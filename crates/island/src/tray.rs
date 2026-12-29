//! The icon beside the clock, and starting when you sign in.

use crate::WM_TRAY;
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

/// Islet's own icon, in the sizes a tray uses.
const PICTURE: &[u8] = include_bytes!("../assets/tray.ico");

/// Dropping it takes the icon away.
pub struct Tray(NOTIFYICONDATAW);

impl Tray {
    pub fn new(window: HWND) -> Self {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: icon().unwrap_or_default(),
            ..Default::default()
        };
        for (to, from) in data.szTip.iter_mut().zip("Rusted Islet".encode_utf16()) {
            *to = from;
        }
        let tray = Self(data);
        tray.add();
        tray
    }

    /// Fails before the taskbar is there, which says so when it is.
    pub fn add(&self) {
        // SAFETY: the data is complete and live.
        let _ = unsafe { Shell_NotifyIconW(NIM_ADD, &self.0) };
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: as above, and the icon was made in `new`.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.0);
            let _ = DestroyIcon(self.0.hIcon);
        }
    }
}

fn icon() -> Result<HICON> {
    // SAFETY: only reads a number.
    let wanted = unsafe { GetSystemMetrics(SM_CXSMICON) };
    let picture = picture_for(PICTURE, wanted).unwrap_or_default();
    // SAFETY: the bytes are one picture of an icon file.
    unsafe { CreateIconFromResourceEx(picture, true, 0x0003_0000, wanted, wanted, LR_DEFAULTCOLOR) }
}

/// The smallest picture in an icon file that's at least that wide, or the widest. Smallest come first.
fn picture_for(file: &[u8], wanted: i32) -> Option<&[u8]> {
    let entries = file.get(6..)?.as_chunks::<16>().0.get(..file[4].into())?;
    let entry = entries.iter().find(|e| i32::from(e[0]) >= wanted).or_else(|| entries.last())?;
    let number = |at: usize| Some(u32::from_le_bytes(entry[at..at + 4].try_into().ok()?) as usize);
    let (length, start) = (number(8)?, number(12)?);
    file.get(start..start + length)
}

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const NAME: PCWSTR = w!("RustedIslet");

pub fn starts_at_sign_in() -> bool {
    // SAFETY: only asks whether it's there.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, None, None) == ERROR_SUCCESS }
}

pub fn start_at_sign_in(on: bool) {
    let Ok(program) = std::env::current_exe() else { return };
    let command = HSTRING::from(format!("\"{}\"", program.display()));
    let bytes = (command.len() as u32 + 1) * 2; // with the 0 at its end
    // SAFETY: `command` is live and that long. If this fails, the menu shows it's still as it was.
    unsafe {
        let _ = if on {
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NAME, REG_SZ.0, Some(command.as_ptr().cast()), bytes)
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_right_picture_for_the_tray() {
        for (wanted, width) in [(16, 16), (20, 20), (21, 24), (32, 32), (64, 32)] {
            let picture = picture_for(PICTURE, wanted).unwrap();
            // Each starts with a header: its own length, then the width.
            assert_eq!(picture[..8], [40, 0, 0, 0, width, 0, 0, 0]);
        }
        icon().unwrap();
    }
}
