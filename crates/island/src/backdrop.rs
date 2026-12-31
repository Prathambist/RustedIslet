//! Dims the screen while the island is carried, and outlines where it would land in the taskbar.
//! Both windows are there only for as long as they show.

use crate::draw::canvas::{Canvas, Rect};
use islet_core::spring::Spring;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

/// How dark it gets, out of 255: what's behind stays easy to see.
const DIM: f64 = 80.0;
const NAME: PCWSTR = w!("RustedIsletBackdrop");

/// Where the island would land, in pixels.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Slot {
    pub left: f64,
    pub top: f64,
    pub w: f64,
    pub h: f64,
    pub radius: f64,
}

impl Slot {
    fn draw(&self) -> Option<Canvas> {
        let mut canvas = Canvas::new(self.w, self.h, 1.0).ok()?;
        canvas.clear((0.0, 0.0));
        let all = Rect { x: 0.0, y: 0.0, w: self.w, h: self.h };
        canvas.fill(all, self.radius, 0x38FF_FFFF, 1.0);
        canvas.shade(all, self.radius, false, &[(0.0, 0xE6FF_FFFF), (1.0, 0xE6FF_FFFF)], Some(2.0), 1.0);
        Some(canvas)
    }
}

pub struct Backdrop {
    level: Spring,
    slot: Spring,
    dim: Option<Window>,
    outline: Option<(Window, Canvas)>,
    place: Slot,
}

impl Default for Backdrop {
    fn default() -> Self {
        let still = || Spring::new(0.0, 0.22, 1.0);
        Self { level: still(), slot: still(), dim: None, outline: None, place: Default::default() }
    }
}

impl Backdrop {
    /// Comes up just under the island.
    pub fn show(&mut self, island: HWND, (width, height): (f64, f64)) {
        self.level.target = 1.0;
        if self.dim.is_none() {
            self.dim = Window::new(island, (0, 0, width as i32, height as i32));
        }
    }

    pub fn hide(&mut self) {
        (self.level.target, self.slot.target) = (0.0, 0.0);
    }

    /// Outlines this place, or none.
    pub fn land(&mut self, island: HWND, place: Option<Slot>) {
        self.slot.target = f64::from(place.is_some());
        let Some(place) = place.filter(|p| *p != self.place || self.outline.is_none()) else { return };
        let before = std::mem::replace(&mut self.place, place);
        if (before.w, before.h, before.radius) != (place.w, place.h, place.radius) {
            self.outline = None;
        }
        if self.outline.is_none() {
            let at = (place.left as i32, place.top as i32, place.w.ceil() as i32, place.h.ceil() as i32);
            self.outline = Window::new(island, at).zip(place.draw());
        }
        self.show_outline();
    }

    fn show_outline(&self) {
        if let Some((window, canvas)) = &self.outline {
            let opacity = self.slot.value.clamp(0.0, 1.0) * 255.0;
            window.picture(canvas, (self.place.left as i32, self.place.top as i32), opacity as u8);
        }
    }

    /// Says whether it still moves.
    pub fn moving(&self) -> bool {
        !self.level.settled() || !self.slot.settled()
    }

    /// Without `lively` it doesn't fade.
    pub fn step(&mut self, dt: f64, lively: bool) {
        for spring in [&mut self.level, &mut self.slot] {
            if lively { spring.step(dt) } else { spring.snap(spring.target) };
        }
        if !self.level.settled() || self.level.target > 0.0 {
            if let Some(dim) = &self.dim {
                dim.fade((self.level.value.clamp(0.0, 1.0) * DIM) as u8);
            }
        } else {
            self.dim = None;
        }
        if !self.slot.settled() || self.slot.target > 0.0 {
            self.show_outline();
        } else {
            self.outline = None;
        }
    }
}

/// One the pointer goes straight through, closed when it's dropped.
struct Window(HWND);

impl Window {
    /// Right under `island`, and unseen until it's given an opacity.
    fn new(island: HWND, (x, y, w, h): (i32, i32, i32, i32)) -> Option<Self> {
        // SAFETY: plain calls on the island's own thread. The class has no code of its own, and making it again just fails.
        unsafe {
            let instance = GetModuleHandleW(None).ok()?.into();
            let class = WNDCLASSW {
                lpfnWndProc: Some(on_message),
                hInstance: instance,
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                lpszClassName: NAME,
                ..Default::default()
            };
            RegisterClassW(&class);
            let how = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let window = Self(CreateWindowExW(how, NAME, None, WS_POPUP, x, y, w, h, None, None, Some(instance), None).ok()?);
            // As large as the screen, but not an app in full screen, for which Windows would hold back notifications.
            let _ = SetPropW(window.0, w!("NonRudeHWND"), Some(HANDLE(1 as _)));
            let _ = SetWindowPos(window.0, Some(island), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            Some(window)
        }
    }

    fn reveal(&self) {
        // SAFETY: a window of this thread.
        let _ = unsafe { ShowWindow(self.0, SW_SHOWNOACTIVATE) };
    }

    /// All of it in one colour.
    fn fade(&self, opacity: u8) {
        // SAFETY: as above.
        let _ = unsafe { SetLayeredWindowAttributes(self.0, COLORREF(0), opacity, LWA_ALPHA) };
        self.reveal();
    }

    fn picture(&self, canvas: &Canvas, (x, y): (i32, i32), opacity: u8) {
        let (at, from, size) = (POINT { x, y }, POINT::default(), SIZE { cx: canvas.width, cy: canvas.height });
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: opacity, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
        // SAFETY: every pointer outlives the call. If it fails, there's no outline.
        let _ = unsafe { UpdateLayeredWindow(self.0, None, Some(&at), Some(&size), Some(canvas.dc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA) };
        self.reveal();
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: made on this thread, and closed once. A window's properties have to go before it.
        unsafe {
            let _ = RemovePropW(self.0, w!("NonRudeHWND"));
            let _ = DestroyWindow(self.0);
        }
    }
}

extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: Windows calls this with a live window, and gets its own answer.
    unsafe { DefWindowProcW(window, message, w, l) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Saves the outline in target/pictures, to look at.
    #[test]
    fn outlines_the_place() {
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        for (name, radius) in [("smooth", 22.0), ("windows", 7.0)] {
            let slot = Slot { w: 190.4, h: 44.0, radius, ..Default::default() };
            slot.draw().unwrap().save(&folder.join(format!("landing-{name}.png"))).unwrap();
        }
    }
}
