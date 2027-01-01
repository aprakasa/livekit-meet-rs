//! The audio devices of this machine.

use livekit::prelude::PlatformAudio;

use crate::model::{AudioDevice, AudioDevices};

/// The microphones of this machine, without turning any of them on. Blocks for
/// as long as the system takes to enumerate its devices.
#[must_use]
pub fn list_microphones() -> Vec<AudioDevice> {
    match PlatformAudio::new() {
        Ok(audio) => devices_of(&audio).microphones,
        Err(err) => {
            log::warn!("could not list microphones: {err}");
            Vec::new()
        }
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
