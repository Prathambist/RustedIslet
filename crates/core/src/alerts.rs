//! Which app a notification came from, and when a wireless device's battery is worth a warning.
//! From Islet's `NotificationWatcher.cs` and `BluetoothBattery.cs`.

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum App {
    Discord,
    WhatsApp,
    Messenger,
    Other,
}

/// The app, and whether it runs in a browser. Browsers add the site's address as the last line,
/// which isn't part of the message, so it's taken out of `texts`.
pub fn app_of(name: &str, texts: &mut Vec<String>) -> (App, bool) {
    const BROWSERS: [&str; 6] = ["chrome", "edge", "brave", "firefox", "opera", "vivaldi"];
    const CHATS: [(&str, App); 3] =
        [("discord", App::Discord), ("whatsapp", App::WhatsApp), ("messenger", App::Messenger)];
    let name = name.to_lowercase();
    let from_browser = BROWSERS.iter().any(|b| name.contains(b));
    // Also web apps installed from a browser, which have their own name.
    if let Some(chat) = CHATS.iter().find(|c| name.contains(c.0)) {
        return (chat.1, from_browser);
    }
    if from_browser && texts.len() > 1 {
        let site = texts.last().map_or("", |t| t.trim()).to_lowercase();
        let site = site.trim_start_matches("https://").trim_start_matches("http://");
        let host = site.split('/').next().unwrap_or("");
        let is = |chat: &str| host.strip_suffix(".com").and_then(|h| h.strip_suffix(chat)).is_some_and(|h| h.is_empty() || h.ends_with('.'));
        if let Some(chat) = CHATS.iter().find(|c| is(c.0)) {
            texts.pop();
            return (chat.1, true);
        }
    }
    (App::Other, from_browser)
}

/// Whether a notification comes from the program in front, so its owner is looking at it already.
/// `name` and `id` are what Windows calls the app. A browser may well show another page.
/// shortcut: goes by the names, so one that isn't called like its app still shows, such as Outlook's "olk".
pub fn is_in_front(program: &str, name: &str, id: &str) -> bool {
    let plain = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    // "WhatsApp.Root" is WhatsApp.
    let program = plain(program.split('.').next().unwrap_or(""));
    let from_browser = app_of(name, &mut vec![]).1;
    !from_browser && program.len() >= 4 && (plain(name).contains(&program) || plain(id).contains(&program))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Other,
    Headphones,
    Mouse,
    Keyboard,
    Controller,
}

impl Kind {
    /// From what a Bluetooth LE device says it looks like.
    pub fn of_appearance(category: u16, subcategory: u16) -> Self {
        match (category, subcategory) {
            (15, 1) => Self::Keyboard,
            (15, 2) => Self::Mouse,
            (15, 3 | 4) => Self::Controller,
            (0x21 | 0x25 | 0x26, _) => Self::Headphones,
            _ => Self::Other,
        }
    }

    /// From an ordinary Bluetooth device's major and minor class.
    pub fn of_class(major: i32, minor: i32) -> Self {
        match (major, minor) {
            (4, _) => Self::Headphones,
            (5, 1 | 2) => Self::Controller,
            (5, m) if m & 0x20 != 0 => Self::Mouse,
            (5, m) if m & 0x10 != 0 => Self::Keyboard,
            _ => Self::Other,
        }
    }

    pub fn icon(self) -> u16 {
        match self {
            Self::Headphones => 0xE7F6,
            Self::Mouse => 0xE962,
            Self::Keyboard => 0xE765,
            Self::Controller => 0xE7FC,
            Self::Other => 0xE702,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Connected,
    Disconnected,
    /// Sound now comes from it.
    Output,
}

/// The last news of a device. One can come up to three times: as ordinary Bluetooth, as Bluetooth
/// LE, and as the sound moving to it.
#[derive(Default)]
pub struct LastNews(Option<(Instant, String, Change)>);

impl LastNews {
    pub fn is_new(&mut self, name: &str, change: Change, now: Instant) -> bool {
        let repeats = self.0.as_ref().is_some_and(|(at, last, what)| {
            now - *at < Duration::from_secs(3) && (change == Change::Output || last == name && *what == change)
        });
        let new = !repeats && !name.trim().is_empty();
        if new {
            self.0 = Some((now, name.to_string(), change));
        }
        new
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Battery {
    pub name: String,
    pub percent: u8,
    pub kind: Kind,
}

/// One for each device, as one can answer in two ways.
pub fn merge(found: Vec<Battery>) -> Vec<Battery> {
    let mut kept: Vec<Battery> = vec![];
    for battery in found {
        let new = !kept.iter().any(|k| k.name.to_lowercase() == battery.name.to_lowercase());
        if new && battery.percent <= 100 && !battery.name.trim().is_empty() {
            kept.push(battery);
        }
    }
    kept.sort_by_key(|b| b.name.to_lowercase());
    kept
}

/// Remembers the lowest level each device was warned about, so each warning comes once.
#[derive(Default)]
pub struct Warnings(Vec<(String, u8)>);

impl Warnings {
    /// Whether this battery needs a warning now.
    pub fn due(&mut self, battery: &Battery) -> bool {
        const LEVELS: [u8; 2] = [10, 20];
        let known = self.0.iter().position(|w| w.0 == battery.name);
        // Charged well past the top one, so the next time it runs low is news again.
        if battery.percent > LEVELS[1] + 5 {
            known.map(|i| self.0.swap_remove(i));
            return false;
        }
        let Some(level) = LEVELS.into_iter().find(|&l| battery.percent <= l) else { return false };
        match known {
            Some(i) if self.0[i].1 <= level => return false,
            Some(i) => self.0[i].1 = level,
            None => self.0.push((battery.name.clone(), level)),
        }
        true
    }
}

/// A battery filled to about that level.
pub fn battery_icon(percent: u8) -> u16 {
    0xE850 + (u16::from(percent.min(100)) + 5) / 10
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_in_front_says_nothing_new() {
        let (discord, whatsapp) = (("Discord", "com.squirrel.Discord.Discord"), ("WhatsApp", "5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App"));
        assert!(is_in_front("Discord", discord.0, discord.1));
        assert!(is_in_front("WhatsApp.Root", whatsapp.0, whatsapp.1));
        assert!(is_in_front("ms-teams", "Microsoft Teams", "MSTeams_8wekyb3d8bbwe!MSTeams"));
        assert!(is_in_front("Code", "Visual Studio Code", "Microsoft.VisualStudioCode"));
        assert!(!is_in_front("Discord", whatsapp.0, whatsapp.1));
        assert!(!is_in_front("brave", "Brave", "Brave"));
        assert!(!is_in_front("", discord.0, discord.1));
    }

    #[test]
    fn knows_chat_apps_their_web_apps_and_their_sites() {
        for (name, last, app, from_browser, lines) in [
            ("Discord", "hello", App::Discord, false, 2),
            ("WhatsApp", "web.whatsapp.com", App::WhatsApp, false, 2),
            ("Google Chrome", "web.whatsapp.com", App::WhatsApp, true, 1),
            ("Microsoft Edge", "https://discord.com/channels", App::Discord, true, 1),
            ("Google Chrome", "www.messenger.com", App::Messenger, true, 1),
            ("Google Chrome", "notdiscord.com", App::Other, true, 2),
            ("Google Chrome", "discord.com.example.org", App::Other, true, 2),
            ("Google Chrome", "look at discord.com", App::Other, true, 2),
            ("Mail", "discord.com", App::Other, false, 2),
        ] {
            let mut texts = vec!["Someone".to_string(), last.to_string()];
            assert_eq!(app_of(name, &mut texts), (app, from_browser), "{name}, {last}");
            assert_eq!(texts.len(), lines, "{name}, {last}");
        }
        // One line alone is the message, even if it's an address.
        let mut texts = vec!["discord.com".to_string()];
        assert_eq!((app_of("Google Chrome", &mut texts), texts.len()), ((App::Other, true), 1));
    }

    #[test]
    fn warns_once_at_each_level_until_charged() {
        let mut warnings = Warnings::default();
        let mut due = |percent| warnings.due(&Battery { name: "Buds".into(), percent, kind: Kind::Headphones });
        let levels = [50, 21, 20, 15, 10, 4, 20, 24, 19, 26, 20, 5];
        assert_eq!(levels.map(&mut due), [
            false, false, true, false, true, false, false, false, false, false, true, true
        ]);
    }

    #[test]
    fn each_device_counts_once_and_odd_ones_not_at_all() {
        let battery = |name: &str, percent| Battery { name: name.into(), percent, kind: Kind::Other };
        let found = vec![battery("Mouse", 40), battery("buds", 70), battery("Buds", 60), battery(" ", 5), battery("x", 255)];
        assert_eq!(merge(found), [battery("buds", 70), battery("Mouse", 40)]);
        assert_eq!([0, 4, 55, 100].map(battery_icon), [0xE850, 0xE850, 0xE856, 0xE85A]);
    }

    #[test]
    fn one_device_connecting_is_news_once() {
        let (mut last, start) = (LastNews::default(), Instant::now());
        let mut new = |name, change, seconds| last.is_new(name, change, start + Duration::from_secs(seconds));
        assert!(new("Buds", Change::Connected, 0));
        assert!(!new("Buds", Change::Connected, 1));
        assert!(!new("Headphones (Buds)", Change::Output, 2));
        assert!(new("Buds", Change::Disconnected, 2));
        assert!(new("Speakers", Change::Output, 6));
        assert!(new("Buds", Change::Connected, 7) && !new(" ", Change::Connected, 20));
    }

    #[test]
    fn tells_what_a_device_is() {
        assert_eq!((Kind::of_appearance(15, 2), Kind::of_appearance(0x25, 1)), (Kind::Mouse, Kind::Headphones));
        assert_eq!((Kind::of_class(4, 6), Kind::of_class(5, 16)), (Kind::Headphones, Kind::Keyboard));
        assert_eq!((Kind::of_class(5, 32), Kind::of_class(5, 2)), (Kind::Mouse, Kind::Controller));
    }
}
