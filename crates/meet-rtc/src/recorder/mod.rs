//! Records microphones that the SDK cannot. WebRTC asks Windows only for a few
//! sample rates, and many webcams run at another one, such as 24 kHz.

#[cfg(windows)]
mod echo;
#[cfg(windows)]
mod wasapi;
#[cfg(windows)]
mod windows;

use livekit::webrtc::audio_source::AudioSourceOptions;
use livekit::webrtc::audio_source::native::NativeAudioSource;

#[cfg(windows)]
pub(crate) use self::windows::Recorder;

/// What recordings are converted to.
const SAMPLE_RATE: u32 = 48_000;

/// Why a microphone could not be recorded.
#[derive(Debug, thiserror::Error)]
pub enum RecorderError {
    #[cfg(windows)]
    #[error(transparent)]
    Device(#[from] ::windows::core::Error),
    #[cfg(windows)]
    #[error("could not process the sound: {}", .0.message)]
    Processing(livekit::webrtc::RtcError),
    #[cfg(windows)]
    #[error("the recording stopped unexpectedly")]
    Stopped,
    #[cfg(not(windows))]
    #[error("only the SDK can record on this system")]
    Unsupported,
}

/// Where a [`Recorder`] delivers to. It passes everything on at once.
pub(crate) fn source() -> NativeAudioSource {
    NativeAudioSource::new(AudioSourceOptions::default(), SAMPLE_RATE, 1, 0)
}

/// Only Windows has needed this so far.
#[cfg(not(windows))]
pub(crate) enum Recorder {}

#[cfg(not(windows))]
impl Recorder {
    pub fn start(
        _source: NativeAudioSource,
        _microphone: Option<String>,
        _speaker: Option<String>,
        _failures: tokio::sync::mpsc::UnboundedSender<crate::capture::CaptureError>,
    ) -> impl Future<Output = Result<Self, RecorderError>> + Send {
        std::future::ready(Err(RecorderError::Unsupported))
    }
}
