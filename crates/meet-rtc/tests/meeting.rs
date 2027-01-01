//! Meetings on a real server. Start one with `livekit-server --dev`, then run
//! `cargo test -p meet-rtc --test meeting -- --ignored`.
#![expect(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a failed setup should fail the test"
)]

use std::time::Duration;

use livekit::e2ee::key_provider::{KeyProvider, KeyProviderOptions};
use livekit::e2ee::{E2eeOptions, EncryptionType};
use livekit::options::TrackPublishOptions;
use livekit::prelude::*;
use livekit::webrtc::prelude::*;
use livekit::webrtc::video_source::native::NativeVideoSource;
use livekit::webrtc::video_source::{RtcVideoSource, VideoResolution};
use livekit_api::access_token::{AccessToken, VideoGrants};
use tokio::runtime::Handle;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::timeout;

use meet_rtc::{
    Background, BgraFrame, CameraPreview, CameraSource, ChatEntry, Command, Encryption,
    JoinRequest, Meeting, MeetingEvent, PreviewEvent, Snapshot, VideoFeed,
};

const URL: &str = "ws://127.0.0.1:7880";
const PATIENCE: Duration = Duration::from_secs(20);

fn token(room: &str, name: &str) -> String {
    AccessToken::with_api_key("devkey", "secret")
        .with_identity(name)
        .with_name(name)
        .with_grants(VideoGrants {
            room: room.to_owned(),
            room_join: true,
            ..Default::default()
        })
        .to_jwt()
        .unwrap()
}

struct Guest {
    meeting: Meeting,
    events: UnboundedReceiver<MeetingEvent>,
    latest: Snapshot,
}

impl Guest {
    async fn join(room: &str, name: &str, passphrase: Option<&str>) -> Self {
        Self::join_with(room, name, passphrase, None, Background::None).await
    }

    /// Joins and waits until in the room.
    async fn join_with(
        room: &str,
        name: &str,
        passphrase: Option<&str>,
        camera: Option<CameraSource>,
        background: Background,
    ) -> Self {
        // Shown with `RUST_LOG=debug`; only the first of the tests gets to set it up.
        let _ = env_logger::builder().is_test(true).try_init();
        let request = JoinRequest {
            server_url: URL.to_owned(),
            token: token(room, name),
            passphrase: passphrase.map(ToOwned::to_owned),
            microphone: false,
            microphone_id: None,
            camera,
            background,
        };
        let (meeting, events) = Meeting::join(&Handle::current(), request);
        let mut guest = Self {
            meeting,
            events,
            latest: Snapshot::default(),
        };
        guest
            .snapshot(|snapshot| (!snapshot.participants.is_empty()).then_some(()))
            .await;
        guest
    }

    async fn event<T>(&mut self, mut pick: impl FnMut(MeetingEvent) -> Option<T>) -> T {
        let search = async {
            loop {
                let event = self.events.recv().await.expect("the meeting goes on");
                let description = format!("{event:?}");
                if let MeetingEvent::Snapshot(snapshot) = &event {
                    self.latest = snapshot.clone();
                }
                if let Some(found) = pick(event) {
                    return found;
                }
                assert!(!description.starts_with("Ended"), "{description}");
            }
        };
        timeout(PATIENCE, search).await.expect("in time")
    }

    /// Looks at the current state of the room first, then at every change.
    async fn snapshot<T>(&mut self, mut pick: impl FnMut(&Snapshot) -> Option<T>) -> T {
        if let Some(found) = pick(&self.latest) {
            return found;
        }
        self.event(|event| match event {
            MeetingEvent::Snapshot(snapshot) => pick(&snapshot),
            _ => None,
        })
        .await
    }

    /// The camera of the only other participant, once it is on.
    async fn others_camera(&mut self) -> VideoFeed {
        self.snapshot(|snapshot| {
            snapshot
                .participants
                .iter()
                .find(|participant| !participant.is_local)?
                .camera
                .clone()
        })
        .await
    }

    /// Waits until the only other participant's encryption is in this state.
    async fn see_others_encryption(&mut self, expected: Encryption) {
        self.snapshot(|snapshot| {
            let other = snapshot.participants.iter().find(|p| !p.is_local)?;
            (other.encryption == expected).then_some(())
        })
        .await;
    }

    async fn next_chat(&mut self) -> ChatEntry {
        self.event(|event| match event {
            MeetingEvent::Chat(entry) => Some(entry),
            _ => None,
        })
        .await
    }

    fn turn_camera_on(&self) {
        self.meeting
            .send(Command::SetCamera(Some(CameraSource::TestPattern)));
    }
}

async fn next_frame(feed: &VideoFeed) -> BgraFrame {
    let mut frames = feed.frames();
    loop {
        if let Some(frame) = feed.take_frame() {
            return frame;
        }
        frames.changed().await.unwrap();
    }
}

/// Whether the frame shows the test pattern's first bar, which is light grey.
fn shows_test_pattern(frame: &BgraFrame) -> bool {
    let row = frame.height as usize / 2 * frame.width as usize;
    let pixel = &frame.data.as_chunks::<4>().0[row + frame.width as usize / 14];
    pixel[..3].iter().all(|channel| channel.abs_diff(191) < 30)
}

/// Whether the frame shows the road of this background, which is far darker than
/// the test pattern.
fn shows_nature(frame: &BgraFrame) -> bool {
    let row = (frame.height as usize - 8) * frame.width as usize;
    let pixel = &frame.data.as_chunks::<4>().0[row + frame.width as usize / 2];
    pixel[..3].iter().all(|channel| *channel < 80)
}

/// Receives the pattern, allowing for a sweeping line and a blurry start.
async fn see_test_pattern(feed: &VideoFeed) {
    timeout(PATIENCE, async {
        while !shows_test_pattern(&next_frame(feed).await) {}
    })
    .await
    .expect("the test pattern arrives");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn camera_should_be_visible_to_others() {
    let ayu = Guest::join("test-camera", "Ayu", None).await;
    let mut budi = Guest::join("test-camera", "Budi", None).await;
    ayu.turn_camera_on();
    see_test_pattern(&budi.others_camera().await).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn camera_should_be_visible_when_on_from_the_start() {
    let mut budi = Guest::join("test-camera-start", "Budi", None).await;
    let camera = Some(CameraSource::TestPattern);
    let _ayu = Guest::join_with("test-camera-start", "Ayu", None, camera, Background::None).await;
    see_test_pattern(&budi.others_camera().await).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn camera_should_move_from_the_preview_to_the_meeting() {
    let mut budi = Guest::join("test-preview", "Budi", None).await;
    let camera = CameraSource::TestPattern;
    let (preview, mut events) =
        CameraPreview::start(&Handle::current(), camera.clone(), Background::None);
    let event = timeout(PATIENCE, events.recv()).await.expect("in time");
    assert!(matches!(event, Some(PreviewEvent::Started(_))), "{event:?}");
    drop(preview);
    let _ayu = Guest::join_with("test-preview", "Ayu", None, Some(camera), Background::None).await;
    see_test_pattern(&budi.others_camera().await).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn background_should_hide_the_room_from_the_first_frame_on() {
    let mut budi = Guest::join("test-background-start", "Budi", None).await;
    let camera = Some(CameraSource::TestPattern);
    let nature = Background::Nature;
    let _ayu = Guest::join_with("test-background-start", "Ayu", None, camera, nature).await;
    let feed = budi.others_camera().await;
    for number in 0..40 {
        let frame = timeout(PATIENCE, next_frame(&feed)).await.expect("in time");
        assert!(shows_nature(&frame), "frame {number} shows the room");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn encrypted_camera_should_be_visible_with_the_passphrase() {
    let ayu = Guest::join("test-encrypted", "Ayu", Some("rahasia")).await;
    let mut budi = Guest::join("test-encrypted", "Budi", Some("rahasia")).await;
    ayu.turn_camera_on();
    see_test_pattern(&budi.others_camera().await).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn encrypted_camera_should_be_hidden_without_the_passphrase() {
    let ayu = Guest::join("test-eavesdropper", "Ayu", Some("rahasia")).await;
    let mut eve = Guest::join("test-eavesdropper", "Eve", Some("salah")).await;
    ayu.turn_camera_on();
    let feed = eve.others_camera().await;
    let seen = timeout(Duration::from_secs(5), async {
        while !shows_test_pattern(&next_frame(&feed).await) {}
    });
    assert!(seen.await.is_err(), "Eve can see the picture");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn encryption_should_be_unknown_until_something_is_published() {
    let mut ayu = Guest::join("test-encryption-unknown", "Ayu", Some("rahasia")).await;
    let budi = Guest::join("test-encryption-unknown", "Budi", Some("rahasia")).await;
    ayu.see_others_encryption(Encryption::Unknown).await;
    budi.turn_camera_on();
    ayu.see_others_encryption(Encryption::Encrypted).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn encrypted_meeting_should_point_out_a_guest_without_a_passphrase() {
    let mut ayu = Guest::join("test-unencrypted", "Ayu", Some("rahasia")).await;
    let eve = Guest::join("test-unencrypted", "Eve", None).await;
    eve.turn_camera_on();
    ayu.see_others_encryption(Encryption::Unencrypted).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn encrypted_meeting_should_point_out_another_passphrase_until_it_fits() {
    let mut ayu = Guest::join("test-passphrase", "Ayu", Some("rahasia")).await;
    let eve = Guest::join("test-passphrase", "Eve", Some("salah")).await;
    eve.turn_camera_on();
    ayu.see_others_encryption(Encryption::Undecryptable).await;
    drop(eve);
    ayu.snapshot(|snapshot| (snapshot.participants.len() == 1).then_some(()))
        .await;

    let eve = Guest::join("test-passphrase", "Eve", Some("rahasia")).await;
    eve.turn_camera_on();
    see_test_pattern(&ayu.others_camera().await).await;
    ayu.see_others_encryption(Encryption::Encrypted).await;
}

/// Uses the SDK itself, as the app cannot change its passphrase in a meeting.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn encrypted_camera_should_return_after_a_spell_of_failures() {
    let mut ayu = Guest::join("test-recovery", "Ayu", Some("rahasia")).await;
    let keys = KeyProvider::with_shared_key(KeyProviderOptions::default(), b"rahasia".to_vec());
    let mut options = RoomOptions::default();
    options.encryption = Some(E2eeOptions {
        encryption_type: EncryptionType::Gcm,
        key_provider: keys.clone(),
    });
    let token = token("test-recovery", "Budi");
    let (budi, _events) = Room::connect(URL, &token, options).await.unwrap();
    let (width, height) = (320, 180);
    let source = NativeVideoSource::new(VideoResolution { width, height }, false);
    let track =
        LocalVideoTrack::create_video_track("camera", RtcVideoSource::Native(source.clone()));
    let camera = TrackPublishOptions {
        source: TrackSource::Camera,
        ..Default::default()
    };
    budi.local_participant()
        .publish_track(LocalTrack::Video(track), camera)
        .await
        .unwrap();
    let _filming = tokio::spawn(async move {
        loop {
            let picture = I420Buffer::new(width, height);
            source.capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, picture));
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    });
    ayu.see_others_encryption(Encryption::Encrypted).await;
    let feed = ayu.others_camera().await;
    next_frame(&feed).await;

    keys.set_shared_key(b"salah".to_vec(), 0);
    ayu.see_others_encryption(Encryption::Undecryptable).await;
    keys.set_shared_key(b"rahasia".to_vec(), 0);
    ayu.see_others_encryption(Encryption::Encrypted).await;
    // One may be left from before.
    let _ = feed.take_frame();
    timeout(PATIENCE, next_frame(&feed))
        .await
        .expect("the camera returns");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn camera_should_disappear_when_turned_off() {
    let ayu = Guest::join("test-camera-off", "Ayu", None).await;
    let mut budi = Guest::join("test-camera-off", "Budi", None).await;
    ayu.turn_camera_on();
    budi.others_camera().await;
    ayu.meeting.send(Command::SetCamera(None));
    budi.snapshot(|snapshot| {
        let is_off = snapshot.participants.iter().all(|p| p.camera.is_none());
        (is_off && snapshot.participants.len() == 2).then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn background_should_change_while_the_camera_is_on() {
    let ayu = Guest::join("test-background", "Ayu", None).await;
    let mut budi = Guest::join("test-background", "Budi", None).await;
    ayu.turn_camera_on();
    let feed = budi.others_camera().await;
    see_test_pattern(&feed).await;
    ayu.meeting.send(Command::SetBackground(Background::Nature));
    timeout(PATIENCE, async {
        while !shows_nature(&next_frame(&feed).await) {}
    })
    .await
    .expect("the background changes");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn chat_should_reach_others() {
    let ayu = Guest::join("test-chat", "Ayu", None).await;
    let mut budi = Guest::join("test-chat", "Budi", None).await;
    ayu.meeting.send(Command::SendChat("Halo é 👋".to_owned()));
    let entry = budi.next_chat().await;
    assert_eq!(
        (entry.sender.as_str(), entry.text.as_str(), entry.is_local),
        ("Ayu", "Halo é 👋", false)
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn chat_should_tell_whether_it_was_encrypted() {
    let mut ayu = Guest::join("test-chat-encrypted", "Ayu", Some("rahasia")).await;
    let budi = Guest::join("test-chat-encrypted", "Budi", Some("rahasia")).await;
    let eve = Guest::join("test-chat-encrypted", "Eve", None).await;
    budi.meeting.send(Command::SendChat("encrypted".to_owned()));
    assert!(
        ayu.next_chat().await.is_encrypted,
        "Budi has the passphrase"
    );
    eve.meeting.send(Command::SendChat("plain".to_owned()));
    assert!(!ayu.next_chat().await.is_encrypted, "Eve has no passphrase");
    ayu.meeting.send(Command::SendChat("my own".to_owned()));
    assert!(ayu.next_chat().await.is_encrypted, "Ayu has the passphrase");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn leave_should_end_the_meeting_without_an_error() {
    let mut ayu = Guest::join("test-leave", "Ayu", None).await;
    ayu.meeting.send(Command::Leave);
    let error = ayu
        .event(|event| match event {
            MeetingEvent::Ended { error } => Some(error),
            _ => None,
        })
        .await;
    assert_eq!(error, None);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn dropping_the_meeting_should_remove_the_participant() {
    let ayu = Guest::join("test-drop", "Ayu", None).await;
    let mut budi = Guest::join("test-drop", "Budi", None).await;
    budi.snapshot(|snapshot| (snapshot.participants.len() == 2).then_some(()))
        .await;
    drop(ayu);
    budi.snapshot(|snapshot| (snapshot.participants.len() == 1).then_some(()))
        .await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn join_should_report_an_invalid_token() {
    let request = JoinRequest {
        server_url: URL.to_owned(),
        token: "not-a-token".to_owned(),
        passphrase: None,
        microphone: false,
        microphone_id: None,
        camera: None,
        background: Background::None,
    };
    let (_meeting, mut events) = Meeting::join(&Handle::current(), request);
    let error = timeout(PATIENCE, async {
        loop {
            if let MeetingEvent::Ended { error } = events.recv().await.unwrap() {
                return error;
            }
        }
    });
    assert!(error.await.expect("in time").is_some());
}
