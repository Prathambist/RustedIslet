//! Whether anyone's there, for the screensaver. Plain questions, asked only when a timer is due. From
//! Islet's `AlbumScreensaver.cs` and `PrivacyWatcher.cs`.

use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Power::{CallNtPowerInformation, SystemExecutionState};
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::core::{Interface, PCWSTR, PWSTR, Result, w};

/// How long since the mouse or keyboard was last used; no time at all if Windows won't say.
pub fn idle() -> Duration {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: `last` is live and says its own size.
    if !unsafe { GetLastInputInfo(&mut last) }.as_bool() {
        return Duration::ZERO;
    }
    // SAFETY: only reads the clock.
    let now = unsafe { GetTickCount() };
    Duration::from_millis(since(now, last.dwTime).into())
}

/// Milliseconds from `then` to `now`, on a clock that starts again after 49 days.
fn since(now: u32, then: u32) -> u32 {
    let passed = now.wrapping_sub(then);
    // More than half the clock means `then` is a little ahead of `now`.
    if passed > i32::MAX as u32 { 0 } else { passed }
}

/// Some app asks Windows to keep the display on, as a film or a call does.
pub fn screen_held() -> bool {
    let mut state = 0u32;
    // SAFETY: this question takes nothing in and writes one u32, whose size is given.
    let asked = unsafe {
        CallNtPowerInformation(SystemExecutionState, None, 0, Some((&raw mut state).cast()), size_of::<u32>() as u32)
    };
    asked.is_ok() && keeps_display_on(state)
}

fn keeps_display_on(state: u32) -> bool {
    /// ES_DISPLAY_REQUIRED
    const DISPLAY: u32 = 0x2;
    state & DISPLAY != 0
}

/// The microphone or camera is in use now. Needs COM on this thread.
// shortcut: Windows 11 24H2 and later may write the camera's record only after it's closed, so a
// camera without the microphone can go unseen; there's no other plain way to ask.
pub fn being_recorded() -> bool {
    // The microphone's record has the same delay, so its live recordings are asked for too.
    recording().unwrap_or(false)
        || recorded(w!(r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone"))
        || recorded(w!(r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam"))
}

/// Some program is recording from a microphone, as the volume mixer sees it.
fn recording() -> Result<bool> {
    // SAFETY: plain calls on live objects.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let microphones = devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        for i in 0..microphones.GetCount()? {
            let manager: IAudioSessionManager2 = microphones.Item(i)?.Activate(CLSCTX_ALL, None)?;
            let sessions = manager.GetSessionEnumerator()?;
            for i in 0..sessions.GetCount()? {
                let session: IAudioSessionControl2 = sessions.GetSession(i)?.cast()?;
                // Windows' own sounds belong to program 0.
                let program = session.GetProcessId().unwrap_or(0);
                if session.GetState()? == AudioSessionStateActive && program != 0 && program != GetCurrentProcessId() {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

/// Whether Windows' privacy record, at this key, has an app using it now.
fn recorded(store: PCWSTR) -> bool {
    // Store apps are listed directly; desktop apps are under NonPackaged, named by their path.
    any_app(HKEY_CURRENT_USER, store, false) || any_app(HKEY_CURRENT_USER, store, true)
}

fn any_app(root: HKEY, store: PCWSTR, desktop: bool) -> bool {
    let mut key = HKEY::default();
    // SAFETY: the name ends in 0, and `key` is live.
    if unsafe { RegOpenKeyExW(root, store, None, KEY_READ, &mut key) } != ERROR_SUCCESS {
        return false;
    }
    let mut apps = key;
    // SAFETY: `key` is open and `apps` is live.
    let opened = !desktop || unsafe { RegOpenKeyExW(key, w!("NonPackaged"), None, KEY_READ, &mut apps) } == ERROR_SUCCESS;
    let mut found = false;
    // Registry key names are at most 255 characters.
    let mut name = [0u16; 256];
    for i in 0.. {
        let mut length = name.len() as u32;
        // SAFETY: `name` is that long, and `apps` is open.
        if !opened
            || unsafe { RegEnumKeyExW(apps, i, Some(PWSTR(name.as_mut_ptr())), &mut length, None, None, None, None) }
                != ERROR_SUCCESS
        {
            break;
        }
        let app = PCWSTR(name.as_ptr());
        if in_use(time(apps, app, w!("LastUsedTimeStart")), time(apps, app, w!("LastUsedTimeStop")))
            // A desktop app that crashed never writes its stop time, so it must still be running.
            && (!desktop || running(exe_of(&String::from_utf16_lossy(&name[..length as usize]))))
        {
            found = true;
            break;
        }
    }
    // SAFETY: each open key is closed once.
    unsafe {
        if desktop && opened {
            let _ = RegCloseKey(apps);
        }
        let _ = RegCloseKey(key);
    }
    found
}

/// A time in an app's record, or 0.
fn time(apps: HKEY, app: PCWSTR, value: PCWSTR) -> u64 {
    let mut time = 0u64;
    let mut size = size_of::<u64>() as u32;
    let to = Some((&raw mut time).cast());
    // SAFETY: only a 64-bit value is accepted, into a u64 whose size is given.
    let read = unsafe { RegGetValueW(apps, app, value, RRF_RT_REG_QWORD, None, to, Some(&mut size)) };
    if read == ERROR_SUCCESS { time } else { 0 }
}

fn in_use(start: u64, stop: u64) -> bool {
    start != 0 && stop == 0
}

/// The program's file name from a desktop app's key, which is its path with '#' for each '\'.
fn exe_of(key: &str) -> &str {
    key.rsplit('#').next().unwrap_or(key)
}

/// Whether a program of that file name runs. Yes if Windows won't say.
fn running(exe: &str) -> bool {
    // SAFETY: a list of the programs, closed below.
    let Ok(list) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return true };
    let exe = exe.to_lowercase();
    let mut program = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    // SAFETY: the list is open, and `program` is live and says its own size.
    let mut more = unsafe { Process32FirstW(list, &mut program) };
    let mut found = false;
    while more.is_ok() && !found {
        let length = program.szExeFile.iter().position(|&c| c == 0).unwrap_or(program.szExeFile.len());
        found = String::from_utf16_lossy(&program.szExeFile[..length]).to_lowercase() == exe;
        // SAFETY: as above.
        more = unsafe { Process32NextW(list, &mut program) };
    }
    // SAFETY: closed once.
    let _ = unsafe { CloseHandle(list) };
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    #[test]
    fn idle_time_survives_the_tick_count_wrapping() {
        assert_eq!(since(5_000, 2_000), 3_000);
        assert_eq!(since(1_000, u32::MAX - 999), 2_000);
        assert_eq!(since(7, 7), 0);
        // Input stamped just after the clock was read isn't 49 days ago.
        assert_eq!(since(100, 116), 0);
    }

    #[test]
    fn only_the_display_bit_holds_the_screen() {
        assert!(keeps_display_on(0x2));
        assert!(keeps_display_on(0x8000_0003));
        assert!(!keeps_display_on(0x1));
        assert!(!keeps_display_on(0));
    }

    #[test]
    fn started_and_not_stopped_is_in_use() {
        assert!(in_use(133, 0));
        assert!(!in_use(133, 140));
        assert!(!in_use(0, 0));
    }

    #[test]
    fn a_desktop_app_key_names_its_program() {
        assert_eq!(exe_of(r"C:#Program Files#Zoom#bin#Zoom.exe"), "Zoom.exe");
        assert_eq!(exe_of("Zoom.exe"), "Zoom.exe");
    }

    #[test]
    fn this_test_is_running_and_a_made_up_program_is_not() {
        let own = std::env::current_exe().unwrap();
        assert!(running(&own.file_name().unwrap().to_string_lossy().to_uppercase()));
        assert!(!running("no-such-program-7c1f.exe"));
    }

    /// Reads this PC's state: `cargo test -p island what_windows_says -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn what_windows_says() {
        // SAFETY: once, first thing with COM on this thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
        println!("idle {:?}, screen held {}, recorded {}", idle(), screen_held(), being_recorded());
        assert!(recording().is_ok());
    }
}
