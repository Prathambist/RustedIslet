//! What the island, its Settings program and its full-screen player need from Windows.

pub mod clipboard;
pub mod clips;
pub mod icon;
pub mod web;

use islet_core::date::{Date, Moment};
use islet_core::release::Version;
use std::path::PathBuf;
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND, LPARAM, WPARAM};
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_APP};
use windows::core::{HSTRING, PCWSTR, w};

pub const ISLAND: &str = "rustedislet.exe";
pub const SETTINGS: &str = "rustedislet-settings.exe";
pub const PLAYER: &str = "rustedislet-player.exe";

/// The island's window class, and the name of its lock.
pub const ISLAND_WINDOW: PCWSTR = w!("RustedIslet");
/// To the island: the settings file changed.
pub const WM_SETTINGS: u32 = WM_APP + 100;
/// To the island: there's a newer version, packed as one number.
pub const WM_UPDATE: u32 = WM_APP + 101;
/// To the island: add what was just listened to to the files, which (1) were changed.
pub const WM_SAVE: u32 = WM_APP + 102;

/// To the island: answers with the colour of the song that's playing, or 0.
pub const WM_COLOUR: u32 = WM_APP + 103;

/// To the island from the full-screen player: one of these, and for the last a time in the song.
pub const WM_PLAYER: u32 = WM_APP + 104;
/// Its window, as the other number, is ready for the song.
pub const PLAYER_READY: usize = 0;
pub const PLAYER_PLAY_PAUSE: usize = 1;
pub const PLAYER_NEXT: usize = 2;
pub const PLAYER_PREVIOUS: usize = 3;
pub const PLAYER_SEEK: usize = 4;
/// To the player, with `WM_COPYDATA`: the song, or its cover as a picture file, empty if there's none.
pub const SENDS_SONG: usize = 1;
pub const SENDS_COVER: usize = 2;

/// Another file in the running program's own folder.
pub fn beside(name: &str) -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name(name))
}

/// Where the installer puts the island. Only a copy there updates itself.
pub fn home() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("RustedIslet"))
}

pub fn installed() -> bool {
    let real = |path: Option<PathBuf>| path.and_then(|p| p.canonicalize().ok());
    real(home()).is_some_and(|home| real(beside("")) == Some(home))
}

/// The island's window, if it's running.
pub fn island() -> Option<HWND> {
    // SAFETY: only looks for a window by a constant name.
    unsafe { FindWindowW(ISLAND_WINDOW, None) }.ok()
}

/// The playing song's colour, as the island knows it. An older island or none gives `None`.
pub fn song_colour() -> Option<u32> {
    let mut colour = 0;
    // SAFETY: the number is live for the call, which gives up on an island that doesn't answer soon.
    unsafe { SendMessageTimeoutW(island()?, WM_COLOUR, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 100, Some(&mut colour)) };
    (colour != 0).then_some(colour as u32)
}

pub fn tell_settings_changed() {
    tell(WM_SETTINGS, 0);
}

pub fn tell_save(changed: bool) {
    tell(WM_SAVE, changed.into());
}

pub fn tell_update(version: Version) {
    tell(WM_UPDATE, version.pack());
}

fn tell(message: u32, what: usize) {
    if let Some(island) = island() {
        // SAFETY: only posts a message; if the window just closed, nothing happens.
        let _ = unsafe { PostMessageW(Some(island), message, WPARAM(what), LPARAM(0)) };
    }
}

pub fn local_now() -> Moment {
    // SAFETY: takes nothing and only reads the clock.
    let t = unsafe { GetLocalTime() };
    let date = Date::new(t.wYear.into(), t.wMonth.into(), t.wDay.into()).expect("Windows knows what day it is");
    let second = f64::from(u32::from(t.wHour) * 3600 + u32::from(t.wMinute) * 60 + u32::from(t.wSecond.min(59)));
    Moment { date, second: second + f64::from(t.wMilliseconds) / 1000.0 }
}

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const NAME: PCWSTR = w!("RustedIslet");

pub fn starts_at_sign_in() -> bool {
    // SAFETY: only asks whether it's there.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, None, None) == ERROR_SUCCESS }
}

pub fn start_at_sign_in(on: bool) {
    let Some(program) = beside(ISLAND) else { return };
    let command = HSTRING::from(format!("\"{}\"", program.display()));
    let bytes = (command.len() as u32 + 1) * 2; // with the 0 at its end
    // SAFETY: `command` is live and that long. If this fails, the menu and the window show it's still as it was.
    unsafe {
        let _ = if on {
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NAME, REG_SZ.0, Some(command.as_ptr().cast()), bytes)
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME)
        };
    }
}
