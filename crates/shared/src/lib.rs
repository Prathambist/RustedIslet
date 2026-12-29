//! What the island and its Settings program both need from Windows.

pub mod icon;
pub mod web;

use islet_core::release::Version;
use std::path::PathBuf;
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND, LPARAM, WPARAM};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_APP};
use windows::core::{HSTRING, PCWSTR, w};

pub const ISLAND: &str = "rustedislet.exe";
pub const SETTINGS: &str = "rustedislet-settings.exe";

/// The island's window class, and the name of its lock.
pub const ISLAND_WINDOW: PCWSTR = w!("RustedIslet");
/// To the island: the settings file changed.
pub const WM_SETTINGS: u32 = WM_APP + 100;
/// To the island: there's a newer version, packed as one number.
pub const WM_UPDATE: u32 = WM_APP + 101;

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

pub fn tell_settings_changed() {
    tell(WM_SETTINGS, 0);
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
