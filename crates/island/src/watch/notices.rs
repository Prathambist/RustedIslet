//! Notifications, Windows' own pop-ups and Do Not Disturb. From Islet's `NotificationWatcher.cs`,
//! `WinEventWatcher.cs` and `DoNotDisturb.cs`. What they say is never written down anywhere.
//!
//! Windows only tells packaged apps that one arrived, so this hears the pop-up appear instead, and
//! then reads the list. Some get no pop-up, so the window also has it read now and then.
//! https://learn.microsoft.com/en-us/windows/apps/develop/notifications/app-notifications/notification-listener

use crate::watch::files::app_icon;
use crate::watch::media::{Square, shrink, shrink_stream};
use crate::{Heard, WM_NEWS, WM_POPUP, post, ticks_now};
use islet_core::alerts::{App, Battery, app_of, battery_icon};
use islet_core::cover::round_corners;
use islet_core::playback::SECOND;
use islet_core::release::Version;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};
use windows::Foundation::Size;
use windows::UI::Notifications::Management::{
    UserNotificationListener as Listener, UserNotificationListenerAccessStatus as Access,
};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::Foundation::{COLORREF, HWND, NTSTATUS};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, Result, w};

/// What a click on a notice does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Opens {
    Nothing,
    /// An app or a web page.
    This(&'static str),
    Shelf,
    /// Installs the newer version it tells of.
    Update,
    /// A page of the Settings window.
    Settings(&'static str),
}

/// The badge's size and rounded corners.
pub const BADGE: (f64, f64) = (44.0, 12.0);
/// How long to look for a notification after its pop-up appeared.
pub const A_MOMENT: Duration = Duration::from_millis(1500);
/// Older ones came while they had to wait, so they stay in Windows' own list.
const FRESH: i64 = 10 * SECOND;

pub struct Notice {
    pub app: Vec<u16>,
    pub title: Vec<u16>,
    pub message: Vec<u16>,
    /// The app's own picture: its size in pixels, and the pixels.
    pub picture: Option<(usize, Vec<u32>)>,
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
            app: "Battery".encode_utf16().collect(),
            title: line(&battery.name),
            message: line(&format!("{}% left. Time to charge it.", battery.percent)),
            picture: None,
            icon: battery_icon(battery.percent),
            colour: if battery.percent <= 10 { 0xFFFF_453A } else { 0xFFFF_9F0A },
            opens: Opens::Nothing,
            file: None,
        }
    }

    pub fn update(version: Version) -> Self {
        Self {
            app: line("Rusted Islet"),
            title: line("Update available"),
            message: line(&format!("Version {version} is ready. Click to install.")),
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
            app: line("Screenshot"),
            title: line(title),
            message: line(message),
            picture: Some(picture),
            icon: 0xE722,
            colour: 0xFF0A_84FF,
            opens: Opens::Shelf,
            file: Some(file),
        }
    }

    fn new(name: &str, mut texts: Vec<String>, shows_message: bool, picture: impl FnOnce(App, bool) -> Option<Square>) -> (App, Self) {
        let (app, from_browser) = app_of(name, &mut texts);
        let (colour, opens) = match (app, from_browser) {
            (App::Discord, false) => (0xFF58_65F2, Opens::This("discord://")),
            (App::Discord, true) => (0xFF58_65F2, Opens::This("https://discord.com/app")),
            (App::WhatsApp, false) => (0xFF25_D366, Opens::This("whatsapp://")),
            (App::WhatsApp, true) => (0xFF25_D366, Opens::This("https://web.whatsapp.com")),
            (App::Messenger, _) => (0xFF00_84FF, Opens::This("https://www.messenger.com")),
            (App::Other, false) => (0xFF48_484A, Opens::This("ms-actioncenter:")),
            (App::Other, true) => (0xFF48_484A, Opens::Nothing),
        };
        let name = match app {
            App::Discord => "Discord",
            App::WhatsApp => "WhatsApp",
            App::Messenger => "Messenger",
            App::Other if name.trim().is_empty() => "Windows",
            App::Other => name,
        };
        let message = texts.get(1..).unwrap_or_default().join(" ");
        let message = match app {
            _ if shows_message && !message.is_empty() => message.as_str(),
            App::Other => "New notification",
            _ => "New message",
        };
        let title = texts.first().map_or(name, |t| t.as_str());
        let picture = picture(app, from_browser);
        (app, Self { app: line(name), title: line(title), message: line(message), picture, icon: 0xE8BD, colour, opens, file: None })
    }
}

/// No longer than fits, and never more than one line.
pub fn line(text: &str) -> Vec<u16> {
    text.chars().take(200).map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().encode_utf16().collect()
}

/// What the owner wants to see.
#[derive(Clone, Copy)]
pub struct Wanted {
    pub from: [bool; 4],
    pub message: bool,
    /// Takes them out of Windows' list as they're shown.
    pub remove: bool,
    pub scale: f64,
}

/// Reads notifications on a thread that ends when there's nothing left to wait for.
pub struct Notices {
    heard: Sender<Heard>,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    /// Until when to keep looking, while there's a thread doing it.
    until: Option<Instant>,
    /// Those in the list the last time.
    seen: Vec<u32>,
}

impl Notices {
    /// Needs COM on this thread. From then on the window gets `WM_POPUP`.
    pub fn watch(heard: Sender<Heard>) -> Self {
        // Asks the owner, the first time ever. Until they agree there's nothing to read.
        let _ = Listener::Current().and_then(|l| l.RequestAccessAsync());
        // SAFETY: `on_popup` is always there, and is called on this thread as it reads its messages.
        unsafe { SetWinEventHook(EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED, None, Some(on_popup), 0, 0, WINEVENT_OUTOFCONTEXT) };
        Self { heard, state: Arc::default() }
    }

    /// Looks for new ones, for this long. They come through the channel, with `WM_NEWS`.
    pub fn look(&self, wait: Duration, wanted: Wanted) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let until = Instant::now() + wait;
        if let Some(before) = &mut state.until {
            *before = until.max(*before);
            return;
        }
        let (heard, ours) = (self.heard.clone(), self.state.clone());
        let work = move || {
            // SAFETY: undone below, on this same thread, after the last use.
            let ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            let mut seen = std::mem::take(&mut ours.lock().unwrap_or_else(PoisonError::into_inner).seen);
            let tell = |news| {
                let _ = heard.send(news);
                post(WM_NEWS, 0, 0);
            };
            let mut taken = false;
            loop {
                taken |= read(&mut seen, wanted, |notice| tell(Heard::Notice(notice))).unwrap_or(false);
                let mut state = ours.lock().unwrap_or_else(PoisonError::into_inner);
                if state.until.is_none_or(|until| Instant::now() >= until) {
                    (state.until, state.seen) = (None, seen);
                    break;
                }
                drop(state);
                thread::sleep(Duration::from_millis(40));
            }
            if !taken {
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

/// Gives every new one the owner wants, oldest first, and says whether there were any.
fn read(seen: &mut Vec<u32>, wanted: Wanted, mut give: impl FnMut(Notice)) -> Result<bool> {
    let listener = Listener::Current()?;
    if listener.GetAccessStatus()? != Access::Allowed {
        return Ok(false);
    }
    let mut ids = vec![];
    let mut new = vec![];
    for one in listener.GetNotificationsAsync(NotificationKinds::Toast)?.join()? {
        let id = one.Id()?;
        ids.push(id);
        let made = one.CreationTime().map_or(0, |t| t.universal_time);
        if !seen.contains(&id) && ticks_now() - made < FRESH {
            new.push((made, id, one));
        }
    }
    *seen = ids;
    new.sort_by_key(|n| n.0);
    let mut taken = false;
    for (_, id, one) in new {
        // One that vanished meanwhile, or has no text, is no reason to miss the others.
        let Ok((app, notice)) = understand(&one, wanted) else { continue };
        if !wanted.from[app as usize] {
            continue;
        }
        taken = true;
        give(notice);
        if wanted.remove {
            let _ = listener.RemoveNotification(id);
        }
    }
    Ok(taken)
}

fn understand(one: &UserNotification, wanted: Wanted) -> Result<(App, Notice)> {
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
    let name = app.as_ref().ok().and_then(|a| a.DisplayName().ok()).unwrap_or_default().to_string_lossy();
    let picture = |from: App, from_browser| {
        // Windows only has the logo of apps from its store; the others have an icon.
        let icon = || app_icon(&info.ok()?.AppUserModelId().ok()?.to_string_lossy(), (BADGE.0 * wanted.scale).round() as usize).ok();
        let stores = || {
            let logo = app.ok()?.GetLogo(Size { Width: 64.0, Height: 64.0 }).ok()?;
            let [picture] = shrink(&logo.cast().ok()?, [BADGE.0], wanted.scale).ok()??.2;
            Some(picture)
        };
        // A chat in a browser would show the browser's.
        let own = if from != App::Other && from_browser { None } else { icon().or_else(stores) };
        let mut picture = own.or_else(|| logo(from, wanted.scale))?;
        round_corners(&mut picture.1, picture.0, BADGE.1 * wanted.scale);
        Some(picture)
    };
    Ok(Notice::new(&name, texts, wanted.message, picture))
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

/// Makes Windows' own pop-up see-through, or brings it back.
/// shortcut: finds it by its English title, add other titles when someone uses another language.
pub fn hide_popup(hidden: bool) {
    // SAFETY: plain calls about a window, which fail if it's gone.
    unsafe {
        let Ok(window) = FindWindowW(w!("Windows.UI.Core.CoreWindow"), w!("New notification")) else { return };
        let style = GetWindowLongW(window, GWL_EXSTYLE);
        let layered = WS_EX_LAYERED.0 as i32;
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
            let (_, n) = Notice::new(name, texts, shows, |app, from_browser| (app == App::Other || !from_browser).then(|| (1, vec![0])));
            let [app, title, message] = [n.app, n.title, n.message].map(|t| String::from_utf16(&t).unwrap());
            (app, title, message, n.picture.is_some(), n.opens)
        };
        let is = |app: &str, title: &str, message: &str, picture, opens| {
            (app.to_string(), title.to_string(), message.to_string(), picture, opens)
        };
        assert_eq!(say("Discord", &["Asha", "one\ntwo", "three"], true), is("Discord", "Asha", "one two three", true, Opens::This("discord://")));
        assert_eq!(
            say("Google Chrome", &["Asha", "hi", "web.whatsapp.com"], false),
            is("WhatsApp", "Asha", "New message", false, Opens::This("https://web.whatsapp.com"))
        );
        assert_eq!(say("", &["Update ready"], true), is("Windows", "Update ready", "New notification", true, Opens::This("ms-actioncenter:")));
        assert_eq!(say("Photos", &["x".repeat(5000).as_str()], true).1.len(), 200);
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
