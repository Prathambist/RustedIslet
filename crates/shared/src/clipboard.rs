//! Puts things on the clipboard.

use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::core::{Error, Result};

/// Windows' own kinds of what's on it.
pub const TEXT: u32 = 13;
pub const PICTURE: u32 = 8;

pub fn copy_text(window: HWND, text: &str) -> Result<()> {
    let letters: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_ne_bytes).collect();
    copy(window, TEXT, &letters)
}

/// Replaces what's on the clipboard with that.
pub fn copy(window: HWND, kind: u32, what: &[u8]) -> Result<()> {
    // SAFETY: the memory is as long as what's put in it, and either the clipboard takes it or it's freed.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, what.len().max(1))?;
        let to = GlobalLock(memory);
        let copied = if to.is_null() {
            Err(Error::from_thread())
        } else {
            std::ptr::copy_nonoverlapping(what.as_ptr(), to.cast(), what.len());
            let _ = GlobalUnlock(memory);
            OpenClipboard(Some(window)).and_then(|()| {
                let put = EmptyClipboard().and_then(|()| SetClipboardData(kind, Some(HANDLE(memory.0))).map(|_| ()));
                let _ = CloseClipboard();
                put
            })
        };
        if copied.is_err() {
            let _ = GlobalFree(Some(memory));
        }
        copied
    }
}
