//! The little of Windows' audio interface that recording takes.
#![expect(unsafe_code, reason = "Windows has no safe interface for this")]

use std::collections::VecDeque;
use std::marker::PhantomData;
use std::{ptr, slice};

use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient,
    IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, eCapture, eCommunications,
    eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::{HSTRING, Result};

use super::SAMPLE_RATE;

/// How much Windows keeps for us, in units of 100 ns.
const BUFFER: i64 = 2_000_000;
const SAMPLE_SIZE: u16 = 2;
/// `WAVE_FORMAT_PCM`, which has the wrong type.
const PCM: u16 = 1;

/// Lets this thread use Windows' audio for as long as it exists.
pub struct Com(PhantomData<*const ()>);

impl Com {
    pub fn new() -> Result<Self> {
        // SAFETY: `drop` balances the call on the same thread, as this is not `Send`.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Self(PhantomData))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: balances the call in `new`. Streams borrow this, so none is left.
        unsafe { CoUninitialize() };
    }
}

/// What to listen to: a device by its id, or else the system's default for calls,
/// which the SDK uses as well.
#[derive(Clone, Copy)]
pub enum Device<'a> {
    Microphone(Option<&'a str>),
    /// What it plays, from all apps.
    Speaker(Option<&'a str>),
}

/// Sound as mono samples at [`SAMPLE_RATE`], whatever the device uses.
pub struct Stream<'com> {
    client: IAudioClient,
    packets: IAudioCaptureClient,
    _com: PhantomData<&'com Com>,
}

impl<'com> Stream<'com> {
    /// Does not listen before [`start`](Self::start).
    pub fn open(_com: &'com Com, device: Device<'_>) -> Result<Self> {
        let (id, flow, loopback) = match device {
            Device::Microphone(id) => (id, eCapture, 0),
            Device::Speaker(id) => (id, eRender, AUDCLNT_STREAMFLAGS_LOOPBACK),
        };
        let format = WAVEFORMATEX {
            wFormatTag: PCM,
            nChannels: 1,
            nSamplesPerSec: SAMPLE_RATE,
            nAvgBytesPerSec: SAMPLE_RATE * u32::from(SAMPLE_SIZE),
            nBlockAlign: SAMPLE_SIZE,
            wBitsPerSample: SAMPLE_SIZE * 8,
            cbSize: 0,
        };
        let convert = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        // SAFETY: COM is ready on this thread, and `format` outlives the call it is for.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = match id {
                Some(id) => devices.GetDevice(&HSTRING::from(id))?,
                None => devices.GetDefaultAudioEndpoint(flow, eCommunications)?,
            };
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                loopback | convert,
                BUFFER,
                0,
                &raw const format,
                None,
            )?;
            Ok(Self {
                packets: client.GetService()?,
                client,
                _com: PhantomData,
            })
        }
    }

    pub fn start(&self) -> Result<()> {
        // SAFETY: the client was initialised in `open`.
        unsafe { self.client.Start() }
    }

    /// Appends all there is since the last time, without waiting for more.
    pub fn read(&self, samples: &mut VecDeque<i16>) -> Result<()> {
        // SAFETY: Windows lends `count` samples of `SAMPLE_SIZE` from `GetBuffer` until
        // `ReleaseBuffer`, except that `data` may be anything if they are silent.
        unsafe {
            while self.packets.GetNextPacketSize()? > 0 {
                let (mut data, mut count, mut flags) = (ptr::null_mut(), 0, 0);
                self.packets.GetBuffer(
                    &raw mut data,
                    &raw mut count,
                    &raw mut flags,
                    None,
                    None,
                )?;
                let length = count as usize;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0.cast_unsigned() != 0 {
                    samples.extend(std::iter::repeat_n(0, length));
                } else if length > 0 {
                    let bytes = slice::from_raw_parts(data, length * usize::from(SAMPLE_SIZE));
                    let pairs = bytes.as_chunks().0.iter();
                    samples.extend(pairs.map(|&pair| i16::from_le_bytes(pair)));
                }
                self.packets.ReleaseBuffer(count)?;
            }
        }
        Ok(())
    }
}
