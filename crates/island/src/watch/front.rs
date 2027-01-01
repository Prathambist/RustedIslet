//! Watches for a full-screen app in front. From Islet's `FullscreenWatcher.cs`, but it only looks
//! when a window comes to the front, moves or changes size, and for a few seconds after.

use crate::watch::media::program_of;
use crate::{WM_FRONT, post};
use islet_core::fullscreen::{Edges, Front as Window, looks_fullscreen};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::{QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::*;

const AGAIN: Duration = Duration::from_millis(400);
/// A game changing resolution can lose the front or its size for a moment. The island coming back
/// right then can stop the change, so the app counts as full screen a little longer.
const GRACE: Duration = Duration::from_secs(3);

pub struct Front {
    /// The full-screen app: its process and the name of its program.
    app: Option<(u32, String)>,
    seen: Instant,
    /// When to look next, and until when to keep looking.
    pub next: Option<Instant>,
    until: Instant,
    /// Follows the window in front: its thread, and the hook.
    following: (u32, HWINEVENTHOOK),
}

impl Front {
    pub fn watch() -> Self {
        let now = Instant::now();
        hook(EVENT_SYSTEM_FOREGROUND, 0, 0);
        Self { app: None, seen: now, next: Some(now), until: now, following: Default::default() }
    }

    pub fn app(&self) -> Option<&str> {
        self.app.as_ref().map(|(_, name)| name.as_str())
    }

    /// Something happened to the window in front, or another one came there.
    pub fn stir(&mut self, another: bool) {
        let now = Instant::now();
        self.until = now + GRACE;
        // A window being dragged says so for every step, so those wait their turn.
        if another || self.next.is_none() {
            self.next = Some(now);
        }
    }

    /// Looks, and says whether another app is full screen now, or none.
    pub fn look(&mut self, now: Instant) -> bool {
        let before = self.app.as_ref().map(|a| a.0);
        let (found, left) = self.find();
        match found {
            Some(id) => {
                self.seen = now;
                if before != Some(id) {
                    self.app = Some((id, program_of(id).unwrap_or_default()));
                }
            }
            None => {
                let waits = !left && now < self.seen + GRACE;
                self.app = self.app.take().filter(|a| waits && program_of(a.0).is_some());
            }
        }
        let unsure = found.is_none() && self.app.is_some();
        self.next = (unsure || now < self.until).then(|| now + AGAIN);
        self.app.as_ref().map(|a| a.0) != before
    }

    /// The process of the full-screen app in front, and whether the last one is still in front but
    /// in an ordinary window.
    fn find(&mut self) -> (Option<u32>, bool) {
        const NOTHING: (Option<u32>, bool) = (None, false);
        // SAFETY: plain questions about windows, which fail or give nothing for one that's gone.
        unsafe {
            let window = GetForegroundWindow();
            let mut id = 0;
            let thread = GetWindowThreadProcessId(window, Some(&mut id));
            if id == 0 || id == GetCurrentProcessId() || !IsWindowVisible(window).as_bool() {
                return NOTHING;
            }
            self.follow(id, thread);

            let mut class = [0; 64];
            let length = GetClassNameW(window, &mut class) as usize;
            let class = String::from_utf16_lossy(&class[..length.min(64)]);
            let shell = [
                "Progman",
                "WorkerW",
                "Shell_TrayWnd",
                "Shell_SecondaryTrayWnd",
                "Windows.UI.Core.CoreWindow",
                "XamlExplorerHostIslandWindow",
            ];
            // Apps made of a web page, like WhatsApp, can have it in a window of its own as large as the screen,
            // which comes in front once it has the keyboard. It says it never does.
            if GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0 != 0 {
                return NOTHING;
            }
            // The island is on the main screen, so the others don't matter.
            let screen = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
            if shell.contains(&class.as_str()) || MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) != screen {
                return NOTHING;
            }
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let mut place = RECT::default();
            if !GetMonitorInfoW(screen, &mut info).as_bool() || GetWindowRect(window, &mut place).is_err() {
                return NOTHING;
            }
            let style = WINDOW_STYLE(GetWindowLongW(window, GWL_STYLE) as u32);
            let framed = style.contains(WS_CAPTION) || style.contains(WS_THICKFRAME);
            let was_fullscreen = self.app.as_ref().is_some_and(|a| a.0 == id);
            let maximised = IsZoomed(window).as_bool();
            let front = Window { window: edges(place), framed, maximised, was_fullscreen };
            if looks_fullscreen(front, edges(info.rcMonitor), is_screen_mode) {
                return (Some(id), false);
            }
            // Games that take the whole screen for themselves, and presentations.
            let state = SHQueryUserNotificationState();
            let taken = state.is_ok_and(|s| [QUNS_RUNNING_D3D_FULL_SCREEN, QUNS_PRESENTATION_MODE].contains(&s));
            (taken.then_some(id), was_fullscreen && framed)
        }
    }

    /// Hears when that thread's windows move, as going full screen with F11 changes nothing else.
    fn follow(&mut self, process: u32, thread: u32) {
        if self.following.0 == thread {
            return;
        }
        if !self.following.1.is_invalid() {
            // SAFETY: made below, on this thread, and removed once.
            let _ = unsafe { UnhookWinEvent(self.following.1) };
        }
        self.following = (thread, hook(EVENT_OBJECT_LOCATIONCHANGE, process, thread));
    }
}

fn edges(r: RECT) -> Edges {
    Edges { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

fn is_screen_mode(width: i32, height: i32) -> bool {
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    for i in 0.. {
        // SAFETY: `mode` is live and says its own size.
        if !unsafe { EnumDisplaySettingsW(None, ENUM_DISPLAY_SETTINGS_MODE(i), &mut mode) }.as_bool() {
            break;
        }
        if (mode.dmPelsWidth as i32, mode.dmPelsHeight as i32) == (width, height) {
            return true;
        }
    }
    false
}

fn hook(event: u32, process: u32, thread: u32) -> HWINEVENTHOOK {
    // SAFETY: `on_event` is always there, and is called on this thread as it reads its messages.
    unsafe { SetWinEventHook(event, event, None, Some(on_event), process, thread, WINEVENT_OUTOFCONTEXT) }
}

extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, window: HWND, object: i32, _: i32, _: u32, _: u32) {
    let another = event == EVENT_SYSTEM_FOREGROUND;
    // SAFETY: takes nothing. The pointer and text cursors move too, but aren't windows.
    if another || object == OBJID_WINDOW.0 && window == unsafe { GetForegroundWindow() } {
        post(WM_FRONT, another.into(), 0);
    }
}
