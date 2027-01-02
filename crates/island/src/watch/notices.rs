//! Notifications, Windows' own pop-ups and Do Not Disturb. From Islet's `NotificationWatcher.cs`,
//! `WinEventWatcher.cs` and `DoNotDisturb.cs`. What they say is never written down anywhere.
//!
//! Windows only tells packaged apps that one arrived, so this notices Windows writing it down
//! instead, and then reads it from its record (`store`), or by asking WinRT if that can't be read.
//! The pop-up comes later, and some get none.
//! https://learn.microsoft.com/en-us/windows/apps/develop/notifications/app-notifications/notification-listener

use crate::watch::files::app_icon;
use crate::watch::store;
use crate::watch::media::{Square, program_of, shrink, shrink_stream};
use crate::{Heard, WM_NEWS, WM_POPUP, open, post, ticks_now};
use islet_core::alerts::{App, Battery, app_of, battery_icon, is_in_front};
use islet_core::cover::round_corners;
use islet_core::pages::CLIPBOARD;
use islet_core::playback::SECOND;
use islet_core::release::Version;
use islet_core::toast::{self, Face};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};
use windows::ApplicationModel::AppInfo;
use windows::Foundation::Size;
use windows::UI::Notifications::Management::{
    UserNotificationListener as Listener, UserNotificationListenerAccessStatus as Access,
};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::Foundation::{COLORREF, E_FAIL, ERROR_SUCCESS, HANDLE, HWND, NTSTATUS};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SHCreateMemStream, SIGDN_NORMALDISPLAY};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface, Result, w};

/// What a click on a notice does.
#[derive(Debug, PartialEq)]
pub enum Opens {
    Nothing,
    /// The chat or page an app sent it for.
    Sent(Sent),
    Shelf,
    /// Installs the newer version it tells of.
    Update,
    /// A page of the Settings window.
    Settings(&'static str),
    /// The year in music.
    Year,
}

/// A notification that's still with Windows. Only its sender knows where a click on it should
/// lead, so a click here is passed on to Windows' own pop-up.
#[derive(Debug, PartialEq)]
pub struct Sent {
    id: u32,
    title: String,
    /// An app or a web page, for when the pop-up has gone already.
    otherwise: String,
    /// Takes it out of Windows' list after.
    remove: bool,
}

impl Sent {
    /// Goes to where it came from. `wait` is how long its pop-up may still take to appear.
    pub fn open(self, wait: Duration) {
        // Or the sender's window may only blink in the taskbar. It fails without a real click.
        // SAFETY: a plain call.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        aside(move || {
            // Windows takes a pressed one out of its list by itself.
            if !self.press(wait) {
                open(&HSTRING::from(&self.otherwise));
                self.take_out();
            }
        });
    }

    /// Its close button was clicked, so it leaves Windows' list whatever the setting.
    pub fn dismiss(mut self, more: bool) {
        self.remove = true;
        self.leave(more)
    }

    /// Nobody clicked it, and `more` are waiting.
    pub fn leave(self, more: bool) {
        if !self.remove {
            return;
        }
        aside(move || {
            // Windows skips the next pop-up if this one is taken out while it's up.
            if more && press_popup(&self.title, true).is_ok() {
                thread::sleep(Duration::from_millis(900));
            }
            self.take_out();
        });
    }

    fn press(&self, wait: Duration) -> bool {
        let until = Instant::now() + wait;
        let mut pressed = false;
        loop {
            if press_popup(&self.title, false).is_ok() {
                // One that's still sliding in takes no notice, and stays.
                pressed = true;
                thread::sleep(Duration::from_millis(600));
            } else if pressed || Instant::now() >= until {
                return pressed;
            } else {
                thread::sleep(Duration::from_millis(100));
            }
            // Pressed in vain this long, it won't work.
            if Instant::now() >= until + Duration::from_secs(3) {
                return false;
            }
        }
    }

    fn take_out(&self) {
        if self.remove {
            let _ = Listener::Current().and_then(|l| l.RemoveNotification(self.id));
        }
    }
}

/// On a thread that ends, as asking Windows takes a moment.
fn aside(work: impl FnOnce() + Send + 'static) {
    let work = || {
        // SAFETY: undone below, on this same thread, after the last use.
        let ready = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        work();
        if ready {
            // SAFETY: as above.
            unsafe { CoUninitialize() };
        }
    };
    let _ = thread::Builder::new().name("sent".into()).spawn(work);
}

/// The badge's size and rounded corners.
pub const BADGE: (f64, f64) = (34.0, 9.0);
/// How long to look for a notification after its pop-up appeared.
pub const A_MOMENT: Duration = Duration::from_millis(1500);
/// The same after Windows wrote in the folder.
pub const SOON: Duration = Duration::from_millis(400);
/// Older ones came while they had to wait, so they stay in Windows' own list.
const FRESH: i64 = 10 * SECOND;

pub struct Notice {
    pub title: Vec<u16>,
    pub message: Vec<u16>,
    /// Whoever sent it, `BADGE` wide and already round: its size in pixels, and the pixels.
    pub face: Option<Square>,
    /// The app's own picture, `BADGE` wide. Not read for one with a face.
    pub picture: Option<Square>,
    /// Shown without one.
    pub icon: u16,
    pub colour: u32,
    pub opens: Opens,
    /// A file it can be dragged off as.
    pub file: Option<PathBuf>,
}

impl Notice {
    pub fn low_battery(battery: &Battery) -> Self {
        Self {
            title: line(&battery.name),
            message: line(&format!("{}% left. Time to charge it.", battery.percent)),
            face: None,
            picture: None,
            icon: battery_icon(battery.percent),
            colour: if battery.percent <= 10 { 0xFFFF_453A } else { 0xFFFF_9F0A },
            opens: Opens::Nothing,
            file: None,
        }
    }

    pub fn rain(title: &str, town: &str) -> Self {
        Self {
            title: line(title),
            message: line(town),
            face: None,
            picture: None,
            // A drop.
            icon: 0xEB42,
            colour: 0xFF0A_84FF,
            opens: Opens::Nothing,
            file: None,
        }
    }

    pub fn keys_taken(keys: &str) -> Self {
        Self {
            title: line(&format!("{keys} is taken")),
            message: line("Another app uses it. Pick one in Settings."),
            face: None,
            picture: None,
            // A keyboard.
            icon: 0xE765,
            colour: 0xFF0A_84FF,
            opens: Opens::Settings(CLIPBOARD),
            file: None,
        }
    }

    pub fn update(version: Version) -> Self {
        Self {
            title: line("Update available"),
            message: line(&format!("Version {version} is ready. Click to install.")),
            face: None,
            picture: None,
            icon: 0xE896,
            colour: 0xFF0A_84FF,
            opens: Opens::Update,
            file: None,
        }
    }

    pub fn screenshot(file: PathBuf, picture: (usize, Vec<u32>), on_shelf: bool) -> Self {
        let (title, message) = match on_shelf {
            true => ("On the shelf", "Drag it into a chat, or click to see the shelf"),
            false => ("The shelf is full", "Drag it from here, or click to make room"),
        };
        Self {
            title: line(title),
            message: line(message),
            face: None,
            picture: Some(picture),
            icon: 0xE722,
            colour: 0xFF0A_84FF,
            opens: Opens::Shelf,
            file: Some(file),
        }
    }

    /// `app_id` is what Windows can start the app by, if it can, and `id` the notification's own.
    fn new(name: &str, mut texts: Vec<String>, app_id: Option<String>, id: u32, wanted: Wanted, picture: impl FnOnce(App, bool) -> Option<Square>) -> (App, Self) {
        let (app, from_browser) = app_of(name, &mut texts);
        let (colour, otherwise) = match (app, from_browser) {
            (App::Discord, false) => (0xFF58_65F2, "discord://"),
            (App::Discord, true) => (0xFF58_65F2, "https://discord.com/app"),
            (App::WhatsApp, false) => (0xFF25_D366, "whatsapp://"),
            (App::WhatsApp, true) => (0xFF25_D366, "https://web.whatsapp.com"),
            (App::Messenger, _) => (0xFF00_84FF, "https://www.messenger.com"),
            (App::Other, _) => (0xFF48_484A, "ms-actioncenter:"),
        };
        let otherwise = match app_id {
            Some(app_id) if app == App::Other => format!("shell:AppsFolder\\{app_id}"),
            _ => otherwise.into(),
        };
        let opens = Opens::Sent(Sent { id, title: texts.first().cloned().unwrap_or_default(), otherwise, remove: wanted.remove });
        let name = match app {
            App::Discord => "Discord",
            App::WhatsApp => "WhatsApp",
            App::Messenger => "Messenger",
            App::Other if name.trim().is_empty() => "Windows",
            App::Other => name,
        };
        let message = texts.get(1..).unwrap_or_default().join(" ");
        let message = match app {
            _ if wanted.message && !message.is_empty() => message.as_str(),
            App::Other => "New notification",
            _ => "New message",
        };
        let title = texts.first().map_or(name, |t| t.as_str());
        let picture = picture(app, from_browser);
        (app, Self { title: line(title), message: line(message), face: None, picture, icon: 0xE8BD, colour, opens, file: None })
    }
}

/// No longer than fits, and never more than one line.
pub fn line(text: &str) -> Vec<u16> {
    text.chars().take(200).map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().encode_utf16().collect()
}

/// What the owner wants to see.
#[derive(Clone, Copy)]
pub struct Wanted {
    /// Or only how far it is by now, while they stay in Windows' own list.
    pub now: bool,
    pub from: [bool; 4],
    pub message: bool,
    /// Takes them out of Windows' list once they've been shown.
    pub remove: bool,
    pub scale: f64,
}

/// Reads notifications on a thread that ends when there's nothing left to wait for.
pub struct Notices {
    heard: Sender<Heard>,
    state: Arc<Mutex<State>>,
    /// Set once Windows wrote in the folder it keeps them in. It does so for each one, pop-up or not.
    written: Option<HANDLE>,
}

#[derive(Default)]
struct State {
    /// Until when to keep looking, while there's a thread doing it.
    until: Option<Instant>,
    /// Whether that's for a pop-up.
    popup: bool,
    inbox: Inbox,
}

/// How far it has read. Windows numbers them in order, and gets one by its number in a third of
/// a second. The whole list takes that long for each one in it.
#[derive(Clone, Copy, Default)]
struct Inbox {
    last: Option<u32>,
    /// When it last got any, which makes Windows write in the folder as well.
    read: Option<Instant>,
    /// When there last was one the owner wants.
    took: Option<Instant>,
    /// Whether the last read was of Windows' record.
    stored: bool,
}

impl Inbox {
    /// Whether to go through the whole list, after the next numbers gave nothing. Badges have numbers
    /// too, so the next one can be far ahead. Without the wait, each look would set off another.
    fn needs_list(&self, last_try: bool, popup: bool) -> bool {
        self.last.is_none() || last_try && !is_recent(if popup { self.took } else { self.read })
    }
}

fn is_recent(at: Option<Instant>) -> bool {
    at.is_some_and(|at| at.elapsed() < Duration::from_secs(3))
}

impl Notices {
    /// Needs COM on this thread. From then on the window gets `WM_POPUP`.
    pub fn watch(heard: Sender<Heard>) -> Self {
        // Asks the owner, the first time ever. Until they agree there's nothing to read.
        let _ = Listener::Current().and_then(|l| l.RequestAccessAsync());
        // SAFETY: `on_popup` is always there, and is called on this thread as it reads its messages.
        unsafe { SetWinEventHook(EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED, None, Some(on_popup), 0, 0, WINEVENT_OUTOFCONTEXT) };
        let folder = std::env::var_os("LOCALAPPDATA").map(|home| PathBuf::from(home).join(r"Microsoft\Windows\Notifications"));
        let what = FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE;
        // SAFETY: the name outlives the call. The handle is for as long as the island runs.
        let written = folder.and_then(|f| unsafe { FindFirstChangeNotificationW(&HSTRING::from(f.as_path()), false, what) }.ok());
        Self { heard, state: Arc::default(), written }
    }

    pub fn written(&self) -> Option<HANDLE> {
        self.written
    }

    /// Has `written` set again by the next one, or at once if there was one meanwhile. Says whether it works.
    pub fn wait_again(&mut self) -> bool {
        // SAFETY: the handle is never closed.
        self.written = self.written.filter(|&w| unsafe { FindNextChangeNotification(w) }.is_ok());
        self.written.is_some()
    }

    /// Looks for new ones, for this long. They come through the channel, with `WM_NEWS`.
    pub fn look(&self, wait: Duration, popup: bool, wanted: Wanted) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let until = Instant::now() + wait;
        state.popup |= popup;
        if let Some(before) = &mut state.until {
            *before = until.max(*before);
            return;
        }
        let (heard, ours) = (self.heard.clone(), self.state.clone());
        let work = move || {
            // SAFETY: undone below, on this same thread, after the last use.
            let ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            let tell = |news| {
                let _ = heard.send(news);
                post(WM_NEWS, 0, 0);
            };
            let is_over = |state: &State| state.until.is_none_or(|until| Instant::now() >= until);
            let (mut inbox, mut last_try, mut popup) = {
                let state = ours.lock().unwrap_or_else(PoisonError::into_inner);
                (state.inbox, is_over(&state), state.popup)
            };
            loop {
                let found = read(&mut inbox, last_try, popup, wanted, |notice| tell(Heard::Notice(notice))).unwrap_or(false);
                let mut state = ours.lock().unwrap_or_else(PoisonError::into_inner);
                popup = state.popup;
                let over = is_over(&state);
                if last_try && over && !found {
                    *state = State { inbox, ..State::default() };
                    break;
                }
                last_try = over;
                drop(state);
                // There may be more right behind it. Its record is quick to read again.
                if !last_try && !found {
                    thread::sleep(Duration::from_millis(if inbox.stored { 15 } else { 40 }));
                }
            }
            // It may have been read before its pop-up came.
            if popup && !is_recent(inbox.took) {
                tell(Heard::NothingTaken);
            }
            if ready {
                // SAFETY: as above.
                unsafe { CoUninitialize() };
            }
        };
        // If no thread can be made, Windows still shows its pop-up.
        state.until = thread::Builder::new().name("notices".into()).spawn(work).is_ok().then_some(until);
    }
}

/// Gives the next one, or all there are in the list, oldest first, if the owner wants it. Says whether there was any.
fn read(inbox: &mut Inbox, last_try: bool, popup: bool, wanted: Wanted, mut give: impl FnMut(Notice)) -> Result<bool> {
    let listener = Listener::Current()?;
    if listener.GetAccessStatus()? != Access::Allowed {
        return Ok(false);
    }
    let stored = read_store(inbox, last_try, popup, wanted, &mut give);
    inbox.stored = stored.is_some();
    if let Some(found) = stored {
        return Ok(found);
    }
    let mut new = vec![];
    if let Some(last) = inbox.last {
        // Asking for a number that isn't there is quick, but not free.
        new.extend((last + 1..=last + if last_try { 10 } else { 2 }).find_map(|id| Some((id, listener.GetNotification(id).ok()?))));
    }
    if new.is_empty() && inbox.needs_list(last_try, popup) {
        for one in listener.GetNotificationsAsync(NotificationKinds::Toast)?.join()? {
            new.push((one.Id()?, one));
        }
        new.sort_by_key(|n| n.0);
    }
    if !new.is_empty() {
        inbox.read = Some(Instant::now());
    }
    let before = inbox.last;
    for (id, one) in new {
        if before.is_some_and(|last| id <= last) {
            continue;
        }
        inbox.last = Some(id);
        let made = one.CreationTime().map_or(0, |t| t.universal_time);
        if !wanted.now || ticks_now() - made >= FRESH {
            continue;
        }
        // One that vanished meanwhile, or has no text, is no reason to miss the others.
        let Ok(said) = said(&one) else { continue };
        offer(inbox, wanted, said, &mut give);
    }
    Ok(inbox.last != before)
}

/// The same from Windows' record, which has each within milliseconds and isn't written by reading it.
/// `None` if that can't be read.
fn read_store(inbox: &mut Inbox, last_try: bool, popup: bool, wanted: Wanted, give: &mut impl FnMut(Notice)) -> Option<bool> {
    // Asked first, so one that comes in between is still read.
    let begin = match inbox.last {
        Some(_) => None,
        None => Some(store::newest()?),
    };
    let before = inbox.last;
    let rows = store::newer_than(before.map_or(0, i64::from))?;
    let found = !rows.is_empty();
    if found {
        inbox.read = Some(Instant::now());
    }
    inbox.last = inbox.last.max(begin).max(rows.last().map(|r| r.id));
    // Windows may have begun its record anew, with lower numbers.
    if !found && last_try && !popup {
        inbox.last = inbox.last.min(Some(store::newest()?));
    }
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    for row in rows {
        if !wanted.now || ticks_now() - row.made >= FRESH {
            continue;
        }
        let toast = toast::read(&row.xml, &row.values);
        // One without any text says nothing, as when WinRT is asked.
        if toast.texts.is_empty() {
            continue;
        }
        let face = toast.face.and_then(|Face { file, round }| Some(Face { file: toast::local_file(&file, &row.app_id, &local)?, round }));
        let name = name_of(&row.app_id);
        offer(inbox, wanted, Said { id: row.id, texts: toast.texts, name, app_id: row.app_id, face }, give);
    }
    Some(found)
}

/// What a notification says and who sent it, however it was read.
struct Said {
    id: u32,
    texts: Vec<String>,
    name: String,
    app_id: String,
    /// Its `file` is a path on this PC.
    face: Option<Face>,
}

fn said(one: &UserNotification) -> Result<Said> {
    let mut texts = vec![];
    let shown = one.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?;
    for text in shown.GetTextElements()?.into_iter().take(8) {
        let text: String = text.Text()?.to_string_lossy().trim().chars().take(400).collect();
        if !text.is_empty() {
            texts.push(text);
        }
    }
    // Some come from no app that Windows knows.
    let info = one.AppInfo();
    let app = info.as_ref().map_err(|e| e.clone()).and_then(|a| a.DisplayInfo());
    let name = app.and_then(|a| a.DisplayName()).unwrap_or_default().to_string_lossy();
    let app_id = info.and_then(|i| i.AppUserModelId()).unwrap_or_default().to_string_lossy();
    Ok(Said { id: one.Id()?, texts, name, app_id, face: None })
}

/// What Windows calls the app. A chat's own id says enough, without looking it up.
fn name_of(app_id: &str) -> String {
    let lower = app_id.to_lowercase();
    let chat = ["Discord", "WhatsApp", "Messenger"].into_iter().find(|c| lower.contains(&c.to_lowercase()));
    chat.map(String::from)
        .or_else(|| shell_name(app_id).ok())
        .or_else(|| registered_name(HKEY_CURRENT_USER, app_id))
        .or_else(|| registered_name(HKEY_LOCAL_MACHINE, app_id))
        .or_else(|| Some(AppInfo::GetFromAppUserModelId(&HSTRING::from(app_id)).ok()?.DisplayInfo().ok()?.DisplayName().ok()?.to_string_lossy()))
        .unwrap_or_default()
}

/// As the Start menu has it.
fn shell_name(app_id: &str) -> Result<String> {
    // SAFETY: COM is ready on this thread. The name is Windows', copied and then freed.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(format!("shell:AppsFolder\\{app_id}")), None)?;
        let given = item.GetDisplayName(SIGDN_NORMALDISPLAY)?;
        let name = given.to_string();
        CoTaskMemFree(Some(given.0.cast()));
        Ok(name?)
    }
}

/// What an app without a place in the Start menu may have said of itself.
fn registered_name(root: windows::Win32::System::Registry::HKEY, app_id: &str) -> Option<String> {
    let key = HSTRING::from(format!("Software\\Classes\\AppUserModelId\\{app_id}"));
    let mut name = [0u16; 128];
    let mut size = size_of_val(&name) as u32;
    // SAFETY: `size` is how many bytes fit in `name`, and all outlive the call.
    let read = unsafe {
        RegGetValueW(root, &key, w!("DisplayName"), RRF_RT_REG_SZ, None, Some(name.as_mut_ptr().cast()), Some(&mut size))
    };
    // `size` counts the nul at the end. One that starts with `@` only points to the name.
    let name = String::from_utf16_lossy(&name[..(size as usize / 2).saturating_sub(1).min(name.len())]);
    (read == ERROR_SUCCESS && !name.is_empty() && !name.starts_with('@')).then_some(name)
}

/// Gives it, if the owner wants to see it.
fn offer(inbox: &mut Inbox, wanted: Wanted, said: Said, give: &mut impl FnMut(Notice)) {
    let (app, notice, in_front) = understand(said, wanted);
    if !wanted.from[app as usize] {
        return;
    }
    inbox.took = Some(Instant::now());
    match notice.opens {
        Opens::Sent(sent) if in_front => sent.leave(false),
        _ => give(notice),
    }
}

/// Also whether its app is in front.
fn understand(said: Said, wanted: Wanted) -> (App, Notice, bool) {
    let Said { id, texts, name, app_id, face } = said;
    let mut front = 0;
    // SAFETY: `front` is live, and stays 0 if there's no window.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut front)) };
    let in_front = program_of(front).is_some_and(|program| is_in_front(&program, &name, &app_id));
    // With a face, that's all that shows.
    let face = face.and_then(|f| Some((face_of(&f.file, wanted.scale)?, f.round)));
    // Windows only has the logo of apps from its store; the others have an icon.
    let size = (BADGE.0 * wanted.scale).round() as usize;
    let icon = face.is_none().then(|| app_icon(&app_id, size).ok()).flatten();
    // What has no icon can't be started either, such as the balloon of a tray icon.
    let starts = if face.is_some() { !name.is_empty() } else { icon.is_some() };
    let picture = |from: App, from_browser| {
        if face.is_some() {
            return None;
        }
        let stores = || {
            let info = AppInfo::GetFromAppUserModelId(&HSTRING::from(app_id.as_str())).ok()?;
            let logo = info.DisplayInfo().ok()?.GetLogo(Size { Width: 64.0, Height: 64.0 }).ok()?;
            let [picture] = shrink(&logo.cast().ok()?, [BADGE.0], wanted.scale).ok()??.2;
            Some(picture)
        };
        // A chat in a browser would show the browser's.
        let own = if from != App::Other && from_browser { None } else { icon.or_else(stores) };
        let mut picture = own.or_else(|| logo(from, wanted.scale))?;
        round_corners(&mut picture.1, picture.0, BADGE.1 * wanted.scale);
        Some(picture)
    };
    let (app, mut notice) = Notice::new(&name, texts, starts.then(|| app_id.clone()), id, wanted, picture);
    notice.face = face.map(|((size, mut pixels), round)| {
        // A person is round, as in the chat itself.
        let radius = if round || app != App::Other { size as f64 / 2.0 } else { BADGE.1 * wanted.scale };
        round_corners(&mut pixels, size, radius);
        (size, pixels)
    });
    (app, notice, in_front)
}

/// The sender's picture, `BADGE` wide. The file may be a moment behind the message.
fn face_of(file: &str, scale: f64) -> Option<Square> {
    let read = || {
        let about = std::fs::metadata(file).ok()?;
        if !about.is_file() || about.len() > 5 << 20 {
            return None;
        }
        // Read in full, so the sender can still delete it.
        // SAFETY: Windows copies the bytes.
        let stream = unsafe { SHCreateMemStream(Some(&std::fs::read(file).ok()?)) }?;
        let [picture] = shrink_stream(&stream, [BADGE.0], scale).ok()??.2;
        Some(picture)
    };
    read().or_else(|| {
        thread::sleep(Duration::from_millis(30));
        read()
    })
}

/// The chat's logo, for one without an app of its own on this PC.
fn logo(app: App, scale: f64) -> Option<Square> {
    let file: &[u8] = match app {
        App::Discord => include_bytes!("../../assets/discord.png"),
        App::WhatsApp => include_bytes!("../../assets/whatsapp.png"),
        App::Messenger => include_bytes!("../../assets/messenger.png"),
        App::Other => return None,
    };
    // SAFETY: Windows copies the bytes.
    let stream = unsafe { SHCreateMemStream(Some(file)) }?;
    let [picture] = shrink_stream(&stream, [BADGE.0], scale).ok()??.2;
    Some(picture)
}

/// Pop-ups are always there, and only covered while there's nothing to say.
extern "system" fn on_popup(_: HWINEVENTHOOK, event: u32, window: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 && is_shell(window) {
        post(WM_POPUP, (event == EVENT_OBJECT_UNCLOAKED).into(), 0);
    }
}

/// Also the Start menu and such, as the pop-up's title is in Windows' language.
fn is_shell(window: HWND) -> bool {
    let mut class = [0; 64];
    // SAFETY: fails and leaves nothing for a window that's gone.
    let length = unsafe { GetClassNameW(window, &mut class) } as usize;
    String::from_utf16_lossy(&class[..length.min(64)]) == "Windows.UI.Core.CoreWindow"
}

/// Presses the pop-up with this title, hidden or not, as a screen reader would, or the button that puts it away.
/// https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-implementinginvoke
fn press_popup(title: &str, away: bool) -> Result<()> {
    // SAFETY: plain calls, with COM ready on this thread. They fail once the pop-up is gone.
    unsafe {
        let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let presses = automation.CreatePropertyCondition(UIA_IsInvokePatternAvailablePropertyId, &true.into())?;
        let found = automation.ElementFromHandle(popup()?)?.FindAll(TreeScope_Descendants, &presses)?;
        let mut ours = false;
        for at in 0..found.Length()? {
            // The whole pop-up comes before the buttons on it, and its name is all it says.
            let one = found.GetElement(at)?;
            ours |= !title.is_empty() && String::from_utf16_lossy(&one.CurrentName()?).contains(title);
            if ours && (!away || String::from_utf16_lossy(&one.CurrentAutomationId()?) == "DismissButton") {
                return one.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)?.Invoke();
            }
        }
    }
    Err(E_FAIL.into())
}

/// shortcut: finds it by its English title, add other titles when someone uses another language.
fn popup() -> Result<HWND> {
    // SAFETY: a plain call.
    unsafe { FindWindowW(w!("Windows.UI.Core.CoreWindow"), w!("New notification")) }
}

/// Makes Windows' own pop-up see-through, or brings it back.
pub fn hide_popup(hidden: bool) {
    // SAFETY: plain calls about a window, which fail if it's gone.
    unsafe {
        let Ok(window) = popup() else { return };
        let style = GetWindowLongW(window, GWL_EXSTYLE);
        // Clicks go through it as well.
        let layered = (WS_EX_LAYERED | WS_EX_TRANSPARENT).0 as i32;
        if hidden {
            SetWindowLongW(window, GWL_EXSTYLE, style | layered);
            let _ = SetLayeredWindowAttributes(window, COLORREF(0), 0, LWA_ALPHA);
        } else if style & layered != 0 {
            let _ = SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA);
            SetWindowLongW(window, GWL_EXSTYLE, style & !layered);
        }
    }
}

// Not documented by Microsoft, and there's no public way to ask. Islet uses the same.
windows_core::link!("ntdll.dll" "system" fn NtQueryWnfStateData(
    name: *const u64, kind: *const u8, scope: *const u8, stamp: *mut u32, data: *mut u32, size: *mut u32,
) -> NTSTATUS);

/// Whether Windows' Do Not Disturb is on. If Windows won't say, it isn't.
pub fn quiet() -> bool {
    const PROFILE: u64 = 0x0D83_063E_A3BF_1C75;
    let (mut stamp, mut data, mut size) = (0, [0; 4], 16);
    // SAFETY: every pointer is live, and `size` is how many bytes fit in `data`.
    let status = unsafe {
        NtQueryWnfStateData(&PROFILE, std::ptr::null(), std::ptr::null(), &mut stamp, data.as_mut_ptr(), &mut size)
    };
    status.is_ok() && size >= 4 && data[0] != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_says_who_wrote_and_hides_the_message_if_asked() {
        let say = |name: &str, texts: &[&str], shows: bool| {
            let texts = texts.iter().map(|t| t.to_string()).collect();
            let wanted = Wanted { now: true, from: [true; 4], message: shows, remove: true, scale: 1.0 };
            let (app, n) = Notice::new(name, texts, Some("An.App".into()), 7, wanted, |app, from_browser| (app == App::Other || !from_browser).then(|| (1, vec![0])));
            let [title, message] = [n.title, n.message].map(|t| String::from_utf16(&t).unwrap());
            (app, title, message, n.picture.is_some(), n.opens)
        };
        let is = |app: App, title: &str, message: &str, picture, otherwise: &str| {
            let opens = Opens::Sent(Sent { id: 7, title: title.into(), otherwise: otherwise.into(), remove: true });
            (app, title.to_string(), message.to_string(), picture, opens)
        };
        assert_eq!(say("Discord", &["Asha", "one\ntwo", "three"], true), is(App::Discord, "Asha", "one two three", true, "discord://"));
        assert_eq!(
            say("Google Chrome", &["Asha", "hi", "web.whatsapp.com"], false),
            is(App::WhatsApp, "Asha", "New message", false, "https://web.whatsapp.com")
        );
        assert_eq!(say("", &["Update ready"], true), is(App::Other, "Update ready", "New notification", true, r"shell:AppsFolder\An.App"));
        assert_eq!(say("Photos", &["x".repeat(5000).as_str()], true).1.len(), 200);
    }

    #[test]
    fn a_face_is_all_that_shows_and_is_round_for_a_person() {
        // SAFETY: the same kind of thread as the one that reads notifications, which ends with the test.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let file = concat!(env!("CARGO_MANIFEST_DIR"), r"\assets\discord.png");
        let local = std::env::var("LOCALAPPDATA").unwrap();
        let shown = |name: &str, hint: &str, src: &str| {
            let xml = format!("<toast><visual><binding template='ToastGeneric'><text>Asha</text><image placement='appLogoOverride' {hint} src='{src}'/></binding></visual></toast>");
            let toast = toast::read(&xml, &[]);
            let face = toast.face.and_then(|f| Some(Face { file: toast::local_file(&f.file, "An.App", &local)?, ..f }));
            let wanted = Wanted { now: true, from: [true; 4], message: true, remove: true, scale: 2.0 };
            understand(Said { id: 1, texts: toast.texts, name: name.into(), app_id: "nobody.made.this".into(), face }, wanted).1
        };
        // The picture's corner and the middle of its top edge.
        let see_through = |notice: &Notice| {
            let (size, pixels) = notice.face.as_ref().unwrap();
            assert_eq!(*size, 68);
            assert!(notice.picture.is_none() && pixels[34] >> 24 > 0);
            (pixels[0] >> 24, pixels[5 * 68 + 5] >> 24)
        };
        let uri = format!("file:///{}", file.replace('\\', "/"));
        let square = see_through(&shown("Photos", "", file));
        assert_eq!(see_through(&shown("Photos", "hint-crop='circle'", &uri)), see_through(&shown("Discord", "", file)));
        assert!(square.1 > see_through(&shown("Discord", "", file)).1, "a chat's is round even unasked");
        for missing in [r"C:\no\such\face.png", r"\\server\face.png", env!("CARGO_MANIFEST_DIR")] {
            let notice = shown("Discord", "", missing);
            assert!(notice.face.is_none() && notice.picture.is_some(), "{missing}");
        }
    }

    #[test]
    fn the_whole_list_is_only_read_when_it_has_to_be() {
        let now = Some(Instant::now());
        let inbox = Inbox { last: Some(5), ..Inbox::default() };
        assert!(Inbox::default().needs_list(false, false), "nothing to count from yet");
        assert!(!inbox.needs_list(false, true) && inbox.needs_list(true, false) && inbox.needs_list(true, true));
        // What it read itself made Windows write, which must not go round and round.
        let listed = Inbox { read: now, ..inbox };
        assert!(!listed.needs_list(true, false) && listed.needs_list(true, true));
        assert!(!Inbox { took: now, ..listed }.needs_list(true, true), "the pop-up of one it has");
    }

    /// Saves them to look at, with the icons of what's installed: `cargo test -p island -- --ignored icons`.
    #[test]
    #[ignore = "looks for the apps on this PC"]
    fn apps_show_their_own_icons() {
        use crate::draw::canvas::{self, Canvas, Picture, Rect};
        canvas::start().unwrap();
        // SAFETY: the same kind of thread as the one that reads notifications, which ends with the test.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let ids = ["com.squirrel.Discord.Discord", "5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App", "Chrome", "Brave", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"];
        let installed = ids.map(|id| app_icon(id, 88).ok());
        let logos = [App::Discord, App::WhatsApp, App::Messenger].map(|app| Some(logo(app, 2.0).unwrap()));
        let mut drawn = Canvas::new(480.0, 60.0, 2.0).unwrap();
        drawn.fill(Rect { x: 0.0, y: 0.0, w: 480.0, h: 60.0 }, 0.0, 0xFF1C_1C1E, 1.0);
        for (at, icon) in installed.into_iter().chain(logos).enumerate() {
            let Some((size, mut pixels)) = icon else { continue };
            assert_eq!(size, 88);
            round_corners(&mut pixels, size, BADGE.1 * 2.0);
            let area = Rect { x: 8.0 + at as f64 * 58.0, y: 8.0, w: 44.0, h: 44.0 };
            drawn.picture(&Picture::new(size, pixels).unwrap(), area, 1.0);
        }
        drawn.save(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures/AppIcons.png")).unwrap();
        assert!(app_icon("nobody.made.this", 88).is_err());
    }
}
