//! The icon beside the clock.

use crate::WM_TRAY;
use islet_shared::icon::icon;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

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
            hIcon: icon(SM_CXSMICON).unwrap_or_default(),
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
