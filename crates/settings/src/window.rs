//! The Settings window. Its controls are Windows' own, so the keyboard and screen readers work with
//! them; switches and buttons only look different. Changes are saved as they're made.

use crate::look::{self, Look};
use crate::update;
use islet_core::files;
use islet_core::pages::{Is, Kind, PAGES, Place, Row, Values, process_name, set_choice, set_switch};
use islet_core::release::Version;
use islet_core::settings::{Change, Rule};
use islet_shared::icon::icon;
use islet_shared::{SETTINGS, beside, installed, start_at_sign_in, starts_at_sign_in, tell_settings_changed};
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};
use std::thread;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::ApplicationInstallationAndServicing::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

const CLASS: PCWSTR = w!("RustedIsletSettings");
const PAGE: PCWSTR = w!("RustedIsletSettingsPage");
/// The updater has something new to say, or finished.
const WM_SAID: u32 = WM_APP;
const WM_UPDATED: u32 = WM_APP + 1;

/// Two flags the library lacks: the source is named by its number, and an "&" is only an "&".
const ACTCTX_FLAG_RESOURCE_NAME_VALID: u32 = 8;
const SS_NOPREFIX: u32 = 0x80;

/// Sizes before scaling.
const SIZE: (i32, i32) = (780, 640);
const SIDE: i32 = 190;
const EDGE: i32 = 24;
/// Inside a row, between its text and its card.
const PAD: i32 = 14;
const COMBO: i32 = 170;

/// What a control on the page does. Its number is its place in `Ui::items`, from `FIRST`.
#[derive(Clone)]
enum Item {
    Switch(&'static str),
    Choice(&'static str, &'static [(&'static str, Is)]),
    App(String),
    /// The box to type in, and the button beside it.
    Typed,
    AddApp,
    StartAtSignIn,
    Check,
    Install(Version),
    Open(Place),
}

const FIRST: usize = 100;
/// Numbers of texts, which say how they look.
const ON_BACK: usize = 10;
const ON_BACK_DIM: usize = 11;
const ON_CARD: usize = 12;
const ON_CARD_DIM: usize = 13;
const LIST: usize = 1000;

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

/// Nothing here stays borrowed during a call to Windows, as it may call right back.
struct Ui {
    window: HWND,
    list: HWND,
    page: HWND,
    look: RefCell<Rc<Look>>,
    items: RefCell<Vec<Item>>,
    cards: RefCell<Vec<RECT>>,
    /// The settings as last shown.
    text: RefCell<String>,
    current: Cell<usize>,
    scroll: Cell<i32>,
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

pub fn run() -> Result<()> {
    // SAFETY: plain calls on this thread; names are constants, and the classes outlive their registration.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        if let Ok(open) = FindWindowW(CLASS, None) {
            let _ = ShowWindow(open, SW_RESTORE);
            let _ = SetForegroundWindow(open);
            return Ok(());
        }
        use_new_controls();
        look::start();
        let instance = GetModuleHandleW(None)?.into();
        for (name, act) in [(CLASS, on_window as WindowProcedure), (PAGE, on_page)] {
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
        let ui = Ui {
            window,
            list,
            page,
            look: RefCell::new(Rc::new(Look::new(window))),
            items: RefCell::default(),
            cards: RefCell::default(),
            text: RefCell::default(),
            current: Cell::new(0),
            scroll: Cell::new(0),
            tall: Cell::new(0),
            focus: Cell::new(list),
        };
        UI.with(|cell| _ = cell.set(ui));
        with(|ui| ui.relook(None));
        let _ = ShowWindow(window, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(window);

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            // The wheel scrolls the page, and doesn't change a choice that happens to have the keyboard.
            if message.message == WM_MOUSEWHEEL && !with(|ui| ui.choosing()) {
                with(|ui| ui.scroll_by(-i32::from((message.wParam.0 >> 16) as i16) * ui.px(100) / 120));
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
        let new = Rc::new(Look::new(self.window));
        let before = self.look.replace(new.clone());
        let (style, dark) = (WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX, BOOL::from(!new.colours.contrast));
        let mut area = RECT { right: new.px(SIZE.0), bottom: new.px(SIZE.1), ..Default::default() };
        // SAFETY: the windows are live and this thread's, and every pointer outlives its call.
        unsafe {
            let _ = DwmSetWindowAttribute(self.window, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), 4);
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
            let (side, top) = (new.px(SIDE), new.px(16));
            let _ = MoveWindow(self.list, new.px(8), top, side - new.px(16), inside.bottom - top, false);
            let _ = MoveWindow(self.page, side, 0, inside.right - side, inside.bottom, false);
            SendMessageW(self.list, LB_SETITEMHEIGHT, Some(WPARAM(0)), Some(LPARAM(new.px(36) as isize)));
            let theme = if new.colours.contrast { w!("Explorer") } else { w!("DarkMode_Explorer") };
            let _ = SetWindowTheme(self.page, theme, None);
        }
        self.show_page();
        drop(before);
        // SAFETY: as above.
        let _ = unsafe { RedrawWindow(Some(self.window), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN) };
    }

    fn open_page(&self, number: usize) {
        if number < PAGES.len() && self.current.replace(number) != number {
            self.scroll.set(0);
            self.show_page();
        }
    }

    /// Builds the page from the settings as they are now, keeping its place and the keyboard's.
    fn show_page(&self) {
        let look = self.look();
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
        let mut builder = Builder::new(self.page, look.clone(), &text);
        builder.page(&PAGES[self.current.get()]);
        let (items, cards, tall) = (builder.items, builder.cards, builder.y + look.px(EDGE));
        self.text.replace(text);
        self.items.replace(items);
        self.cards.replace(cards);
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

    /// The settings may have been changed from the island's menu meanwhile.
    fn refresh(&self) {
        if *self.text.borrow() != files::text() {
            self.show_page();
        }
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
            SB_LINEUP => self.scroll_by(-self.px(40)),
            SB_LINEDOWN => self.scroll_by(self.px(40)),
            SB_PAGEUP => self.scroll_by(-inside.bottom),
            SB_PAGEDOWN => self.scroll_by(inside.bottom),
            SB_THUMBTRACK | SB_THUMBPOSITION => self.scroll_to(bar.nTrackPos),
            _ => {}
        }
    }

    /// Brings a control that got the keyboard into view.
    fn reveal(&self, control: HWND) {
        let (mut inside, mut area) = (RECT::default(), RECT::default());
        // SAFETY: as above; a RECT is two points.
        unsafe {
            let _ = GetClientRect(self.page, &mut inside);
            let _ = GetWindowRect(control, &mut area);
            MapWindowPoints(None, Some(self.page), std::slice::from_raw_parts_mut((&raw mut area).cast(), 2));
        }
        let room = self.px(EDGE);
        if area.top < room {
            self.scroll_by(area.top - room);
        } else if area.bottom > inside.bottom - room {
            self.scroll_by(area.bottom - inside.bottom + room);
        }
    }

    /// Whether a list of choices is open.
    fn choosing(&self) -> bool {
        // SAFETY: asks whatever has the keyboard; others than choices answer 0.
        unsafe {
            let focus = GetFocus();
            GetParent(focus).is_ok_and(|p| p == self.page) && SendMessageW(focus, CB_GETDROPPEDSTATE, None, None).0 != 0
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
        let is_choice = matches!(item, Item::Choice(..) | Item::App(_));
        match (item, code) {
            (Item::Typed, EN_SETFOCUS) => self.reveal(control),
            (Item::Typed, _) => {}
            (_, CBN_SETFOCUS) if is_choice => self.reveal(control),
            (Item::Choice(key, choices), CBN_SELCHANGE) => {
                if let Some(choice) = choices.get(ask(CB_GETCURSEL) as usize) {
                    self.save(set_choice(key, &choice.1));
                }
            }
            (Item::App(process), CBN_SELCHANGE) => {
                if let Some(&rule) = Rule::ALL.get(ask(CB_GETCURSEL) as usize) {
                    self.save(Change::Rule(process, rule));
                }
            }
            (_, BN_SETFOCUS) if !is_choice => self.reveal(control),
            (Item::Switch(key), BN_CLICKED) => self.save(set_switch(key, ask(BM_GETCHECK) == 1)),
            (Item::StartAtSignIn, BN_CLICKED) => {
                start_at_sign_in(ask(BM_GETCHECK) == 1);
                // Shows what it really is now.
                // SAFETY: as above.
                unsafe { SendMessageW(control, BM_SETCHECK, Some(WPARAM(starts_at_sign_in().into())), None) };
            }
            (Item::AddApp, BN_CLICKED) => self.add_app(),
            (Item::Check, BN_CLICKED) => self.look_for_update(),
            (Item::Install(version), BN_CLICKED) => self.install(version),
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

    fn add_app(&self) {
        let Some(id) = self.number_of(|i| matches!(i, Item::Typed)) else { return };
        let mut typed = [0u16; 300];
        // SAFETY: the page is live, and the buffer is as long as it is.
        let length = unsafe { GetDlgItemTextW(self.page, id as i32, &mut typed) } as usize;
        let Some(name) = process_name(&String::from_utf16_lossy(&typed[..length])) else { return };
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
        for card in self.cards.borrow().iter() {
            let up = self.scroll.get();
            let card = RECT { top: card.top - up, bottom: card.bottom - up, ..*card };
            look::round(dc, card, look.px(10), look.colours.card, None);
            if look.colours.contrast {
                look::round(dc, card, look.px(10), look.colours.text, Some(1.0));
            }
        }
    }

    /// A page's name in the list.
    fn draw_name(&self, item: &DRAWITEMSTRUCT) {
        let look = self.look();
        let c = &look.colours;
        let (dc, mut area) = (item.hDC, item.rcItem);
        // SAFETY: Windows lends the surface for this call.
        unsafe { FillRect(dc, &area, look.side) };
        let Some(page) = PAGES.get(item.itemID as usize) else { return };
        let state = |is: ODS_FLAGS| item.itemState.0 & is.0 != 0;
        let chosen = state(ODS_SELECTED);
        area.bottom -= look.px(4);
        if chosen {
            look::round(dc, area, look.px(7), if c.contrast { c.accent } else { c.button }, None);
        }
        if state(ODS_FOCUS) && !state(ODS_NOFOCUSRECT) {
            look::round(dc, area, look.px(7), c.text, Some(look.px(2) as f32));
        }
        area.left += look.px(12);
        let colour = if chosen && c.contrast { c.on_accent } else if chosen { c.text } else { c.dim };
        look::write(dc, look.text, colour, page.name, area, DT_SINGLELINE | DT_VCENTER);
    }

    /// A switch or button. Windows still handles it and tells screen readers about it.
    fn draw_button(&self, draw: &NMCUSTOMDRAW) {
        let look = self.look();
        let c = &look.colours;
        let (dc, area, control) = (draw.hdc, draw.rc, draw.hdr.hwndFrom);
        let mut text = [0u16; 400];
        // SAFETY: the control is live, and the buffer is as long as it is.
        let (length, style, on) = unsafe {
            let style = GetWindowLongPtrW(control, GWL_STYLE) as i32;
            (GetWindowTextW(control, &mut text), style & BS_TYPEMASK, SendMessageW(control, BM_GETCHECK, None, None).0 == 1)
        };
        let text = String::from_utf16_lossy(&text[..length as usize]);
        // SAFETY: Windows lends the surface for this call.
        unsafe { FillRect(dc, &area, look.card) };
        let keyboard = draw.uItemState.contains(CDIS_FOCUS) && draw.uItemState.contains(CDIS_SHOWKEYBOARDCUES);
        if style != BS_AUTOCHECKBOX {
            let id = draw.hdr.idFrom.wrapping_sub(FIRST);
            let main = matches!(self.items.borrow().get(id), Some(Item::Install(_)));
            let (fill, ink) = if main { (c.accent, c.on_accent) } else { (c.button, c.text) };
            look::round(dc, area, look.px(7), fill, None);
            if keyboard || c.contrast {
                look::round(dc, area, look.px(7), c.text, Some(look.px(if keyboard { 2 } else { 1 }) as f32));
            }
            return look::write(dc, look.text, ink, &text, area, DT_SINGLELINE | DT_CENTER | DT_VCENTER);
        }
        let (name, about) = text.split_once('\n').unwrap_or((&text, ""));
        let words = RECT { left: area.left + look.px(PAD), top: area.top + look.px(PAD - 2), ..area };
        if about.is_empty() {
            look::write(dc, look.text, c.text, name, RECT { top: area.top, ..words }, DT_SINGLELINE | DT_VCENTER);
        } else {
            look::write(dc, look.text, c.text, name, words, DT_SINGLELINE);
            let right = words.left + about_width(&look, area.right - area.left);
            let below = RECT { top: words.top + look.px(21), right, ..words };
            look::write(dc, look.small, c.dim, about, below, DT_WORDBREAK);
        }
        let (w, h) = (look.px(40), look.px(22));
        let (right, top) = (area.right - look.px(PAD), (area.top + area.bottom - h) / 2);
        let track = RECT { left: right - w, top, right, bottom: top + h };
        look::round(dc, track, h / 2, if on { c.accent } else { c.off }, None);
        let (gap, knob) = (look.px(3), h - 2 * look.px(3));
        let left = if on { right - gap - knob } else { right - w + gap };
        let knob = RECT { left, top: top + gap, right: left + knob, bottom: top + gap + knob };
        look::round(dc, knob, h / 2, c.on_accent, None);
        if keyboard {
            look::round(dc, area, look.px(10), c.text, Some(look.px(2) as f32));
        }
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
    cards: Vec<RECT>,
}

impl Builder {
    fn new(page: HWND, look: Rc<Look>, text: &str) -> Self {
        let mut inside = RECT::default();
        // Always leaves room for the scroll bar, so pages with and without one look the same.
        // SAFETY: the page is live.
        let bar = unsafe {
            let _ = GetWindowRect(page, &mut inside);
            GetSystemMetricsForDpi(SM_CXVSCROLL, GetDpiForWindow(page))
        };
        let left = look.px(EDGE);
        let width = inside.right - inside.left - bar - 2 * left;
        Self { page, values: Values::read(text), left, width, y: look.px(20), look, items: vec![], cards: vec![] }
    }

    fn page(&mut self, page: &'static islet_core::pages::Page) {
        let look = self.look.clone();
        self.words(ON_BACK, look.title, page.name, self.left, self.width);
        self.y += look.px(4);
        self.words(ON_BACK_DIM, look.small, page.about, self.left, self.width);
        for group in page.groups {
            self.y += look.px(20);
            if !group.name.is_empty() {
                self.words(ON_BACK, look.heading, group.name, self.left, self.width);
                self.y += look.px(6);
            }
            let top = self.y;
            // Room for the card's round corners.
            self.y += look.px(4);
            for row in group.rows {
                self.row(row);
            }
            self.y += look.px(4);
            self.cards.push(RECT { left: self.left, top, right: self.left + self.width, bottom: self.y });
        }
    }

    fn row(&mut self, row: &'static Row) {
        match &row.kind {
            Kind::Switch(key, usual) => {
                let on = self.values.on(key, *usual);
                self.switch(row, Item::Switch(key), on);
            }
            Kind::StartAtSignIn => self.switch(row, Item::StartAtSignIn, starts_at_sign_in()),
            Kind::Choice(key, choices) => {
                let names: Vec<_> = choices.iter().map(|c| c.0).collect();
                self.choice(row.name, row.about, Item::Choice(key, choices), &names, self.values.chosen(key, choices));
            }
            Kind::Apps => {
                let apps = self.values.apps();
                if apps.is_empty() {
                    let (look, top) = (self.look.clone(), self.y + self.look.px(PAD));
                    self.y = top;
                    self.words(ON_CARD_DIM, look.small, row.about, self.left + look.px(PAD), self.width - 2 * look.px(PAD));
                    self.y += look.px(PAD);
                }
                for (process, shown, rule) in apps {
                    let about = if shown == process { String::new() } else { format!("{process}.exe") };
                    let chosen = Rule::ALL.iter().position(|r| *r == rule);
                    self.choice(&shown, &about, Item::App(process), &["Default", "Hide the island", "Show the island"], chosen);
                }
            }
            Kind::AddApp => self.add_app(row),
            Kind::Update => self.update(),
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
        let made = child(self.page, WINDOW_EX_STYLE(0), w!("STATIC"), text, WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_NOPREFIX), id);
        self.put(made, font, x, self.y, width, height);
        self.y += height;
    }

    fn switch(&mut self, row: &Row, item: Item, on: bool) {
        let look = self.look.clone();
        let about = if row.about.is_empty() {
            0
        } else {
            look.measure(look.small, row.about, about_width(&look, self.width)).1 + look.px(2)
        };
        let height = look.px(2 * PAD + 17) + about;
        let text = if row.about.is_empty() { row.name.to_string() } else { format!("{}\n{}", row.name, row.about) };
        let id = self.number(item);
        let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE((BS_AUTOCHECKBOX | BS_NOTIFY) as u32);
        let made = child(self.page, WINDOW_EX_STYLE(0), w!("BUTTON"), &text, style, id);
        if let Some(control) = self.put(made, look.text, self.left, self.y, self.width, height) {
            // SAFETY: the control is live and this thread's.
            unsafe { SendMessageW(control, BM_SETCHECK, Some(WPARAM(on.into())), None) };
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
            let end = std::mem::replace(&mut self.y, name_at);
            self.words(ON_CARD, look.text, name, x, width);
            self.y = end;
        } else {
            self.words(ON_CARD, look.text, name, x, width);
        }
        self.y = (self.y + look.px(PAD)).max(top + look.px(48));
        (top + self.y) / 2
    }

    fn choice(&mut self, name: &str, about: &str, item: Item, choices: &[&str], chosen: Option<usize>) {
        let look = self.look.clone();
        let width = look.px(COMBO);
        let middle = self.left_words(name, about, width);
        let id = self.number(item);
        let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE((CBS_DROPDOWNLIST | CBS_HASSTRINGS) as u32);
        let made = child(self.page, WINDOW_EX_STYLE(0), w!("COMBOBOX"), "", style, id);
        let (x, h) = (self.left + self.width - look.px(PAD) - width, look.px(28));
        // The height is that of the open list.
        let Some(control) = self.put(made, look.text, x, middle - h / 2, width, look.px(240)) else { return };
        // SAFETY: the control is live and this thread's, and copies the names.
        unsafe {
            for name in choices {
                SendMessageW(control, CB_ADDSTRING, None, Some(LPARAM(HSTRING::from(*name).as_ptr() as isize)));
            }
            SendMessageW(control, CB_SETCURSEL, Some(WPARAM(chosen.unwrap_or(usize::MAX))), None);
            if !look.colours.contrast {
                let _ = SetWindowTheme(control, w!("DarkMode_CFD"), None);
                let mut parts = COMBOBOXINFO { cbSize: size_of::<COMBOBOXINFO>() as u32, ..Default::default() };
                if GetComboBoxInfo(control, &mut parts).is_ok() {
                    let _ = SetWindowTheme(parts.hwndList, w!("DarkMode_Explorer"), None);
                }
            }
        }
    }

    fn buttons(&mut self, name: &str, about: &str, buttons: &[(&str, Item)]) {
        let look = self.look.clone();
        let (gap, h) = (look.px(8), look.px(30));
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
        self.put(made, self.look.text, x, y, w, h);
    }

    fn add_app(&mut self, row: &Row) {
        let look = self.look.clone();
        let (box_width, add, gap, h) = (look.px(COMBO), look.px(64), look.px(8), look.px(30));
        let middle = self.left_words(row.name, row.about, box_width + gap + add);
        let x = self.left + self.width - look.px(PAD) - add - gap - box_width;
        let id = self.number(Item::Typed);
        let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32);
        let made = child(self.page, WINDOW_EX_STYLE(0), w!("EDIT"), "", style, id);
        let line = look.measure(look.text, "Ag", 1000).1 + look.px(6);
        if let Some(control) = self.put(made, look.text, x, middle - line / 2, box_width, line) {
            // SAFETY: the control is live and this thread's.
            unsafe { SendMessageW(control, EM_LIMITTEXT, Some(WPARAM(260)), None) };
        }
        let id = self.number(Item::AddApp);
        self.button("Add", id, x + box_width + gap, middle - h / 2, add, h);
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
            // Escape, which the keyboard's handling turns into this.
            WM_COMMAND if w.0 & 0xFFFF == IDCANCEL.0 as usize => _ = DestroyWindow(window),
            // Enter, in the box for an app's name.
            WM_COMMAND if w.0 & 0xFFFF == IDOK.0 as usize => with(|ui| {
                let typed = ui.number_of(|i| matches!(i, Item::Typed));
                if typed.is_some_and(|id| GetDlgCtrlID(GetFocus()) == id as i32) {
                    ui.add_app();
                }
            }),
            WM_DRAWITEM => with(|ui| ui.draw_name(&*(l.0 as *const DRAWITEMSTRUCT))),
            WM_ERASEBKGND => {
                let mut inside = RECT::default();
                let _ = GetClientRect(window, &mut inside);
                with(|ui| _ = FillRect(HDC(w.0 as _), &inside, ui.look().side));
                return LRESULT(1);
            }
            WM_CTLCOLORLISTBOX => return LRESULT(with(|ui| ui.look().side.0 as isize)),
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
            WM_SAID => with(Ui::show_page),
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

fn place_of(window: HWND) -> RECT {
    let mut place = RECT::default();
    // SAFETY: the window is live.
    let _ = unsafe { GetWindowRect(window, &mut place) };
    place
}

unsafe extern "system" fn on_page(page: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: as above.
    unsafe {
        match message {
            WM_COMMAND => with(|ui| ui.act(w.0 & 0xFFFF, (w.0 >> 16) as u32, HWND(l.0 as _))),
            WM_NOTIFY if (*(l.0 as *const NMHDR)).code == NM_CUSTOMDRAW => {
                let draw = &*(l.0 as *const NMCUSTOMDRAW);
                // It asks before clearing too, and skipping that would skip the drawing.
                if draw.dwDrawStage != CDDS_PREPAINT {
                    return LRESULT(CDRF_DODEFAULT as isize);
                }
                with(|ui| ui.draw_button(draw));
                return LRESULT(CDRF_SKIPDEFAULT as isize);
            }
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
                    LRESULT(look.button.0 as isize)
                });
            }
            WM_VSCROLL => with(|ui| ui.scroll_bar(SCROLLBAR_COMMAND((w.0 & 0xFFFF) as i32))),
            WM_ERASEBKGND => {
                with(|ui| ui.draw_page(HDC(w.0 as _)));
                return LRESULT(1);
            }
            _ => return DefWindowProcW(page, message, w, l),
        }
    }
    LRESULT(0)
}
