//! Puts things on the clipboard.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::core::{Error, Result};

/// Windows' own kinds of what's on it.
pub const TEXT: u32 = 13;
pub const PICTURE: u32 = 8;
const FILES: u32 = 15;

pub fn copy_text(window: HWND, text: &str) -> Result<()> {
    let letters: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_ne_bytes).collect();
    copy(window, TEXT, &letters)
}

/// Puts the file itself on it, as copying it in Explorer does.
pub fn copy_file(window: HWND, file: &Path) -> Result<()> {
    copy(window, FILES, &dropped(file))
}

/// A `DROPFILES`: where the names start, no drop point, wide letters, then the names, ended by an empty one.
fn dropped(file: &Path) -> Vec<u8> {
    let header = [20u32, 0, 0, 0, 1].into_iter().flat_map(u32::to_ne_bytes);
    let names = file.as_os_str().encode_wide().chain([0, 0]).flat_map(u16::to_ne_bytes);
    header.chain(names).collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_laid_out_as_a_drop() {
        let mut expected = vec![20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0];
        expected.extend([b'C', 0, b':', 0, b'\\', 0, 0xE9, 0, 0, 0, 0, 0]);
        assert_eq!(dropped(Path::new("C:\\é")), expected);
    }
}
