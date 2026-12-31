//! What was on screen fades out over what's there now, so another page or other colours don't jump in.

use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

struct Fade {
    window: HWND,
    dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    began: Instant,
    takes: Duration,
}

impl Drop for Fade {
    fn drop(&mut self) {
        // SAFETY: all made in `out`, and nothing uses them any more. Its timer goes with the window.
        unsafe {
            let _ = DestroyWindow(self.window);
            SelectObject(self.dc, self.before);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

thread_local! {
    static FADE: RefCell<Option<Fade>> = const { RefCell::new(None) };
}

/// Call right before that part of the screen changes. Does nothing if the owner isn't in front, or if
/// Windows is set not to animate.
pub fn out(owner: HWND, area: RECT, takes: Duration) {
    let (w, h) = (area.right - area.left, area.bottom - area.top);
    // SAFETY: the owner is live and this thread's, and everything made is given back here or in `drop`.
    unsafe {
        if GetForegroundWindow() != owner || !crate::look::moves() || w <= 0 || h <= 0 {
            return;
        }
        let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        let made = CreateWindowExW(ex, w!("STATIC"), None, WS_POPUP, area.left, area.top, w, h, Some(owner), None, None, None);
        let Ok(window) = made else { return };
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let before = SelectObject(dc, bitmap.into());
        let copied = BitBlt(dc, 0, 0, w, h, Some(screen), area.left, area.top, SRCCOPY);
        let blend = opaque(255);
        let (size, from) = (SIZE { cx: w, cy: h }, POINT::default());
        let shown = UpdateLayeredWindow(window, Some(screen), None, Some(&size), Some(dc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA);
        ReleaseDC(None, screen);
        let fade = Fade { window, dc, bitmap, before, began: Instant::now(), takes };
        if copied.is_err() || shown.is_err() || SetTimer(Some(window), 1, 10, Some(on_time)) == 0 {
            return; // which also takes the window away
        }
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        // Only now does one that was still fading go, as this one shows it too.
        drop(FADE.replace(Some(fade)));
    }
}

fn opaque(alpha: u8) -> BLENDFUNCTION {
    BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: alpha, ..Default::default() }
}

unsafe extern "system" fn on_time(window: HWND, _: u32, _: usize, _: u32) {
    let Some(share) = FADE.with_borrow(|f| {
        let fade = f.as_ref().filter(|f| f.window == window)?;
        Some(1.0 - fade.began.elapsed().as_secs_f64() / fade.takes.as_secs_f64())
    }) else {
        return;
    };
    if share <= 0.0 {
        return drop(FADE.take());
    }
    // Slower towards its end.
    let blend = opaque((share * share * 255.0) as u8);
    // SAFETY: the window is live and this thread's.
    let _ = unsafe { UpdateLayeredWindow(window, None, None, None, None, None, COLORREF(0), Some(&blend), ULW_ALPHA) };
}
