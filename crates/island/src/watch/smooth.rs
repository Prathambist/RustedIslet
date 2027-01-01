//! Where Smooth's bar is: a taskbar by someone else, which can stand in for Windows' own.

use crate::post;
use islet_core::smooth::{Seen, seen};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

/// Smooth's bar changed, came or went.
pub const WM_SMOOTH: u32 = WM_APP + 14;

/// Its shape has some hundred parts, as every round corner is a pile of lines.
const MOST: usize = 2048;

/// The window being followed, for `on_event`.
static FOLLOWED: AtomicIsize = AtomicIsize::new(0);

#[derive(Default)]
pub struct Smooth {
    window: HWND,
    hooks: [HWINEVENTHOOK; 2],
}

impl Smooth {
    /// Follows it, or stops. Finds it again, as it may have started anew or gone to another screen.
    pub fn follow(&mut self, on: bool) {
        let window = on.then(find).flatten().unwrap_or_default();
        if window != self.window {
            *self = Self::default(); // lets go of the last one first
            if !window.is_invalid() {
                self.hook(window);
            }
        }
    }

    fn hook(&mut self, window: HWND) {
        self.window = window;
        FOLLOWED.store(window.0 as isize, Ordering::Relaxed);
        // A new shape counts as a new place, even if it's as large as before.
        let events = [(EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE), (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE)];
        // SAFETY: `on_event` is always there, and is called on this thread as it reads its messages.
        self.hooks = events.map(|(first, last)| unsafe {
            let mut process = 0;
            let thread = GetWindowThreadProcessId(window, Some(&mut process));
            SetWinEventHook(first, last, None, Some(on_event), process, thread, WINEVENT_OUTOFCONTEXT)
        });
    }

    /// Whether it's there, along the bottom of the main screen. Also while it hides.
    pub fn runs(&self) -> bool {
        // SAFETY: a plain question about a window, which may be gone.
        let there = unsafe { IsWindow(Some(self.window)).as_bool() };
        there && place_of(self.window).zip(region_of(self.window)).is_some_and(|(at, r)| along_bottom(&on_screen(r, at), screen()))
    }

    /// What shows of it now.
    pub fn look(&self) -> Seen {
        // SAFETY: a plain question about a window, which may be gone.
        if !unsafe { IsWindowVisible(self.window).as_bool() } {
            return Seen::Away;
        }
        let Some((at, region)) = place_of(self.window).zip(region_of(self.window)) else { return Seen::Unclear };
        // It moves first and gets its shape after, which is told too.
        if !fits(&region, at) {
            return Seen::Unclear;
        }
        let (w, h) = screen();
        seen(&on_screen(region, at), (w.into(), h.into()))
    }
}

impl Drop for Smooth {
    fn drop(&mut self) {
        for hook in self.hooks.into_iter().filter(|h| !h.is_invalid()) {
            // SAFETY: made in `hook`, on this thread, and removed once.
            let _ = unsafe { UnhookWinEvent(hook) };
        }
    }
}

/// Whether Smooth shows the volume and brightness, so the island needn't too.
// shortcut: its own switches for them aren't read, until someone turns those off and misses the island's.
pub fn shows_levels() -> bool {
    find().is_some()
}

/// Each screen has one, also while it's hidden. The one that only draws has no title.
fn find() -> Option<HWND> {
    let mut last = None;
    loop {
        // SAFETY: looks for a window by constant names, after the last one found, and asks for its screen.
        unsafe {
            last = FindWindowExW(None, last, w!("SmoothShell"), w!("Smooth")).ok();
            if MonitorFromWindow(last?, MONITOR_DEFAULTTONEAREST) == MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) {
                return last;
            }
        }
    }
}

/// The main screen's size. It starts at 0, 0.
fn screen() -> (i32, i32) {
    // SAFETY: plain questions.
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

fn place_of(window: HWND) -> Option<RECT> {
    let mut place = RECT::default();
    // SAFETY: a plain question about a window, which fails for one that's gone.
    unsafe { GetWindowRect(window, &mut place) }.ok().map(|()| place)
}

/// The parts of a window's shape: left, top, right and bottom, from the window's corner. `None` if it
/// has no shape of its own, or one with too many parts.
fn region_of(window: HWND) -> Option<Vec<[i32; 4]>> {
    const HEAD: usize = size_of::<RGNDATAHEADER>() / size_of::<[i32; 4]>();
    let mut data = [[0i32; 4]; HEAD + MOST];
    // SAFETY: the region is ours and deleted once, whatever happened, and no more than `data` is written.
    let written = unsafe {
        let region = CreateRectRgn(0, 0, 0, 0);
        let known = GetWindowRgn(window, region) != GDI_REGION_TYPE(0);
        let written = if known { GetRegionData(region, size_of_val(&data) as u32, Some(data.as_mut_ptr().cast())) } else { 0 };
        let _ = DeleteObject(region.into());
        written as usize
    };
    // Its third number is how many parts there are.
    let count = data[0][2] as usize;
    let whole = written >= size_of::<RGNDATAHEADER>() && count <= MOST;
    whole.then(|| data[HEAD..HEAD + count].to_vec())
}

fn on_screen(mut region: Vec<[i32; 4]>, at: RECT) -> Vec<[i32; 4]> {
    for part in &mut region {
        *part = [part[0] + at.left, part[1] + at.top, part[2] + at.left, part[3] + at.top];
    }
    region
}

/// Whether the shape belongs to a window of this size, as Smooth's is just as large as its shape.
fn fits(region: &[[i32; 4]], at: RECT) -> bool {
    let near = |a: i32, b: i32| (a - b).abs() <= 2;
    let right = region.iter().map(|p| p[2]).max();
    let bottom = region.iter().map(|p| p[3]).max();
    right.is_none_or(|r| near(r, at.right - at.left)) && bottom.is_none_or(|b| near(b, at.bottom - at.top))
}

/// Whether it has at least as much of the bottom edge as of any other. That's true too for an empty
/// shape, which it has while it keeps off, and for one over the whole screen, while something is open.
fn along_bottom(region: &[[i32; 4]], (width, height): (i32, i32)) -> bool {
    let sum = |on: fn(&[i32; 4], i32, i32) -> bool, long: fn(&[i32; 4]) -> i32| -> i32 {
        region.iter().filter(|p| on(p, width, height)).map(long).sum()
    };
    let (across, down) = (|p: &[i32; 4]| p[2] - p[0], |p: &[i32; 4]| p[3] - p[1]);
    let bottom = sum(|p, _, h| p[3] >= h, across);
    let others = [sum(|p, _, _| p[1] <= 0, across), sum(|p, _, _| p[0] <= 0, down), sum(|p, w, _| p[2] >= w, down)];
    others.into_iter().all(|other| bottom >= other)
}

extern "system" fn on_event(_: HWINEVENTHOOK, _: u32, window: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 && window.0 as isize == FOLLOWED.load(Ordering::Relaxed) {
        post(WM_SMOOTH, 0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use windows::Win32::System::Threading::{GR_GDIOBJECTS, GetCurrentProcess, GetGuiResources};
    use windows::Win32::UI::HiDpi::*;

    /// A window nobody sees.
    fn window() -> HWND {
        // SAFETY: an ordinary window of a class Windows has. The tests destroy it.
        unsafe { CreateWindowExW(WS_EX_TOOLWINDOW, w!("Static"), None, WS_POPUP, 100, 50, 300, 40, None, None, None, None).unwrap() }
    }

    fn shape(window: HWND, pills: &[[i32; 4]]) {
        // SAFETY: every region is deleted once, but the last, which is Windows' from then on.
        unsafe {
            let all = CreateRectRgn(0, 0, 0, 0);
            for p in pills {
                let one = CreateRoundRectRgn(p[0], p[1], p[2] + 1, p[3] + 1, 20, 20);
                CombineRgn(Some(all), Some(all), Some(one), RGN_OR);
                let _ = DeleteObject(one.into());
            }
            assert_ne!(SetWindowRgn(window, Some(all), false), 0);
        }
    }

    #[test]
    fn reads_the_shape_of_a_window_and_leaves_nothing_behind() {
        let window = window();
        assert_eq!(region_of(window), None);
        shape(window, &[]);
        assert_eq!(region_of(window), Some(vec![]));
        shape(window, &[[0, 0, 100, 40], [200, 0, 300, 40]]);
        let region = region_of(window).unwrap();
        // The middle line goes from side to side of both.
        let middle: Vec<_> = region.iter().filter(|p| p[1] <= 20 && p[3] > 20).map(|p| (p[0], p[2])).collect();
        assert_eq!(middle, [(0, 100), (200, 300)]);
        let at = place_of(window).unwrap();
        assert!(fits(&region, at) && !fits(&region, RECT { right: at.right + 50, ..at }));
        assert!(on_screen(region, at).iter().all(|p| p[0] >= 100 && p[2] <= 400 && p[1] >= 50 && p[3] <= 90));

        // SAFETY: only counts what this process has.
        let count = || unsafe { GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS) };
        let before = count();
        for _ in 0..1000 {
            region_of(window);
        }
        // Other tests draw meanwhile.
        assert!(count() < before + 500, "{before} {}", count());
        // SAFETY: made above, on this thread.
        unsafe { DestroyWindow(window).unwrap() };
        assert_eq!(region_of(window), None);
    }

    /// How often it was told, within a moment.
    fn told() -> usize {
        let (until, mut told) = (Instant::now() + Duration::from_millis(200), 0);
        while Instant::now() < until {
            let mut message = MSG::default();
            // SAFETY: reads this thread's own messages.
            while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() } {
                told += usize::from(message.message == WM_SMOOTH);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        told
    }

    #[test]
    fn hears_of_a_new_shape_until_it_lets_go() {
        let (window, other) = (window(), window());
        let mut smooth = Smooth::default();
        smooth.hook(window);
        shape(window, &[[0, 0, 100, 40]]);
        assert!(told() > 0);
        // As large as before, but not the same.
        shape(window, &[[0, 0, 40, 40], [60, 0, 100, 40]]);
        assert!(told() > 0);
        shape(other, &[[0, 0, 100, 40]]);
        assert_eq!(told(), 0);
        smooth.follow(false);
        shape(window, &[[0, 0, 100, 40]]);
        assert_eq!(told(), 0);
        smooth.hook(window);
        // SAFETY: made above, on this thread.
        unsafe {
            DestroyWindow(window).unwrap();
            DestroyWindow(other).unwrap();
        }
        assert!(told() > 0);
        assert!(!smooth.runs() && matches!(smooth.look(), Seen::Away));
    }

    #[test]
    fn knows_a_bar_along_the_bottom() {
        let bottom = |region: &[[i32; 4]]| along_bottom(region, (1920, 1080));
        // Islands at both ends and in the middle, and a panel over them.
        assert!(bottom(&[[0, 1056, 60, 1080], [700, 1056, 1200, 1080], [1700, 1056, 1920, 1080], [600, 300, 1300, 1000]]));
        // Hidden, keeping off, and with everything covered.
        assert!(bottom(&[[0, 1078, 1920, 1080]]) && bottom(&[]) && bottom(&[[0, 0, 1920, 1080]]));
        assert!(!bottom(&[[700, 0, 1200, 24]]) && !bottom(&[[0, 0, 1920, 2]]));
        // On the left and the right, down to the lower corner.
        assert!(!bottom(&[[0, 0, 24, 200], [0, 800, 24, 1080]]) && !bottom(&[[1918, 0, 1920, 1080]]));
    }

    /// Needs Smooth to run: `cargo test -p island smooth -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn finds_the_real_smooth() {
        // SAFETY: for this thread only, so that its pixels are the screen's, as the island's are.
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let mut smooth = Smooth::default();
        smooth.follow(true);
        assert!(!smooth.window.is_invalid());
        let (at, region) = (place_of(smooth.window).unwrap(), region_of(smooth.window).unwrap());
        // SAFETY: a plain question about a window.
        let shows = unsafe { IsWindowVisible(smooth.window).as_bool() };
        println!("{at:?} on {:?}, shows {shows}, runs {}, fits {}, {} parts", screen(), smooth.runs(), fits(&region, at), region.len());
        let right = region.iter().map(|p| p[2]).max();
        let bottom = region.iter().map(|p| p[3]).max();
        println!("ends at {right:?} {bottom:?}, on the screen {:?}", on_screen(region, at));
        println!("{:?}", smooth.look());
        let start = Instant::now();
        for _ in 0..1000 {
            smooth.look();
        }
        let looked = start.elapsed();
        for _ in 0..1000 {
            smooth.follow(true);
        }
        println!("a look takes {:?}, finding it {:?}", looked / 1000, (start.elapsed() - looked) / 1000);
        assert!(smooth.runs());
    }
}
