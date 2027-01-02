//! The Settings window. Its controls are Windows' own, so the keyboard and screen readers work with
//! them; switches and buttons only look different. Changes are saved as they're made.

use crate::{clips, fade, listening, palette};
use crate::look::{self, Look};
use crate::paint::colour_of;
use crate::palette::Palette;
use crate::update;
use islet_core::cover::NO_COVER;
use islet_core::files;
use islet_core::pages::{CLIPBOARD, Is, Kind, LISTENING, NOTICES, NOTICES_OFF, PAGES, Place, Row, Values, find, process_name, set_choice, set_switch};
use islet_core::release::Version;
use islet_core::settings::{Change, Rule, Town};
use islet_core::weather::{TOWNS_HOST, read_town, town_path};
use islet_shared::icon::icon;
use islet_shared::web::Web;
use islet_shared::{SETTINGS, beside, installed, notices_are_off, song_colour, start_at_sign_in, starts_at_sign_in, tell_settings_changed};
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::ApplicationInstallationAndServicing::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, GetKeyState, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_CONTROL, VK_F};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

const CLASS: PCWSTR = w!("RustedIsletSettings");
const PAGE: PCWSTR = w!("RustedIsletSettingsPage");
/// The updater has something new to say, or finished.
const WM_SAID: u32 = WM_APP;
const WM_UPDATED: u32 = WM_APP + 1;
/// Another start of the program wants that page.
const WM_PAGE: u32 = WM_APP + 4;

/// Two flags the library lacks: the source is named by its number, and an "&" is only an "&".
const ACTCTX_FLAG_RESOURCE_NAME_VALID: u32 = 8;
const SS_NOPREFIX: u32 = 0x80;

/// Sizes before scaling.
const SIZE: (i32, i32) = (900, 690);
const SIDE: i32 = 214;
const EDGE: i32 = 24;
/// Inside a row, between its text and its card.
const PAD: i32 = 14;
/// How far a switch's row stays off its card's edge.
const INSET: i32 = 4;
const COMBO: i32 = 180;
/// How high options, buttons and boxes are, and how high a row is at least.
const CONTROL: i32 = 32;
const ROW: i32 = 52;
/// The palettes' dots at the bottom of the side: how large each is, and how high they are with their words.
const DOT: i32 = 26;
const PALETTES: i32 = 118;
/// The room for the magnifying glass in a search box.
const GLASS: i32 = 32;

/// What a control on the page does. Its number is its place in `Ui::items`, from `FIRST`.
#[derive(Clone)]
enum Item {
    Switch(&'static str),
    /// One of a setting's options.
    Choice(&'static str, &'static Is),
    App(String, Rule),
    /// The box to type in, and the button beside it.
    Typed,
    AddApp,
    /// The same for the weather's town.
    TypedTown,
    FindTown,
    ForgetTown,
    StartAtSignIn,
    Check,
    Install(Version),
    Open(Place),
    /// Goes to a page, by its place in `PAGES`.
    Page(usize),
    ClearListening,
    /// The box to search what was copied, and the list below it.
    SearchClips,
    Clips,
    ClearClips,
}

const FIRST: usize = 100;
/// Numbers of texts, which say how they look.
const ON_BACK: usize = 10;
const ON_BACK_DIM: usize = 11;
const ON_CARD: usize = 12;
const ON_CARD_DIM: usize = 13;
const LIST: usize = 1000;
const STATS: usize = 1001;
/// The box to find a setting.
const FIND: usize = 1002;
const PALETTE: usize = 1100;

const TICK: usize = 1;
/// Looks whether another song plays, for the palette with its colours.
const FOLLOW: usize = 2;

#[derive(Clone, Copy, PartialEq)]
enum Update {
    Quiet,
    Checking,
    Newest,
    Ready(Version),
    Installing(Version),
    Failed(&'static str),
}

/// Written by the updater's thread, read by the window's.
static UPDATE: Mutex<Update> = Mutex::new(Update::Quiet);

fn update_says() -> Update {
    *UPDATE.lock().unwrap_or_else(PoisonError::into_inner)
}

enum Search {
    Quiet,
    Looking,
    Found(Town),
    Failed(&'static str),
}

/// Written by the thread that looks for a town, read by the window's.
static SEARCH: Mutex<Search> = Mutex::new(Search::Quiet);

fn search() -> std::sync::MutexGuard<'static, Search> {
    SEARCH.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What's drawn on the page itself, under its controls.
#[derive(Default)]
struct Shapes {
    cards: Vec<RECT>,
    /// Between rows.
    lines: Vec<RECT>,
    /// Under options that belong together.
    tracks: Vec<RECT>,
    /// Around boxes to type in, with the box's number.
    boxes: Vec<(RECT, usize)>,
}

/// How far a control is on its way to looking pointed at, and to being on.
struct Glide {
    control: HWND,
    now: [f64; 2],
    to: [f64; 2],
}

/// Nothing here stays borrowed during a call to Windows, as it may call right back.
struct Ui {
    window: HWND,
    list: HWND,
    page: HWND,
    find: HWND,
    look: RefCell<Rc<Look>>,
    items: RefCell<Vec<Item>>,
    shapes: RefCell<Shapes>,
    /// The control under the pointer.
    hot: Cell<HWND>,
    /// The same in the list of pages.
    hot_name: Cell<Option<usize>>,
    glides: RefCell<Vec<Glide>>,
    /// While something moves, when it last did.
    ticked: Cell<Option<Instant>>,
    palette: Cell<Palette>,
    /// The colour of the song that played last.
    song: Cell<u32>,
    /// What's searched for in the settings. Empty while a page is shown.
    query: RefCell<String>,
    /// The town as last typed.
    town: RefCell<String>,
    /// The settings as last shown.
    text: RefCell<String>,
    /// Whether Windows had notifications switched off then.
    notices_off: Cell<bool>,
    current: Cell<usize>,
    scroll: Cell<i32>,
    /// Where it's scrolling to.
    aim: Cell<i32>,
    tall: Cell<i32>,
    /// What had the keyboard when another window came in front.
    focus: Cell<HWND>,
}

thread_local! {
    static UI: OnceCell<Ui> = const { OnceCell::new() };
}

fn with<T: Default>(act: impl FnOnce(&Ui) -> T) -> T {
    UI.with(|ui| ui.get().map(act)).unwrap_or_default()
}

pub fn run(page: Option<&str>) -> Result<()> {
    let number = page.and_then(|name| PAGES.iter().position(|p| p.name == name));
    // SAFETY: plain calls on this thread; names are constants, and the classes outlive their registration.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        if let Ok(open) = FindWindowW(CLASS, None) {
            let _ = ShowWindow(open, SW_RESTORE);
            let _ = SetForegroundWindow(open);
            if let Some(number) = number {
                let _ = PostMessageW(Some(open), WM_PAGE, WPARAM(number), LPARAM(0));
            }
            return Ok(());
        }
        use_new_controls();
        look::start();
        let instance = GetModuleHandleW(None)?.into();
        for (name, act) in [(CLASS, on_window as WindowProcedure), (PAGE, on_page), (listening::CLASS, listening::on_listening)] {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(act),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hIcon: icon(SM_CXICON).unwrap_or_default(),
                lpszClassName: name,
                ..Default::default()
            });
        }
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let (x, y) = (CW_USEDEFAULT, CW_USEDEFAULT);
        let title = w!("Rusted Islet Settings");
        let window = CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, title, style, x, y, 0, 0, None, None, Some(instance), None)?;
        let small = icon(SM_CXSMICON).unwrap_or_default();
        SendMessageW(window, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(small.0 as isize)));
        let list = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE((LBS_NOTIFY | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOINTEGRALHEIGHT) as u32);
        let list = child(window, WINDOW_EX_STYLE(0), w!("LISTBOX"), "Pages", list, LIST)?;
        let page = child(window, WS_EX_CONTROLPARENT, PAGE, "", WS_CHILD | WS_VISIBLE | WS_VSCROLL | WS_CLIPCHILDREN, 0)?;
        for page in PAGES {
            SendMessageW(list, LB_ADDSTRING, None, Some(LPARAM(HSTRING::from(page.name).as_ptr() as isize)));
        }
        SendMessageW(list, LB_SETCURSEL, Some(WPARAM(0)), None);
        let _ = SetWindowSubclass(list, Some(on_names), 0, 0);
        // Screen readers take the text before a box as its name.
        child(window, WINDOW_EX_STYLE(0), w!("STATIC"), "Find a setting", WS_CHILD | WS_VISIBLE, 0)?;
        let find = child(window, WINDOW_EX_STYLE(0), w!("EDIT"), "", WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32), FIND)?;
        SendMessageW(find, EM_LIMITTEXT, Some(WPARAM(100)), None);
        let _ = SetWindowSubclass(find, Some(on_find), 0, 0);
        let song = song_colour().unwrap_or(NO_COVER);
        let palette = palette::find(Values::read(&files::text()).word("SettingsPalette"), song);
        for (i, choice) in palette::all(song).iter().enumerate() {
            let chosen = choice.name == palette.name;
            let first = if i == 0 { WS_GROUP } else { WINDOW_STYLE(0) } | if chosen { WS_TABSTOP } else { WINDOW_STYLE(0) };
            let style = WS_CHILD | WS_VISIBLE | first | WINDOW_STYLE((BS_AUTORADIOBUTTON | BS_NOTIFY) as u32);
            let dot = child(window, WINDOW_EX_STYLE(0), w!("BUTTON"), &format!("{} palette", choice.name), style, PALETTE + i)?;
            SendMessageW(dot, BM_SETCHECK, Some(WPARAM(chosen.into())), None);
            let _ = SetWindowSubclass(dot, Some(on_control), 0, 0);
        }
        let ui = Ui {
            window,
            list,
            page,
            find,
            look: RefCell::new(Rc::new(Look::new(window, &palette))),
            items: RefCell::default(),
            shapes: RefCell::default(),
            hot: Cell::default(),
            hot_name: Cell::default(),
            glides: RefCell::default(),
            ticked: Cell::default(),
            palette: Cell::new(palette),
            song: Cell::new(song),
            query: RefCell::default(),
            town: RefCell::default(),
            text: RefCell::default(),
            current: Cell::new(0),
            scroll: Cell::new(0),
            aim: Cell::new(0),
            notices_off: Cell::new(false),
            tall: Cell::new(0),
            focus: Cell::new(list),
        };
        UI.with(|cell| _ = cell.set(ui));
        with(|ui| ui.relook(None));
        with(|ui| ui.go_to(number.unwrap_or(0)));
        SetTimer(Some(window), FOLLOW, 2000, None);
        let _ = ShowWindow(window, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(window);

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            if message.message == WM_MOUSEWHEEL && clips::wheel(&message) {
                continue;
            }
            if message.message == WM_MOUSEWHEEL {
                with(|ui| ui.glide_by(-i32::from((message.wParam.0 >> 16) as i16) * ui.px(100) / 120));
                continue;
            }
            if message.message == WM_KEYDOWN && message.wParam.0 == VK_F.0 as usize && GetKeyState(VK_CONTROL.0.into()) < 0 {
                with(|ui| ui.focus_find());
                continue;
            }
            if !IsDialogMessageW(window, &message).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    Ok(())
}

type WindowProcedure = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// Windows' newer controls, which can be drawn over and look like Windows 11's. A program asks for them
/// in a file built into it, which needs a tool this project does without; Windows' own shell32 has the same.
fn use_new_controls() {
    let mut path = [0u16; 280];
    // SAFETY: the path ends in a zero, and is copied. If this fails, the older ones are used.
    unsafe {
        let length = GetSystemDirectoryW(Some(&mut path[..260])) as usize;
        if length == 0 || length > 260 {
            return;
        }
        for (to, from) in path[length..].iter_mut().zip(r"\shell32.dll".encode_utf16()) {
            *to = from;
        }
        let wanted = ACTCTXW {
            cbSize: size_of::<ACTCTXW>() as u32,
            dwFlags: ACTCTX_FLAG_RESOURCE_NAME_VALID,
            lpSource: PCWSTR(path.as_ptr()),
            lpResourceName: PCWSTR(124 as _),
            ..Default::default()
        };
        if let Ok(context) = CreateActCtxW(&wanted) {
            let mut cookie = 0;
            let _ = ActivateActCtx(Some(context), &mut cookie);
        }
    }
}

fn child(parent: HWND, ex: WINDOW_EX_STYLE, class: PCWSTR, text: &str, style: WINDOW_STYLE, id: usize) -> Result<HWND> {
    // SAFETY: the parent is live and this thread's; the text is copied.
    unsafe { CreateWindowExW(ex, class, &HSTRING::from(text), style, 0, 0, 0, 0, Some(parent), Some(HMENU(id as _)), None, None) }
}

impl Ui {
    fn look(&self) -> Rc<Look> {
        self.look.borrow().clone()
    }

    fn px(&self, units: i32) -> i32 {
        self.look().px(units)
    }

    /// Sizes and draws everything again, for the screen it's on now.
    fn relook(&self, place: Option<RECT>) {
        let new = Rc::new(Look::new(self.window, &self.palette.get()));
        let before = self.look.replace(new.clone());
        let (style, dark) = (WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX, BOOL::from(!new.colours.contrast && !new.colours.light));
        // Windows 10 can't colour a title bar, and says so.
        let title = if new.colours.contrast { COLORREF(DWMWA_COLOR_DEFAULT) } else { new.colours.side };
        let mut area = RECT { right: new.px(SIZE.0), bottom: new.px(SIZE.1), ..Default::default() };
        // SAFETY: the windows are live and this thread's, and every pointer outlives its call.
        unsafe {
            let _ = DwmSetWindowAttribute(self.window, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), 4);
            let _ = DwmSetWindowAttribute(self.window, DWMWA_CAPTION_COLOR, (&raw const title).cast(), 4);
            let _ = AdjustWindowRectExForDpi(&mut area, style, false, WINDOW_EX_STYLE(0), GetDpiForWindow(self.window));
            let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(self.window, MONITOR_DEFAULTTONEAREST), &mut monitor);
            let free = monitor.rcWork;
            let (w, h) = (area.right - area.left, (area.bottom - area.top).min(free.bottom - free.top));
            let middle = ((free.left + free.right - w) / 2, (free.top + free.bottom - h) / 2);
            let (x, y) = place.map_or(middle, |p| (p.left, p.top));
            let _ = SetWindowPos(self.window, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            let mut inside = RECT::default();
            let _ = GetClientRect(self.window, &mut inside);
            let (side, top, area) = (new.px(SIDE), new.px(60), self.find_area());
            let line = new.measure(new.text, "Ag", 1000).1;
            SendMessageW(self.find, WM_SETFONT, Some(WPARAM(new.text.0 as usize)), None);
            let (x, y) = (area.left + new.px(GLASS), (area.top + area.bottom - line) / 2);
            let _ = MoveWindow(self.find, x, y, area.right - x - new.px(10), line, false);
            // In high contrast the colours are the owner's, so there's nothing to choose.
            let palettes = if new.colours.contrast { 0 } else { new.px(PALETTES) };
            for i in 0..palette::all(0).len() {
                let Ok(dot) = GetDlgItem(Some(self.window), (PALETTE + i) as i32) else { continue };
                let (row, column) = if i < palette::DARK { (0, i) } else { (1, i - palette::DARK) };
                let (x, y) = (new.px(14 + DOT * column as i32), inside.bottom - palettes + new.px(24 + 29 * row));
                let _ = MoveWindow(dot, x, y, new.px(DOT), new.px(DOT), false);
                let _ = ShowWindow(dot, if palettes > 0 { SW_SHOWNA } else { SW_HIDE });
            }
            let room = inside.bottom - palettes - top;
            // On a low screen the pages move closer together.
            let each = new.px(40).min(room / PAGES.len() as i32);
            let _ = MoveWindow(self.list, new.px(8), top, side - new.px(16), room, false);
            let _ = MoveWindow(self.page, side, 0, inside.right - side, inside.bottom, false);
            SendMessageW(self.list, LB_SETITEMHEIGHT, Some(WPARAM(0)), Some(LPARAM(each as isize)));
            let _ = SetWindowTheme(self.page, new.theme(), None);
        }
        self.show_page();
        drop(before);
        // SAFETY: as above.
        let _ = unsafe { RedrawWindow(Some(self.window), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN) };
    }

    /// The box to find a setting, with the room around its letters.
    fn find_area(&self) -> RECT {
        let look = self.look();
        RECT { left: look.px(14), top: look.px(14), right: look.px(SIDE - 14), bottom: look.px(14 + CONTROL) }
    }

    /// Says which palette is chosen or pointed at, under the dots.
    fn palette_name(&self) -> RECT {
        let (look, mut inside) = (self.look(), RECT::default());
        // SAFETY: the window is live and this thread's.
        let _ = unsafe { GetClientRect(self.window, &mut inside) };
        let top = inside.bottom - look.px(PALETTES - 24 - 2 * 29 - 2);
        RECT { left: look.px(18), top, right: look.px(SIDE), bottom: top + look.px(18) }
    }

    fn choose_palette(&self, number: usize) {
        let chosen = palette::all(self.song.get())[number].name;
        // Windows also says so for one that only gets the keyboard.
        if chosen != self.palette.get().name {
            self.save(Change::Set("SettingsPalette", chosen.into()));
            self.recolour();
        }
    }

    /// Follows the palette in the settings file, and its song.
    fn recolour(&self) {
        let new = palette::find(Values::read(&files::text()).word("SettingsPalette"), self.song.get());
        let before = self.palette.replace(new);
        if before == new {
            return;
        }
        let mut area = RECT::default();
        // SAFETY: the windows are live and this thread's, and a RECT is two points.
        unsafe {
            let _ = GetClientRect(self.window, &mut area);
            MapWindowPoints(Some(self.window), None, std::slice::from_raw_parts_mut((&raw mut area).cast(), 2));
            for (i, one) in palette::all(0).iter().enumerate() {
                let chosen = WPARAM((one.name == new.name).into());
                SendDlgItemMessageW(self.window, (PALETTE + i) as i32, BM_SETCHECK, chosen, LPARAM(0));
            }
        }
        fade::out(self.window, area, Duration::from_millis(320));
        self.relook(Some(place_of(self.window)));
    }

    fn follow_song(&self) {
        // SAFETY: the windows are live and this thread's.
        if unsafe { IsIconic(self.window) }.as_bool() {
            return;
        }
        let Some(song) = song_colour() else { return };
        if self.song.replace(song) != song {
            // SAFETY: as above.
            unsafe {
                if let Ok(dot) = GetDlgItem(Some(self.window), (PALETTE + palette::DARK - 1) as i32) {
                    let _ = InvalidateRect(Some(dot), None, false);
                }
            }
        }
        // Other colours build the page again, which would lose what's being typed. It's tried again.
        let boxes: [fn(&Item) -> bool; 3] =
            [|i| matches!(i, Item::Typed), |i| matches!(i, Item::TypedTown), |i| matches!(i, Item::SearchClips)];
        if !boxes.iter().any(|b| self.typed(*b).is_some_and(|t| !t.is_empty())) {
            self.recolour();
        }
    }

    fn open_page(&self, number: usize) {
        if number >= PAGES.len() {
            return;
        }
        let searched = !self.query.take().is_empty();
        if searched {
            // SAFETY: the box is live and this thread's. It says that it changed, but `look_up` knows already.
            let _ = unsafe { SetWindowTextW(self.find, w!("")) };
        }
        if self.current.replace(number) != number || searched {
            self.fade_page();
            self.scroll.set(0);
            if PAGES[number].name == LISTENING { listening::open() } else { listening::leave() }
            clips::leave();
            self.show_page();
        }
    }

    fn fade_page(&self) {
        let mut area = place_of(self.page);
        // Not the scroll bar, which moves by itself.
        // SAFETY: a plain question.
        area.right -= unsafe { GetSystemMetricsForDpi(SM_CXVSCROLL, GetDpiForWindow(self.page)) };
        fade::out(self.window, area, Duration::from_millis(180));
    }

    fn go_to(&self, number: usize) {
        // SAFETY: the list is live and this thread's.
        unsafe { SendMessageW(self.list, LB_SETCURSEL, Some(WPARAM(number)), None) };
        self.open_page(number);
    }

    /// Something was typed in the box to find a setting.
    fn look_up(&self) {
        let mut typed = [0u16; 101];
        // SAFETY: the box is live, and the buffer is as long as it is.
        let length = unsafe { GetWindowTextW(self.find, &mut typed) } as usize;
        let typed = String::from_utf16_lossy(&typed[..length]).trim().to_string();
        let before = self.query.replace(typed.clone());
        if before == typed {
            return;
        }
        // No page is chosen while searching, so any can be clicked.
        let chosen = if typed.is_empty() { self.current.get() } else { usize::MAX };
        // SAFETY: the list is live and this thread's.
        unsafe { SendMessageW(self.list, LB_SETCURSEL, Some(WPARAM(chosen)), None) };
        if before.is_empty() {
            listening::leave();
            clips::leave();
        } else if typed.is_empty() && PAGES[self.current.get()].name == LISTENING {
            listening::open();
        }
        self.scroll.set(0);
        self.show_page();
    }

    fn focus_find(&self) {
        // SAFETY: the box is live and this thread's.
        unsafe {
            let _ = SetFocus(Some(self.find));
            SendMessageW(self.find, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
    }

    /// Builds the page from the settings as they are now, keeping its place and the keyboard's.
    fn show_page(&self) {
        self.notices_off.set(notices_are_off());
        let look = self.look();
        let query = self.typed(|i| matches!(i, Item::SearchClips)).unwrap_or_default();
        // SAFETY: the page is live and this thread's, and so are the controls on it.
        let focused = unsafe {
            let focus = GetFocus();
            // While another window is in front, it's the one that gets the keyboard back.
            let away = focus.is_invalid();
            let focus = if away { self.focus.get() } else { focus };
            let on_page = IsChild(self.page, focus).as_bool();
            SendMessageW(self.page, WM_SETREDRAW, Some(WPARAM(0)), None);
            let id = on_page.then(|| (GetDlgCtrlID(focus), away));
            while let Ok(control) = GetWindow(self.page, GW_CHILD) {
                if DestroyWindow(control).is_err() {
                    break;
                }
            }
            id
        };
        let text = files::text();
        let mut builder = Builder::new(self.page, look.clone(), &text, self.town.borrow().clone(), query);
        match self.query.borrow().as_str() {
            "" => builder.page(&PAGES[self.current.get()]),
            query => builder.results(query),
        }
        let (items, shapes, tall) = (builder.items, builder.shapes, builder.y + look.px(EDGE));
        self.text.replace(text);
        self.items.replace(items);
        self.glides.borrow_mut().clear();
        self.shapes.replace(shapes);
        self.tall.set(tall);
        let to = self.scroll.replace(0);
        self.scroll_to(to);
        // SAFETY: as above.
        unsafe {
            SendMessageW(self.page, WM_SETREDRAW, Some(WPARAM(1)), None);
            let _ = RedrawWindow(Some(self.page), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN);
            if let Some((id, away)) = focused {
                let control = GetDlgItem(Some(self.page), id).unwrap_or(self.list);
                if away {
                    self.focus.set(control);
                } else {
                    let _ = SetFocus(Some(control));
                }
            }
        }
    }

    /// The settings may have been changed from the island's menu meanwhile, or in Windows.
    fn refresh(&self) {
        self.recolour();
        if *self.text.borrow() != files::text() || self.notices_off.get() != notices_are_off() {
            self.show_page();
        } else {
            clips::refresh();
        }
    }

    /// Scrolls there bit by bit.
    fn glide_by(&self, more: i32) {
        let mut inside = RECT::default();
        // SAFETY: the page is live and this thread's.
        let _ = unsafe { GetClientRect(self.page, &mut inside) };
        let to = (self.aim.get() + more).clamp(0, (self.tall.get() - inside.bottom).max(0));
        if look::moves() {
            self.aim.set(to);
            self.start();
        } else {
            self.scroll_to(to);
        }
    }

    /// Something has to move. It stops by itself.
    fn start(&self) {
        if self.ticked.get().is_none() {
            self.ticked.set(Some(Instant::now()));
            // SAFETY: the window is live and this thread's.
            unsafe { SetTimer(Some(self.window), TICK, 10, None) };
        }
    }

    fn tick(&self) {
        let now = Instant::now();
        let Some(before) = self.ticked.replace(Some(now)) else { return };
        // The same share of what's left in the same time, so it slows down at the end.
        let share = 1.0 - (-(now - before).as_secs_f64() / 0.05).exp();
        let mut moved = vec![];
        for glide in self.glides.borrow_mut().iter_mut().filter(|g| g.now != g.to) {
            for (now, to) in glide.now.iter_mut().zip(glide.to) {
                *now += (to - *now) * share;
                if (to - *now).abs() < 0.01 {
                    *now = to;
                }
            }
            moved.push(glide.control);
        }
        for control in &moved {
            // SAFETY: a control that's gone is only refused.
            let _ = unsafe { InvalidateRect(Some(*control), None, false) };
        }
        let (at, aim) = (self.scroll.get(), self.aim.get());
        if at != aim {
            let step = f64::from(aim - at) * share;
            self.scroll_to(at + if step > 0.0 { step.ceil() } else { step.floor() } as i32);
            self.aim.set(aim);
        } else if moved.is_empty() {
            self.ticked.set(None);
            // SAFETY: the window is live and this thread's.
            let _ = unsafe { KillTimer(Some(self.window), TICK) };
        }
    }

    /// How much a control looks pointed at and on, from 0 to 1, on its way to how it is now.
    fn glide(&self, control: HWND, on: bool) -> [f64; 2] {
        let to = [self.hot.get() == control, on].map(|is| f64::from(u8::from(is)));
        let mut all = self.glides.borrow_mut();
        let Some(glide) = all.iter_mut().find(|g| g.control == control) else {
            all.push(Glide { control, now: to, to });
            return to;
        };
        if glide.to != to {
            glide.to = to;
            if look::moves() { self.start() } else { glide.now = to }
        }
        glide.now
    }

    fn scroll_by(&self, more: i32) {
        self.scroll_to(self.scroll.get() + more);
    }

    fn scroll_to(&self, to: i32) {
        let mut inside = RECT::default();
        // SAFETY: the page is live and this thread's, and every pointer outlives its call.
        unsafe {
            let _ = GetClientRect(self.page, &mut inside);
            let to = to.clamp(0, (self.tall.get() - inside.bottom).max(0));
            let from = self.scroll.replace(to);
            self.aim.set(to);
            let bar = SCROLLINFO {
                cbSize: size_of::<SCROLLINFO>() as u32,
                fMask: SIF_ALL,
                nMax: self.tall.get() - 1,
                nPage: inside.bottom as u32,
                nPos: to,
                ..Default::default()
            };
            SetScrollInfo(self.page, SB_VERT, &bar, true);
            if from != to {
                ScrollWindowEx(self.page, 0, from - to, None, None, None, None, SW_SCROLLCHILDREN | SW_INVALIDATE | SW_ERASE);
            }
        }
    }

    fn scroll_bar(&self, what: SCROLLBAR_COMMAND) {
        let mut inside = RECT::default();
        let mut bar = SCROLLINFO { cbSize: size_of::<SCROLLINFO>() as u32, fMask: SIF_TRACKPOS, ..Default::default() };
        // SAFETY: as above.
        unsafe {
            let _ = GetClientRect(self.page, &mut inside);
            let _ = GetScrollInfo(self.page, SB_VERT, &mut bar);
        }
        match what {
            SB_LINEUP => self.glide_by(-self.px(40)),
            SB_LINEDOWN => self.glide_by(self.px(40)),
            SB_PAGEUP => self.glide_by(-inside.bottom),
            SB_PAGEDOWN => self.glide_by(inside.bottom),
            SB_THUMBTRACK | SB_THUMBPOSITION => self.scroll_to(bar.nTrackPos),
            _ => {}
        }
    }

    /// Brings a control that got the keyboard into view.
    fn reveal(&self, control: HWND) {
        let height = place_of(control);
        self.reveal_part(control, 0, height.bottom - height.top);
    }

    /// The same for what's from `top` to `bottom` in it.
    pub fn reveal_part(&self, control: HWND, top: i32, bottom: i32) {
        let mut inside = RECT::default();
        let place = place_of(control);
        let mut area = RECT { top: place.top + top, bottom: place.top + bottom, ..place };
        // SAFETY: as above; a RECT is two points.
        unsafe {
            let _ = GetClientRect(self.page, &mut inside);
            MapWindowPoints(None, Some(self.page), std::slice::from_raw_parts_mut((&raw mut area).cast(), 2));
        }
        let room = self.px(EDGE);
        if area.top < room {
            self.scroll_by(area.top - room);
        } else if area.bottom > inside.bottom - room {
            self.scroll_by(area.bottom - inside.bottom + room);
        }
    }

    fn save(&self, change: Change) {
        let saved = files::save(change);
        if !matches!(saved, Some((_, Ok(())))) {
            let (text, title) = (w!("This change couldn't be saved. The disk may be full, or the settings file is in use."), w!("Rusted Islet"));
            // SAFETY: the window is live, and the texts are constants.
            unsafe { MessageBoxW(Some(self.window), text, title, MB_ICONWARNING) };
        }
        self.text.replace(files::text());
        tell_settings_changed();
    }

    /// A control on the page was used.
    fn act(&self, id: usize, code: u32, control: HWND) {
        let item = id.checked_sub(FIRST).and_then(|i| self.items.borrow().get(i).cloned());
        let Some(item) = item else { return };
        let ask = |message| {
            // SAFETY: the control is live and this thread's.
            unsafe { SendMessageW(control, message, None, None).0 }
        };
        match (item, code) {
            (Item::Typed | Item::TypedTown | Item::SearchClips, EN_SETFOCUS | EN_KILLFOCUS) => {
                if code == EN_SETFOCUS {
                    self.reveal(control);
                }
                // SAFETY: the page is live and this thread's.
                let _ = unsafe { InvalidateRect(Some(self.page), None, true) };
            }
            (Item::SearchClips, EN_CHANGE) => {
                if let Some(typed) = self.typed(|i| matches!(i, Item::SearchClips)) {
                    clips::search(typed);
                }
            }
            (Item::Clips, LBN_SETFOCUS) => self.reveal(control),
            (Item::Typed | Item::TypedTown | Item::SearchClips | Item::Clips, _) => {}
            (_, BN_SETFOCUS) => self.reveal(control),
            // Windows also says so for an option that only gets the keyboard.
            (Item::Choice(..) | Item::App(..), BN_CLICKED) if ask(BM_GETCHECK) != 1 => {}
            (Item::Choice(key, is), BN_CLICKED) => self.save(set_choice(key, is)),
            (Item::App(process, rule), BN_CLICKED) => self.save(Change::Rule(process, rule)),
            (Item::Switch(key), BN_CLICKED) => self.save(set_switch(key, ask(BM_GETCHECK) == 1)),
            (Item::StartAtSignIn, BN_CLICKED) => {
                start_at_sign_in(ask(BM_GETCHECK) == 1);
                // Shows what it really is now.
                // SAFETY: as above.
                unsafe { SendMessageW(control, BM_SETCHECK, Some(WPARAM(starts_at_sign_in().into())), None) };
            }
            (Item::AddApp, BN_CLICKED) => self.add_app(),
            (Item::FindTown, BN_CLICKED) => self.find_town(),
            (Item::ForgetTown, BN_CLICKED) => {
                self.save(Change::Town(None));
                self.show_page();
            }
            (Item::Check, BN_CLICKED) => self.look_for_update(),
            (Item::Install(version), BN_CLICKED) => self.install(version),
            (Item::ClearListening, BN_CLICKED) => listening::clear(self.window),
            (Item::ClearClips, BN_CLICKED) => clips::clear(self.window),
            (Item::Open(Place::Shelf), BN_CLICKED) => {
                if let Some(folder) = files::folder().map(|f| f.join("Shelf")) {
                    // If it can't be made, Windows says it isn't there.
                    let _ = std::fs::create_dir_all(&folder);
                    open(&HSTRING::from(folder.as_path()));
                }
            }
            (Item::Page(number), BN_CLICKED) => self.go_to(number),
            (Item::Open(Place::Page(page)), BN_CLICKED) => open(&HSTRING::from(page)),
            (Item::Open(Place::Data), BN_CLICKED) => {
                if let Some(folder) = files::folder() {
                    open(&HSTRING::from(folder.as_path()));
                }
            }
            _ => {}
        }
    }

    fn number_of(&self, wanted: fn(&Item) -> bool) -> Option<usize> {
        self.items.borrow().iter().position(wanted).map(|i| i + FIRST)
    }

    fn typed(&self, wanted: fn(&Item) -> bool) -> Option<String> {
        let id = self.number_of(wanted)?;
        let mut typed = [0u16; 300];
        // SAFETY: the page is live, and the buffer is as long as it is.
        let length = unsafe { GetDlgItemTextW(self.page, id as i32, &mut typed) } as usize;
        Some(String::from_utf16_lossy(&typed[..length]))
    }

    /// Asks where a town is, on a thread that then ends.
    fn find_town(&self) {
        let Some(typed) = self.typed(|i| matches!(i, Item::TypedTown)).filter(|t| !t.trim().is_empty()) else { return };
        if matches!(*search(), Search::Looking) {
            return;
        }
        *search() = Search::Looking;
        let path = town_path(&typed);
        self.town.replace(typed);
        let window = self.window.0 as isize;
        let look = move || {
            let answer = Web::open(w!("rustedislet")).and_then(|web| web.text(TOWNS_HOST, &path));
            *search() = match answer {
                Ok((200, answer)) => read_town(&answer).map_or(Search::Failed("No town has that name."), Search::Found),
                _ => Search::Failed("Couldn't reach Open-Meteo. Try again later."),
            };
            // SAFETY: only posts a message; if the window is gone, so is the program.
            let _ = unsafe { PostMessageW(Some(HWND(window as _)), WM_SAID, WPARAM(0), LPARAM(0)) };
        };
        if thread::Builder::new().spawn(look).is_err() {
            *search() = Search::Failed("Windows couldn't start it. Try again later.");
        }
        self.show_page();
    }

    /// One of the threads has news.
    fn said(&self) {
        let mut now = search();
        let found = if matches!(*now, Search::Found(_)) { std::mem::replace(&mut *now, Search::Quiet) } else { Search::Quiet };
        drop(now);
        if let Search::Found(town) = found {
            self.town.take();
            self.save(Change::Town(Some(town)));
        }
        self.show_page();
    }

    fn add_app(&self) {
        let Some(name) = self.typed(|i| matches!(i, Item::Typed)).and_then(|t| process_name(&t)) else { return };
        let known = Values::read(&files::text()).apps().iter().any(|a| a.0.to_lowercase() == name.to_lowercase());
        if !known {
            self.save(Change::Rule(name, Rule::Default));
        }
        self.show_page();
    }

    fn look_for_update(&self) {
        self.updater(Update::Checking, || match update::check() {
            Ok(Some(version)) => Update::Ready(version),
            Ok(None) => Update::Newest,
            Err(_) => Update::Failed("Couldn't reach GitHub. Try again later."),
        });
    }

    fn install(&self, version: Version) {
        if !installed() {
            return open(&HSTRING::from("https://github.com/Prathambist/RustedIslet/releases/latest"));
        }
        self.updater(Update::Installing(version), move || match update::install(version) {
            Ok(()) => Update::Quiet,
            Err(why) => Update::Failed(why),
        });
    }

    /// Does that on a thread that then ends, as the internet can be slow. One at a time.
    fn updater(&self, meanwhile: Update, work: impl FnOnce() -> Update + Send + 'static) {
        if matches!(update_says(), Update::Checking | Update::Installing(_)) {
            return;
        }
        let window = self.window.0 as isize;
        let say = move |what: Update| {
            *UPDATE.lock().unwrap_or_else(PoisonError::into_inner) = what;
            let message = if what == Update::Quiet { WM_UPDATED } else { WM_SAID };
            // SAFETY: only posts a message; if the window is gone, so is the program.
            let _ = unsafe { PostMessageW(Some(HWND(window as _)), message, WPARAM(0), LPARAM(0)) };
        };
        say(meanwhile);
        if thread::Builder::new().spawn(move || say(work())).is_err() {
            say(Update::Failed("Windows couldn't start it. Try again later."));
        }
    }

    fn draw_page(&self, dc: HDC) {
        let look = self.look();
        let mut inside = RECT::default();
        // SAFETY: the page and its surface are live.
        unsafe {
            let _ = GetClientRect(self.page, &mut inside);
            FillRect(dc, &inside, look.back);
        }
        let (up, c) = (self.scroll.get(), &look.colours);
        let at = |area: &RECT| RECT { top: area.top - up, bottom: area.bottom - up, ..*area };
        let shapes = self.shapes.borrow();
        for card in &shapes.cards {
            look::round(dc, at(card), look.px(10), c.card, None);
            look::round(dc, at(card), look.px(10), c.line, Some(1.0));
        }
        for line in &shapes.lines {
            // SAFETY: as above.
            unsafe { FillRect(dc, &at(line), look.line) };
        }
        for area in &shapes.tracks {
            look.field(dc, at(area), c.button, false);
        }
        for (area, id) in &shapes.boxes {
            // SAFETY: a plain question.
            let typing = unsafe { GetFocus() == GetDlgItem(Some(self.page), *id as i32).unwrap_or_default() };
            look.field(dc, at(area), c.button, typing);
            if matches!(self.items.borrow().get(id - FIRST), Some(Item::SearchClips)) {
                let glass = RECT { left: area.right - look.px(GLASS), ..at(area) };
                look::write(dc, look.arrow, c.dim, "\u{E721}", glass, DT_SINGLELINE | DT_CENTER | DT_VCENTER);
            }
        }
    }

    fn erase(&self, window: HWND, dc: HDC, draw: impl FnOnce(HDC)) {
        let mut inside = RECT::default();
        // SAFETY: the window is live and this thread's.
        let _ = unsafe { GetClientRect(window, &mut inside) };
        look::buffered(dc, inside, draw);
    }

    /// What's beside the page, under its controls.
    fn draw_side(&self, dc: HDC) {
        let look = self.look();
        let (c, area, name, line) = (&look.colours, self.find_area(), self.palette_name(), DT_SINGLELINE | DT_VCENTER);
        let mut inside = RECT::default();
        // SAFETY: the window and its surface are live.
        let typing = unsafe {
            let _ = GetClientRect(self.window, &mut inside);
            FillRect(dc, &inside, look.side);
            GetFocus() == self.find
        };
        look.field(dc, area, c.button, typing);
        look::write(dc, look.arrow, c.dim, "\u{E721}", RECT { right: area.left + look.px(GLASS), ..area }, line | DT_CENTER);
        if c.contrast {
            return;
        }
        let top = inside.bottom - look.px(PALETTES);
        look::write(dc, look.small, c.dim, "Palette", RECT { top, bottom: top + look.px(18), ..name }, line);
        let hot = self.hot.get();
        // SAFETY: a plain question.
        let over = (unsafe { GetDlgCtrlID(hot) } as usize).checked_sub(PALETTE).filter(|_| !hot.is_invalid());
        let shown = over.and_then(|i| palette::all(0).get(i).map(|p| p.name)).unwrap_or(self.palette.get().name);
        let says = if shown == palette::ALBUM { "Album (follows the song)" } else { shown };
        look::write(dc, look.small, c.text, says, name, line);
    }

    /// An option, button, switch or palette's dot. Windows still handles it and tells screen readers about it;
    /// only its looks are ours.
    fn draw_control(&self, control: HWND) {
        let (mut paint, mut area) = (PAINTSTRUCT::default(), RECT::default());
        // SAFETY: the control is live and this thread's.
        unsafe {
            let hidden = SendMessageW(control, WM_QUERYUISTATE, None, None).0 as u32 & UISF_HIDEFOCUS != 0;
            let keyboard = GetFocus() == control && !hidden;
            let id = GetDlgCtrlID(control) as usize;
            let _ = GetClientRect(control, &mut area);
            let dc = BeginPaint(control, &mut paint);
            look::buffered(dc, area, |dc| match id.checked_sub(PALETTE) {
                Some(number) => self.draw_dot(dc, area, control, number, keyboard),
                None if self.items.borrow().get(id.wrapping_sub(FIRST)).is_some_and(Item::is_option) => {
                    self.draw_option(dc, area, control, keyboard);
                }
                None => self.draw_button(dc, area, control, keyboard),
            });
            let _ = EndPaint(control, &paint);
        }
    }

    /// A palette's accent, on its own background if it's a light one.
    fn draw_dot(&self, dc: HDC, area: RECT, control: HWND, number: usize, keyboard: bool) {
        let look = self.look();
        let (c, all) = (&look.colours, palette::all(self.song.get()));
        let Some(one) = all.get(number) else { return };
        // SAFETY: Windows lends the surface for this call.
        unsafe { FillRect(dc, &area, look.side) };
        let chosen = one.name == self.palette.get().name;
        let [hot, on] = self.glide(control, chosen);
        let (x, y) = ((area.left + area.right) / 2, (area.top + area.bottom) / 2);
        let circle = |size: f64, colour, edge: Option<f32>| {
            let half = (size * look.scale / 2.0).round() as i32;
            look::round(dc, RECT { left: x - half, top: y - half, right: x + half, bottom: y + half }, half, colour, edge);
        };
        if on > 0.0 || keyboard {
            let ring = if keyboard { c.accent } else { look::mix(c.side, c.text, on * 0.9) };
            circle(24.0, ring, Some(look.px(if keyboard { 2 } else { 1 }) as f32 * 1.25));
        }
        let size = 15.0 + 2.5 * hot;
        let accent = colour_of(one.accent);
        if one.light {
            circle(size, colour_of(one.back), None);
            circle(size, look::mix(colour_of(one.back), COLORREF(0), 0.2), Some(1.0));
            circle(size / 2.0, accent, None);
        } else {
            circle(size, accent, None);
        }
        if one.name == palette::ALBUM {
            look::write(dc, look.arrow, colour_of(one.card), "\u{E8D6}", area, DT_SINGLELINE | DT_CENTER | DT_VCENTER);
        }
    }

    /// One of a setting's options, on the track they share.
    fn draw_option(&self, dc: HDC, area: RECT, control: HWND, keyboard: bool) {
        let look = self.look();
        let c = &look.colours;
        let mut text = [0u16; 400];
        // SAFETY: the control is live, the buffer is as long as it is, and Windows lends the surface.
        let (length, chosen) = unsafe {
            FillRect(dc, &area, look.button);
            (GetWindowTextW(control, &mut text), SendMessageW(control, BM_GETCHECK, None, None).0 == 1)
        };
        let text = String::from_utf16_lossy(&text[..length as usize]);
        let [hot, on] = self.glide(control, chosen);
        let under = if c.contrast { c.button } else { look::mix(c.button, c.text, 0.06 * hot) };
        look::round(dc, area, look.px(7), look::mix(under, c.picked, on), None);
        if keyboard {
            look::round(dc, area, look.px(7), if c.contrast { c.text } else { c.accent }, Some(look.px(2) as f32));
        }
        let ink = look::mix(look::mix(c.dim, c.text, if c.contrast { 1.0 } else { hot }), c.on_picked, on);
        let name = text.split_once('\n').map_or(&*text, |t| t.1);
        let font = if chosen { look.strong } else { look.text };
        look::write(dc, font, ink, name, area, DT_SINGLELINE | DT_CENTER | DT_VCENTER);
    }

    /// A page's name in the list.
    fn draw_name(&self, item: &DRAWITEMSTRUCT) {
        let look = self.look();
        let c = &look.colours;
        look::buffered(item.hDC, item.rcItem, |dc| self.draw_name_on(dc, item, &look, c));
    }

    fn draw_name_on(&self, dc: HDC, item: &DRAWITEMSTRUCT, look: &Look, c: &look::Colours) {
        let mut area = item.rcItem;
        // SAFETY: Windows lends the surface for this call.
        unsafe { FillRect(dc, &area, look.side) };
        let Some(page) = PAGES.get(item.itemID as usize) else { return };
        let state = |is: ODS_FLAGS| item.itemState.0 & is.0 != 0;
        let chosen = state(ODS_SELECTED);
        area.bottom -= look.px(4);
        if chosen {
            look::round(dc, area, look.px(9), c.chosen, None);
        } else if self.hot_name.get() == Some(item.itemID as usize) && !c.contrast {
            look::round(dc, area, look.px(9), look::mix(c.side, c.text, 0.05), None);
        }
        if state(ODS_FOCUS) && !state(ODS_NOFOCUSRECT) {
            look::round(dc, area, look.px(9), if c.contrast { c.text } else { c.accent }, Some(look.px(2) as f32));
        }
        if chosen && !c.contrast {
            let (middle, half) = ((area.top + area.bottom) / 2, look.px(8));
            let mark = RECT { right: area.left + look.px(3), top: middle - half, bottom: middle + half, ..area };
            look::round(dc, mark, look.px(2), c.accent, None);
        }
        area.left += look.px(14);
        let colour = if chosen && c.contrast { c.on_accent } else if chosen { c.text } else { c.dim };
        look::write(dc, look.icons, colour, &page.icon.to_string(), area, DT_SINGLELINE | DT_VCENTER);
        area.left += look.px(28);
        look::write(dc, look.text, colour, page.name, area, DT_SINGLELINE | DT_VCENTER);
    }

    /// A switch or button.
    fn draw_button(&self, dc: HDC, area: RECT, control: HWND, keyboard: bool) {
        let look = self.look();
        let c = &look.colours;
        let mut text = [0u16; 400];
        // SAFETY: the control is live, the buffer is as long as it is, and Windows lends the surface.
        let (length, style, state, id) = unsafe {
            FillRect(dc, &area, look.card);
            let style = GetWindowLongPtrW(control, GWL_STYLE) as i32 & BS_TYPEMASK;
            (GetWindowTextW(control, &mut text), style, SendMessageW(control, BM_GETSTATE, None, None).0 as u32, GetDlgCtrlID(control) as usize)
        };
        let text = String::from_utf16_lossy(&text[..length as usize]);
        let [hot, on] = self.glide(control, state & BST_CHECKED.0 != 0);
        if style != BS_AUTOCHECKBOX {
            let main = matches!(self.items.borrow().get(id.wrapping_sub(FIRST)), Some(Item::Install(_)));
            let (fill, ink) = if main { (c.accent, c.on_accent) } else { (look::mix(c.button, c.hot, hot), c.text) };
            // Pressed, it goes a little back into its card.
            let fill = if state & BST_PUSHED != 0 { look::mix(fill, c.card, 0.4) } else { fill };
            look.field(dc, area, fill, keyboard);
            return look::write(dc, look.text, ink, &text, area, DT_SINGLELINE | DT_CENTER | DT_VCENTER);
        }
        if hot > 0.0 && !c.contrast {
            look::round(dc, area, look.px(9), look::mix(c.card, c.hot_row, hot), None);
        }
        let (name, about) = text.split_once('\n').unwrap_or((&text, ""));
        let pad = look.px(PAD) - look.px(INSET);
        let words = RECT { left: area.left + pad, top: area.top + look.px(PAD - 2), ..area };
        if about.is_empty() {
            look::write(dc, look.text, c.text, name, RECT { top: area.top, ..words }, DT_SINGLELINE | DT_VCENTER);
        } else {
            look::write(dc, look.text, c.text, name, words, DT_SINGLELINE);
            let right = words.left + about_width(&look, area.right - area.left + 2 * look.px(INSET));
            let below = RECT { top: words.top + look.px(21), right, ..words };
            look::write(dc, look.small, c.dim, about, below, DT_WORDBREAK);
        }
        let (w, h) = (look.px(40), look.px(22));
        let (right, top) = (area.right - pad, (area.top + area.bottom - h) / 2);
        let track = RECT { left: right - w, top, right, bottom: top + h };
        look::round(dc, track, h / 2, look::mix(c.off, c.on, on), None);
        let (gap, knob) = (look.px(3), h - 2 * look.px(3));
        let left = right - w + gap + (f64::from(w - 2 * gap - knob) * on).round() as i32;
        let knob = RECT { left, top: top + gap, right: left + knob, bottom: top + gap + knob };
        look::round(dc, knob, h / 2, c.knob, None);
        if keyboard {
            look::round(dc, area, look.px(9), if c.contrast { c.text } else { c.accent }, Some(look.px(2) as f32));
        }
    }
}

impl Item {
    fn is_option(&self) -> bool {
        matches!(self, Item::Choice(..) | Item::App(..))
    }
}

/// How wide the words under a switch's name may be.
fn about_width(look: &Look, row: i32) -> i32 {
    row - look.px(2 * PAD + 40 + 24)
}

/// Puts a page's controls in their places, from the top down.
struct Builder {
    page: HWND,
    look: Rc<Look>,
    values: Values,
    left: i32,
    width: i32,
    y: i32,
    items: Vec<Item>,
    shapes: Shapes,
    town: String,
    /// What's searched for in what was copied.
    query: String,
    /// The last text put on the page: in a row with one, what the row is about.
    about: HWND,
    /// Whether these are the settings found by a search.
    found: bool,
}

impl Builder {
    fn new(page: HWND, look: Rc<Look>, text: &str, town: String, query: String) -> Self {
        let mut inside = RECT::default();
        // Always leaves room for the scroll bar, so pages with and without one look the same.
        // SAFETY: the page is live.
        let bar = unsafe {
            let _ = GetWindowRect(page, &mut inside);
            GetSystemMetricsForDpi(SM_CXVSCROLL, GetDpiForWindow(page))
        };
        let left = look.px(EDGE);
        let width = inside.right - inside.left - bar - 2 * left;
        let (values, y, about) = (Values::read(text), look.px(20), HWND::default());
        Self { page, values, left, width, y, look, items: vec![], shapes: Shapes::default(), town, query, about, found: false }
    }

    fn page(&mut self, page: &'static islet_core::pages::Page) {
        let look = self.look.clone();
        self.words(ON_BACK, look.title, page.name, self.left, self.width);
        self.y += look.px(4);
        self.words(ON_BACK_DIM, look.small, page.about, self.left, self.width);
        if page.name == LISTENING {
            self.y += look.px(20);
            let owner = with(|ui| ui.window);
            self.y += listening::put(owner, self.page, STATS, look.clone(), (self.left, self.y, self.width));
        }
        if page.name == NOTICES && notices_are_off() {
            self.group("", [&NOTICES_OFF]);
        }
        for group in page.groups {
            self.group(group.name, group.rows);
        }
    }

    /// The settings with those words, from every page, to change right there.
    fn results(&mut self, query: &str) {
        let look = self.look.clone();
        let found = find(query);
        let count: usize = found.iter().map(|f| f.1.len()).sum();
        let says = match count {
            0 => format!("Nothing matches \"{query}\"."),
            1 => format!("1 setting matches \"{query}\"."),
            _ => format!("{count} settings match \"{query}\"."),
        };
        self.words(ON_BACK, look.title, "Search", self.left, self.width);
        self.y += look.px(4);
        self.words(ON_BACK_DIM, look.small, &says, self.left, self.width);
        self.found = true;
        for (page, rows) in found {
            self.group(page.name, rows);
        }
    }

    /// A card with those rows, under its name.
    fn group(&mut self, name: &str, rows: impl IntoIterator<Item = &'static Row>) {
        let look = self.look.clone();
        self.y += look.px(20);
        if !name.is_empty() {
            self.words(ON_BACK, look.heading, name, self.left, self.width);
            self.y += look.px(6);
        }
        let top = self.y;
        // Room for the card's round corners.
        self.y += look.px(4);
        for (i, row) in rows.into_iter().enumerate() {
            if i > 0 {
                self.line();
            }
            self.row(row);
        }
        self.y += look.px(4);
        self.shapes.cards.push(RECT { left: self.left, top, right: self.left + self.width, bottom: self.y });
    }

    /// Between two rows.
    fn line(&mut self) {
        let (inset, top) = (self.look.px(PAD), self.y);
        self.y += self.look.px(1);
        self.shapes.lines.push(RECT { left: self.left + inset, top, right: self.left + self.width - inset, bottom: self.y });
    }

    fn row(&mut self, row: &'static Row) {
        match &row.kind {
            Kind::Switch(key, usual) => {
                let on = self.values.on(key, *usual);
                self.switch(row, Item::Switch(key), on);
            }
            Kind::StartAtSignIn => self.switch(row, Item::StartAtSignIn, starts_at_sign_in()),
            Kind::Choice(key, choices, usual) => {
                let options: Vec<_> = choices.iter().map(|c| (c.0, Item::Choice(key, &c.1))).collect();
                self.options(row.name, row.about, options, self.values.chosen(key, choices, *usual));
            }
            Kind::Apps => {
                let apps = self.values.apps();
                if apps.is_empty() {
                    let (look, top) = (self.look.clone(), self.y + self.look.px(PAD));
                    self.y = top;
                    self.words(ON_CARD_DIM, look.small, row.about, self.left + look.px(PAD), self.width - 2 * look.px(PAD));
                    self.y += look.px(PAD);
                }
                for (i, (process, shown, rule)) in apps.into_iter().enumerate() {
                    if i > 0 {
                        self.line();
                    }
                    let about = if shown == process { String::new() } else { format!("{process}.exe") };
                    let chosen = Rule::ALL.iter().position(|r| *r == rule);
                    let options = ["Default", "Hide", "Show"].into_iter().zip(Rule::ALL.map(|r| Item::App(process.clone(), r)));
                    self.options(&shown, &about, options.collect(), chosen);
                }
            }
            Kind::AddApp => self.type_in(row.name, row.about, "", Item::Typed, Some(("Add", Item::AddApp))),
            Kind::Town => self.town_row(row.about),
            Kind::Update => self.update(),
            Kind::ClearListening => self.buttons(row.name, row.about, &[("Clear", Item::ClearListening)]),
            Kind::ClearClips => self.buttons(row.name, row.about, &[("Clear", Item::ClearClips)]),
            // The whole history is too much among other settings.
            Kind::Clips if self.found => {
                let number = PAGES.iter().position(|p| p.name == CLIPBOARD).unwrap_or(0);
                self.buttons(row.name, "What you copied, to search and copy again.", &[("Open", Item::Page(number))]);
            }
            Kind::Clips => self.clips(row.name),
            Kind::Open(button, place) => self.buttons(row.name, row.about, &[(button, Item::Open(*place))]),
        }
    }

    fn put(&mut self, control: Result<HWND>, font: HFONT, x: i32, y: i32, w: i32, h: i32) -> Option<HWND> {
        // Without memory for a control, the rest of the page still works.
        let control = control.ok()?;
        // SAFETY: the control is live and this thread's, and the font outlives it.
        unsafe {
            SendMessageW(control, WM_SETFONT, Some(WPARAM(font.0 as usize)), None);
            let _ = MoveWindow(control, x, y, w, h, false);
        }
        Some(control)
    }

    fn number(&mut self, item: Item) -> usize {
        self.items.push(item);
        self.items.len() - 1 + FIRST
    }

    /// Text at the current height, which moves down past it.
    fn words(&mut self, id: usize, font: HFONT, text: &str, x: i32, width: i32) {
        if text.is_empty() {
            return;
        }
        let (_, height) = self.look.measure(font, text, width);
        let made = child(self.page, WINDOW_EX_STYLE(0), w!("STATIC"), text, WS_CHILD | WS_VISIBLE | WS_GROUP | WINDOW_STYLE(SS_NOPREFIX), id);
        self.about = self.put(made, font, x, self.y, width, height).unwrap_or_default();
        self.y += height;
    }

    fn switch(&mut self, row: &Row, item: Item, on: bool) {
        let look = self.look.clone();
        let about = if row.about.is_empty() {
            0
        } else {
            look.measure(look.small, row.about, about_width(&look, self.width)).1 + look.px(2)
        };
        let height = (look.px(2 * PAD + 17) + about).max(look.px(ROW));
        let text = if row.about.is_empty() { row.name.to_string() } else { format!("{}\n{}", row.name, row.about) };
        let id = self.number(item);
        let style = WS_CHILD | WS_VISIBLE | WS_GROUP | WS_TABSTOP | WINDOW_STYLE((BS_AUTOCHECKBOX | BS_NOTIFY) as u32);
        let made = child(self.page, WINDOW_EX_STYLE(0), w!("BUTTON"), &text, style, id);
        if let Some(control) = self.put(made, look.text, self.left + look.px(INSET), self.y, self.width - 2 * look.px(INSET), height) {
            // SAFETY: the control is live and this thread's.
            unsafe {
                SendMessageW(control, BM_SETCHECK, Some(WPARAM(on.into())), None);
                let _ = SetWindowSubclass(control, Some(on_control), 0, 0);
            }
        }
        self.y += height;
    }

    /// A row's name and what it's about, with that much room left at its right. Returns the row's middle.
    fn left_words(&mut self, name: &str, about: &str, right: i32) -> i32 {
        let look = self.look.clone();
        let (top, x) = (self.y, self.left + look.px(PAD));
        let width = self.width - look.px(2 * PAD + 16) - right;
        self.y += look.px(PAD);
        // The name comes right before the control, so screen readers take it as the control's.
        let after = self.y + look.measure(look.text, name, width).1 + look.px(2);
        if !about.is_empty() {
            let name_at = std::mem::replace(&mut self.y, after);
            self.words(ON_CARD_DIM, look.small, about, x, width);
            let (end, about) = (std::mem::replace(&mut self.y, name_at), self.about);
            self.words(ON_CARD, look.text, name, x, width);
            (self.y, self.about) = (end, about);
        } else {
            self.words(ON_CARD, look.text, name, x, width);
        }
        self.y = (self.y + look.px(PAD)).max(top + look.px(ROW));
        (top + self.y) / 2
    }

    /// Options side by side, of which one is chosen: at the row's right, or below its words if they're wide.
    /// They're Windows' radio buttons.
    fn options(&mut self, name: &str, about: &str, options: Vec<(&str, Item)>, chosen: Option<usize>) {
        let look = self.look.clone();
        let (gap, h) = (look.px(2), look.px(CONTROL));
        // As wide as when it's chosen, so nothing moves then.
        let widths: Vec<_> = options.iter().map(|o| look.measure(look.strong, o.0, i32::MAX / 2).0 + look.px(28)).collect();
        let all = widths.iter().sum::<i32>() + 2 * gap;
        let (mut x, top) = if 2 * all <= self.width {
            (self.left + self.width - look.px(PAD) - all, self.left_words(name, about, all) - h / 2)
        } else {
            self.left_words(name, about, 0);
            let top = self.y - look.px(PAD - 8);
            self.y = top + h + look.px(PAD);
            (self.left + look.px(PAD), top)
        };
        self.shapes.tracks.push(RECT { left: x, top, right: x + all, bottom: top + h });
        x += gap;
        for (i, ((option, item), width)) in options.into_iter().zip(widths).enumerate() {
            let id = self.number(item);
            // Tab goes to the chosen one, and the arrow keys to the others.
            let first = if i == 0 { WS_GROUP } else { WINDOW_STYLE(0) };
            let tab = if i == chosen.unwrap_or(0) { WS_TABSTOP } else { WINDOW_STYLE(0) };
            let style = WS_CHILD | WS_VISIBLE | first | tab | WINDOW_STYLE((BS_AUTORADIOBUTTON | BS_NOTIFY) as u32);
            // Screen readers say the setting's name too.
            let made = child(self.page, WINDOW_EX_STYLE(0), w!("BUTTON"), &format!("{name}\n{option}"), style, id);
            if let Some(control) = self.put(made, look.text, x, top + gap, width, h - 2 * gap) {
                // SAFETY: the control is live and this thread's.
                unsafe {
                    SendMessageW(control, BM_SETCHECK, Some(WPARAM((chosen == Some(i)).into())), None);
                    let _ = SetWindowSubclass(control, Some(on_control), 0, 0);
                }
            }
            x += width;
        }
    }

    fn buttons(&mut self, name: &str, about: &str, buttons: &[(&str, Item)]) {
        let look = self.look.clone();
        let (gap, h) = (look.px(8), look.px(CONTROL));
        let widths: Vec<_> = buttons.iter().map(|b| look.measure(look.text, b.0, i32::MAX / 2).0 + look.px(28)).collect();
        let all = widths.iter().sum::<i32>() + gap * (widths.len() as i32 - 1);
        let middle = self.left_words(name, about, all);
        let mut x = self.left + self.width - look.px(PAD) - all;
        for ((text, item), width) in buttons.iter().zip(widths) {
            let id = self.number(item.clone());
            self.button(text, id, x, middle - h / 2, width, h);
            x += width + gap;
        }
    }

    fn button(&mut self, text: &str, id: usize, x: i32, y: i32, w: i32, h: i32) {
        let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE((BS_PUSHBUTTON | BS_NOTIFY) as u32);
        let made = child(self.page, WINDOW_EX_STYLE(0), w!("BUTTON"), text, style, id);
        if let Some(control) = self.put(made, self.look.text, x, y, w, h) {
            // SAFETY: the control is live and this thread's.
            let _ = unsafe { SetWindowSubclass(control, Some(on_control), 0, 0) };
        }
    }

    fn town_row(&mut self, about: &str) {
        if let Some(town) = self.values.town() {
            let name = if town.name.is_empty() { format!("{:.2}, {:.2}", town.latitude, town.longitude) } else { town.name };
            return self.buttons(&name, about, &[("Remove", Item::ForgetTown)]);
        }
        let about = match &*search() {
            Search::Looking => "Looking\u{2026}",
            Search::Failed(why) => why,
            _ => about,
        };
        let typed = self.town.clone();
        self.type_in("Town", about, &typed, Item::TypedTown, Some(("Find", Item::FindTown)));
    }

    /// A box to type in, and perhaps a button beside it.
    fn type_in(&mut self, name: &str, about: &str, typed: &str, item: Item, button: Option<(&str, Item)>) {
        let look = self.look.clone();
        let (box_width, add, gap, h) = (look.px(COMBO), look.px(64), look.px(8), look.px(CONTROL));
        let beside = if button.is_some() { gap + add } else { 0 };
        let middle = self.left_words(name, about, box_width + beside);
        let x = self.left + self.width - look.px(PAD) - beside - box_width;
        let id = self.number(item);
        self.shapes.boxes.push((RECT { left: x, top: middle - h / 2, right: x + box_width, bottom: middle - h / 2 + h }, id));
        let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32);
        let made = child(self.page, WINDOW_EX_STYLE(0), w!("EDIT"), typed, style, id);
        let (line, inset) = (look.measure(look.text, "Ag", 1000).1, look.px(10));
        // Without a button it's for searching.
        let end = if button.is_some() { inset } else { look.px(GLASS) };
        if let Some(control) = self.put(made, look.text, x + inset, middle - line / 2, box_width - inset - end, line) {
            // SAFETY: the control is live and this thread's.
            unsafe { SendMessageW(control, EM_LIMITTEXT, Some(WPARAM(260)), None) };
        }
        if let Some((button, act)) = button {
            let id = self.number(act);
            self.button(button, id, x + box_width + gap, middle - h / 2, add, h);
        }
    }

    /// What was copied, with a box to search it.
    fn clips(&mut self, name: &str) {
        let look = self.look.clone();
        let query = std::mem::take(&mut self.query);
        // The about is replaced with how many there are.
        self.type_in(name, " ", &query, Item::SearchClips, None);
        let count = self.about;
        self.line();
        self.y += look.px(4);
        let id = self.number(Item::Clips);
        let style = (LBS_NOTIFY | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOINTEGRALHEIGHT) as u32;
        let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(style);
        let made = child(self.page, WINDOW_EX_STYLE(0), w!("LISTBOX"), name, style, id);
        let (x, height) = (self.left + look.px(4), clips::height(&look));
        if let Some(list) = self.put(made, look.text, x, self.y, self.width - look.px(8), height) {
            clips::fill(list, count, look, query);
        }
        self.y += height;
    }

    fn update(&mut self) {
        let says = update_says();
        let about = match says {
            Update::Quiet => "Updates are signed, and checked before they're installed.".to_string(),
            Update::Checking => "Looking\u{2026}".to_string(),
            Update::Newest => "You have the newest version.".to_string(),
            Update::Ready(version) if installed() => format!("Version {version} is available."),
            Update::Ready(version) => {
                format!("Version {version} is available. The installer didn't put this copy here, so Install opens the download page.")
            }
            Update::Installing(version) => format!("Installing version {version}\u{2026}"),
            Update::Failed(why) => why.to_string(),
        };
        let mut buttons = vec![("Check now", Item::Check)];
        if let Update::Ready(version) = says {
            buttons.push(("Install", Item::Install(version)));
        }
        self.buttons(&format!("Rusted Islet {}", update::current()), &about, &buttons);
    }
}

/// Opens a folder or page. If it isn't there, Windows says so.
fn open(what: &HSTRING) {
    // SAFETY: the strings outlive the call.
    unsafe { ShellExecuteW(None, w!("open"), what, None, None, SW_SHOWNORMAL) };
}

unsafe extern "system" fn on_window(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: Windows calls this with a live window on the thread that made it, and with pointers that
    // are live for the call.
    unsafe {
        match message {
            WM_COMMAND if w.0 & 0xFFFF == LIST && (w.0 >> 16) as u32 == LBN_SELCHANGE => {
                let chosen = SendMessageW(HWND(l.0 as _), LB_GETCURSEL, None, None).0;
                with(|ui| ui.open_page(chosen as usize));
            }
            WM_COMMAND if w.0 & 0xFFFF == FIND => match (w.0 >> 16) as u32 {
                EN_CHANGE => {
                    with(Ui::look_up);
                    // Its hint comes and goes.
                    let _ = InvalidateRect(Some(HWND(l.0 as _)), None, true);
                }
                EN_SETFOCUS | EN_KILLFOCUS => with(|ui| _ = InvalidateRect(Some(window), Some(&ui.find_area()), true)),
                _ => {}
            },
            WM_COMMAND if (w.0 & 0xFFFF).checked_sub(PALETTE).is_some_and(|i| i < palette::all(0).len()) => {
                if (w.0 >> 16) as u32 == BN_CLICKED {
                    with(|ui| ui.choose_palette((w.0 & 0xFFFF) - PALETTE));
                }
            }
            WM_TIMER if w.0 == TICK => with(Ui::tick),
            WM_TIMER if w.0 == FOLLOW => with(Ui::follow_song),
            // Escape ends a search first.
            WM_COMMAND if w.0 & 0xFFFF == IDCANCEL.0 as usize && with(|ui| !ui.query.borrow().is_empty()) => with(|ui| {
                ui.focus_find();
                let _ = SetWindowTextW(ui.find, w!(""));
            }),
            // Escape, which the keyboard's handling turns into this.
            WM_COMMAND if w.0 & 0xFFFF == IDCANCEL.0 as usize => _ = DestroyWindow(window),
            // Enter, in the box for an app's name.
            WM_COMMAND if w.0 & 0xFFFF == IDOK.0 as usize => with(|ui| {
                let typing = |wanted| ui.number_of(wanted).is_some_and(|id| GetDlgCtrlID(GetFocus()) == id as i32);
                if typing(|i| matches!(i, Item::Typed)) {
                    ui.add_app();
                } else if typing(|i| matches!(i, Item::TypedTown)) {
                    ui.find_town();
                } else if typing(|i| matches!(i, Item::SearchClips)) || typing(|i| matches!(i, Item::Clips)) {
                    clips::copy_chosen();
                }
            }),
            WM_DRAWITEM => with(|ui| ui.draw_name(&*(l.0 as *const DRAWITEMSTRUCT))),
            WM_ERASEBKGND => {
                with(|ui| ui.erase(window, HDC(w.0 as _), |dc| ui.draw_side(dc)));
                return LRESULT(1);
            }
            WM_CTLCOLORLISTBOX => return LRESULT(with(|ui| ui.look().side.0 as isize)),
            WM_CTLCOLOREDIT => return with(|ui| {
                let look = ui.look();
                SetTextColor(HDC(w.0 as _), look.colours.text);
                SetBkColor(HDC(w.0 as _), look.colours.button);
                LRESULT(look.button.0 as isize)
            }),
            WM_ACTIVATE => with(|ui| {
                if w.0 & 0xFFFF == WA_INACTIVE as usize {
                    ui.focus.set(GetFocus());
                } else {
                    ui.refresh();
                    let before = Some(ui.focus.get()).filter(|f| IsWindow(Some(*f)).as_bool());
                    let _ = SetFocus(Some(before.unwrap_or(ui.list)));
                }
            }),
            WM_DPICHANGED => with(|ui| ui.relook(Some(*(l.0 as *const RECT)))),
            WM_SYSCOLORCHANGE => with(|ui| ui.relook(Some(place_of(window)))),
            WM_SAID => with(Ui::said),
            WM_PAGE => with(|ui| ui.go_to(w.0)),
            listening::WM_READ => listening::news(),
            listening::WM_TALLER => with(Ui::show_page),
            WM_UPDATED => {
                let _ = DestroyWindow(window);
                // The new version's own window.
                if let Some(program) = beside(SETTINGS) {
                    let _ = std::process::Command::new(program).spawn();
                }
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(window, message, w, l),
        }
    }
    LRESULT(0)
}

/// Brings part of a control on the page into view.
pub fn show_part(control: HWND, top: i32, bottom: i32) {
    with(|ui| ui.reveal_part(control, top, bottom));
}

fn place_of(window: HWND) -> RECT {
    let mut place = RECT::default();
    // SAFETY: the window is live.
    let _ = unsafe { GetWindowRect(window, &mut place) };
    place
}

/// Which page's name is under the pointer.
unsafe extern "system" fn on_names(list: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    // SAFETY: as above.
    unsafe {
        if message == WM_MOUSEMOVE || message == WM_MOUSELEAVE {
            // The answer's high half says that the point is below the last one.
            let over = || Some(SendMessageW(list, LB_ITEMFROMPOINT, None, Some(l)).0 as usize).filter(|row| row >> 16 == 0);
            let hot = if message == WM_MOUSEMOVE { over() } else { None };
            let before = with(|ui| ui.hot_name.replace(hot));
            if before != hot {
                track(list);
                for row in [before, hot].into_iter().flatten() {
                    let mut area = RECT::default();
                    SendMessageW(list, LB_GETITEMRECT, Some(WPARAM(row)), Some(LPARAM(&raw mut area as isize)));
                    let _ = InvalidateRect(Some(list), Some(&area), false);
                }
            }
        }
        DefSubclassProc(list, message, w, l)
    }
}

/// The box to find a setting. Windows' own hint for an empty one is too faint on dark colours.
unsafe extern "system" fn on_find(find: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    // SAFETY: as above.
    unsafe {
        let answer = DefSubclassProc(find, message, w, l);
        if message == WM_PAINT && GetWindowTextLengthW(find) == 0 {
            let mut area = RECT::default();
            // Where its letters go.
            SendMessageW(find, EM_GETRECT, None, Some(LPARAM(&raw mut area as isize)));
            let dc = GetDC(Some(find));
            with(|ui| {
                let look = ui.look();
                look::write(dc, look.text, look.colours.dim, "Find a setting", area, DT_SINGLELINE);
            });
            ReleaseDC(Some(find), dc);
        }
        answer
    }
}

/// Has Windows say when the pointer leaves.
fn track(control: HWND) {
    let size = size_of::<TRACKMOUSEEVENT>() as u32;
    // SAFETY: the control is live and this thread's.
    let _ = unsafe { TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size, dwFlags: TME_LEAVE, hwndTrack: control, dwHoverTime: 0 }) };
}

/// An option, switch or button. Windows paints some changes right away in its own way, so those are painted over.
unsafe extern "system" fn on_control(control: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    // SAFETY: as above.
    unsafe {
        let point = |hot: HWND| {
            let moved = with(|ui| ui.hot.replace(hot) != hot);
            if moved && GetDlgCtrlID(control) as usize >= PALETTE {
                with(|ui| _ = InvalidateRect(Some(ui.window), Some(&ui.palette_name()), true));
            }
            moved
        };
        match message {
            WM_PAINT => {
                with(|ui| ui.draw_control(control));
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_MOUSEMOVE if point(control) => track(control),
            WM_MOUSEMOVE => return DefSubclassProc(control, message, w, l),
            WM_MOUSELEAVE => _ = point(HWND::default()),
            _ => {}
        }
        let answer = DefSubclassProc(control, message, w, l);
        let shows = [
            WM_MOUSEMOVE, WM_MOUSELEAVE, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_SETFOCUS, WM_KILLFOCUS, WM_KEYDOWN, WM_KEYUP, WM_CHAR,
            WM_UPDATEUISTATE, BM_SETCHECK, BM_SETSTATE,
        ];
        if shows.contains(&message) {
            let _ = InvalidateRect(Some(control), None, false);
        }
        answer
    }
}

unsafe extern "system" fn on_page(page: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: as above.
    unsafe {
        match message {
            WM_DRAWITEM => clips::draw(&*(l.0 as *const DRAWITEMSTRUCT)),
            WM_COMMAND => with(|ui| ui.act(w.0 & 0xFFFF, (w.0 >> 16) as u32, HWND(l.0 as _))),
            WM_CTLCOLORSTATIC => {
                let id = GetDlgCtrlID(HWND(l.0 as _)) as usize;
                let dc = HDC(w.0 as _);
                return with(|ui| {
                    let look = ui.look();
                    let c = &look.colours;
                    let (ink, back, brush) = match id {
                        ON_BACK => (c.text, c.back, look.back),
                        ON_BACK_DIM => (c.dim, c.back, look.back),
                        ON_CARD_DIM => (c.dim, c.card, look.card),
                        _ => (c.text, c.card, look.card),
                    };
                    SetTextColor(dc, ink);
                    SetBkColor(dc, back);
                    LRESULT(brush.0 as isize)
                });
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                let dc = HDC(w.0 as _);
                return with(|ui| {
                    let look = ui.look();
                    SetTextColor(dc, look.colours.text);
                    SetBkColor(dc, look.colours.button);
                    // The list is part of its card.
                    LRESULT(if message == WM_CTLCOLORLISTBOX { look.card } else { look.button }.0 as isize)
                });
            }
            WM_VSCROLL => with(|ui| ui.scroll_bar(SCROLLBAR_COMMAND((w.0 & 0xFFFF) as i32))),
            WM_ERASEBKGND => {
                with(|ui| ui.erase(page, HDC(w.0 as _), |dc| ui.draw_page(dc)));
                return LRESULT(1);
            }
            _ => return DefWindowProcW(page, message, w, l),
        }
    }
    LRESULT(0)
}
