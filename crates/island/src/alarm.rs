//! The sound of the timer's end.

use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_LOOP, SND_MEMORY, SND_NODEFAULT};
use windows::core::PCWSTR;

/// Repeats until it's dropped.
pub struct Alarm {
    /// Windows reads this for as long as it plays.
    /// https://learn.microsoft.com/en-us/previous-versions/dd743680(v=vs.85)
    _sound: Vec<u8>,
}

impl Alarm {
    pub fn start() -> Self {
        let sound = islet_core::timer::sound();
        // SAFETY: a whole WAV file in memory, freed only after `drop` stopped it. Without speakers
        // it fails, and the lights still do the job.
        let _ = unsafe { PlaySoundW(PCWSTR(sound.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_LOOP | SND_NODEFAULT) };
        Self { _sound: sound }
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        // SAFETY: only stops this program's own sound.
        let _ = unsafe { PlaySoundW(PCWSTR::null(), None, SND_ASYNC) };
    }
}

#[cfg(test)]
mod tests {
    use super::Alarm;
    use std::{thread::sleep, time::Duration};
    use windows::Win32::Media::Audio::{Endpoints::*, *};
    use windows::Win32::System::Com::*;
    use windows::core::{Interface, Result};

    /// How loud this program was in the next moment, whatever else is playing.
    fn own_loudness() -> Result<f32> {
        let mut most = 0.0;
        for _ in 0..30 {
            sleep(Duration::from_millis(20));
            // SAFETY: plain calls on live objects.
            unsafe {
                let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let device = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
                let sessions = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)?.GetSessionEnumerator()?;
                for i in 0..sessions.GetCount()? {
                    let session: IAudioSessionControl2 = sessions.GetSession(i)?.cast()?;
                    if session.GetProcessId().is_ok_and(|id| id == std::process::id()) {
                        most = session.cast::<IAudioMeterInformation>()?.GetPeakValue()?.max(most);
                    }
                }
            }
        }
        Ok(most)
    }

    /// Plays aloud for a moment, so it's only run by hand.
    #[test]
    #[ignore]
    fn it_can_be_heard_until_it_is_dropped() {
        // SAFETY: once on this thread, which ends with the test.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
        let alarm = Alarm::start();
        let during = own_loudness().unwrap();
        drop(alarm);
        sleep(Duration::from_millis(300));
        let after = own_loudness().unwrap();
        println!("during {during:.2}, after {after:.2}");
        assert!(during > 0.1 && after == 0.0);
    }
}
