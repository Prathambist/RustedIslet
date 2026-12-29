//! Hears what the PC plays, for the bars. Its thread runs only while bars show and music plays.

use islet_core::bars::{Analyser, BARS};
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::core::{Error, Result};

/// Dropping it stops the listening.
pub struct Ears(Arc<Shared>);

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    levels: Mutex<[f64; BARS]>,
}

impl Shared {
    fn set(&self, levels: [f64; BARS]) {
        *self.levels.lock().unwrap_or_else(PoisonError::into_inner) = levels;
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

impl Ears {
    pub fn open() -> Self {
        let shared = Arc::new(Shared::default());
        let ours = shared.clone();
        // If no thread can be made, the bars stay flat.
        let _ = thread::Builder::new().name("sound".into()).spawn(move || {
            // SAFETY: paired with the call below, after everything `listen` made is gone.
            let ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            while !ours.stopped() {
                // Fails when the speakers change or go away, so look for the new ones.
                if listen(&ours).is_err() {
                    ours.set([0.0; BARS]);
                    thread::sleep(Duration::from_millis(1500));
                }
            }
            if ready.is_ok() {
                // SAFETY: as above.
                unsafe { CoUninitialize() };
            }
        });
        Self(shared)
    }

    pub fn levels(&self) -> [f64; BARS] {
        *self.0.levels.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Ears {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Relaxed);
    }
}

/// Memory that Windows made and wants back.
struct FromWindows<T>(*mut T);

impl<T> Drop for FromWindows<T> {
    fn drop(&mut self) {
        // SAFETY: Windows gave it to us to free, once.
        unsafe { CoTaskMemFree(Some(self.0.cast::<c_void>())) };
    }
}

/// Returns when told to stop or when the default speakers change.
fn listen(shared: &Shared) -> Result<()> {
    const LOOK: Duration = Duration::from_millis(33);
    const BUFFER: i64 = 2_000_000; // 0.2 seconds
    // SAFETY: COM is ready on this thread, and each pointer is live and used as documented.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let speakers = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let name = FromWindows(speakers.GetId()?.0);
        let client: IAudioClient = speakers.Activate(CLSCTX_ALL, None)?;
        let format = FromWindows(client.GetMixFormat()?);
        let (channels, rate, bits) = ((*format.0).nChannels, (*format.0).nSamplesPerSec, (*format.0).wBitsPerSample);
        // shortcut: only reads 32-bit floats, which Windows always mixes in; convert others if one turns up.
        if bits != 32 || channels == 0 {
            return Err(Error::from_hresult(AUDCLNT_E_UNSUPPORTED_FORMAT));
        }
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, BUFFER, 0, format.0, None)?;
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;

        let mut analyser = Analyser::default();
        let (mut last_look, mut last_sound) = (Instant::now(), Instant::now());
        for turn in 1.. {
            thread::sleep(LOOK);
            if shared.stopped() {
                break;
            }
            // Every 2 seconds, as plugging in headphones leaves the old speakers working.
            if turn % 60 == 0 {
                let now = FromWindows(devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?.GetId()?.0);
                if windows::core::PCWSTR(now.0).as_wide() != windows::core::PCWSTR(name.0).as_wide() {
                    break;
                }
            }
            let mut heard = false;
            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (null_mut(), 0, 0);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    (0..frames).for_each(|_| analyser.hear(0.0));
                } else {
                    let samples = frames as usize * usize::from(channels);
                    let samples = std::slice::from_raw_parts(data.cast::<f32>(), samples);
                    for frame in samples.chunks_exact(channels.into()) {
                        analyser.hear(frame.iter().sum::<f32>() / f32::from(channels));
                    }
                }
                capture.ReleaseBuffer(frames)?;
                heard = true;
            }
            let now = Instant::now();
            if heard {
                last_sound = now;
                shared.set(analyser.levels(rate.into(), (now - last_look).as_secs_f64()));
            } else if now - last_sound > Duration::from_millis(150) {
                // Windows sends nothing at all during silence.
                shared.set([0.0; BARS]);
            }
            last_look = now;
        }
        client.Stop()
    }
}
