//! The task that owns the room.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use futures::FutureExt;
use futures::future::BoxFuture;
use livekit::e2ee::key_provider::{KeyProvider, KeyProviderOptions};
use livekit::e2ee::{E2eeOptions, EncryptionType};
use livekit::options::VideoEncoding;
use livekit::participant::ParticipantKind;
use livekit::prelude::*;
use livekit::webrtc::audio_source::native::NativeAudioSource;
use livekit::webrtc::native::frame_cryptor::EncryptionState;
use livekit::{SendTextOptions, StreamError, StreamReader, TextStreamReader};
use parking_lot::Mutex;
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::timeout;

use crate::audio::{alternatives, devices_of, remaining};
use crate::background::{Background, SharedBackground};
use crate::capture::camera::{self, CameraSource};
use crate::capture::screen::{self, ScreenSource};
use crate::capture::{Capture, CaptureError};
use crate::model::{
    AudioDevice, AudioDevices, CameraState, ChatEntry, Encryption, LocalMedia, MeetingEvent,
    ParticipantView, Quality, Snapshot, Status,
};
use crate::recorder::{self, Recorder};
use crate::video::VideoFeed;

/// The topic LiveKit's web components use for chat.
const CHAT_TOPIC: &str = "lk.chat";
const HOUSEKEEPING_INTERVAL: Duration = Duration::from_millis(500);
/// Where the SDK keeps the key made from the passphrase.
const KEY_INDEX: i32 = 0;
/// How many frames of a participant may fail to decrypt, as in the web app.
const DECRYPTION_FAILURE_TOLERANCE: i32 = 10;
const DECRYPTION_RETRY_INTERVAL: Duration = Duration::from_secs(10);
/// How long a device may take to close before the meeting stops waiting for it.
const RELEASE_TIMEOUT: Duration = Duration::from_secs(5);

/// How to join a meeting.
pub struct JoinRequest {
    /// The LiveKit server, starting with `wss://`.
    pub server_url: String,
    /// The join token, which also names the room and the participant.
    pub token: String,
    /// Turns on end-to-end encryption when set.
    pub passphrase: Option<String>,
    /// Whether to start with the microphone on.
    pub microphone: bool,
    /// The device to record from; `None` leaves it to the system.
    pub microphone_id: Option<String>,
    /// The camera to start with, if any.
    pub camera: Option<CameraSource>,
    /// What the camera shows behind the user from its first frame on.
    pub background: Background,
}

/// What the user wants to happen.
#[derive(Clone, Debug)]
pub enum Command {
    /// Turns the microphone on or off.
    SetMicrophone(bool),
    /// Switches to a camera; `None` turns it off.
    SetCamera(Option<CameraSource>),
    /// Changes what the camera shows behind the user, now and whenever it is on.
    SetBackground(Background),
    /// Shares a screen or window; `None` stops sharing.
    ShareScreen(Option<ScreenSource>),
    /// Records from the device with this id.
    SelectMicrophone(String),
    /// Plays through the device with this id.
    SelectSpeaker(String),
    /// Looks for audio devices that were plugged in or out, and replaces a chosen
    /// one that is gone. The answer is a [`MeetingEvent::AudioDevices`].
    RefreshAudioDevices,
    /// Sends a message to everyone.
    SendChat(String),
    /// Leaves the meeting.
    Leave,
}

/// The UI's handle of a meeting. Dropping it leaves the meeting.
pub struct Meeting {
    commands: UnboundedSender<Command>,
}

impl Meeting {
    /// Starts joining. The receiver works on any async executor and ends with
    /// [`MeetingEvent::Ended`].
    #[must_use]
    pub fn join(runtime: &Handle, request: JoinRequest) -> (Self, UnboundedReceiver<MeetingEvent>) {
        let open_camera =
            |source, background, failures| camera::start(source, background, failures).boxed();
        Self::join_with(runtime, request, Box::new(open_camera))
    }

    fn join_with(
        runtime: &Handle,
        request: JoinRequest,
        open_camera: OpenCamera,
    ) -> (Self, UnboundedReceiver<MeetingEvent>) {
        let (commands, command_rx) = unbounded_channel();
        let (events, event_rx) = unbounded_channel();
        runtime.spawn(run(request, open_camera, command_rx, events));
        (Self { commands }, event_rx)
    }

    /// Queues a command. Failures arrive as [`MeetingEvent::Warning`]; once the
    /// meeting has ended, commands are ignored.
    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// Resolves once the meeting has been left and its devices released, which a
    /// camera that is still opening delays. A device that hangs is given up on.
    pub fn closed(&self) -> impl Future<Output = ()> + use<> {
        let commands = self.commands.clone();
        async move { commands.closed().await }
    }
}

async fn run(
    mut request: JoinRequest,
    open_camera: OpenCamera,
    mut commands: UnboundedReceiver<Command>,
    events: UnboundedSender<MeetingEvent>,
) {
    let _ = events.send(MeetingEvent::Status(Status::Connecting));
    let options = room_options(request.passphrase.as_deref());
    let connect = Room::connect(&request.server_url, &request.token, options);
    tokio::pin!(connect);
    // Commands sent while connecting are applied afterwards.
    let mut pending = Vec::new();
    let connected = loop {
        tokio::select! {
            result = &mut connect => break result,
            command = commands.recv() => match command {
                None | Some(Command::Leave) => {
                    let _ = events.send(MeetingEvent::Ended { error: None });
                    return;
                }
                // The camera must not start with an outdated choice.
                Some(Command::SetBackground(background)) => request.background = background,
                Some(command) => pending.push(command),
            },
        }
    };
    let (room, room_events) = match connected {
        Ok(connected) => connected,
        Err(err) => {
            log::error!("could not join: {err}");
            let error = Some(format!("Could not join the meeting: {err}"));
            let _ = events.send(MeetingEvent::Ended { error });
            return;
        }
    };

    let (failures, mut failure_rx) = unbounded_channel();
    let mut actor = Actor {
        room,
        events,
        audio: None,
        microphone_id: None,
        speaker_id: None,
        microphone: None,
        recorder: None,
        recorded: recorder::source(),
        open_camera,
        camera: None,
        starting_camera: None,
        background: Arc::new(Mutex::new(request.background)),
        screen: None,
        starting_screen: None,
        failures,
        feeds: HashMap::new(),
        undecryptable: HashSet::new(),
        last_snapshot: None,
    };
    actor.emit(MeetingEvent::Status(Status::Connected));
    actor.start_audio();
    actor.publish_snapshot();
    if let Some(id) = request.microphone_id {
        actor.handle(Command::SelectMicrophone(id)).await;
    }
    if request.microphone {
        actor.handle(Command::SetMicrophone(true)).await;
    }
    if request.camera.is_some() {
        actor.handle(Command::SetCamera(request.camera)).await;
    }
    for command in pending {
        actor.handle(command).await;
    }
    let error = actor.run(&mut commands, room_events, &mut failure_rx).await;
    actor.shut_down().await;
    actor.emit(MeetingEvent::Ended { error });
    drop(actor);
    // Each capture keeps a sender until its thread has released the device.
    let released = async { while failure_rx.recv().await.is_some() {} };
    if timeout(RELEASE_TIMEOUT, released).await.is_err() {
        log::warn!("a camera or screen is still in use after the meeting");
    }
}

fn room_options(passphrase: Option<&str>) -> RoomOptions {
    let mut options = RoomOptions::default();
    options.auto_subscribe = true;
    options.adaptive_stream = true;
    options.dynacast = true;
    // A single connection repeats every ICE candidate for each media section. With
    // a few network interfaces that exceeds the server's limit of 256, and it then
    // drops the offer, so that video silently never starts.
    options.single_peer_connection = false;
    options.encryption = passphrase.map(|passphrase| E2eeOptions {
        encryption_type: EncryptionType::Gcm,
        key_provider: KeyProvider::with_shared_key(
            KeyProviderOptions {
                // By default, the SDK keeps failures to itself.
                failure_tolerance: DECRYPTION_FAILURE_TOLERANCE,
                ..KeyProviderOptions::default()
            },
            passphrase.as_bytes().to_vec(),
        ),
    });
    options
}

struct LocalVideo {
    sid: TrackSid,
    _capture: Capture,
}

struct LocalMicrophone {
    track: LocalAudioTrack,
    sid: TrackSid,
    /// Whether it plays what a [`Recorder`] records, and not the SDK.
    is_own: bool,
}

type StartingCapture = BoxFuture<'static, Result<Capture, CaptureError>>;

/// [`camera::start`], or what stands in for it in tests.
type OpenCamera = Box<
    dyn Fn(CameraSource, SharedBackground, UnboundedSender<CaptureError>) -> StartingCapture
        + Send
        + Sync,
>;

/// Never resolves while nothing is starting.
async fn until_started(starting: &mut Option<StartingCapture>) -> Result<Capture, CaptureError> {
    match starting {
        Some(starting) => starting.await,
        None => std::future::pending().await,
    }
}

struct Feed {
    video: VideoFeed,
    /// Set for remote tracks, whose resolution follows the size on screen.
    publication: Option<RemoteTrackPublication>,
    requested: Option<(u32, u32)>,
}

struct Actor {
    room: Room,
    events: UnboundedSender<MeetingEvent>,
    /// Also plays the remote audio. `None` without usable audio devices.
    audio: Option<PlatformAudio>,
    /// Unset until the user picks one.
    microphone_id: Option<String>,
    speaker_id: Option<String>,
    /// Published on first use, then muted and unmuted.
    microphone: Option<LocalMicrophone>,
    /// Set while the SDK cannot record the microphone that is on.
    recorder: Option<Recorder>,
    /// What the `recorder` records.
    recorded: NativeAudioSource,
    open_camera: OpenCamera,
    camera: Option<LocalVideo>,
    /// Set until the camera is open, which takes some of them seconds.
    starting_camera: Option<StartingCapture>,
    background: SharedBackground,
    screen: Option<LocalVideo>,
    /// Set until the first frame. That can take long: the user may have to choose
    /// in a dialog of the system first, or the window may be minimised.
    starting_screen: Option<StartingCapture>,
    failures: UnboundedSender<(TrackSource, CaptureError)>,
    feeds: HashMap<TrackSid, Feed>,
    /// Who sends encrypted media that the passphrase does not fit.
    undecryptable: HashSet<ParticipantIdentity>,
    last_snapshot: Option<Snapshot>,
}

impl Actor {
    /// Returns the reason the meeting ended, or `None` if the user left.
    async fn run(
        &mut self,
        commands: &mut UnboundedReceiver<Command>,
        mut room_events: UnboundedReceiver<RoomEvent>,
        failures: &mut UnboundedReceiver<(TrackSource, CaptureError)>,
    ) -> Option<String> {
        let mut housekeeping = tokio::time::interval(HOUSEKEEPING_INTERVAL);
        let mut decryption_retry = tokio::time::interval(DECRYPTION_RETRY_INTERVAL);
        loop {
            tokio::select! {
                command = commands.recv() => match command {
                    None | Some(Command::Leave) => return None,
                    Some(command) => self.handle(command).await,
                },
                event = room_events.recv() => match event {
                    None => return Some("The connection was closed".to_owned()),
                    Some(RoomEvent::Disconnected { reason }) => return describe(reason.into()),
                    Some(event) => self.on_room_event(event),
                },
                started = until_started(&mut self.starting_camera) => {
                    self.starting_camera = None;
                    if let Err(err) = self.publish_camera(started).await {
                        self.warn(err);
                    }
                }
                started = until_started(&mut self.starting_screen) => {
                    self.starting_screen = None;
                    if let Err(err) = self.publish_screen(started).await {
                        self.warn(err);
                    }
                }
                Some((source, error)) = failures.recv() => {
                    if source == TrackSource::Microphone {
                        log::warn!("{error}");
                        if let Err(err) = self.restart_recorder().await {
                            self.warn(err);
                        }
                    } else {
                        self.warn(error);
                        self.stop_video(source).await;
                    }
                }
                _ = decryption_retry.tick() => {
                    for identity in &self.undecryptable {
                        self.retry_decryption(identity);
                    }
                    continue;
                }
                _ = housekeeping.tick() => {
                    self.request_resolutions();
                    continue;
                }
            }
            self.publish_snapshot();
        }
    }

    async fn shut_down(&mut self) {
        self.camera = None;
        self.starting_camera = None;
        self.screen = None;
        self.starting_screen = None;
        self.feeds.clear();
        if let Err(err) = self.room.close().await {
            log::debug!("closing the room: {err}");
        }
        self.microphone = None;
        self.recorder = None;
        self.audio = None;
    }

    async fn handle(&mut self, command: Command) {
        let result = match command {
            Command::SetMicrophone(on) => self.set_microphone(on).await,
            Command::SetCamera(source) => {
                self.starting_camera = None;
                self.stop_video(TrackSource::Camera).await;
                self.starting_camera = source.map(|source| {
                    let failures = self.failures_of(TrackSource::Camera);
                    (self.open_camera)(source, self.background.clone(), failures)
                });
                Ok(())
            }
            Command::SetBackground(background) => {
                *self.background.lock() = background;
                Ok(())
            }
            Command::ShareScreen(source) => {
                self.stop_video(TrackSource::Screenshare).await;
                let failures = self.failures_of(TrackSource::Screenshare);
                self.starting_screen = source.map(|source| screen::start(source, failures).boxed());
                Ok(())
            }
            Command::SelectMicrophone(id) => {
                let selected = self.select_microphone(&id).await;
                self.list_audio_devices();
                selected
            }
            Command::SelectSpeaker(id) => {
                let selected = self.select_speaker(&id).await;
                self.list_audio_devices();
                selected
            }
            Command::RefreshAudioDevices => self.refresh_audio_devices().await,
            Command::SendChat(text) => self.send_chat(text).await,
            Command::Leave => Ok(()),
        };
        if let Err(err) = result {
            self.warn(err);
        }
        self.publish_snapshot();
    }

    fn start_audio(&mut self) {
        match PlatformAudio::new() {
            Ok(audio) => {
                self.audio = Some(audio);
                self.list_audio_devices();
            }
            Err(err) => self.warn(format!("Audio is not available: {err}")),
        }
    }

    fn list_audio_devices(&self) {
        if let Some(audio) = &self.audio {
            self.emit(MeetingEvent::AudioDevices(AudioDevices {
                microphone_id: self.microphone_id.clone(),
                speaker_id: self.speaker_id.clone(),
                ..devices_of(audio)
            }));
        }
    }

    async fn refresh_audio_devices(&mut self) -> Result<(), CommandError> {
        let Some(audio) = &self.audio else {
            return Ok(());
        };
        let devices = devices_of(audio);
        let microphone = match self.microphone_id.take() {
            Some(id) => self.keep_microphone(id, &devices.microphones).await,
            None => Ok(()),
        };
        let speaker = match self.speaker_id.take() {
            Some(id) => self.keep_speaker(id, &devices.speakers).await,
            None => Ok(()),
        };
        self.list_audio_devices();
        microphone.and(speaker)
    }

    async fn keep_microphone(
        &mut self,
        id: String,
        all: &[AudioDevice],
    ) -> Result<(), CommandError> {
        match remaining(&id, all) {
            Some(device) if device.id != id => self.select_microphone(&device.id).await,
            device => {
                self.microphone_id = device.map(|_| id);
                Ok(())
            }
        }
    }

    async fn keep_speaker(&mut self, id: String, all: &[AudioDevice]) -> Result<(), CommandError> {
        match remaining(&id, all) {
            Some(device) if device.id != id => self.select_speaker(&device.id).await,
            device => {
                self.speaker_id = device.map(|_| id);
                Ok(())
            }
        }
    }

    async fn set_microphone(&mut self, on: bool) -> Result<(), CommandError> {
        if on {
            return self.turn_microphone_on(None).await;
        }
        self.recorder = None;
        if let Some(microphone) = &self.microphone {
            microphone.track.mute();
            // Also turns off the system's microphone indicator.
            if let Some(audio) = &self.audio {
                audio.stop_recording()?;
            }
        }
        Ok(())
    }

    fn is_microphone_on(&self) -> bool {
        let microphone = self.microphone.as_ref();
        microphone.is_some_and(|microphone| !microphone.track.is_muted())
    }

    /// Settles for another microphone if the chosen one does not work, preferably
    /// for the `previous` one.
    async fn turn_microphone_on(&mut self, previous: Option<&str>) -> Result<(), CommandError> {
        if let Err(err) = self.record().await {
            self.replace_microphone(previous, err).await?;
        }
        self.publish_microphone().await
    }

    /// Records with the chosen microphone. The SDK goes first. Both at once would
    /// send everything twice, as the SDK adds its recording to every track.
    async fn record(&mut self) -> Result<(), CommandError> {
        self.recorder = None;
        let audio = self.audio.as_ref().ok_or(CommandError::NoAudioDevice)?;
        let Err(err) = audio.start_recording() else {
            return Ok(());
        };
        let started = Recorder::start(
            self.recorded.clone(),
            self.microphone_id.clone(),
            self.speaker_id.clone(),
            self.failures_of(TrackSource::Microphone),
        );
        match started.await {
            Ok(recorder) => {
                log::info!("recording without the SDK, as it cannot: {err}");
                self.recorder = Some(recorder);
                Ok(())
            }
            Err(own) => {
                log::warn!("recording without the SDK failed, too: {own}");
                Err(err.into())
            }
        }
    }

    /// Publishes what is being recorded, in place of an earlier track if that
    /// plays the other recording.
    async fn publish_microphone(&mut self) -> Result<(), CommandError> {
        let audio = self.audio.as_ref().ok_or(CommandError::NoAudioDevice)?;
        let is_own = self.recorder.is_some();
        let source = if is_own {
            RtcAudioSource::Native(self.recorded.clone())
        } else {
            audio.rtc_source()
        };
        if let Some(microphone) = &self.microphone
            && microphone.is_own == is_own
        {
            microphone.track.unmute();
            return Ok(());
        }
        let participant = self.room.local_participant();
        if let Some(old) = self.microphone.take()
            && let Err(err) = participant.unpublish_track(&old.sid).await
        {
            log::warn!("could not unpublish the microphone: {err}");
        }
        let track = LocalAudioTrack::create_audio_track("microphone", source);
        let options = TrackPublishOptions {
            source: TrackSource::Microphone,
            ..Default::default()
        };
        let publication = participant
            .publish_track(LocalTrack::Audio(track.clone()), options)
            .await?;
        self.microphone = Some(LocalMicrophone {
            track,
            sid: publication.sid(),
            is_own,
        });
        Ok(())
    }

    /// After a failure, such as when the microphone was unplugged or got another
    /// format in the system's settings.
    async fn restart_recorder(&mut self) -> Result<(), CommandError> {
        self.recorder = None;
        let failed = self.microphone_id.clone();
        self.refresh_audio_devices().await?;
        if self.is_microphone_on() && self.microphone_id == failed {
            self.turn_microphone_on(None).await?;
        }
        Ok(())
    }

    async fn select_microphone(&mut self, id: &str) -> Result<(), CommandError> {
        let Some(name) = self.point_sdk_to(id)? else {
            return Ok(());
        };
        self.recorder = None;
        log::info!("the microphone is now {name}");
        let previous = self.microphone_id.replace(id.to_owned());
        if self.is_microphone_on() {
            self.turn_microphone_on(previous.as_deref()).await?;
        }
        Ok(())
    }

    /// Returns the name of the microphone, or `None` if it is gone. Recording has
    /// to be started again after this.
    fn point_sdk_to(&self, id: &str) -> Result<Option<String>, CommandError> {
        let Some(audio) = &self.audio else {
            return Ok(None);
        };
        let device = audio.recording_devices().find(|d| d.id.as_str() == id);
        let Some(device) = device else {
            return Ok(None);
        };
        // The SDK would start the new one right away, and fail if it cannot use it.
        if audio.is_recording_initialized() {
            audio.stop_recording()?;
        }
        audio.switch_recording_device(&device.id)?;
        Ok(Some(device.name))
    }

    /// Records with another microphone, as the chosen one failed with `err`.
    async fn replace_microphone(
        &mut self,
        previous: Option<&str>,
        err: CommandError,
    ) -> Result<(), CommandError> {
        let audio = self.audio.as_ref().ok_or(CommandError::NoAudioDevice)?;
        let devices = devices_of(audio).microphones;
        let broken = self.microphone_id.take();
        for device in alternatives(broken.as_deref(), previous, &devices) {
            if !matches!(self.point_sdk_to(&device.id), Ok(Some(_))) {
                continue;
            }
            self.microphone_id = Some(device.id.clone());
            if self.record().await.is_ok() {
                let name = match &broken {
                    Some(id) => devices
                        .iter()
                        .find(|device| device.id == *id)
                        .map_or("The chosen microphone", |device| &device.name),
                    None => "The default microphone",
                };
                self.warn(format!(
                    "{name} does not work here. Using {} instead.",
                    device.name
                ));
                self.list_audio_devices();
                return Ok(());
            }
        }
        self.microphone_id = None;
        // Nothing is recorded, so do not look as if it were.
        if let Some(microphone) = &self.microphone {
            microphone.track.mute();
        }
        Err(err)
    }

    async fn select_speaker(&mut self, id: &str) -> Result<(), CommandError> {
        if let Some(audio) = &self.audio
            && let Some(device) = audio.playout_devices().find(|d| d.id.as_str() == id)
        {
            audio.switch_playout_device(&device.id)?;
            log::info!("the speaker is now {}", device.name);
            self.speaker_id = Some(id.to_owned());
        }
        // It removes the echo of one speaker only.
        if self.recorder.is_some() {
            self.turn_microphone_on(None).await?;
        }
        Ok(())
    }
    async fn publish_camera(
        &mut self,
        started: Result<Capture, CaptureError>,
    ) -> Result<(), CommandError> {
        let capture = started?;
        let options = TrackPublishOptions {
            source: TrackSource::Camera,
            simulcast: true,
            ..Default::default()
        };
        self.camera = Some(self.publish_video("camera", capture, options).await?);
        Ok(())
    }

    async fn publish_screen(
        &mut self,
        started: Result<Capture, CaptureError>,
    ) -> Result<(), CommandError> {
        let capture = started?;
        let options = TrackPublishOptions {
            source: TrackSource::Screenshare,
            // Text has to stay sharp, so there are no low-resolution layers.
            simulcast: false,
            video_encoding: Some(VideoEncoding {
                max_bitrate: 2_500_000,
                max_framerate: 15.0,
            }),
            ..Default::default()
        };
        self.screen = Some(self.publish_video("screen", capture, options).await?);
        Ok(())
    }

    async fn publish_video(
        &mut self,
        name: &str,
        capture: Capture,
        options: TrackPublishOptions,
    ) -> Result<LocalVideo, CommandError> {
        // As in a mirror, but only for the local preview.
        let is_mirrored = options.source == TrackSource::Camera;
        log::info!("publishing {name} at {:?}", capture.resolution);
        let track = LocalVideoTrack::create_video_track(name, capture.source.clone());
        let publication = self
            .room
            .local_participant()
            .publish_track(LocalTrack::Video(track.clone()), options)
            .await?;
        let sid = publication.sid();
        self.feeds.insert(
            sid.clone(),
            Feed {
                video: VideoFeed::new(track.rtc_track(), is_mirrored),
                publication: None,
                requested: None,
            },
        );
        Ok(LocalVideo {
            sid,
            _capture: capture,
        })
    }

    async fn stop_video(&mut self, source: TrackSource) {
        let video = match source {
            TrackSource::Camera => self.camera.take(),
            TrackSource::Screenshare => self.screen.take(),
            _ => None,
        };
        let Some(video) = video else { return };
        self.feeds.remove(&video.sid);
        let participant = self.room.local_participant();
        if let Err(err) = participant.unpublish_track(&video.sid).await {
            log::warn!("could not unpublish {source:?}: {err}");
        }
    }

    /// A sender for one capture that tags its failures with their source.
    fn failures_of(&self, source: TrackSource) -> UnboundedSender<CaptureError> {
        let (tx, mut rx) = unbounded_channel();
        let failures = self.failures.clone();
        tokio::spawn(async move {
            while let Some(error) = rx.recv().await {
                let _ = failures.send((source, error));
            }
        });
        tx
    }

    async fn send_chat(&mut self, text: String) -> Result<(), CommandError> {
        let participant = self.room.local_participant();
        let options = SendTextOptions::new_with_topic(CHAT_TOPIC);
        participant.send_text(&text, options).await?;
        self.emit(MeetingEvent::Chat(ChatEntry {
            sender: display_name(&Participant::Local(participant)),
            is_local: true,
            is_encrypted: self.room.e2ee_manager().is_dc_encryption_enabled(),
            text,
            sent_at: SystemTime::now(),
        }));
        Ok(())
    }

    fn on_room_event(&mut self, event: RoomEvent) {
        match event {
            RoomEvent::TrackSubscribed {
                track: RemoteTrack::Video(track),
                publication,
                ..
            } => {
                self.feeds.insert(
                    publication.sid(),
                    Feed {
                        video: VideoFeed::new(track.rtc_track(), false),
                        publication: Some(publication),
                        requested: None,
                    },
                );
                self.request_resolutions();
            }
            RoomEvent::TrackUnsubscribed { publication, .. } => {
                self.feeds.remove(&publication.sid());
            }
            // A full reconnect publishes the local tracks again, under new ids.
            RoomEvent::LocalTrackRepublished {
                previous_sid,
                publication,
                ..
            } => {
                let sid = publication.sid();
                if let Some(feed) = self.feeds.remove(&previous_sid) {
                    self.feeds.insert(sid.clone(), feed);
                }
                for video in [&mut self.camera, &mut self.screen].into_iter().flatten() {
                    if video.sid == previous_sid {
                        video.sid = sid.clone();
                    }
                }
            }
            RoomEvent::TextStreamOpened {
                reader,
                topic,
                participant_identity,
            } if topic == CHAT_TOPIC => {
                if let Some(reader) = reader.take() {
                    self.receive_chat(reader, &participant_identity);
                }
            }
            RoomEvent::E2eeStateChanged {
                participant: Participant::Remote(participant),
                state,
            } => self.on_encryption_state(participant.identity(), state),
            // They may come back with another passphrase.
            RoomEvent::ParticipantDisconnected(participant) => {
                self.undecryptable.remove(&participant.identity());
            }
            RoomEvent::TrackSubscriptionFailed {
                error, track_sid, ..
            } => log::warn!("could not subscribe to {track_sid}: {error}"),
            RoomEvent::Reconnecting => self.emit(MeetingEvent::Status(Status::Reconnecting)),
            RoomEvent::Reconnected => self.emit(MeetingEvent::Status(Status::Connected)),
            // Everything else only matters for the snapshot, taken after each event.
            _ => {}
        }
    }

    fn on_encryption_state(&mut self, identity: ParticipantIdentity, state: EncryptionState) {
        match state {
            EncryptionState::DecryptionFailed | EncryptionState::MissingKey => {
                log::warn!("cannot decrypt the media of a participant: {state:?}");
                self.retry_decryption(&identity);
                self.undecryptable.insert(identity);
            }
            EncryptionState::Ok => {
                self.undecryptable.remove(&identity);
            }
            _ => {}
        }
    }

    /// Sets the participant's key again. WebRTC gives up on a key after too many
    /// failures, counted over the whole meeting, even if it fits most of the time.
    fn retry_decryption(&self, identity: &ParticipantIdentity) {
        if let Some(keys) = self.room.e2ee_manager().key_provider()
            && let Some(key) = keys.get_shared_key(KEY_INDEX)
        {
            keys.set_key(identity, KEY_INDEX, key);
        }
    }

    /// Reads the message off the actor, as its text may still be arriving.
    fn receive_chat(&self, reader: TextStreamReader, identity: &ParticipantIdentity) {
        let sender = self
            .room
            .remote_participants()
            .remove(identity)
            .map_or_else(
                || identity.to_string(),
                |participant| display_name(&Participant::Remote(participant)),
            );
        let is_encrypted = reader.info().encryption_type != EncryptionType::None;
        let events = self.events.clone();
        tokio::spawn(async move {
            match reader.read_all().await {
                Ok(text) => {
                    let _ = events.send(MeetingEvent::Chat(ChatEntry {
                        sender,
                        is_local: false,
                        is_encrypted,
                        text,
                        sent_at: SystemTime::now(),
                    }));
                }
                Err(err) => log::warn!("incomplete chat message: {err}"),
            }
        });
    }

    /// Asks the server for no more than what is visible.
    fn request_resolutions(&mut self) {
        for feed in self.feeds.values_mut() {
            let size = feed.video.display_size();
            if let Some(publication) = &feed.publication
                && feed.requested != Some(size)
            {
                publication.update_video_dimensions(TrackDimension(size.0, size.1));
                feed.requested = Some(size);
            }
        }
    }

    fn publish_snapshot(&mut self) {
        let snapshot = self.snapshot();
        if self.last_snapshot.as_ref() != Some(&snapshot) {
            self.last_snapshot = Some(snapshot.clone());
            self.emit(MeetingEvent::Snapshot(snapshot));
        }
    }

    fn snapshot(&self) -> Snapshot {
        let mut remote: Vec<_> = self
            .room
            .remote_participants()
            .into_values()
            // The recorder joins as a participant of its own.
            .filter(|participant| participant.kind() != ParticipantKind::Egress)
            .map(Participant::Remote)
            .collect();
        // A stable order keeps tiles from jumping around.
        remote.sort_by_key(|participant| (participant.joined_at(), participant.identity().0));

        let local = Participant::Local(self.room.local_participant());
        Snapshot {
            participants: std::iter::once(local)
                .chain(remote)
                .map(|participant| self.view(&participant))
                .collect(),
            local: LocalMedia {
                microphone: self.is_microphone_on(),
                camera: if self.camera.is_some() {
                    CameraState::On
                } else if self.starting_camera.is_some() {
                    CameraState::Starting
                } else {
                    CameraState::Off
                },
                screen: self.screen.is_some(),
                background: *self.background.lock(),
            },
            is_recording: self.room.active_recording(),
        }
    }

    fn view(&self, participant: &Participant) -> ParticipantView {
        let publications = participant.track_publications();
        let active = |source: TrackSource| {
            publications
                .values()
                .find(|publication| publication.source() == source && !publication.is_muted())
        };
        let feed = |source| {
            active(source)
                .and_then(|publication| self.feeds.get(&publication.sid()))
                .map(|feed| feed.video.clone())
        };
        ParticipantView {
            identity: participant.identity().to_string(),
            name: display_name(participant),
            is_local: matches!(participant, Participant::Local(_)),
            is_speaking: participant.is_speaking(),
            is_muted: active(TrackSource::Microphone).is_none(),
            quality: match participant.connection_quality() {
                ConnectionQuality::Excellent | ConnectionQuality::Good => Quality::Good,
                ConnectionQuality::Poor => Quality::Poor,
                ConnectionQuality::Lost => Quality::Lost,
            },
            encryption: encryption_of(
                publications.values().map(TrackPublication::encryption_type),
                self.undecryptable.contains(&participant.identity()),
            ),
            camera: feed(TrackSource::Camera),
            screen: feed(TrackSource::Screenshare),
        }
    }

    fn warn(&self, message: impl fmt::Display) {
        log::warn!("{message}");
        self.emit(MeetingEvent::Warning(message.to_string()));
    }

    fn emit(&self, event: MeetingEvent) {
        let _ = self.events.send(event);
    }
}

/// Judges a participant by what they publish, even while it is muted. What is not
/// encrypted weighs more than what does not fit the passphrase.
fn encryption_of(
    published: impl IntoIterator<Item = EncryptionType>,
    is_undecryptable: bool,
) -> Encryption {
    let mut published = published.into_iter().peekable();
    if published.peek().is_none() {
        Encryption::Unknown
    } else if published.any(|encryption| encryption == EncryptionType::None) {
        Encryption::Unencrypted
    } else if is_undecryptable {
        Encryption::Undecryptable
    } else {
        Encryption::Encrypted
    }
}

fn display_name(participant: &Participant) -> String {
    let name = participant.name();
    if name.is_empty() {
        participant.identity().to_string()
    } else {
        name
    }
}

fn describe(reason: DisconnectReason) -> Option<String> {
    let message = match reason {
        DisconnectReason::ClientInitiated => return None,
        DisconnectReason::DuplicateIdentity => "You joined this meeting from another device",
        DisconnectReason::ParticipantRemoved => "You were removed from the meeting",
        DisconnectReason::RoomDeleted | DisconnectReason::RoomClosed => "The meeting was ended",
        DisconnectReason::ServerShutdown => "The server is shutting down",
        _ => return Some(format!("The connection was lost ({reason:?})")),
    };
    Some(message.to_owned())
}

/// Why a command failed. The messages are fit for the user.
#[derive(Debug, thiserror::Error)]
enum CommandError {
    #[error("There is no audio device")]
    NoAudioDevice,
    #[error("The server refused the request: {0}")]
    Room(#[from] RoomError),
    #[error("Audio device error: {0}")]
    Audio(#[from] AudioError),
    #[error("Could not capture video: {0}")]
    Capture(#[from] CaptureError),
    #[error("Could not send the message: {0}")]
    Chat(#[from] StreamError),
}

#[cfg(test)]
mod tests {
    use livekit_api::access_token::{AccessToken, VideoGrants};
    use nokhwa::utils::CameraIndex;
    use rstest::rstest;

    use crate::capture::start_when_told;

    use super::*;

    const PATIENCE: Duration = Duration::from_secs(10);

    /// A meeting with a camera that opens when told, like one that is slow.
    struct SlowStart {
        meeting: Meeting,
        events: UnboundedReceiver<MeetingEvent>,
        /// Lets the camera open.
        open: std::sync::mpsc::Sender<()>,
        /// Tells when the camera has been released.
        released: UnboundedReceiver<()>,
    }

    impl SlowStart {
        /// Joins with the camera on, and returns while it is still opening.
        async fn join(room: &str) -> Self {
            let grants = VideoGrants {
                room: room.to_owned(),
                room_join: true,
                ..Default::default()
            };
            let token = AccessToken::with_api_key("devkey", "secret")
                .with_identity("Ayu")
                .with_grants(grants)
                .to_jwt()
                .unwrap();
            let request = JoinRequest {
                server_url: "ws://127.0.0.1:7880".to_owned(),
                token,
                passphrase: None,
                microphone: false,
                microphone_id: None,
                camera: Some(CameraSource::Device {
                    index: CameraIndex::Index(0),
                    name: "Slow camera".to_owned(),
                }),
                background: Background::None,
            };
            let (open, told) = std::sync::mpsc::channel();
            let (begin, mut opening) = unbounded_channel();
            let (release, released) = unbounded_channel();
            let told = Arc::new(Mutex::new(told));
            let open_camera: OpenCamera =
                Box::new(move |source, background, failures| match source {
                    CameraSource::Device { .. } => {
                        start_when_told(begin.clone(), told.clone(), release.clone(), failures)
                            .boxed()
                    }
                    CameraSource::TestPattern => {
                        camera::start(source, background, failures).boxed()
                    }
                });
            let (meeting, events) = Meeting::join_with(&Handle::current(), request, open_camera);
            let mut this = Self {
                meeting,
                events,
                open,
                released,
            };
            this.event(|event| matches!(event, MeetingEvent::Status(Status::Connected)))
                .await;
            // A start that is cancelled earlier has no camera to release.
            timeout(PATIENCE, opening.recv()).await.unwrap();
            this
        }

        /// Waits for such an event, and returns the states of the camera until then.
        async fn event(&mut self, is_it: impl Fn(&MeetingEvent) -> bool) -> Vec<CameraState> {
            let mut states = Vec::new();
            let search = async {
                loop {
                    let event = self.events.recv().await.expect("the meeting goes on");
                    if let MeetingEvent::Snapshot(snapshot) = &event {
                        states.push(snapshot.local.camera);
                    }
                    if is_it(&event) {
                        return;
                    }
                }
            };
            timeout(PATIENCE, search).await.expect("in time");
            states
        }

        async fn camera(&mut self, expected: CameraState) {
            self.event(|event| {
                matches!(event, MeetingEvent::Snapshot(now) if now.local.camera == expected)
            })
            .await;
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs a LiveKit dev server"]
    async fn leaving_should_not_wait_for_the_camera() {
        let mut ayu = SlowStart::join("test-slow-leave").await;
        ayu.meeting.send(Command::Leave);
        ayu.event(|event| matches!(event, MeetingEvent::Ended { error: None }))
            .await;
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs a LiveKit dev server"]
    async fn closed_should_wait_until_the_camera_is_released() {
        let mut ayu = SlowStart::join("test-slow-closed").await;
        ayu.camera(CameraState::Starting).await;
        ayu.meeting.send(Command::Leave);
        ayu.event(|event| matches!(event, MeetingEvent::Ended { error: None }))
            .await;
        let closed = ayu.meeting.closed();
        tokio::pin!(closed);
        let early = timeout(Duration::from_millis(300), &mut closed).await;
        assert!(early.is_err(), "the camera is still opening");
        ayu.open.send(()).unwrap();
        timeout(PATIENCE, closed).await.unwrap();
        assert_eq!(ayu.released.try_recv(), Ok(()));
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs a LiveKit dev server"]
    async fn chat_should_not_wait_for_the_camera() {
        let mut ayu = SlowStart::join("test-slow-chat").await;
        ayu.meeting.send(Command::SendChat("Hi".to_owned()));
        ayu.event(|event| matches!(event, MeetingEvent::Chat(_)))
            .await;
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs a LiveKit dev server"]
    async fn camera_should_be_on_once_it_has_opened() {
        let mut ayu = SlowStart::join("test-slow-open").await;
        ayu.camera(CameraState::Starting).await;
        ayu.open.send(()).unwrap();
        ayu.camera(CameraState::On).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs a LiveKit dev server"]
    async fn camera_should_stay_off_when_turned_off_while_it_opens() {
        let mut ayu = SlowStart::join("test-slow-off").await;
        ayu.camera(CameraState::Starting).await;
        ayu.meeting.send(Command::SetCamera(None));
        ayu.camera(CameraState::Off).await;
        ayu.open.send(()).unwrap();
        timeout(PATIENCE, ayu.released.recv()).await.unwrap();
        ayu.meeting.send(Command::SendChat("Still off?".to_owned()));
        let states = ayu
            .event(|event| matches!(event, MeetingEvent::Chat(_)))
            .await;
        assert!(!states.contains(&CameraState::On), "{states:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs a LiveKit dev server"]
    async fn switching_should_not_wait_for_the_slow_camera() {
        let mut ayu = SlowStart::join("test-slow-switch").await;
        ayu.camera(CameraState::Starting).await;
        let other = CameraSource::TestPattern;
        ayu.meeting.send(Command::SetCamera(Some(other)));
        ayu.camera(CameraState::On).await;
    }

    #[test]
    fn describe_should_be_silent_when_the_user_left() {
        assert_eq!(describe(DisconnectReason::ClientInitiated), None);
    }

    #[rstest]
    #[case::kicked(
        DisconnectReason::ParticipantRemoved,
        "You were removed from the meeting"
    )]
    #[case::ended(DisconnectReason::RoomDeleted, "The meeting was ended")]
    #[case::unknown(
        DisconnectReason::UnknownReason,
        "The connection was lost (UnknownReason)"
    )]
    fn describe_should_explain(#[case] reason: DisconnectReason, #[case] expected: &str) {
        assert_eq!(describe(reason).as_deref(), Some(expected));
    }

    #[rstest]
    #[case::nothing(&[], false, Encryption::Unknown)]
    #[case::nothing_any_more(&[], true, Encryption::Unknown)]
    #[case::encrypted(&[EncryptionType::Gcm; 2], false, Encryption::Encrypted)]
    #[case::other_key(&[EncryptionType::Gcm], true, Encryption::Undecryptable)]
    #[case::partly(
        &[EncryptionType::Gcm, EncryptionType::None],
        false,
        Encryption::Unencrypted
    )]
    #[case::worst_first(
        &[EncryptionType::Gcm, EncryptionType::None],
        true,
        Encryption::Unencrypted
    )]
    fn encryption_of_should_tell(
        #[case] published: &[EncryptionType],
        #[case] is_undecryptable: bool,
        #[case] expected: Encryption,
    ) {
        let published = published.iter().copied();
        assert_eq!(encryption_of(published, is_undecryptable), expected);
    }

    #[test]
    fn room_options_should_not_encrypt_without_a_passphrase() {
        assert!(room_options(None).encryption.is_none());
    }

    #[test]
    fn room_options_should_encrypt_with_a_passphrase() {
        assert!(room_options(Some("secret")).encryption.is_some());
    }
}
