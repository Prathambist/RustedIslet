//! Rusted Islet's full-screen player and screensaver, a program of its own so its graphics memory goes
//! when it closes. The island starts it, sends it the song, and does what its buttons ask.
//!
//! `rustedislet-player.exe <player|saver|now> <island's window>`: `now` is the screensaver asked for by hand.
//! `rustedislet-player.exe year <island's window>` is the year in music, with the window 0 if there's no island.

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod cover;
mod motion;
mod paint;
mod rows;
mod year;

use islet_core::clock::{self, Clock};
use islet_core::cover::NO_COVER;
use islet_core::date::Date;
use islet_core::lyrics;
use islet_core::settings::Performance;
use islet_core::show::Show;
use islet_core::stage::Style;
use islet_shared::*;
use motion::{LEAD, Motion, Spot};
use paint::{Now, Painter, Setup};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTimeAsFileTime};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Result, w};

/// Without a song by then, the island has gone or changed its mind.
const PATIENCE: Duration = Duration::from_secs(3);
/// Asked for by hand, a nudge of the mouse just after isn't someone coming back.
const GRACE: Duration = Duration::from_secs(3);
/// While only the backdrop drifts, about a pixel a second, more pictures would look the same.
const REST: Duration = Duration::from_millis(250);
/// A new song's cover usually comes this soon. Until then the one before stays, rather than a stand-in.
const COVER_SOON: Duration = Duration::from_millis(700);
/// Stuck this long, or up to twice as long, as when the graphics card's driver hangs, it ends rather than cover the screen for good.
const STUCK: Duration = Duration::from_secs(10);
/// Goes up each time a loop comes round, which is at least once a second.
static ROUNDS: AtomicU32 = AtomicU32::new(0);
/// The largest message taken from the island.
const MOST: u32 = 20 << 20;

enum News {
    Song(String),
    Cover(Vec<u8>),
    Close,
}

thread_local! {
    /// Windows calls the window whenever it likes, so what it's told waits here for the loop.
    static NEWS: RefCell<Vec<News>> = const { RefCell::new(vec![]) };
    /// The island's window, the only one listened to.
    static ISLAND_IS: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static POINTER: Cell<bool> = const { Cell::new(false) };
}

struct App {
    window: HWND,
    island: HWND,
    painter: Painter,
    motion: Motion,
    clock: Clock,
    hours24: bool,
    song: Option<Show>,
    /// The song's picture file, and since when it's awaited.
    cover: Vec<u8>,
    awaited: Option<Instant>,
    /// Where the bar is held.
    held: Option<f64>,
    opened: Instant,
    input: u32,
    grace: Duration,
}

fn main() {
    if let Some(asked) = arguments() {
        std::thread::spawn(end_if_stuck);
        // SAFETY: before any window is made, and nothing is passed that has to outlive the calls.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        // Without a working graphics card, or if the screen goes, it only closes. The island carries on.
        let _ = match asked {
            Asked::Player(run) => show(run),
            Asked::Year(island, today) => year::run(island, today),
        };
    }
}

/// Counts rounds, not time, as the PC may sleep in between.
fn end_if_stuck() {
    let mut before = None;
    loop {
        let rounds = ROUNDS.load(Ordering::Relaxed);
        if before.replace(rounds) == Some(rounds) {
            std::process::exit(1);
        }
        std::thread::sleep(STUCK);
    }
}

enum Asked {
    Player(Run),
    /// The year in music. A date stands in for today in debug builds, to try it out.
    Year(HWND, Option<Date>),
}

struct Run {
    player: bool,
    grace: Duration,
    island: HWND,
}

fn arguments() -> Option<Asked> {
    let mut given = std::env::args().skip(1);
    let window = |given: Option<String>| Some(HWND(given?.parse::<isize>().ok()? as *mut _));
    let (player, grace) = match given.next()?.as_str() {
        "year" => {
            let island = window(given.next())?;
            let today = given.next().filter(|_| cfg!(debug_assertions)).and_then(|d| Date::parse(&d));
            return Some(Asked::Year(island, today));
        }
        "player" => (true, Duration::ZERO),
        "saver" => (false, Duration::ZERO),
        "now" => (false, GRACE),
        _ => return None,
    };
    let island = window(given.next())?;
    Some(Asked::Player(Run { player, grace, island }))
}

fn show(run: Run) -> Result<()> {
    let settings = islet_core::files::settings();
    let style = match settings.performance {
        Performance::Low => return Ok(()),
        Performance::Medium => Style::Line,
        Performance::High => Style::Stage,
    };
    ISLAND_IS.set(run.island);
    let input = last_input();
    // SAFETY: only reads the first screen's size.
    let size = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let window = open_window(run.player, size)?;
    // SAFETY: `window` is live and this thread's.
    let scale = f64::from(unsafe { GetDpiForWindow(window) }) / 96.0;
    let size = (size.0.max(1) as u32, size.1.max(1) as u32);
    let setup = Setup { size, scale, player: run.player, style };
    let mut app = App {
        window,
        island: run.island,
        painter: Painter::new(Some(window), setup)?,
        motion: Motion::new(!animates()),
        clock: Clock::default(),
        hours24: settings.hours24,
        song: None,
        cover: vec![],
        awaited: None,
        held: None,
        opened: Instant::now(),
        input,
        grace: run.grace,
    };
    app.tell(PLAYER_READY, window.0 as isize);
    let shown = app.run();
    // SAFETY: this thread's own window. The painter is still there, and goes after it.
    unsafe { DestroyWindow(window)? };
    shown
}

fn open_window(player: bool, (width, height): (i32, i32)) -> Result<HWND> {
    // SAFETY: the class and its name are constants, and `window_procedure` lives as long as the program.
    unsafe {
        let program = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW { lpfnWndProc: Some(window_procedure), hInstance: program, lpszClassName: w!("RustedIsletPlayer"), ..Default::default() };
        RegisterClassW(&class);
        // The screensaver never takes the keyboard, so the key that wakes the PC goes nowhere unexpected.
        let quiet = if player { WINDOW_EX_STYLE::default() } else { WS_EX_NOACTIVATE };
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP | quiet,
            class.lpszClassName,
            if player { w!("Rusted Islet full screen") } else { w!("Rusted Islet screensaver") },
            WS_POPUP,
            0,
            0,
            width,
            height,
            None,
            None,
            Some(program),
            None,
        )
    }
}

impl App {
    /// Until it's closed.
    fn run(&mut self) -> Result<()> {
        let mut last = Instant::now();
        let mut moving = false;
        loop {
            ROUNDS.fetch_add(1, Ordering::Relaxed);
            if !moving {
                self.wait();
            }
            if !self.messages() || !self.news()? {
                return Ok(());
            }
            self.look_around();
            let Some(song) = self.song.as_ref().filter(|_| self.painter.has_face()) else {
                if self.motion.closing || self.opened.elapsed() > PATIENCE {
                    return Ok(());
                }
                last = Instant::now();
                continue;
            };
            let dt = last.elapsed().as_secs_f64().min(1.0);
            last = Instant::now();
            let ticks = ticks_now();
            moving = self.motion.step(dt, song, ticks, self.painter.places.focus)
                || self.painter.sweeps(&self.motion, song, ticks);
            if self.motion.closed() {
                return Ok(());
            }
            if self.motion.before().0 == 0.0 {
                self.painter.forget();
            }
            self.painter.paint(&self.motion, &Now { show: song, ticks, clock: &self.clock, held: self.held })?;
            let pointer = self.painter.player && self.motion.awake();
            if POINTER.replace(pointer) != pointer {
                show_pointer();
            }
        }
    }

    /// Until something happens, the next line begins, or it's time for the next slow step.
    fn wait(&self) {
        let next = self.song.as_ref().filter(|s| s.timeline.playing).and_then(|song| {
            let time = song.timeline.at(ticks_now()) + LEAD;
            let after = lyrics::line_at(&song.lines, time).map_or(0, |i| i + 1);
            let left = song.lines.get(after)?.at - time;
            Some(Duration::from_nanos(left.max(0) as u64 * 100))
        });
        let wait = next.map_or(REST, |next| next.min(REST)).as_millis() as u32 + 1;
        // SAFETY: waits for this thread's messages, with nothing else to watch.
        unsafe { MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
    }

    /// Returns false once the window should go at once.
    fn messages(&mut self) -> bool {
        let mut message = MSG::default();
        // SAFETY: `message` is live, and only this thread's messages are taken.
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            if message.message == WM_QUIT {
                return false;
            }
            if self.painter.player {
                self.input(&message);
            }
            // SAFETY: a message Windows just gave.
            unsafe { DispatchMessageW(&message) };
        }
        true
    }

    fn input(&mut self, message: &MSG) {
        let (x, y) = (f64::from(message.lParam.0 as i16), f64::from((message.lParam.0 >> 16) as i16));
        match message.message {
            WM_MOUSEMOVE => {
                self.motion.mouse_moved();
                self.motion.on = self.painter.spot(x, y, &self.motion);
                if self.held.is_some() {
                    self.held = Some(self.painter.along(x));
                }
            }
            WM_LBUTTONDOWN => {
                self.motion.mouse_moved();
                self.motion.on = self.painter.spot(x, y, &self.motion);
                self.motion.pressed = self.motion.on;
                self.held = (self.motion.on == Some(Spot::Bar)).then(|| self.painter.along(x));
                // SAFETY: this thread's own window. The mouse stays with it until the button is let go.
                unsafe { SetCapture(self.window) };
            }
            WM_LBUTTONUP => {
                // SAFETY: gives back what was taken above, if it was.
                let _ = unsafe { ReleaseCapture() };
                let pressed = self.motion.pressed.take();
                let held = self.held.take();
                if let (Some(share), Some(song)) = (held, &self.song) {
                    let to = (share * song.timeline.duration as f64) as i64;
                    self.seek(to);
                } else if pressed.is_some() && pressed == self.painter.spot(x, y, &self.motion) {
                    self.click(pressed);
                }
            }
            WM_KEYDOWN => match VIRTUAL_KEY(message.wParam.0 as u16) {
                VK_ESCAPE => self.motion.closing = true,
                // Held down, it plays or pauses once.
                VK_SPACE if message.lParam.0 & 1 << 30 == 0 => {
                    self.motion.mouse_moved();
                    self.tell(PLAYER_PLAY_PAUSE, 0);
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn click(&mut self, on: Option<Spot>) {
        match on {
            Some(Spot::Previous) => self.tell(PLAYER_PREVIOUS, 0),
            Some(Spot::PlayPause) => self.tell(PLAYER_PLAY_PAUSE, 0),
            Some(Spot::Next) => self.tell(PLAYER_NEXT, 0),
            Some(Spot::Exit) => self.motion.closing = true,
            Some(Spot::Line(line)) => {
                if let Some(at) = self.song.as_ref().and_then(|s| s.lines.get(line)).map(|l| l.at) {
                    self.seek(at.max(0));
                }
            }
            Some(Spot::Bar) | None => {}
        }
    }

    /// Shown at once, as players take a moment to say where they are. The island's word comes after.
    fn seek(&mut self, to: i64) {
        if let Some(song) = &mut self.song {
            (song.timeline.position, song.timeline.updated) = (to, ticks_now());
        }
        self.tell(PLAYER_SEEK, to as isize);
    }

    fn tell(&self, what: usize, with: isize) {
        // SAFETY: only posts a message; if that window is gone, nothing happens.
        let _ = unsafe { PostMessageW(Some(self.island), WM_PLAYER, WPARAM(what), LPARAM(with)) };
    }

    /// Takes in what the island sent. Returns false if it should close at once.
    fn news(&mut self) -> Result<bool> {
        for news in NEWS.take() {
            match news {
                News::Close if !self.painter.has_face() => return Ok(false),
                News::Close => self.motion.closing = true,
                News::Song(text) => {
                    let Some(show) = Show::read(&text) else { continue };
                    self.new_song(show)?;
                }
                News::Cover(bytes) => {
                    let changed = self.cover != bytes;
                    self.cover = bytes;
                    if self.song.is_some() && (changed || self.awaited.is_some()) {
                        self.new_face()?;
                    }
                }
            }
        }
        if self.awaited.is_some_and(|since| since.elapsed() > COVER_SOON) {
            self.new_face()?;
        }
        Ok(true)
    }

    fn new_song(&mut self, show: Show) -> Result<()> {
        let focus = self.painter.places.focus;
        let line = lyrics::line_at(&show.lines, show.timeline.at(ticks_now()) + LEAD).unwrap_or(0);
        let Some(song) = &mut self.song else {
            self.motion.new_lines(self.painter.set_lines(&show.lines)?, focus, line);
            self.song = Some(show);
            // It opens once its cover is there, or won't come.
            self.awaited = Some(Instant::now());
            return Ok(());
        };
        let same = (&song.title, &song.artist) == (&show.title, &show.artist);
        if song.lines != show.lines {
            self.motion.new_lines(self.painter.set_lines(&show.lines)?, focus, line);
        }
        *song = show;
        if !same {
            // Its cover comes in a message of its own.
            self.cover.clear();
            self.awaited = Some(Instant::now());
            self.held = None;
        }
        Ok(())
    }

    fn new_face(&mut self) -> Result<()> {
        let first = !self.painter.has_face();
        self.awaited = None;
        let Some(song) = &self.song else { return Ok(()) };
        let side = self.painter.places.side as u32;
        // A cover that can't be read is as good as none.
        let art = cover::open(&self.cover, side, self.painter.screen()).ok();
        self.painter.set_face(song, art.as_ref())?;
        self.motion.new_cover(art.map_or(NO_COVER, |art| art.colour), first);
        if first {
            self.appear();
        }
        Ok(())
    }

    fn appear(&mut self) {
        // SAFETY: this thread's own window. The island let this program come to the front.
        unsafe {
            let _ = ShowWindow(self.window, if self.painter.player { SW_SHOW } else { SW_SHOWNOACTIVATE });
            if self.painter.player {
                let _ = SetForegroundWindow(self.window);
            }
        }
    }

    /// The time, whether someone came back, and whether the island is still there.
    fn look_around(&mut self) {
        // SAFETY: only reads the clock.
        let t = unsafe { GetLocalTime() };
        let (month, day, weekday, hour, minute) = (t.wMonth, t.wDay, t.wDayOfWeek, t.wHour, t.wMinute);
        self.clock.update(clock::Now { month, day, weekday, hour, minute, hours24: self.hours24 });
        // SAFETY: only asks whether that window is still there.
        if !unsafe { IsWindow(Some(self.island)) }.as_bool() {
            self.motion.closing = true;
        }
        if !self.painter.player {
            let input = last_input();
            if self.opened.elapsed() < self.grace {
                self.input = input;
            } else if input != self.input {
                self.motion.closing = true;
            }
        }
    }
}

extern "system" fn window_procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let push = |news| NEWS.with_borrow_mut(|all| all.push(news));
    match message {
        WM_COPYDATA if HWND(wparam.0 as *mut _) == ISLAND_IS.get() && lparam.0 != 0 => {
            // SAFETY: Windows copied this into the program and keeps it for the length of the call.
            let bytes = unsafe {
                let sent = &*(lparam.0 as *const COPYDATASTRUCT);
                let empty = sent.lpData.is_null() || sent.cbData > MOST;
                let bytes = if empty { &[][..] } else { std::slice::from_raw_parts(sent.lpData.cast::<u8>(), sent.cbData as usize) };
                (sent.dwData, bytes.to_vec())
            };
            match bytes {
                (SENDS_SONG, text) => push(News::Song(String::from_utf8_lossy(&text).into_owned())),
                (SENDS_COVER, cover) => push(News::Cover(cover)),
                _ => return LRESULT(0),
            }
            return LRESULT(1);
        }
        // Alt+F4, or the island. A screen that changed size would need everything laid out again.
        WM_CLOSE | WM_DISPLAYCHANGE => {
            push(News::Close);
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            show_pointer();
            return LRESULT(1);
        }
        WM_MOUSEACTIVATE if !POINTER.get() => return LRESULT(MA_NOACTIVATE as isize),
        _ => {}
    }
    // SAFETY: what Windows gave, passed on.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn show_pointer() {
    // SAFETY: one of Windows' own pointers, or none.
    unsafe { SetCursor(if POINTER.get() { LoadCursorW(None, IDC_ARROW).ok() } else { None }) };
}

/// When the keyboard or mouse was last used, in Windows' own count.
fn last_input() -> u32 {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: `last` is live and says its size.
    let _ = unsafe { GetLastInputInfo(&mut last) };
    last.dwTime
}

fn ticks_now() -> i64 {
    // SAFETY: only reads the clock.
    let now = unsafe { GetSystemTimeAsFileTime() };
    i64::from(now.dwHighDateTime) << 32 | i64::from(now.dwLowDateTime)
}

/// Whether Windows is set to show animations.
fn animates() -> bool {
    let mut animate = BOOL(1);
    // SAFETY: this setting is written as one BOOL. If it can't be read, animations stay on.
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut animate).cast()), Default::default()) };
    animate.as_bool()
}
