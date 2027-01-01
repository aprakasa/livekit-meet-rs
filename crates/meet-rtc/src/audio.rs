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
        microphone_id: None,
        speaker_id: None,
    }
}

/// The device to use from now on: the chosen one, or else the first one left. The
/// SDK cannot go back to the system's choice once a device was selected.
pub(crate) fn remaining<'a>(chosen: &str, devices: &'a [AudioDevice]) -> Option<&'a AudioDevice> {
    let is_chosen = |device: &&AudioDevice| device.id == chosen;
    devices.iter().find(is_chosen).or(devices.first())
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::still_there(&["built-in", "headset"], Some("headset"))]
    #[case::unplugged(&["built-in", "webcam"], Some("built-in"))]
    #[case::none_left(&[], None)]
    fn remaining_should_replace_only_an_unplugged_device(
        #[case] ids: &[&str],
        #[case] expected: Option<&str>,
    ) {
        let devices: Vec<AudioDevice> = ids
            .iter()
            .map(|id| AudioDevice {
                id: (*id).to_owned(),
                name: "Device".to_owned(),
            })
            .collect();
        let device = remaining("headset", &devices);
        assert_eq!(device.map(|device| device.id.as_str()), expected);
    }
}
