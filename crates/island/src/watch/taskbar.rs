//! Where the taskbar is, also while it slides away, and where its buttons are.

use crate::watch::media::program_of;
use crate::{Heard, WM_NEWS, WM_STRIP, post};
use islet_core::dock::{Span, group};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND, RECT};
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

/// Buttons come and go without a word, so they're read again this often, and this long after another
/// window came in front, as that often means another button.
const READ_EVERY: Duration = Duration::from_secs(20);
const READ_AFTER: Duration = Duration::from_millis(700);
/// Its slide is over when it hasn't moved for this long.
const SETTLES: Duration = Duration::from_millis(100);

/// Windows puts the taskbar above everything while one of these is open: Start and the search. It doesn't for
/// the lists on its buttons, the calendar or quick settings.
const OVER_ALL: [&str; 3] = ["StartMenuExperienceHost", "SearchHost", "SearchApp"];

/// The window being followed, for `on_event`.
static FOLLOWED: AtomicIsize = AtomicIsize::new(0);

/// Its top and bottom, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    pub top: f64,
    pub bottom: f64,
}

#[derive(Default)]
pub struct Taskbar {
    window: HWND,
    hook: HWINEVENTHOOK,
    /// `None` if it isn't along the bottom of the main screen.
    pub strip: Option<Strip>,
    /// Its buttons, once they're known.
    pub buttons: Option<Vec<Span>>,
    /// When to read them next. `None` while nobody asks.
    pub read_at: Option<Instant>,
    /// Something of Windows' is open that lifts it above everything.
    pub lifted: bool,
    /// When its slide counts as over. `None` while it stands still.
    pub slides_until: Option<Instant>,
}

impl Taskbar {
    /// Follows it, or stops. Finds it again, as it may have started anew.
    pub fn follow(&mut self, on: bool) {
        if !self.hook.is_invalid() {
            // SAFETY: made below, on this thread, and removed once.
            let _ = unsafe { UnhookWinEvent(self.hook) };
        }
        *self = Self::default();
        if let Some(window) = Some(()).filter(|()| on).and_then(|()| find()) {
            self.window = window;
            FOLLOWED.store(window.0 as isize, Ordering::Relaxed);
            let event = EVENT_OBJECT_LOCATIONCHANGE;
            // SAFETY: `on_event` is always there, and is called on this thread as it reads its messages.
            self.hook = unsafe {
                let mut process = 0;
                let thread = GetWindowThreadProcessId(window, Some(&mut process));
                SetWinEventHook(event, event, None, Some(on_event), process, thread, WINEVENT_OUTOFCONTEXT)
            };
        }
        self.look();
    }

    /// Sees where it is now. Says whether it moved.
    pub fn look(&mut self) -> bool {
        let strip = strip_of(self.window);
        let moved = std::mem::replace(&mut self.strip, strip) != strip;
        if moved {
            self.slides_until = Some(Instant::now() + SETTLES);
        }
        moved
    }

    /// Whether there's nothing of it on a screen this high but the line it leaves.
    pub fn hidden(&self, height: f64) -> bool {
        self.strip.is_none_or(|s| s.top >= height - 6.0)
    }

    /// Whether it's in front of that window.
    pub fn covers(&self, window: HWND) -> bool {
        let mut at = window;
        // Only what stays in front of the rest can be there, which is little. The limit is for windows
        // that change places meanwhile.
        for _ in 0..500 {
            // SAFETY: a plain question about a window, which fails for one that's gone.
            let Ok(above) = (unsafe { GetWindow(at, GW_HWNDPREV) }) else { return false };
            if above == self.window {
                return true;
            }
            at = above;
        }
        false
    }

    /// Makes that window belong to the taskbar, or to none. Windows keeps it in front of its owner, so a click
    /// on the taskbar doesn't cover it for a moment.
    ///
    /// Start and the search lift the taskbar, and what belongs to it, above everything. Windows then denies there's
    /// an owner, and a window whose owner is set meanwhile stays up there for good, so it's left alone.
    // shortcut: it also stays up there if Explorer crashes with Start open, until the island starts again.
    pub fn own(&self, window: HWND, on: bool) {
        let owner = if on { self.window } else { HWND::default() };
        // SAFETY: only this thread's own windows are given. An owner that's gone is refused, and nothing changes.
        unsafe {
            let has = HWND(GetWindowLongPtrW(window, GWLP_HWNDPARENT) as _);
            let lifted = !has.is_invalid() && GetWindow(window, GW_OWNER).is_err();
            if has != owner && !lifted {
                SetWindowLongPtrW(window, GWLP_HWNDPARENT, owner.0 as isize);
            }
        }
    }

    /// Reads the buttons soon. Not while it slides, as answering would make it stutter.
    pub fn read_soon(&mut self) {
        self.read_at = self.read_at.map(|_| Instant::now() + READ_AFTER);
    }

    /// Another window came in front.
    pub fn stir(&mut self) {
        // SAFETY: plain questions about a window, which give nothing for one that's gone.
        let process = unsafe {
            let mut process = 0;
            GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process));
            process
        };
        let name = program_of(process).unwrap_or_default();
        self.lifted = OVER_ALL.iter().any(|n| n.eq_ignore_ascii_case(&name));
        self.read_at = self.read_at.map(|at| at.min(Instant::now() + READ_AFTER));
    }

    /// Reads the buttons on a thread that then ends, as it takes about a tenth of a second.
    pub fn read(&mut self, hears: &Sender<Heard>, hidden: bool) {
        self.read_at = Some(Instant::now() + READ_EVERY);
        if hidden {
            return;
        }
        let (window, hears) = (self.window.0 as isize, hears.clone());
        // If no thread can be made, the last answer stays.
        let _ = thread::Builder::new().name("taskbar".into()).spawn(move || {
            // SAFETY: once, first thing on this thread. Everything made after is gone before it's undone.
            unsafe {
                let ready = CoInitializeEx(None, COINIT_MULTITHREADED);
                // Hidden, it shows almost nothing, which isn't an empty taskbar.
                let buttons = buttons_of(HWND(window as _)).ok().filter(|b| b.len() > 1);
                let _ = hears.send(Heard::Buttons(buttons.map(group)));
                post(WM_NEWS, 0, 0);
                if ready.is_ok() {
                    CoUninitialize();
                }
            }
        });
    }
}

/// Whether Windows' taskbar is set to be light.
pub fn is_light() -> bool {
    let (mut light, mut size) = (0u32, 4u32);
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    // SAFETY: writes one number, as long as said.
    let read = unsafe {
        let to = Some((&raw mut light).cast());
        RegGetValueW(HKEY_CURRENT_USER, key, w!("SystemUsesLightTheme"), RRF_RT_REG_DWORD, None, to, Some(&mut size))
    };
    read == ERROR_SUCCESS && light != 0
}

/// Other programs may have a window that calls itself the taskbar too, but theirs don't show.
fn find() -> Option<HWND> {
    let mut last = None;
    loop {
        // SAFETY: looks for a window by a constant name, after the last one found.
        last = unsafe { FindWindowExW(None, last, w!("Shell_TrayWnd"), None) }.ok();
        let window = last?;
        if strip_of(window).is_some() {
            return last;
        }
    }
}

fn strip_of(window: HWND) -> Option<Strip> {
    let mut place = RECT::default();
    // SAFETY: plain questions about a window, which fail for one that's gone.
    let (shows, height) = unsafe {
        GetWindowRect(window, &mut place).ok()?;
        (IsWindowVisible(window).as_bool(), GetSystemMetrics(SM_CYSCREEN))
    };
    let (w, h) = (place.right - place.left, place.bottom - place.top);
    let along_bottom = w > 2 * h && h > 0 && place.top > height / 2;
    (shows && along_bottom).then(|| Strip { top: place.top.into(), bottom: place.bottom.into() })
}

/// Asked as screen readers do, as Windows 11's taskbar has no windows for its buttons.
///
/// # Safety
/// COM is ready on this thread.
unsafe fn buttons_of(taskbar: HWND) -> Result<Vec<Span>> {
    let mut bar = RECT::default();
    // SAFETY: `bar` is live, and every object is used only while it is.
    unsafe {
        GetWindowRect(taskbar, &mut bar)?;
        let asks: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let is_button = asks.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_ButtonControlTypeId.0))?;
        // All their places in one answer.
        let wanted = asks.CreateCacheRequest()?;
        wanted.AddProperty(UIA_BoundingRectanglePropertyId)?;
        let found = asks.ElementFromHandle(taskbar)?.FindAllBuildCache(TreeScope_Descendants, &is_button, &wanted)?;
        let places = (0..found.Length()?.min(500)).filter_map(|i| found.GetElement(i).ok()?.CachedBoundingRectangle().ok());
        // Not one far off it, an empty one, or the whole bar.
        let on_bar = |r: &RECT| r.right > r.left && r.right - r.left < (bar.right - bar.left) / 2 && r.left >= bar.left - 1 && r.right <= bar.right + 1;
        Ok(places.filter(on_bar).map(|r| (r.left.into(), r.right.into())).collect())
    }
}

extern "system" fn on_event(_: HWINEVENTHOOK, _: u32, window: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 && window.0 as isize == FOLLOWED.load(Ordering::Relaxed) {
        post(WM_STRIP, 0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a taskbar that shows along the bottom: `cargo test -p island -- --ignored`
    #[test]
    #[ignore]
    fn finds_the_real_taskbar_and_its_buttons() {
        let taskbar = find().unwrap();
        // SAFETY: once, first thing with COM on this thread.
        let buttons = unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
            buttons_of(taskbar).unwrap()
        };
        println!("{:?} {:?}", strip_of(taskbar), group(buttons.clone()));
        assert!(buttons.len() > 2);
    }
}
