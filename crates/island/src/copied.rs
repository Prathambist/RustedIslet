//! Notices what's copied, and adds it to the history on a short thread. Nothing of it stays in memory here.

use crate::{App, Heard, WM_NEWS, post};
use islet_core::clips::{LONGEST, add, worth_keeping};
use islet_shared::clipboard::TEXT;
use islet_shared::clips;
use std::thread::Builder;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HGLOBAL, HWND};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::core::{PCWSTR, w};

/// Another app may still have the clipboard open.
const TRIES: u32 = 5;
const TRY_AGAIN: Duration = Duration::from_millis(100);

pub fn watch(window: HWND) {
    // SAFETY: the window is live. If it fails, nothing is noticed.
    let _ = unsafe { AddClipboardFormatListener(window) };
}

impl App {
    /// Something was copied. Several at once, as Office does it, count as one.
    pub fn something_copied(&mut self) {
        if self.settings.keep_clips {
            self.copied_at = Some(Instant::now() + TRY_AGAIN);
        }
    }

    pub fn keep_copied(&mut self) {
        self.copied_at = None;
        let (hours, hears) = (self.settings.clip_hours, self.hears.clone());
        // If no thread can be made, or the file is in use, that one isn't kept.
        let _ = Builder::new().name("copied".into()).spawn(move || {
            if let Some(text) = copied().filter(|t| worth_keeping(t))
                && clips::change(hours, |all| add(all, &text, clips::now())).is_ok()
            {
                let _ = hears.send(Heard::Copied);
                post(WM_NEWS, 0, 0);
            }
        });
    }

    /// Deletes what has been kept long enough, once an hour. The first time it also brings Islet's over.
    pub fn tidy_clips(&self) {
        let hours = self.settings.clip_hours;
        if self.keeps && self.settings.keep_clips {
            let _ = Builder::new().name("clips".into()).spawn(move || clips::all(hours));
        }
    }
}

/// The text on the clipboard, unless whoever put it there asks for it not to be kept, as password managers do.
pub fn copied() -> Option<String> {
    for _ in 0..TRIES {
        // SAFETY: closed again below, on this thread.
        if unsafe { OpenClipboard(None) }.is_ok() {
            let text = if private() { None } else { data(TEXT) };
            // SAFETY: opened above.
            let _ = unsafe { CloseClipboard() };
            let letters: Vec<u16> = text?.as_chunks().0.iter().map(|c| u16::from_ne_bytes(*c)).take_while(|c| *c != 0).collect();
            return Some(String::from_utf16_lossy(&letters));
        }
        std::thread::sleep(TRY_AGAIN);
    }
    None
}

fn private() -> bool {
    let kind = |name: PCWSTR| {
        // SAFETY: the name is a constant.
        unsafe { RegisterClipboardFormatW(name) }
    };
    // SAFETY: only asks whether it's there.
    let has = |name| unsafe { IsClipboardFormatAvailable(kind(name)) }.is_ok();
    has(w!("ExcludeClipboardContentFromMonitorProcessing"))
        || has(w!("Clipboard Viewer Ignore"))
        || data(kind(w!("CanIncludeInClipboardHistory"))).is_some_and(|d| d.iter().take(4).all(|b| *b == 0))
}

/// What the open clipboard has of that kind. No more than the longest text that's kept, and a bit.
fn data(kind: u32) -> Option<Vec<u8>> {
    // SAFETY: the clipboard is open and owns the memory, which is only read while it's locked, up to its size.
    unsafe {
        let memory = HGLOBAL(GetClipboardData(kind).ok()?.0);
        let from = GlobalLock(memory);
        if from.is_null() {
            return None;
        }
        let size = GlobalSize(memory).min(2 * LONGEST + 4);
        let bytes = std::slice::from_raw_parts(from.cast::<u8>(), size).to_vec();
        let _ = GlobalUnlock(memory);
        Some(bytes)
    }
}
