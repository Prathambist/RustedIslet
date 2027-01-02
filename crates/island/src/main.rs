//! The island: a see-through window exactly as big as what it shows. It sleeps until something
//! happens. Steps and rules are in docs/ISLET-RUST.md.
//!
//! `rustedislet --demo 20` opens and closes by itself for 20 seconds, then prints how smooth it was.
//! It opens the music card if there is a song. `--demo 20 drag` carries it around instead,
//! and `--demo 20 still` leaves it alone.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod alarm;
mod backdrop;
mod copied;
mod draw;
mod full;
mod keep;
mod menu;
mod net;
mod place;
mod pocket;
mod shelf;
mod tray;
mod watch;

use alarm::Alarm;
use backdrop::Backdrop;
use draw::canvas::Canvas;
use draw::surfaces::{Behind, Level, NowPlaying, Outside, Scene, Shown, TimerView, View, stretched, timer_buttons};
use draw::{canvas, surfaces};
use islet_core::alerts::{Battery, Change as News, LastNews, Warnings};
use islet_core::bars::{BARS, follow};
use full::{Full, Kind};
use islet_core::card::{Control, FULL_BUTTON, LYRICS, TIMER_BUTTONS, SHELF_BUTTONS, TIMER_ROOM, TimerButton, control_at, NOTICE_END, pill_control_at, seek_at, timer_at};
use islet_core::clips::Clip;
use islet_core::clock::{Clock, Now};
use islet_core::dock::{self, Edge, Place, Span};
use islet_core::files;
use islet_core::focus::{self, Focus};
use islet_core::lyrics::{Line, Wanted, clean, is_clip, plain, shift};
use islet_core::motion::Motion;
use islet_core::pets::Petting;
use islet_core::pages::CLIPBOARD;
use islet_core::playback::{LastSong, SECOND};
use islet_core::release::Version;
use islet_core::pocket::Tab;
use islet_core::settings::{Change, Profile, Rule, Settings, Shortcut};
use islet_core::shelf::Part;
use islet_core::smooth::{Bar, Carrier};
use islet_core::stage::{LEAD, Stage, Style};
use islet_core::state::{Inputs, Music, Surface, TimerShows, choose};
use islet_core::timer::{Timer, whole_seconds};
use islet_core::weather::{RainSpell, Weather};
use islet_core::year::open_on;
use islet_core::history::Today;
use islet_core::listening::Unsaved;
use keep::Keeper;
use menu::Row;
use net::{Answer, Finder, Found, Question};
use pocket::Pocket;
use islet_shared::{ISLAND_WINDOW, SETTINGS, WM_COLOUR, WM_PLAYER, WM_SAVE, WM_SETTINGS, WM_UPDATE, local_now, start_at_sign_in, starts_at_sign_in};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use shelf::Parked;
use tray::Tray;
use watch::files::Dropped;
use watch::front::Front;
use watch::media::{Cover, Order, Song, Square};
use watch::notices::{A_MOMENT, SOON, Notice, Notices, Opens, Wanted as WantedNotices, hide_popup, quiet};
use watch::smooth::{Smooth, WM_SMOOTH, shows_levels};
use watch::sound::Ears;
use watch::taskbar::Taskbar;
use watch::volume::{Speakers, TAKE_KEYS};
use watch::{devices, media, volume};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTimeAsFileTime};
use windows::Win32::System::SystemServices::{GUID_CONSOLE_DISPLAY_STATE, GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_NOREPEAT, MOD_WIN, RegisterHotKey, UnregisterHotKey,
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Error, HSTRING, Result, w};

/// How long the volume shows.
const LEVEL_SHOWS: Duration = Duration::from_millis(1400);
/// How long another song's name shows.
const SONG_SHOWS: Duration = Duration::from_millis(2500);
/// How long a device that came or went shows, and a notice.
const DEVICE_SHOWS: Duration = Duration::from_millis(2600);
const NOTICE_SHOWS: Duration = Duration::from_millis(4500);
/// How often batteries are read, and how long after a device connects, when it knows its own.
const BATTERIES_EVERY: Duration = Duration::from_secs(5 * 60);
const BATTERY_AFTER: Duration = Duration::from_secs(6);
/// How often it looks for notifications if it can't tell when Windows gets one.
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// It's told again this long after the last time.
const WRITES_FOR: Duration = Duration::from_millis(250);
/// Windows' pop-up of a notice the island took may appear or stay this long after it.
const POPUP_LASTS: Duration = Duration::from_secs(8);
/// How often to ask for a newer version, how long after the island starts, and how often to see
/// whether it's a good moment to install one.
const UPDATES_EVERY: Duration = Duration::from_secs(60 * 60);
const UPDATES_AFTER: Duration = Duration::from_secs(60);
const INSTALL_TRIES: Duration = Duration::from_secs(60);
/// How much one step of the mouse wheel changes the volume.
const WHEEL_STEP: f32 = 0.02;
/// Bars in the Low mode, which don't move.
const STILL_BARS: [f64; BARS] = [0.25, 0.55, 0.8, 0.45, 0.7, 0.35, 0.2];

/// Room between the island and the edges of the screen.
const MARGIN: f64 = 10.0;
/// Room for the card to swell past its size as it opens.
const BOUNCE: f64 = 24.0;

const WM_MOUSELEAVE: u32 = 0x2A3;
/// The screen's size or scaling changed.
const WM_REFIT: u32 = WM_APP;
/// Only wakes the window; the song itself is waiting in `App::news`.
const WM_NEWS: u32 = WM_APP + 1;
/// The volume of the speakers changed: the level's bits, and whether it's muted.
const WM_VOLUME: u32 = WM_APP + 2;
/// Other speakers are now the default.
const WM_SPEAKERS: u32 = WM_APP + 3;
/// A volume key was pressed.
const WM_KEY: u32 = WM_APP + 4;
/// The window in front moved, or (1) another came there.
const WM_FRONT: u32 = WM_APP + 5;
/// The screen's brightness, in percent.
const WM_BRIGHTNESS: u32 = WM_APP + 6;
/// The screen went off (0), on (1) or dim (2).
const WM_SCREEN: u32 = WM_APP + 15;
/// The mouse did something on the tray icon.
const WM_TRAY: u32 = WM_APP + 7;
const WM_MENU: u32 = WM_APP + 8;
/// The taskbar started again, without the icon.
const WM_TASKBAR: u32 = WM_APP + 9;
/// One of Windows' own pop-ups or menus appeared (1), or went.
const WM_POPUP: u32 = WM_APP + 10;
/// The taskbar moved.
const WM_STRIP: u32 = WM_APP + 11;
/// The pointer isn't the island's any more.
const WM_LET_GO: u32 = WM_APP + 12;
/// Something was copied.
const WM_COPIED: u32 = WM_APP + 13;
const MK_LBUTTON: usize = 1;

/// The island's window, for `post`.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// The number Windows gave to its message about a new taskbar.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
/// The playing song's, or 0, for the Settings window.
static SONG_COLOUR: AtomicU32 = AtomicU32::new(0);

/// Leaves a message for the window, from any thread.
fn post(message: u32, w: usize, l: isize) {
    let window = HWND(WINDOW.load(Ordering::Relaxed) as _);
    // SAFETY: only posts a message; if the window is gone, so is the program.
    let _ = unsafe { PostMessageW(Some(window), message, WPARAM(w), LPARAM(l)) };
}

/// What the threads that look at notifications and devices have to say, with `WM_NEWS`.
enum Heard {
    Notice(Notice),
    /// The year in music there's enough for, if any, and its notice the first time.
    Year(Option<i32>, Option<Notice>),
    /// Windows' pop-up was about something the island doesn't show.
    NothingTaken,
    Device(String, News),
    Batteries(Vec<Battery>),
    /// Where the taskbar's buttons are. `None` if they can't be seen now.
    Buttons(Option<Vec<Span>>),
    /// What was listened to is in the files: the day so far, and which songs have no cover. Or it couldn't be.
    Saved(std::result::Result<(Today, Vec<String>), Unsaved>),
    /// The cover of the day's artist from the file of that name, and what's behind the open clock.
    Artist(String, Square, Vec<u32>),
    /// A song's cover is now in that file.
    CoverKept(String, String),
    /// Something that the shelf can take is over the island, or left it again.
    DraggedOver(bool),
    /// And was let go there. `None` if it couldn't be read.
    Dropped(Option<Dropped>),
    /// A file's small picture, for the shelf.
    Thumbnail(PathBuf, Square),
    Screenshot(PathBuf, Square),
    /// What was copied, for the shelf.
    Clips(Vec<Clip>),
    /// A new text was kept.
    Copied,
    /// The last screenshots and texts. Only the pocket's own answers have it.
    Pocket(Vec<PathBuf>, Vec<Clip>),
    /// A song's cover in full, as its title's player gave it.
    FullCover(Vec<u16>, Vec<u8>),
}

struct App {
    window: HWND,
    settings: Settings,
    profile: Profile,
    canvas: Canvas,
    screen: Screen,
    motion: Motion,
    place: Place,
    /// Where it was last drawn: left, top, width and height in pixels.
    shown: (f64, f64, f64, f64),
    taskbar: Taskbar,
    /// Someone else's taskbar, which can stand in for Windows' own, and whether it does.
    smooth: Smooth,
    among: bool,
    /// Its pills when they were last seen, and whether they're out now.
    bar: Option<Bar>,
    bar_out: bool,
    /// Brings the island in and out with them.
    carrier: Carrier,
    /// Behind the island while it's carried.
    backdrop: Backdrop,
    /// Where its middle belongs in the taskbar, while it's in there, and whether that's a light one.
    docked: Option<f64>,
    /// The same, also while a card is open above it.
    docked_at: Option<f64>,
    on_light: bool,
    /// When to see whether the taskbar moved.
    strip_at: Option<Instant>,
    /// Opened from the taskbar, and the pointer hasn't come to the card yet.
    wait_for_pointer: bool,
    /// When a press becomes a hold, and where it was.
    held_at: Option<(Instant, (f64, f64))>,
    /// The demo's own pointer.
    pretend: Option<(f64, f64)>,
    weather: Option<Weather>,
    outside: Option<Outside>,
    view: Option<View>,
    /// The same behind the open clock, on days without music.
    card_view: Option<View>,
    /// The pointer and the pet, and the time the card's picture of it was painted for.
    petting: Petting,
    painted_at: f64,
    /// Tells answers for this town from late ones for another.
    weather_id: u64,
    weather_at: Option<Instant>,
    /// When the view of it moves on.
    view_at: Option<Instant>,
    /// Nobody can see it, so nothing is drawn and nothing moves until the screen is back.
    screen_off: bool,
    clock: Clock,
    /// Whether the window is on the screen at all.
    visible: bool,
    /// Whether the pointer is over the island, and whether it counts as hovering yet.
    inside: bool,
    hovering: bool,
    hover_change: Option<Instant>,
    tracking: bool,
    menu_wanted: bool,
    dirty: bool,
    /// The last song, kept after it ends so it can fade away.
    playing: Option<NowPlaying>,
    music: Music,
    /// How far the song was when the card was last drawn.
    second: i64,
    /// When a paused song gives up its pill.
    rests_at: Option<Instant>,
    /// The button being pressed.
    pressed: Option<Control>,
    news: Receiver<Option<Song>>,
    orders: Sender<Order>,
    /// Only while bars show and music plays.
    ears: Option<Ears>,
    front: Front,
    hidden_for_app: bool,
    speakers: Option<Speakers>,
    level: Level,
    /// Until when the volume or brightness shows.
    level_until: Option<Instant>,
    /// Until when another song's name shows, and the song last heard.
    song_until: Option<Instant>,
    last_song: LastSong,
    rain: RainSpell,
    /// Turns of the mouse wheel not yet acted on.
    turned: f32,
    brightness: Option<usize>,
    tray: Option<Tray>,
    lyrics: Option<Vec<Line>>,
    stage: Stage,
    search: Search,
    finder: Finder,
    answers: Receiver<Answer>,
    /// The button under the pointer.
    hot: Option<Control>,
    heard: Receiver<Heard>,
    /// For those who'll be heard.
    hears: Sender<Heard>,
    /// Only if the owner wants them.
    notices: Option<Notices>,
    look_at: Option<Instant>,
    popup_hidden: bool,
    /// When the last notification was taken.
    taken: Option<Instant>,
    /// The notice showing, kept after it so it can fade away, until when, and those after it.
    notice: Option<Shown>,
    notice_until: Option<Instant>,
    waiting: VecDeque<Notice>,
    timer: Timer,
    /// The part of a focus session it's on, if it's one.
    focus: Option<Focus>,
    /// What it read when last drawn.
    timer_read: i64,
    /// Whether the card shows the row for choosing a time, and the minutes chosen there.
    timer_open: bool,
    minutes: u8,
    alarm: Option<Alarm>,
    batteries: Vec<Battery>,
    batteries_at: Option<Instant>,
    warnings: Warnings,
    last_news: LastNews,
    keeper: Keeper,
    /// When to read what was just copied.
    copied_at: Option<Instant>,
    parked: Parked,
    pocket: Pocket,
    /// What was right-clicked.
    menu_on: Option<Control>,
    /// Whether what's listened to and copied is kept. The demo doesn't.
    keeps: bool,
    /// Whether the keyboard and Bluetooth are being watched. Once they are, that stays.
    watches_keys: bool,
    watches_devices: bool,
    /// When to ask for a newer version, and when to install the one there is. Only if this copy can.
    update_at: Option<Instant>,
    install_at: Option<Instant>,
    /// The version the owner was told about.
    told_of: Option<Version>,
    /// A device that just connected, and its battery if that was known.
    connected: Option<(String, Option<u8>)>,
    full: Full,
    /// Whether the full-screen player's program is there.
    has_player: bool,
}

/// The lookup of the current song's lyrics.
#[derive(Default)]
struct Search {
    /// Tells answers about this song from late ones about another.
    id: u64,
    /// The song's title and artist, and how long it was when last looked up.
    song: (Vec<u16>, Vec<u16>),
    duration: i64,
    /// Its own cover, for a player that gives none or only a video's picture.
    cover: Option<Arc<Cover>>,
    /// How many seconds later the owner moved its lyrics.
    nudge: f64,
    /// When to ask, and how often it failed.
    at: Option<Instant>,
    failed: u32,
}

/// The main screen, in pixels.
struct Screen {
    width: f64,
    height: f64,
    /// Where the taskbar starts, or the screen ends.
    bottom: f64,
}

impl Screen {
    fn read() -> Self {
        let mut free = RECT::default();
        // SAFETY: the first only reads; the second writes one RECT, or fails and leaves it.
        unsafe {
            let (width, height) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let read = SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some((&raw mut free).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
            Self { width: width.into(), height: height.into(), bottom: if read.is_ok() { free.bottom } else { height }.into() }
        }
    }
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let demo = (args.next().as_deref() == Some("--demo"))
        .then(|| Duration::from_secs(args.next().and_then(|s| s.parse().ok()).unwrap_or(20)));
    let how = args.next();
    let (drags, still) = (how.as_deref() == Some("drag"), how.as_deref() == Some("still"));
    // SAFETY: takes a name; the lock is held until the program ends. The demo may run beside it.
    unsafe {
        let _lock = CreateMutexW(None, false, ISLAND_WINDOW);
        if demo.is_none() && GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
    }
    let settings = files::settings();
    // SAFETY: plain Win32 calls on this thread; `class` outlives RegisterClassW, which copies it.
    let window = unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        // Also readies COM, as dragging files needs both.
        OleInitialize(None)?;
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: ISLAND_WINDOW,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(Error::from_thread());
        }
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.lpszClassName,
            w!("RustedIslet"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?
    };
    WINDOW.store(window.0 as isize, Ordering::Relaxed);
    canvas::start()?;
    let canvas = new_canvas(window, &settings)?;
    let (sender, news) = channel();
    let orders = media::watch(canvas.scale, settings.allowed, move |song| {
        let _ = sender.send(song);
        post(WM_NEWS, 0, 0);
    });
    // SAFETY: the window is live. Screens that can't say how bright they are just never do.
    unsafe {
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
        for setting in [&GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS, &GUID_CONSOLE_DISPLAY_STATE] {
            let _ = RegisterPowerSettingNotification(window.into(), setting, DEVICE_NOTIFY_WINDOW_HANDLE);
        }
    }
    let profile = settings.performance.profile();
    let (found, answers) = channel();
    let (hears, heard) = channel();
    let watches = demo.is_none();
    if watches && settings.hide_popups {
        // One left see-through if the island was stopped by force.
        hide_popup(false);
    }
    let mut app = App {
        window,
        canvas,
        screen: Screen::read(),
        motion: Motion::new(dock::resting(settings.edge, settings.idle, false).0, profile.quick),
        place: Place::default(),
        shown: Default::default(),
        taskbar: Taskbar::default(),
        smooth: Smooth::default(),
        among: false,
        bar: None,
        bar_out: false,
        carrier: Carrier::default(),
        backdrop: Backdrop::default(),
        docked: None,
        docked_at: None,
        on_light: false,
        strip_at: None,
        wait_for_pointer: false,
        held_at: None,
        pretend: drags.then_some((0.0, 0.0)),
        weather: None,
        outside: None,
        view: None,
        card_view: None,
        petting: Petting::default(),
        painted_at: 0.0,
        weather_id: 0,
        weather_at: None,
        view_at: None,
        screen_off: false,
        clock: Clock::default(),
        visible: false,
        inside: false,
        hovering: false,
        hover_change: None,
        tracking: false,
        menu_wanted: false,
        dirty: true,
        playing: None,
        music: Music::None,
        second: 0,
        rests_at: None,
        pressed: None,
        news,
        orders,
        ears: None,
        front: Front::watch(),
        hidden_for_app: false,
        // Without them the island works, but doesn't know the volume.
        speakers: Speakers::open().ok(),
        level: Level::new(),
        level_until: None,
        song_until: None,
        last_song: LastSong::default(),
        rain: RainSpell::default(),
        turned: 0.0,
        brightness: None,
        tray: demo.is_none().then(|| Tray::new(window)),
        lyrics: None,
        stage: Stage::new(lyrics_style(&settings)),
        search: Search::default(),
        finder: Finder::new(found),
        answers,
        hot: None,
        heard,
        hears,
        look_at: None,
        notices: None,
        popup_hidden: false,
        taken: None,
        notice: None,
        notice_until: None,
        waiting: VecDeque::new(),
        timer: Timer::Idle,
        focus: None,
        timer_read: 0,
        timer_open: false,
        minutes: 15,
        alarm: None,
        batteries: vec![],
        batteries_at: None,
        warnings: Warnings::default(),
        last_news: LastNews::default(),
        keeper: Keeper::default(),
        copied_at: None,
        parked: Parked::new(watches),
        pocket: Pocket::default(),
        menu_on: None,
        keeps: watches,
        watches_keys: false,
        watches_devices: false,
        update_at: (watches && islet_shared::installed()).then(|| Instant::now() + UPDATES_AFTER),
        install_at: None,
        told_of: None,
        connected: None,
        full: Full::default(),
        has_player: full::installed(),
        settings,
        profile,
    };
    if watches {
        watch::files::take_drops(window, app.hears.clone());
        app.watch();
        copied::watch(window);
        app.tidy_clips();
    }
    app.save_listening();
    app.follow_taskbar();
    app.new_town();
    // Sets who gets the volume keys until a full-screen app comes.
    app.hide_or_return();
    if let Some(saved) = files::timer().filter(|_| watches) {
        app.focus = focus::restore(&saved);
        app.set_timer(Timer::restore(&saved, ticks_now()));
        if app.timer == Timer::Idle {
            app.focus = None;
            files::save_timer(None);
        }
    }
    app.run(demo, still)
}

/// Messages Windows sends straight here. The rest are read in `App::run`, which owns the state.
extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: Windows calls this with a live window on the thread that made it.
    unsafe {
        match message {
            WM_MEASUREITEM | WM_DRAWITEM => {
                if let Some(done) = menu::answer(window, message, l) {
                    return done;
                }
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                post(WM_REFIT, 0, 0);
                post(WM_FRONT, 1, 0);
            }
            WM_SETTINGCHANGE if w.0 == SPI_SETWORKAREA.0 as usize => post(WM_REFIT, 0, 0),
            WM_CAPTURECHANGED => post(WM_LET_GO, 0, 0),
            WM_POWERBROADCAST if w.0 == PBT_POWERSETTINGCHANGE as usize => {
                let setting = &*(l.0 as *const POWERBROADCAST_SETTING);
                if setting.PowerSetting == GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS {
                    // A DWORD, of which only the first byte can be more than 0.
                    post(WM_BRIGHTNESS, setting.Data[0].into(), 0);
                } else if setting.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                    post(WM_SCREEN, setting.Data[0].into(), 0);
                }
                return LRESULT(1);
            }
            WM_TRAY if [WM_LBUTTONUP, WM_RBUTTONUP].contains(&(l.0 as u32)) => post(WM_MENU, 0, 0),
            _ if message == TASKBAR_CREATED.load(Ordering::Relaxed) => post(WM_TASKBAR, 0, 0),
            WM_COLOUR => return LRESULT(SONG_COLOUR.load(Ordering::Relaxed) as isize),
            WM_CLIPBOARDUPDATE => post(WM_COPIED, 0, 0),
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(window, message, w, l),
        }
    }
    LRESULT(0)
}

fn new_canvas(window: HWND, settings: &Settings) -> Result<Canvas> {
    let (w, h) = Surface::MusicCard.size();
    let h = h + lyrics_style(settings).room() + TIMER_ROOM;
    // SAFETY: `window` is live.
    let dpi = unsafe { GetDpiForWindow(window) };
    Canvas::new(w + BOUNCE, h + BOUNCE, f64::from(dpi) / 96.0 * settings.size)
}

fn lyrics_style(settings: &Settings) -> Style {
    if settings.show_lyrics { settings.performance.profile().lyrics } else { Style::None }
}

impl App {
    fn run(&mut self, demo: Option<Duration>, still: bool) -> Result<()> {
        let started = Instant::now();
        let mut demo_report = DemoReport::default();
        if let Some(length) = demo {
            // Up front, so growth seen from outside is the island's and not this report's.
            let most = length.as_secs() as usize * 240;
            demo_report.gaps.reserve(most);
            demo_report.work.reserve(most);
        }
        let mut last_frame: Option<Instant> = None;
        loop {
            let mut message = MSG::default();
            // SAFETY: `message` is live, and this thread made the window.
            while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                if message.message == WM_QUIT {
                    self.cover_popup(false);
                    self.save_last();
                    return Ok(());
                }
                self.on_posted(&message, demo.is_some());
            }
            while let Ok(song) = self.news.try_recv() {
                self.hear_news(song);
            }
            while let Ok((id, found)) = self.answers.try_recv() {
                match found {
                    Found::Weather(weather, ahead) if id == self.weather_id => self.hear_weather(weather, &ahead),
                    Found::Weather(..) => {}
                    _ if id != self.search.id => {}
                    Found::Lyrics(lyrics) => self.hear_lyrics(lyrics),
                    Found::Cover(cover) => {
                        self.search.cover = Some(cover.into());
                        self.use_found_cover();
                    }
                }
            }
            while let Ok(heard) = self.heard.try_recv() {
                self.hear(heard);
            }
            self.follow_full(Instant::now());
            let cover = self.playing.as_ref().and_then(|p| p.song.cover.as_ref());
            SONG_COLOUR.store(cover.map_or(0, |c| c.colour), Ordering::Relaxed);

            let now = Instant::now();
            // All turns at once, as a touchpad sends many small ones.
            let steps = if self.on_minutes() { self.turned.trunc() } else { self.turned };
            self.turned -= steps;
            if self.on_minutes() {
                self.choose_minutes(steps as i32);
            }
            let on_shelf = self.motion.shape == Surface::Shelf;
            if on_shelf && steps != 0.0 {
                self.scroll_shelf(-72.0 * f64::from(steps));
            }
            let turned = if self.on_minutes() || on_shelf { 0.0 } else { steps };
            if turned != 0.0 && self.settings.scroll_volume {
                self.turn_volume(turned);
            }
            if let Some(length) = demo {
                let elapsed = now - started;
                if elapsed >= length {
                    demo_report.print();
                    return Ok(());
                }
                if self.pretend.is_some() {
                    self.demo_drag(elapsed.as_secs_f64());
                } else if !still {
                    self.point(elapsed.as_secs() % 2 == 1);
                }
            }
            if self.hover_change.is_some_and(|at| now >= at) {
                self.hover_change = None;
                // Resting on a notice keeps it, and doesn't open the card.
                self.hovering = self.inside && (self.hovering || self.notice_until.is_none());
                self.reshape();
                self.next_notice();
            }
            if self.held_at.is_some_and(|held| now >= held.0) {
                self.pick_up();
            }
            self.strip_checks(now);
            self.check_weather(now);
            if self.rests_at.is_some_and(|at| now >= at) {
                self.rests_at = None;
                self.music = Music::Resting;
                self.reshape();
            }
            if self.level_until.is_some_and(|at| now >= at) {
                self.level_until = None;
                self.level.row.target = 0.0;
                self.reshape();
                self.hover_again(now);
            }
            if self.song_until.is_some_and(|at| now >= at) {
                self.song_until = None;
                self.reshape();
            }
            if self.notice_until.is_some_and(|at| now >= at) {
                if self.inside {
                    self.notice_until = Some(now + Duration::from_millis(500));
                } else {
                    self.end_notice();
                }
            }
            if self.look_at.is_some_and(|at| now >= at) {
                let watched = self.notices.as_mut().is_some_and(Notices::wait_again);
                self.look_at = (!watched).then(|| now + LOOK_EVERY);
                self.look_for_notices(Duration::ZERO, false);
            }
            if self.update_at.is_some_and(|at| now >= at) {
                self.update_at = Some(now + UPDATES_EVERY);
                if self.settings.check_updates {
                    run_settings(&["--check"]);
                }
            }
            if self.install_at.is_some_and(|at| now >= at) {
                self.install_at = Some(now + INSTALL_TRIES);
                if self.unused() {
                    // It closes this island once the new one is in place.
                    self.install_at = None;
                    run_settings(&["--install"]);
                }
            }
            if self.batteries_at.is_some_and(|at| now >= at) {
                self.batteries_at = Some(now + BATTERIES_EVERY);
                devices::read_batteries(&self.hears);
            }
            let ticks = ticks_now();
            let (timer, part) = focus::update(self.timer, self.focus, ticks);
            self.focus = part;
            self.set_timer(timer);
            let reading = whole_seconds(self.timer.left(ticks));
            self.dirty |= std::mem::replace(&mut self.timer_read, reading) != reading;
            let ringing = matches!(self.timer, Timer::Ringing { .. });
            if self.front.next.is_some_and(|at| now >= at) && self.front.look(now) {
                self.hide_or_return();
            }
            if self.keeper.count_at.is_some_and(|at| now >= at) {
                self.count(now);
            }
            if self.keeper.save_at.is_some_and(|at| now >= at) {
                self.save_listening();
            }
            if self.copied_at.is_some_and(|at| now >= at) {
                self.keep_copied();
            }
            if self.search.at.is_some_and(|at| now >= at) {
                self.search.at = None;
                self.look_up();
            }
            // SAFETY: takes nothing and only reads the clock.
            let time = unsafe { GetLocalTime() };
            let new_minute = self.clock.update(Now {
                month: time.wMonth,
                day: time.wDay,
                weekday: time.wDayOfWeek,
                hour: time.wHour,
                minute: time.wMinute,
                hours24: self.settings.hours24,
            });
            if new_minute {
                self.dirty = true;
                if time.wMinute == 0 {
                    self.tidy_clips();
                }
                if time.wMinute % 5 == 0 {
                    self.tidy_shelf();
                }
                self.tell_evening();
                self.tell_year();
            }

            if std::mem::take(&mut self.menu_wanted) {
                // Nothing moves while a menu is open, so don't leave the island half open behind it.
                self.motion.finish();
                self.level.finish();
                self.place.finish();
                if self.bar_out {
                    self.carrier.rest();
                }
                self.show(false);
                self.menu()?;
                continue;
            }

            let gap = last_frame.map_or(1.0 / 60.0, |at| (now - at).as_secs_f64()).min(0.05);
            self.carry();
            let moves = self.motion.moving() || self.level.moving() || self.place.moving() || self.carrier.moving() || self.backdrop.moving() || !self.parked.scroll.settled();
            let moving = moves && !self.screen_off;
            if moving {
                self.place.step(gap);
                self.carry_step(gap);
                self.backdrop.step(gap, self.lively());
                self.motion.step(gap);
                self.level.step(gap);
                self.parked.scroll.step(gap);
            }
            let lively = self.move_bars(gap);
            let singing = self.sing(gap);
            self.dirty |= singing | self.second_passed();
            self.dirty |= ringing;
            let lively = (lively || singing || ringing) && !self.screen_off;
            let rides = self.rides();
            if (moving || lively || self.dirty) && !rides && !self.screen_off {
                let only_bars = !moving && !self.dirty;
                self.dirty = false;
                self.show(only_bars);
            }
            let pocket_moves = self.step_pocket(now, gap);
            if (moving || lively) && !rides || pocket_moves {
                if demo.is_some() {
                    demo_report.add(last_frame.map(|at| now - at), now.elapsed());
                }
                last_frame = Some(now);
                // Bars in the small pill look the same at half the rate.
                let full = moving || pocket_moves || self.profile.full_rate && self.motion.shape == Surface::MusicCard;
                let frames = if full { 1 } else { 2 };
                (0..frames).for_each(|_| wait_for_frame());
                continue;
            }
            self.empty_shelf();
            last_frame = None;

            let next_minute = 60_000 - u32::from(time.wSecond) * 1000 - u32::from(time.wMilliseconds).min(999);
            let until = |at: Option<Instant>| {
                at.map_or(u32::MAX, |at| at.saturating_duration_since(now).as_millis() as u32 + 1)
            };
            let [pocket_ends, pocket_closes] = self.pocket.next();
            let next = [
                pocket_ends,
                pocket_closes,
                self.hover_change,
                self.rests_at,
                self.level_until,
                self.song_until,
                self.front.next,
                self.search.at,
                self.notice_until,
                self.look_at,
                self.batteries_at,
                self.update_at,
                self.install_at,
                self.held_at.map(|held| held.0),
                self.strip_at,
                self.taskbar.read_at,
                self.taskbar.slides_until,
                self.weather_at,
                self.view_at,
                self.keeper.count_at,
                self.keeper.save_at,
                self.copied_at,
                self.full.look_at,
            ];
            let next_second = self.timer.next(ticks_now()).map_or(u32::MAX, |left| (left / 10_000) as u32 + 1);
            let next_minute = next_minute.min(next_second);
            let wait = next.into_iter().map(until).fold(next_minute, u32::min).min(if demo.is_some() { 50 } else { u32::MAX });
            // The card's time and lyrics go on even when its bars stand still.
            let plays = self.playing.as_ref().is_some_and(|p| p.song.timeline.playing);
            let wait = match self.motion.shape {
                Surface::MusicCard if plays => wait.min(200),
                Surface::LineMusic if plays => wait.min(1000),
                _ => wait,
            };
            let folder = self.parked.screenshots.as_ref().map(|s| s.changed);
            // Windows writes a dozen times for each, so it's left alone for a bit after the first.
            let listens = self.settings.show_notices && self.look_at.is_none();
            let written = self.notices.as_ref().filter(|_| listens).and_then(Notices::written);
            let handles: Vec<_> = folder.into_iter().chain(written).chain(self.full.handle()).collect();
            // SAFETY: the handles are live; wakes for them, for any message or when the time is up.
            let woken = unsafe { MsgWaitForMultipleObjectsEx(Some(&handles), wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
            let set = handles.get(woken.0.wrapping_sub(WAIT_OBJECT_0.0) as usize).copied();
            if set.is_some() && set == folder {
                self.new_screenshots();
            } else if set.is_some() && set == written {
                self.look_at = Some(Instant::now() + WRITES_FOR);
                self.look_for_notices(SOON, false);
            }
        }
    }

    fn on_posted(&mut self, message: &MSG, demo: bool) {
        // The pocket's windows get the same messages as the island's.
        if self.on_pocket(message) {
            return;
        }
        match message.message {
            WM_MOUSEMOVE if !demo => {
                if !self.tracking {
                    self.track();
                }
                self.point(true);
                self.move_over(message.lParam, message.wParam.0 & MK_LBUTTON != 0);
            }
            WM_LBUTTONDOWN => self.press(message.lParam),
            WM_LBUTTONUP => self.release(message.lParam),
            WM_MOUSELEAVE if !demo => {
                self.tracking = false;
                self.held_at = None;
                self.point(false);
                self.set_hot(None);
                self.point_at_pet(None);
            }
            WM_LET_GO if !demo => self.let_go(),
            WM_STRIP => self.strip_moved(),
            WM_SMOOTH => self.smooth_moved(),
            WM_RBUTTONUP => (self.menu_wanted, self.menu_on) = (true, self.control_under(message.lParam)),
            WM_REFIT => self.refit(),
            // Its high half is how far the wheel turned, in 120ths of a step.
            // Sideways, right is further.
            WM_MOUSEHWHEEL if self.motion.shape == Surface::Shelf => self.turned -= f32::from((message.wParam.0 >> 16) as i16) / 120.0,
            WM_MOUSEWHEEL => self.turned += f32::from((message.wParam.0 >> 16) as i16) / 120.0,
            WM_VOLUME => {
                let (level, muted) = (f32::from_bits(message.wParam.0 as u32), message.lParam.0 != 0);
                if self.speakers.as_mut().is_some_and(|s| s.changed(level, muted)) && self.settings.show_volume && !shows_levels() {
                    self.level.volume(level.into(), muted);
                    self.show_level(LEVEL_SHOWS);
                }
            }
            WM_SPEAKERS => {
                if let Some(speakers) = &mut self.speakers {
                    speakers.follow_default();
                    if let Some(name) = speakers.name() {
                        self.hear(Heard::Device(name, News::Output));
                    }
                }
            }
            WM_KEY => {
                if let Some(speakers) = &self.speakers {
                    // If it fails, the speakers just went away.
                    let _ = speakers.press(message.wParam.0 as u16);
                }
            }
            WM_BRIGHTNESS => {
                // The first is only how bright it already is.
                let before = self.brightness.replace(message.wParam.0);
                if before.is_some_and(|b| b != message.wParam.0) && self.settings.show_volume && !shows_levels() {
                    self.level.brightness(message.wParam.0 as f64 / 100.0);
                    self.show_level(LEVEL_SHOWS);
                }
            }
            WM_SCREEN => self.screen_off = message.wParam.0 == 0,
            WM_FRONT => {
                self.front.stir(message.wParam.0 == 1);
                if message.wParam.0 == 1 {
                    self.front_changed();
                }
            }
            WM_MENU => self.menu_wanted = true,
            WM_HOTKEY => self.pocket_key(if message.wParam.0 == 0 { Tab::Clips } else { Tab::Screens }),
            // Between two notices the next pop-up would flash if it wasn't hidden already.
            WM_POPUP if message.wParam.0 == 0 && self.notice_until.is_some() => {}
            WM_POPUP if message.wParam.0 == 0 => self.cover_popup(false),
            WM_POPUP => {
                let takes = self.settings.show_notices && self.notices.is_some() && !self.notices_wait();
                self.cover_popup(takes && self.settings.hide_popups);
                if takes {
                    self.look_for_notices(A_MOMENT, true);
                }
            }
            WM_SETTINGS if !demo => self.apply(files::settings()),
            WM_COPIED => self.something_copied(),
            WM_PLAYER => self.hear_full(message.wParam.0, message.lParam.0),
            WM_SAVE => self.history_wanted(message.wParam.0 == 1),
            WM_UPDATE => self.hear_update(Version::unpack(message.wParam.0)),
            WM_TASKBAR => {
                self.follow_taskbar();
                self.reshape();
                if let Some(tray) = &self.tray {
                    tray.add();
                }
            }
            // SAFETY: the message came from PeekMessageW.
            _ => _ = unsafe { DispatchMessageW(message) },
        }
    }

    /// Starts what the settings ask for and isn't running yet, and stops what they don't.
    fn watch(&mut self) {
        let (now, s) = (Instant::now(), &self.settings);
        if s.take_volume_keys && !std::mem::replace(&mut self.watches_keys, true) {
            volume::watch_keys();
        }
        if (s.show_volume || s.batteries) && !std::mem::replace(&mut self.watches_devices, true) {
            devices::watch(&self.hears);
        }
        if s.show_notices && self.notices.is_none() {
            self.notices = Some(Notices::watch(self.hears.clone()));
        }
        self.look_at = s.show_notices.then_some(now);
        self.batteries_at = s.batteries.then(|| self.batteries_at.unwrap_or(now));
        self.watch_shelf();
        self.watch_shortcuts();
    }

    /// Windows wakes the island for these, so nothing waits for them. Given up first, as they may have changed.
    fn watch_shortcuts(&mut self) {
        let with = self.settings.shelf_keys;
        let (held, name) = if with == Some(Shortcut::WinAlt) { (MOD_WIN | MOD_ALT, "Win + Alt") } else { (MOD_ALT, "Alt") };
        for (i, letter, keeps) in [(0, 'V', self.settings.keep_clips), (1, 'S', self.catches())] {
            // SAFETY: this thread's own window. Giving up one it hasn't got just fails.
            let taken = unsafe {
                let _ = UnregisterHotKey(Some(self.window), i);
                with.is_some() && keeps && RegisterHotKey(Some(self.window), i, held | MOD_NOREPEAT, letter as u32).is_err()
            };
            if taken {
                self.add_notice(Notice::keys_taken(&format!("{name} + {letter}")));
            }
        }
    }

    /// The settings changed while the island runs.
    fn apply(&mut self, settings: Settings) {
        let before = std::mem::replace(&mut self.settings, settings);
        self.profile = self.settings.performance.profile();
        self.motion.quick = self.profile.quick;
        let style = lyrics_style(&self.settings);
        if style != self.stage.style || self.settings.find_covers != before.find_covers {
            self.stage = Stage::new(style);
            (self.lyrics, self.search) = (None, Search { id: self.search.id + 1, ..Default::default() });
            self.follow_song();
        }
        if self.settings.size != before.size || style != lyrics_style(&before) {
            self.refit();
        }
        if self.settings.edge != before.edge && !self.place.held {
            self.follow_taskbar();
        }
        if self.settings.pet != before.pet {
            self.card_view = None;
        }
        if self.settings.town != before.town {
            self.rain = RainSpell::default();
        }
        if self.settings.town != before.town || self.settings.fahrenheit != before.fahrenheit {
            self.new_town();
        }
        if self.settings.allowed != before.allowed {
            let _ = self.orders.send(Order::Allow(self.settings.allowed));
        }
        if self.settings.rest_after != before.rest_after && self.rests_at.is_some() {
            self.rests_at = self.settings.rest_after.map(|after| Instant::now() + after);
        }
        if !(self.settings.real_bars && self.profile.live_bars) {
            self.ears = None;
        }
        if !self.settings.hide_popups {
            self.cover_popup(false);
        }
        if !self.settings.show_notices {
            self.waiting.clear();
        }
        if !self.settings.install_updates {
            self.install_at = None;
        }
        self.watch();
        self.pocket_follows();
        self.full.look_at = None;
        self.expect_away(Duration::ZERO);
        self.dirty = true;
        self.hide_or_return();
    }

    /// There's a newer version: installs it at a quiet moment, or says so once.
    fn hear_update(&mut self, version: Version) {
        if self.update_at.is_none() || !self.settings.check_updates {
            return;
        }
        if self.settings.install_updates {
            self.install_at = self.install_at.or(Some(Instant::now()));
        } else if self.told_of.replace(version) != Some(version) {
            self.add_notice(Notice::update(version));
        }
    }

    /// Nobody would miss the island for the few seconds a new version takes to start.
    fn unused(&self) -> bool {
        let ringing = matches!(self.timer, Timer::Ringing { .. });
        !self.inside && !self.hovering && !self.hidden_for_app && !ringing && self.notice_until.is_none()
    }

    fn refit(&mut self) {
        // If this fails, the old picture still fits well enough to keep.
        if let Ok(canvas) = new_canvas(self.window, &self.settings) {
            if canvas.scale != self.canvas.scale && self.search.cover.take().is_some() {
                // Another size of it, once the player's own is back.
                self.search.at = Some(Instant::now() + Duration::from_millis(500));
            }
            let rescaled = canvas.scale != self.canvas.scale;
            self.canvas = canvas;
            if rescaled {
                self.keeper.artist = None; // read again below, as sharp as the screen now
                self.read_artist();
            }
            let _ = self.orders.send(Order::Scale(self.canvas.scale));
        }
        self.screen = Screen::read();
        self.taskbar.look();
        self.find_smooth();
        self.reshape();
    }

    /// Asks Windows to say when the pointer leaves, which it does once.
    fn track(&mut self) {
        let mut track = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: self.window,
            ..Default::default()
        };
        // SAFETY: `track` is live and complete.
        self.tracking = unsafe { TrackMouseEvent(&mut track) }.is_ok();
    }

    /// The pointer came over the island or left it. Both count only after a moment.
    fn point(&mut self, inside: bool) {
        if self.inside == inside {
            return;
        }
        self.inside = inside;
        self.dirty |= self.docked.is_some();
        let wait = self.hover_wait(inside).filter(|_| self.hovering != inside && !self.place.held);
        self.hover_change = wait.map(|wait| Instant::now() + wait);
    }

    /// Whether Windows is set to show animations.
    fn animates() -> bool {
        let mut animate = BOOL(1);
        // SAFETY: this setting is written as one BOOL. If it can't be read, animations stay on.
        unsafe {
            let _ = SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut animate).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
        }
        animate.as_bool()
    }

    fn reshape(&mut self) {
        self.make_room();
        let shelf = self.shelf_shows();
        let inputs = Inputs {
            hidden_for_app: self.hidden_for_app,
            shelf,
            hovering: self.hovering,
            level_showing: self.level_until.is_some(),
            notice_showing: self.notice_until.is_some(),
            song_showing: false,
            timer: match self.timer {
                Timer::Idle => TimerShows::No,
                Timer::Ringing { .. } => TimerShows::Ringing,
                _ => TimerShows::Counting,
            },
            music: self.music,
            idle_look: self.resting().0,
            music_look: self.settings.music,
        };
        // A paused or stopped song isn't named any more.
        let peeking = self.song_until.is_some()
            && self.timer == Timer::Idle
            && self.playing.as_ref().is_some_and(|p| p.song.timeline.playing);
        let shape = match choose(Inputs { song_showing: peeking, ..inputs }) {
            Surface::Music if peeking => self.dock_peek(choose(inputs)),
            shape => self.dock(shape),
        };
        self.motion.change(shape, Self::animates());
        self.settle();
    }

    /// Something kept the card from opening, but the pointer is still there.
    fn hover_again(&mut self, now: Instant) {
        if self.inside && !self.hovering && self.docked.is_none() && !self.place.held {
            self.hover_change = Some(now + self.profile.open_after);
        }
    }

    fn hear(&mut self, heard: Heard) {
        match heard {
            Heard::Year(year, notice) => self.hear_year(year, notice),
            Heard::Notice(notice) => {
                self.taken = Some(Instant::now());
                self.add_notice(notice);
            }
            // Unless it's the pop-up of one that was taken before it appeared.
            Heard::NothingTaken if self.notice_until.is_some() || self.taken.is_some_and(|at| at.elapsed() < POPUP_LASTS) => {}
            Heard::NothingTaken => self.cover_popup(false),
            Heard::Device(name, news) => {
                if !self.last_news.is_new(&name, news, Instant::now()) {
                    return;
                }
                if news == News::Connected && self.settings.batteries {
                    self.connected = Some((name.clone(), self.battery_of(&name).map(|b| b.percent)));
                    self.batteries_at = Some(Instant::now() + BATTERY_AFTER);
                }
                self.show_device(&name, news);
            }
            Heard::Buttons(buttons) => self.hear_buttons(buttons),
            Heard::Saved(saved) => self.hear_saved(saved),
            Heard::Artist(name, cover, behind) => self.hear_artist(name, cover, behind),
            Heard::CoverKept(song, name) => self.cover_kept(song, name),
            Heard::DraggedOver(over) => self.dragged_over(over),
            Heard::Dropped(what) => self.hear_dropped(what),
            Heard::Thumbnail(file, picture) => self.hear_thumbnail(file, picture),
            Heard::Screenshot(file, picture) => self.hear_screenshot(file, picture),
            Heard::Clips(all) => self.hear_clips(all),
            Heard::Copied => self.pocket_gets(false),
            Heard::Pocket(..) => {}
            Heard::FullCover(title, file) => self.hear_full_cover(&title, &file),
            Heard::Batteries(batteries) => {
                for battery in &batteries {
                    if self.warnings.due(battery) {
                        self.add_notice(Notice::low_battery(battery));
                    }
                }
                self.batteries = batteries;
                // Said with "Connected" already if it was known then.
                if let Some((name, before)) = self.connected.take()
                    && self.battery_of(&name).is_some_and(|b| Some(b.percent) != before)
                {
                    self.show_device(&name, News::Connected);
                }
            }
        }
    }

    fn battery_of(&self, name: &str) -> Option<&Battery> {
        self.batteries.iter().find(|b| b.name.to_lowercase() == name.to_lowercase())
    }

    fn show_device(&mut self, name: &str, news: News) {
        if self.settings.show_volume {
            let battery = self.battery_of(name).filter(|_| news != News::Disconnected).map(|b| (b.kind.icon(), b.percent));
            self.level.device(name, news, battery);
            self.show_level(DEVICE_SHOWS);
        }
    }

    /// Whether they stay in Windows' own list for now.
    fn notices_wait(&self) -> bool {
        self.hidden_for_app || self.settings.follow_quiet && quiet()
    }

    fn look_for_notices(&self, wait: Duration, popup: bool) {
        let Some(notices) = &self.notices else { return };
        let s = &self.settings;
        // During Do Not Disturb they stay in Windows' list too.
        let remove = s.hide_popups && !quiet();
        notices.look(wait, popup, WantedNotices { now: !self.notices_wait(), from: s.notice_from, message: s.show_message, remove, scale: self.canvas.scale });
    }

    /// Hides Windows' own pop-up while the island shows the same, or brings it back.
    fn cover_popup(&mut self, hidden: bool) {
        if std::mem::replace(&mut self.popup_hidden, hidden) != hidden {
            hide_popup(hidden);
        }
    }

    fn add_notice(&mut self, notice: Notice) {
        // Not over a game or a film. More than this at once is noise.
        if !self.hidden_for_app && self.waiting.len() < 20 {
            self.waiting.push_back(notice);
            self.next_notice();
        }
    }

    /// Shows the next one, if there is one and nothing is in its way.
    fn next_notice(&mut self) {
        if self.notice_until.is_some() || self.hovering || self.hidden_for_app {
            return;
        }
        let Some(notice) = self.waiting.pop_front() else { return };
        let shown = Shown::new(notice);
        self.motion.widen(surfaces::notice_width(&mut self.canvas, &shown), Self::animates());
        self.notice = Some(shown);
        // Its button may be elsewhere now.
        self.set_hot(None);
        self.notice_until = Some(Instant::now() + NOTICE_SHOWS);
        self.hover_change = None;
        if self.motion.shape == Surface::Notice && Self::animates() {
            // A little nudge, as only the words change.
            self.motion.width.velocity += 260.0;
            self.motion.height.velocity += 90.0;
        }
        self.dirty = true;
        self.reshape();
    }

    fn end_notice(&mut self) {
        if let Some(Opens::Sent(sent)) = self.notice.as_mut().map(Shown::take_opens) {
            sent.leave(!self.waiting.is_empty());
            // Its pop-up may be late.
            self.taken = Some(Instant::now());
        }
        self.notice_until = None;
        self.next_notice();
        self.reshape();
        if self.notice_until.is_none() {
            self.hover_again(Instant::now());
        }
    }

    fn set_timer(&mut self, timer: Timer) {
        if self.timer == timer {
            return;
        }
        self.timer = timer;
        let rings = matches!(timer, Timer::Ringing { .. }) && self.settings.timer_sound;
        self.alarm = rings.then(Alarm::start);
        self.timer_open &= timer != Timer::Idle;
        if timer == Timer::Idle {
            self.focus = None;
        }
        files::save_timer(focus::save(timer, self.focus, ticks_now()).as_deref());
        // Painted again, also where it stands still, as the pet is up during breaks.
        self.card_view = None;
        self.dirty = true;
        self.reshape();
    }

    fn press_timer(&mut self, button: TimerButton) {
        const MINUTE: i64 = 60 * SECOND;
        let now = ticks_now();
        if button == TimerButton::Focus {
            self.focus = Some(Focus::FIRST);
        }
        self.set_timer(match button {
            TimerButton::Start(minutes) => Timer::start(i64::from(minutes) * MINUTE, now),
            TimerButton::StartChosen => Timer::start(i64::from(self.minutes) * MINUTE, now),
            TimerButton::Focus => Timer::start(Focus::FIRST.length(), now),
            TimerButton::Pause => self.timer.pause_or_resume(now),
            TimerButton::Add(minutes) => self.timer.add(i64::from(minutes) * MINUTE, now),
            TimerButton::Stop => Timer::Idle,
            TimerButton::Fewer => return self.choose_minutes(-1),
            TimerButton::More => return self.choose_minutes(1),
            TimerButton::Chosen => return,
            TimerButton::Open => {
                self.timer_open = !self.timer_open;
                self.dirty = true;
                return self.reshape();
            }
        });
    }

    /// Whether a focus session is in a break, or ringing into one.
    fn on_break(&self) -> bool {
        focus::on_break(self.timer, self.focus)
    }

    fn choose_minutes(&mut self, more: i32) {
        let minutes = (i32::from(self.minutes) + more).clamp(1, 180) as u8;
        self.dirty |= std::mem::replace(&mut self.minutes, minutes) != minutes;
    }

    /// Whether the pointer is where the wheel changes the timer's minutes.
    fn on_minutes(&self) -> bool {
        let there = [TimerButton::Fewer, TimerButton::Chosen, TimerButton::More].map(|b| Some(Control::Timer(b)));
        there.contains(&self.hot)
    }

    /// Fits the cards to their lyrics and timer. For lyrics, under the pointer it never shrinks, as it would slip away from
    /// it and close, and between songs the lyrics are only gone for a moment.
    fn make_room(&mut self) {
        let room = if self.lyrics.is_some() { self.stage.style.room() } else { 0.0 };
        let held = self.hovering && self.motion.shape == Surface::MusicCard && room < self.motion.room.target;
        let room = if held { self.motion.room.target } else { room };
        let timer = if self.timer_open || self.timer != Timer::Idle { TIMER_ROOM } else { 0.0 };
        self.motion.make_room(room, timer, Self::animates());
    }

    /// Looks for lyrics and a cover when the song changed, or turned out to be longer or shorter: a browser may
    /// play an advert under the song's name first.
    fn follow_song(&mut self) {
        if self.stage.style == Style::None && !self.settings.find_covers {
            return;
        }
        let Some(song) = self.playing.as_ref().map(|p| &p.song).filter(|_| self.music != Music::None) else {
            (self.lyrics, self.search) = (None, Search { id: self.search.id + 1, ..Default::default() });
            return;
        };
        let (known, duration) = (&self.search.song, song.timeline.duration);
        let another = known.0 != song.title || known.1 != song.artist;
        if !another && (duration - self.search.duration).abs() <= 2 * SECOND {
            self.use_found_cover();
            return;
        }
        if another {
            self.lyrics = None;
            self.stage.reset();
        }
        // A moment, in case it's skipped too. Browsers say how long it is a little later.
        let wait = Duration::from_millis(if duration > 0 { 300 } else { 1500 });
        self.search = Search {
            id: self.search.id + 1,
            song: (song.title.clone(), song.artist.clone()),
            duration,
            cover: self.search.cover.take().filter(|_| !another),
            at: Some(Instant::now() + wait),
            ..Default::default()
        };
        self.use_found_cover();
    }

    /// Shows the song's own cover, unless its player gave a proper one.
    fn use_found_cover(&mut self) {
        let (Some(playing), Some(found)) = (&mut self.playing, &self.search.cover) else { return };
        if playing.song.cover.as_ref().is_none_or(|c| !c.square) {
            let song = Song { cover: Some(found.clone()), ..playing.song.clone() };
            playing.update(song);
            self.dirty = true;
        }
    }

    fn look_up(&mut self) {
        let Some(playing) = &self.playing else { return };
        let song = &playing.song;
        let [title, artist] = [&song.title, &song.artist].map(|t| String::from_utf16_lossy(t));
        let clip = song.from_browser && song.album.is_empty() && is_clip(&artist, &title);
        let (artist, title) = clean(&artist, &title, song.from_browser);
        if title.is_empty() {
            return;
        }
        let covered = self.search.cover.is_some() || song.cover.as_ref().is_some_and(|c| c.square);
        let lyrics = self.stage.style != Style::None;
        let cover = (self.settings.find_covers && !covered).then_some(self.canvas.scale);
        if lyrics || cover.is_some() {
            let song = Wanted { artist, title, album: song.album.clone(), duration: song.timeline.duration, clip };
            self.finder.ask(Question { id: self.search.id, song, lyrics, cover });
        }
    }

    fn hear_lyrics(&mut self, lyrics: Result<Option<Vec<Line>>>) {
        match lyrics {
            Ok(lyrics) => {
                self.lyrics = lyrics;
                self.search.nudge = files::nudge(&self.nudge_name());
                shift(self.lyrics.as_deref_mut().unwrap_or_default(), in_ticks(self.search.nudge));
                self.stage.reset();
                self.make_room();
                self.dirty = true;
            }
            // The service is busy or there's no network. Twice more, later.
            Err(_) if self.search.failed < 2 => {
                self.search.failed += 1;
                self.search.at = Some(Instant::now() + Duration::from_secs(20) * self.search.failed);
            }
            Err(_) => {}
        }
    }

    /// What this song's moved lyrics are remembered by.
    fn nudge_name(&self) -> String {
        let (title, artist) = &self.search.song;
        format!("{}|{}", plain(&String::from_utf16_lossy(artist)), plain(&String::from_utf16_lossy(title)))
    }

    /// Moves this song's lyrics to this many seconds later than they were found, and remembers it.
    fn nudge(&mut self, seconds: f64) {
        let Some(lines) = &mut self.lyrics else { return };
        let seconds = seconds.clamp(-30.0, 30.0);
        shift(lines, in_ticks(seconds) - in_ticks(self.search.nudge));
        self.search.nudge = seconds;
        files::save_nudge(&self.nudge_name(), seconds);
        self.dirty = true;
    }

    /// Moves the lyrics along, and says whether they need another frame.
    fn sing(&mut self, dt: f64) -> bool {
        let (Some(playing), Some(lines)) = (&self.playing, &self.lyrics) else { return false };
        if self.motion.shape != Surface::MusicCard {
            return false;
        }
        if self.motion.opacity(Surface::MusicCard) <= 0.003 {
            // Opening: they're in place when it shows.
            self.stage.reset();
        }
        let timeline = &playing.song.timeline;
        let (canvas, font) = (&mut self.canvas, surfaces::lyrics_font(self.stage.style));
        let before = self.stage.current();
        self.stage.follow(lines, timeline.at(ticks_now()) + LEAD, |line| canvas.text_height(&line.text, font, LYRICS.2));
        self.stage.step(dt);
        // Only the full view lights the words as they're sung.
        let lights = self.stage.style == Style::Stage && timeline.playing && self.stage.current().is_some();
        lights || self.stage.moving() || self.stage.current() != before
    }

    /// Shows the volume, brightness or a device for a moment, on the card if that's open.
    fn show_level(&mut self, shows: Duration) {
        self.level_until = Some(Instant::now() + shows);
        if self.hovering {
            self.level.row.target = 1.0;
        } else {
            self.hover_change = None;
        }
        self.dirty = true;
        self.reshape();
    }

    fn turn_volume(&mut self, steps: f32) {
        let Some(speakers) = &self.speakers else { return };
        let player = self.playing.as_ref().filter(|_| self.settings.scroll_player && self.music != Music::None);
        let turned = speakers.turn(steps * WHEEL_STEP, player.map(|p| p.song.process.as_str()));
        if let Ok(Some((level, muted))) = turned {
            self.level.volume(level.into(), muted);
            self.show_level(LEVEL_SHOWS);
        }
    }

    /// Another app is full screen, or none, or its rule changed.
    fn hide_or_return(&mut self) {
        // The year in music is a window of the player's that isn't opened from here, and always hides it.
        self.hidden_for_app = self.full.shows() || self.front.app().is_some_and(|app| full::is_player(app) || self.settings.hides_for(app));
        // When the island can't appear, Windows shows its own pop-up.
        TAKE_KEYS.store(self.settings.take_volume_keys && !self.hidden_for_app, Ordering::Relaxed);
        if self.hidden_for_app {
            self.notice_until = None;
            self.waiting.clear();
        }
        self.reshape();
        if self.hidden_for_app {
            // At once, as a game may be changing the resolution already.
            self.motion.finish();
            self.dirty = true;
        }
    }

    fn hear_news(&mut self, song: Option<Song>) {
        self.dirty = true;
        match &song {
            None => (self.music, self.rests_at) = (Music::None, None),
            Some(song) if song.timeline.playing => (self.music, self.rests_at) = (Music::Active, None),
            Some(_) if self.music == Music::Active && self.rests_at.is_none() => {
                self.rests_at = self.settings.rest_after.map(|after| Instant::now() + after);
            }
            // Already paused when it was found, so it isn't what the owner is listening to.
            Some(_) if self.music == Music::None => self.music = Music::Resting,
            Some(_) => {}
        }
        match (song, &mut self.playing) {
            (Some(song), Some(playing)) => playing.update(song),
            (Some(song), playing) => *playing = Some(NowPlaying::new(song)),
            (None, Some(playing)) => playing.song.timeline.playing = false,
            (None, None) => {}
        }
        // Not under the pointer, where the taskbar's pill was just used to skip and its buttons are wanted.
        if let Some(song) = self.playing.as_ref().map(|p| &p.song)
            && self.last_song.another(&song.title, &song.artist, song.timeline.playing)
        {
            self.song_until = (self.settings.show_next_song && !self.inside).then(|| Instant::now() + SONG_SHOWS);
        }
        self.follow_song();
        self.expect_away(Duration::ZERO);
        self.count(Instant::now());
        self.reshape();
    }

    /// Moves the bars with the sound, and says whether they need another frame.
    fn move_bars(&mut self, dt: f64) -> bool {
        let Some(playing) = &mut self.playing else { return false };
        if !self.motion.shape.has_bars() || self.screen_off {
            self.ears = None;
            playing.bars = [0.0; BARS];
            return false;
        }
        if !(self.settings.real_bars && self.profile.live_bars) {
            playing.bars = STILL_BARS;
            return false;
        }
        let sounding = playing.song.timeline.playing;
        if !sounding {
            self.ears = None;
        } else if self.ears.is_none() {
            self.ears = Some(Ears::open());
        }
        let levels = self.ears.as_ref().map_or([0.0; BARS], Ears::levels);
        follow(&mut playing.bars, levels, dt);
        if !sounding && playing.bars.iter().all(|&b| b < 0.002) {
            let moved = playing.bars != [0.0; BARS];
            playing.bars = [0.0; BARS];
            return moved;
        }
        true
    }

    /// Whether the time on the card reads differently from the last time this was asked.
    fn second_passed(&mut self) -> bool {
        let Some(playing) = &self.playing else { return false };
        let second = playing.song.timeline.at(ticks_now()) / SECOND;
        matches!(self.motion.shape, Surface::MusicCard | Surface::LineMusic) && std::mem::replace(&mut self.second, second) != second
    }

    /// Where a mouse message happened on an open card, a notice or the pill with buttons, in its units.
    fn on_card(&self, place: LPARAM) -> Option<(f64, f64)> {
        let shape = self.motion.shape;
        let on_pill = shape == Surface::MusicControls;
        if !shape.is_card() && shape != Surface::Notice && !on_pill {
            return None;
        }
        // Among Smooth's pills it has their size.
        let scale = if on_pill { self.shown_scale() } else { self.canvas.scale };
        let part = |shift: u32| f64::from((place.0 >> shift) as i16) / scale;
        let (w, h) = self.motion.size_of(shape);
        let lower = if self.place.from_bottom { self.motion.height.value - h } else { 0.0 };
        Some((part(0) - (self.motion.width.value - w) / 2.0, part(16) - lower))
    }

    /// What's there on the open card or notice.
    fn control_under(&self, place: LPARAM) -> Option<Control> {
        let (x, y) = self.on_card(place)?;
        let shape = self.motion.shape;
        if shape == Surface::Notice {
            // All of its right end is the button, which is easier to hit than what's drawn.
            let close = x >= self.motion.size_of(shape).0 - NOTICE_END;
            return Some(if close { Control::Dismiss } else { Control::Notice });
        }
        if shape == Surface::MusicControls {
            // A timer takes their place.
            return pill_control_at(x).filter(|_| self.timer == Timer::Idle);
        }
        if shape == Surface::Shelf {
            return self.shelf_under(x, y);
        }
        let on_music = shape == Surface::MusicCard;
        let controls_y = if on_music { y - self.motion.room.value } else { y };
        let (middle, down, size) = TIMER_BUTTONS[usize::from(on_music)];
        if (x - middle).hypot(controls_y - down) <= size / 2.0 {
            return Some(Control::Timer(TimerButton::Open));
        }
        let (middle, down, size) = SHELF_BUTTONS[usize::from(on_music)];
        if self.settings.shelf && (x - middle).hypot(controls_y - down) <= size / 2.0 {
            return Some(Control::Shelf(Part::Open));
        }
        let shown = self.timer_open || self.timer != Timer::Idle;
        let row = if shown { timer_buttons(self.timer) } else { &[] };
        let button = timer_at(x, controls_y - shape.size().1, row);
        if button.is_some() || !on_music {
            return button;
        }
        let line = || {
            let inside = (0.0..LYRICS.2).contains(&(x - LYRICS.0)) && (0.0..self.stage.style.height()).contains(&(y - LYRICS.1));
            self.lyrics.as_ref().filter(|_| inside)?;
            self.stage.line_under(y - LYRICS.1).map(Control::Line)
        };
        // Beside the title, above what makes room for the lyrics.
        let (middle, down, size) = FULL_BUTTON;
        if self.can_fill() && (x - middle).hypot(y - down) <= size / 2.0 {
            return Some(Control::Full);
        }
        control_at(x, controls_y).or_else(line)
    }

    fn set_hot(&mut self, hot: Option<Control>) {
        let hot = hot.filter(|c| !matches!(c, Control::Seek(_) | Control::Line(_) | Control::Notice));
        self.dirty |= std::mem::replace(&mut self.hot, hot) != hot;
    }

    fn move_over(&mut self, place: LPARAM, button_down: bool) {
        if self.drag_moves(client(place), button_down) {
            return;
        }
        self.hold_moves(client(place));
        let at = self.on_card(place);
        let under = self.control_under(place);
        self.set_hot(under);
        // Where something can be pressed, the pet isn't.
        self.point_at_pet(at.filter(|_| under.is_none()));
        let Some(playing) = &mut self.playing else { return };
        if playing.seeking.is_some() {
            // If the button came up somewhere this window couldn't see, the drag is off.
            playing.seeking = at.filter(|_| button_down).and_then(|(x, _)| place_of(seek_at(x)));
            self.dirty = true;
        }
    }

    fn press(&mut self, place: LPARAM) {
        if matches!(self.timer, Timer::Ringing { .. }) {
            // Anywhere on the island ends the alert, and does nothing else.
            let (timer, part) = focus::end_alert(self.timer, self.focus, ticks_now());
            self.focus = part;
            return self.set_timer(timer);
        }
        self.pressed = self.control_under(place);
        if self.press_draggable(client(place)) {
            return;
        }
        // Held a little long, the close button still only closes.
        if self.pressed != Some(Control::Dismiss) {
            self.hold(client(place));
        }
        let Some(playing) = &mut self.playing else { return };
        if playing.song.timeline.duration > 0 {
            playing.seeking = self.pressed.and_then(place_of);
        }
        if playing.seeking.is_some() {
            self.held_at = None;
            self.dirty = true;
            // SAFETY: this thread's own window; keeps the drag going past its edges.
            unsafe { SetCapture(self.window) };
        }
    }

    fn release(&mut self, place: LPARAM) {
        if self.place.held {
            return self.let_go();
        }
        // Without one, the press began elsewhere or ended an alert.
        let clicked = self.held_at.take().is_some();
        if clicked && self.docked.is_some() && self.pressed.is_none() {
            return self.open_from_taskbar();
        }
        self.release_draggable();
        let over = self.control_under(place);
        let pressed = self.pressed.take();
        match pressed.filter(|_| pressed == over) {
            Some(Control::Timer(button)) => return self.press_timer(button),
            Some(Control::Shelf(part)) => return self.press_shelf(part),
            Some(Control::Full) => return self.open_full(Kind::Player),
            Some(Control::Dismiss) => {
                // As the X on Windows' own pop-up, it takes the message out of Windows' list too.
                if let Some(Opens::Sent(sent)) = self.notice.as_mut().map(Shown::take_opens) {
                    sent.dismiss(!self.waiting.is_empty());
                    self.taken = Some(Instant::now());
                }
                return self.end_notice();
            }
            Some(Control::Notice) => {
                let opens = self.notice.as_mut().map_or(Opens::Nothing, Shown::take_opens);
                // Its pop-up comes after the notice if others came at once, but not in Do Not Disturb.
                let new = self.notice_until.is_some_and(|at| at > Instant::now() + NOTICE_SHOWS / 3);
                let wait = if new && !quiet() { Duration::from_secs(3) } else { Duration::ZERO };
                self.end_notice();
                match opens {
                    Opens::Nothing => {}
                    Opens::Sent(sent) => {
                        self.taken = Some(Instant::now());
                        sent.open(wait);
                    }
                    Opens::Shelf => self.open_shelf(true),
                    Opens::Update => run_settings(&["--install"]),
                    Opens::Settings(page) => run_settings(&["--page", page]),
                    Opens::Year => islet_shared::show_year(),
                }
                return;
            }
            _ => {}
        }
        let Some(playing) = &mut self.playing else { return };
        let line = match pressed.filter(|_| pressed == over) {
            Some(Control::Line(i)) => self.lyrics.as_ref().and_then(|l| l.get(i)),
            _ => None,
        };
        let duration = playing.song.timeline.duration;
        let line = line.filter(|_| duration > 0).map(|l| (l.at as f64 / duration as f64).clamp(0.0, 1.0));
        if let Some(to) = playing.seeking.take().or(line) {
            // SAFETY: undoes the capture above, if there is one.
            let _ = unsafe { ReleaseCapture() };
            self.seek(to);
            // The pointer may have left during the drag. If so, this says it at once.
            self.track();
        } else if let Some(control) = pressed.filter(|_| pressed == over)
            && !matches!(control, Control::Seek(_) | Control::Line(_))
        {
            let _ = self.orders.send(Order::Press(control));
        }
    }

    /// Holds the island for 2.5 of every 4 seconds, and carries it around the screen. The second time it ends at the very bottom.
    fn demo_drag(&mut self, seconds: f64) {
        let (part, turn) = (seconds % 4.0, seconds * 1.3);
        let round = |middle: f64, reach: f64| middle * (1.0 + reach * turn.sin());
        self.pretend = Some((round(self.screen.width / 2.0, 0.8), self.screen.height * (0.5 + 0.49 * (turn * 0.645).cos())));
        match (part > 1.0 && part < 3.5, self.place.held) {
            (true, false) => self.pick_up(),
            (false, true) => self.let_go(),
            _ => {}
        }
    }

    /// Draws the island and puts it in its place on the main screen.
    fn show(&mut self, only_bars: bool) {
        if self.motion.shape == Surface::Hidden && !self.motion.moving() {
            if std::mem::take(&mut self.visible) {
                // SAFETY: this thread's own window.
                let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
                // Windows may not say that the pointer left it.
                (self.inside, self.hovering, self.tracking, self.hover_change) = (false, false, false, None);
                (self.held_at, self.view_at, self.view, self.card_view) = (None, None, None, None);
                self.set_hot(None);
            }
            return;
        }
        if !self.visible {
            self.place.finish(); // it comes back where it belongs, rather than from where it was
        }
        if !only_bars {
            self.paint_view();
            if let Some(playing) = &mut self.playing {
                playing.pet = self.settings.pet;
            }
        }
        // Picked up, all of it is a little larger.
        let own_scale = self.canvas.scale;
        let (grown, aside, down, opacity) = self.carried();
        let (scale, stretch) = (self.shown_scale() * self.place.pop.value, self.place.stretch.value);
        let (w, h) = stretched(&self.motion, stretch);
        let (w, h) = (w * scale, h * scale);
        let margin = MARGIN * own_scale / self.settings.size;
        // Pushed in from the sides of the screen, and the card grows up from the bottom.
        let farthest = (self.screen.width - margin - w).max(margin);
        let exact_left = (self.place.x() - w / 2.0).clamp(margin, farthest);
        let exact_top = self.place.top(h);
        // On its way with Smooth's pills, it grows and shrinks around its middle.
        let (exact_left, exact_top) = (exact_left + aside + w * (1.0 - grown) / 2.0, exact_top + down + h * (1.0 - grown) / 2.0);
        let (scale, w, h) = (scale * grown, w * grown, h * grown);
        self.canvas.scale = scale;
        self.shown = (exact_left, exact_top, w, h);
        let look = self.look();
        // The window sits on whole pixels, so the rest goes inside it, or the island would wobble.
        let (left, top) = (exact_left.floor(), exact_top.floor());
        let at = (exact_left - left, exact_top - top);
        let changed = match &self.playing {
            Some(playing) if only_bars => {
                let area = surfaces::redraw_bars(&mut self.canvas, &self.motion, look, playing, at);
                Some(RECT {
                    left: (at.0 + area.x * scale).floor() as i32,
                    top: (at.1 + area.y * scale).floor() as i32,
                    right: (at.0 + (area.x + area.w) * scale).ceil() as i32,
                    bottom: (at.1 + (area.y + area.h) * scale).ceil() as i32,
                })
            }
            playing => {
                let (mut today, mut artist) = (vec![], (vec![], vec![]));
                if self.motion.behind() * self.motion.behind_card() > 0.003 {
                    (today, artist) = (self.listened_today(), self.artist_today());
                }
                let sky = self.card_view.as_ref().map(|view| Behind { view, artist: None, pet: self.settings.pet.is_some() });
                let scene = Scene {
                    motion: &self.motion,
                    clock: &self.clock,
                    music: playing.as_ref(),
                    level: &self.level,
                    notice: self.notice.as_ref(),
                    timer: TimerView { timer: self.timer, minutes: self.minutes, alert: self.profile.alert, focus: self.focus, on_break: self.on_break() },
                    hot: self.hot,
                    lyrics: self.lyrics.as_deref().map(|lines| (lines, &self.stage)),
                    now: ticks_now(),
                    at,
                    from_bottom: self.place.from_bottom,
                    look,
                    stretch,
                    weather: self.outside.as_ref(),
                    today: &today,
                    behind: self.keeper.behind(&artist.0, &artist.1).or(sky),
                    in_clock: self.resting().1,
                    can_fill: self.can_fill(),
                    shelf: self.settings.shelf.then(|| self.parked.view(self.settings.keep_clips)),
                };
                surfaces::draw(&mut self.canvas, scene, self.view.as_mut());
                None
            }
        };

        self.canvas.scale = own_scale;

        let place = POINT { x: left as i32, y: top as i32 };
        let size = SIZE {
            cx: ((at.0 + w).ceil() as i32).clamp(1, self.canvas.width),
            cy: ((at.1 + h + surfaces::room_below(self.motion.shape) * scale).ceil() as i32).clamp(1, self.canvas.height),
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: (255.0 * opacity * (1.0 - self.motion.opacity(Surface::Hidden))) as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        // SAFETY: every pointer outlives the call. If it fails, the last picture stays up.
        unsafe {
            let _ = UpdateLayeredWindowIndirect(
                self.window,
                &UPDATELAYEREDWINDOWINFO {
                    cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                    pptDst: &place,
                    psize: &size,
                    hdcSrc: self.canvas.dc,
                    pptSrc: &POINT::default(),
                    pblend: &blend,
                    dwFlags: ULW_ALPHA,
                    prcDirty: changed.as_ref().map_or(std::ptr::null(), |c| c),
                    ..Default::default()
                },
            );
            if !std::mem::replace(&mut self.visible, true) {
                // Above whatever came to the top while it was away, without taking the keyboard.
                let _ = SetWindowPos(
                    self.window,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
                );
            }
        }
    }

    /// After a menu, or dragging a file off: Windows took the messages meanwhile, like that the pointer left
    /// or the screen changed.
    fn back_to_work(&mut self) {
        self.refit();
        self.tracking = false;
        let mut pointer = POINT::default();
        // SAFETY: `pointer` is live.
        let over = unsafe { GetCursorPos(&mut pointer).is_ok() && WindowFromPoint(pointer) == self.window };
        if over {
            self.track();
        }
        self.point(over);
        self.pocket.find_pointer(Instant::now());
    }

    fn menu(&mut self) -> Result<()> {
        let on = self.menu_on.take();
        if self.shelf_menu(on)? {
            return Ok(());
        }
        enum Choice {
            Change(Change),
            StartAtSignIn(bool),
            /// Only there to be read.
            Nothing,
            ReadBatteries,
            /// Moves the lyrics to this many seconds later.
            Nudge(f64),
            Settings,
            Year,
            Shelf,
            Clipboard,
            Fill(Kind),
            Quit,
        }
        // Each row's number is its choice's place here, counting from 1.
        let mut choices = vec![];
        let mut row = |icon: &'static str, name: &str, ticked: bool, choice: Choice| {
            choices.push(choice);
            Row { id: choices.len(), icon, name: name.into(), ticked, ..Row::default() }
        };
        let mut rows = vec![];
        if self.can_fill() {
            rows.push(row("\u{E740}", "Full screen", false, Choice::Fill(Kind::Player)));
            rows.push(row("\u{E7F4}", "Screensaver now", false, Choice::Fill(Kind::ScreensaverNow)));
        }
        if self.lyrics.is_some() {
            let now = self.search.nudge;
            let timing = vec![
                row("\u{E892}", "Half a second earlier", false, Choice::Nudge(now - 0.5)),
                row("\u{E893}", "Half a second later", false, Choice::Nudge(now + 0.5)),
                row("\u{E777}", "As they were found", now == 0.0, Choice::Nudge(0.0)),
            ];
            let hint = if now == 0.0 { String::new() } else { format!("{now:+.1} s") };
            rows.push(Row { hint, ..Row::opens("\u{E895}", "Lyrics timing", timing) });
        }
        if !rows.is_empty() {
            rows.push(Row::default());
        }
        let weather = self.settings.clock_weather;
        let looks = [
            ("Tiny clock", Surface::TinyClock, false),
            ("Clock", Surface::Clock, false),
            ("Clock and weather", Surface::Clock, true),
            ("Circle", Surface::Circle, false),
            ("Hide", Surface::Hidden, false),
        ];
        let looks = looks.map(|(name, look, with_weather)| {
            let change = if with_weather { Change::Set("IdleMode", "ClockWeather".into()) } else { Change::Idle(look) };
            row("", name, look == self.settings.idle && with_weather == weather, Choice::Change(change))
        });
        rows.push(Row::opens("\u{E121}", "When idle", looks.into()));
        let places = [("In the taskbar", Edge::Taskbar), ("Top of the screen", Edge::Top), ("Bottom of the screen", Edge::Bottom)];
        let places = places.map(|(name, edge)| {
            row("", name, edge == self.settings.edge, Choice::Change(Change::Place(edge, self.settings.x)))
        });
        rows.push(Row::opens("\u{E707}", "Place", places.into()));
        if self.settings.batteries {
            let mut all = vec![];
            for battery in &self.batteries {
                all.push(Row { hint: format!("{}%", battery.percent), ..row("", &battery.name, false, Choice::Nothing) });
            }
            if self.batteries.is_empty() {
                all.push(Row { name: "No battery levels found".into(), ..Row::default() });
            }
            all.push(Row::default());
            all.push(row("\u{E72C}", "Check again", false, Choice::ReadBatteries));
            rows.push(Row::opens("\u{E83F}", "Device batteries", all));
        }
        rows.push(Row::default());
        let hides = self.settings.hide_in_fullscreen;
        rows.push(row("\u{ED1A}", "Hide in full-screen apps", hides, Choice::Change(Change::HideInFullscreen(!hides))));
        if let Some(app) = self.front.app().filter(|app| !app.is_empty() && !full::is_player(app)) {
            let names = ["Use default", "Always hide the island", "Always show the island"];
            let rules = Rule::ALL.into_iter().zip(names).map(|(rule, name)| {
                row("", name, rule == self.settings.rule_for(app), Choice::Change(Change::Rule(app.to_string(), rule)))
            });
            rows.push(Row::opens("\u{E737}", format!("When {app} is full screen"), rules.collect()));
        }
        let starts = starts_at_sign_in();
        rows.push(row("\u{E77B}", "Start when you sign in", starts, Choice::StartAtSignIn(!starts)));
        rows.push(Row::default());
        if self.settings.shelf {
            rows.push(row("\u{E8B7}", "File shelf", false, Choice::Shelf));
        }
        if self.settings.keep_clips {
            rows.push(row("\u{E8C8}", "Clipboard history", false, Choice::Clipboard));
        }
        // By the date now, so it's gone on 1 January without anything having to happen.
        let year = open_on(local_now().date).filter(|y| self.has_player && self.keeper.year == Some(*y));
        if let Some(year) = year {
            rows.push(row("\u{E8D6}", &format!("Your {year} in music"), false, Choice::Year));
        }
        rows.push(row("\u{E713}", "Settings", false, Choice::Settings));
        rows.push(row("\u{E7E8}", "Quit", false, Choice::Quit));
        let chosen = menu::show(self.window, &rows)?;
        match chosen.checked_sub(1).filter(|&i| i < choices.len()).map(|i| choices.swap_remove(i)) {
            // SAFETY: this thread made the window.
            Some(Choice::Quit) => return unsafe { DestroyWindow(self.window) },
            Some(Choice::StartAtSignIn(on)) => start_at_sign_in(on),
            Some(Choice::Change(change)) => {
                // If it couldn't be written, it still counts until the island closes.
                if let Some((saved, _)) = files::save(change) {
                    self.apply(saved);
                }
            }
            Some(Choice::Nudge(seconds)) => self.nudge(seconds),
            Some(Choice::Settings) => run_settings(&[]),
            Some(Choice::Year) => {
                self.back_to_work();
                islet_shared::show_year();
                return Ok(());
            }
            Some(Choice::Shelf) => {
                self.back_to_work();
                self.open_shelf(true);
                return Ok(());
            }
            Some(Choice::Clipboard) => run_settings(&["--page", CLIPBOARD]),
            Some(Choice::ReadBatteries) => devices::read_batteries(&self.hears),
            Some(Choice::Fill(kind)) => {
                self.back_to_work();
                self.open_full(kind);
                return Ok(());
            }
            Some(Choice::Nothing) | None => {}
        }
        self.back_to_work();
        Ok(())
    }
}

/// Opens an app or page. If it isn't there, Windows says so or nothing happens.
fn open(what: &HSTRING) {
    // SAFETY: the strings outlive the call.
    unsafe { ShellExecuteW(None, w!("open"), what, None, None, SW_SHOWNORMAL) };
}

/// Starts the Settings program: its window, with `--page` at that page, or with `--check` or `--install` its updater alone.
fn run_settings(args: &[&str]) {
    if let Some(program) = islet_shared::beside(SETTINGS) {
        // If it isn't there, nothing opens.
        let _ = std::process::Command::new(program).args(args).spawn();
    }
}

/// Where a mouse message happened, in pixels of the window.
fn client(place: LPARAM) -> (f64, f64) {
    let part = |shift: u32| f64::from((place.0 >> shift) as i16);
    (part(0), part(16))
}

fn in_ticks(seconds: f64) -> i64 {
    (seconds * SECOND as f64) as i64
}

fn place_of(control: Control) -> Option<f64> {
    if let Control::Seek(place) = control { Some(place) } else { None }
}

/// The time as players give it: ticks of 100 nanoseconds.
fn ticks_now() -> i64 {
    // SAFETY: takes nothing and only reads the clock.
    let now = unsafe { GetSystemTimeAsFileTime() };
    i64::from(now.dwHighDateTime) << 32 | i64::from(now.dwLowDateTime)
}

fn wait_for_frame() {
    let started = Instant::now();
    // SAFETY: takes nothing; waits for the screen's next frame.
    let waited = unsafe { DwmFlush() }.is_ok();
    // With the screen off it can return at once, and music may play for hours like that.
    if !waited || started.elapsed() < Duration::from_micros(200) {
        std::thread::sleep(Duration::from_millis(16));
    }
}

/// Frames while something was moving, in milliseconds.
#[derive(Default)]
struct DemoReport {
    gaps: Vec<f64>,
    work: Vec<f64>,
}

impl DemoReport {
    fn add(&mut self, gap: Option<Duration>, work: Duration) {
        self.gaps.extend(gap.map(|g| g.as_secs_f64() * 1000.0));
        self.work.push(work.as_secs_f64() * 1000.0);
    }

    fn print(&mut self) {
        for (name, times) in [("between frames", &mut self.gaps), ("drawing one", &mut self.work)] {
            times.sort_by(f64::total_cmp);
            let Some(&slowest) = times.last() else { return };
            let average = times.iter().sum::<f64>() / times.len() as f64;
            let p99 = times[times.len() * 99 / 100];
            eprintln!("{name}: {} frames, average {average:.2} ms, 99% under {p99:.2}, slowest {slowest:.2}", times.len());
        }
    }
}
