//! A thread that records through Windows' own interface.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use futures::FutureExt;
use livekit::webrtc::audio_frame::AudioFrame;
use livekit::webrtc::audio_source::native::NativeAudioSource;
use tokio::sync::{mpsc, oneshot};

use super::echo::EchoCanceller;
use super::wasapi::{Com, Device, Stream};
use super::{RecorderError, SAMPLE_RATE};

use crate::capture::CaptureError;

/// Windows delivers about every 10 ms.
const POLL_INTERVAL: Duration = Duration::from_millis(5);
/// How long to go without the speaker after it failed, such as when unplugged.
const SPEAKER_RETRY: Duration = Duration::from_secs(1);

/// A running recording; dropping it stops the thread.
pub(crate) struct Recorder {
    stop: Arc<AtomicBool>,
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Recorder {
    /// Delivers to `source` what the microphone hears, without what the speaker
    /// plays. Both are ids, or `None` for the system's default. Errors after the
    /// start go to `failures`.
    pub async fn start(
        source: NativeAudioSource,
        microphone: Option<String>,
        speaker: Option<String>,
        failures: mpsc::UnboundedSender<CaptureError>,
    ) -> Result<Self, RecorderError> {
        let stop = Arc::new(AtomicBool::new(false));
        // Stops the thread as well if this future is dropped.
        let this = Self { stop: stop.clone() };
        let (started, starting) = oneshot::channel();
        let (failed, failure) = oneshot::channel();
        thread::Builder::new()
            .name("meet-microphone".to_owned())
            .spawn(move || {
                let recording = Recording {
                    source: &source,
                    microphone: microphone.as_deref(),
                    speaker: speaker.as_deref(),
                    stop: &stop,
                };
                if let Err(err) = recording.run(started)
                    // Nobody waits for `failure` any more once it is running.
                    && let Err(err) = failed.send(err)
                    && !stop.load(Ordering::Relaxed)
                {
                    let _ = failures.send(err.into());
                }
            })
            .map_err(|_| RecorderError::Stopped)?;
        match starting.await {
            Ok(()) => Ok(this),
            Err(_) => Err(failure.await.unwrap_or(RecorderError::Stopped)),
        }
    }
}

struct Recording<'a> {
    source: &'a NativeAudioSource,
    microphone: Option<&'a str>,
    speaker: Option<&'a str>,
    stop: &'a AtomicBool,
}

impl Recording<'_> {
    fn run(&self, started: oneshot::Sender<()>) -> Result<(), RecorderError> {
        let com = Com::new()?;
        let microphone = Stream::open(&com, Device::Microphone(self.microphone))?;
        let mut speaker = self.listen_to_speaker(&com);
        let mut speaker_retry = Instant::now() + SPEAKER_RETRY;
        let mut echo = EchoCanceller::new();
        microphone.start()?;
        let _ = started.send(());
        while !self.stop.load(Ordering::Relaxed) {
            if let Some(stream) = &speaker {
                if let Err(err) = stream.read(&mut echo.played) {
                    log::warn!("cannot remove echoes, as the speaker is gone: {err}");
                    speaker = None;
                    speaker_retry = Instant::now() + SPEAKER_RETRY;
                }
            } else if Instant::now() >= speaker_retry {
                speaker = self.listen_to_speaker(&com);
                speaker_retry = Instant::now() + SPEAKER_RETRY;
            }
            microphone.read(&mut echo.heard)?;
            while let Some(samples) = echo.next_frame().map_err(RecorderError::Processing)? {
                self.deliver(samples)?;
            }
            thread::sleep(POLL_INTERVAL);
        }
        Ok(())
    }

    /// Without it, others may hear themselves, which beats not hearing the user.
    fn listen_to_speaker<'com>(&self, com: &'com Com) -> Option<Stream<'com>> {
        Stream::open(com, Device::Speaker(self.speaker))
            .and_then(|stream| stream.start().map(|()| stream))
            .inspect_err(|err| log::debug!("could not listen to the speaker: {err}"))
            .ok()
    }

    fn deliver(&self, samples: Vec<i16>) -> Result<(), RecorderError> {
        let frame = AudioFrame {
            data: samples.into(),
            sample_rate: SAMPLE_RATE,
            num_channels: 1,
            samples_per_channel: SAMPLE_RATE / 100,
        };
        // Never has to wait, as the source has no queue.
        self.source
            .capture_frame(&frame)
            .now_or_never()
            .unwrap_or(Ok(()))
            .map_err(RecorderError::Processing)
    }
}
