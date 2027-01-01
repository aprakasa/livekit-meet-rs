//! Removes what the speaker plays from what the microphone hears.

use std::collections::VecDeque;
use std::iter;

use livekit::webrtc::RtcError;
use livekit::webrtc::native::apm::AudioProcessingModule;

use super::SAMPLE_RATE;

/// WebRTC processes 10 ms at a time.
pub const FRAME: usize = SAMPLE_RATE as usize / 100;
/// More would only pile up because the clocks of the devices differ.
const MAX_WAITING: usize = FRAME * 10;

/// Also removes noise and evens out the volume, like the SDK does.
pub struct EchoCanceller {
    processing: AudioProcessingModule,
    /// What the microphone recorded.
    pub heard: VecDeque<i16>,
    /// What the speaker played. Nothing arrives here while it is silent.
    pub played: VecDeque<i16>,
}

impl EchoCanceller {
    pub fn new() -> Self {
        Self {
            processing: AudioProcessingModule::new(true, true, true, true),
            heard: VecDeque::new(),
            played: VecDeque::new(),
        }
    }

    /// The next [`FRAME`], or `None` until enough was heard.
    pub fn next_frame(&mut self) -> Result<Option<Vec<i16>>, RtcError> {
        if self.heard.len() < FRAME {
            return Ok(None);
        }
        let mut heard: Vec<i16> = self.heard.drain(..FRAME).collect();
        let excess = self.played.len().saturating_sub(MAX_WAITING);
        self.played.drain(..excess);
        let available = if self.played.len() < FRAME { 0 } else { FRAME };
        let mut played: Vec<i16> = self
            .played
            .drain(..available)
            .chain(iter::repeat(0))
            .take(FRAME)
            .collect();
        let rate = SAMPLE_RATE.cast_signed();
        self.processing
            .process_reverse_stream(&mut played, rate, 1)?;
        self.processing.process_stream(&mut heard, rate, 1)?;
        Ok(Some(heard))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bursts of noise, about as irregular as speech.
    fn sound(seconds: usize) -> Vec<i16> {
        let mut state = 1_u32;
        (0..seconds * SAMPLE_RATE as usize)
            .map(|i| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = i16::try_from(state >> 18).unwrap() - 8192;
                if (i / (FRAME * 15)).is_multiple_of(3) {
                    0
                } else {
                    noise
                }
            })
            .collect()
    }

    /// How loud the last second is once `heard` was processed.
    fn loudness(heard: &[i16], played: &[i16]) -> f64 {
        let mut echo = EchoCanceller::new();
        let mut result = Vec::new();
        for (i, heard) in heard.chunks(FRAME).enumerate() {
            echo.played
                .extend(played.iter().skip(i * FRAME).take(FRAME));
            echo.heard.extend(heard);
            result.extend(echo.next_frame().unwrap().unwrap());
        }
        let last = &result[result.len() - SAMPLE_RATE as usize..];
        let sum: f64 = last.iter().map(|&s| f64::from(s).powi(2)).sum();
        (sum / f64::from(SAMPLE_RATE)).sqrt()
    }

    #[test]
    fn next_frame_should_remove_what_the_speaker_plays() {
        let played = sound(6);
        // It reaches the microphone 40 ms later and at half the volume.
        let echo: Vec<i16> = iter::repeat_n(0, FRAME * 4)
            .chain(played.iter().map(|sample| sample / 2))
            .take(played.len())
            .collect();
        let (with, without) = (loudness(&echo, &played), loudness(&echo, &[]));
        assert!(with * 10.0 < without, "{with} is not far below {without}");
    }

    #[test]
    fn next_frame_should_wait_for_enough_samples() {
        let mut echo = EchoCanceller::new();
        echo.heard.extend([0; FRAME - 1]);
        assert!(echo.next_frame().unwrap().is_none());
    }

    #[test]
    fn next_frame_should_not_fall_behind_the_speaker() {
        let mut echo = EchoCanceller::new();
        echo.heard.extend([0; FRAME]);
        echo.played.extend(iter::repeat_n(0, MAX_WAITING * 3));
        echo.next_frame().unwrap();
        assert_eq!(echo.played.len(), MAX_WAITING - FRAME);
    }
}
