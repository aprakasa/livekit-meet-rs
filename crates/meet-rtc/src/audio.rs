//! The audio devices of this machine.

use livekit::prelude::PlatformAudio;

use crate::model::{AudioDevice, AudioDevices};

/// The microphones of this machine, without turning any of them on.
///
/// Opening this takes the system far longer than reading the list, so keep it
/// to notice devices that are plugged in or out.
pub struct Microphones(PlatformAudio);

impl Microphones {
    /// Blocks until the system's audio is ready. Returns `None` if there is none.
    #[must_use]
    pub fn open() -> Option<Self> {
        PlatformAudio::new()
            .inspect_err(|err| log::debug!("could not list microphones: {err}"))
            .ok()
            .map(Self)
    }

    /// The microphones there are right now. Blocks for a moment.
    #[must_use]
    pub fn list(&self) -> Vec<AudioDevice> {
        devices_of(&self.0).microphones
    }
}

pub(crate) fn devices_of(audio: &PlatformAudio) -> AudioDevices {
    AudioDevices {
        microphones: audio
            .recording_devices()
            .map(|device| AudioDevice {
                id: device.id.as_str().to_owned(),
                name: device.name,
            })
            .collect(),
        speakers: audio
            .playout_devices()
            .map(|device| AudioDevice {
                id: device.id.as_str().to_owned(),
                name: device.name,
            })
            .collect(),
    }
}
