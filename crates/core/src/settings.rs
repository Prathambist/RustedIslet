//! The settings file, with the same names and values as Islet's `AppSettings.cs`. Only what the
//! island uses is read. Changes are made to the file's own text, so the rest of it stays.

use crate::dock::Edge;
use crate::pets::Pet;
use crate::players::Allowed;
use crate::stage::Style;
use crate::state::Surface;
use crate::timer::Alert;
use serde_json::{Map, Value, json};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Performance {
    Low,
    Medium,
    High,
}

/// What each performance mode means here, from Islet's `Performance.cs`.
pub struct Profile {
    /// Multiplies how long the springs take.
    pub quick: f64,
    pub open_after: Duration,
    pub close_after: Duration,
    /// Bars that move, rather than stand still.
    pub live_bars: bool,
    /// The open card at the screen's full rate, rather than half of it.
    pub full_rate: bool,
    pub lyrics: Style,
    /// The light when the timer ends.
    pub alert: Alert,
    /// The weather outside as a moving picture.
    pub scenes: bool,
}

impl Performance {
    pub fn profile(self) -> Profile {
        let ms = Duration::from_millis;
        let medium = Profile {
            quick: 1.0,
            open_after: ms(120),
            close_after: ms(160),
            live_bars: true,
            full_rate: false,
            lyrics: Style::Line,
            alert: Alert::Fade,
            scenes: false,
        };
        match self {
            Performance::Low => Profile { quick: 0.85, live_bars: false, lyrics: Style::None, alert: Alert::Flash, ..medium },
            Performance::Medium => medium,
            Performance::High => Profile {
                quick: 0.85,
                open_after: ms(80),
                close_after: ms(120),
                full_rate: true,
                lyrics: Style::Stage,
                alert: Alert::Bloom,
                scenes: true,
                ..medium
            },
        }
    }
}

/// What the island is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Midnight,
    Graphite,
    AlbumTint,
    Translucent,
    Glass,
}

/// Where the weather is looked up.
#[derive(Clone, Debug, PartialEq)]
pub struct Town {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Default,
    Hide,
    Show,
}

impl Rule {
    pub const ALL: [Rule; 3] = [Self::Default, Self::Hide, Self::Show];

    fn name(self) -> &'static str {
        match self {
            Rule::Default => "Default",
            Rule::Hide => "Hide",
            Rule::Show => "Show",
        }
    }
}

/// The keys that go with V for copied texts and S for screenshots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    Alt,
    WinAlt,
}

#[derive(Debug)]
pub struct Settings {
    /// How many times its usual size the island is.
    pub size: f64,
    /// Where its middle is, as a share of the screen's width.
    pub x: f64,
    pub edge: Edge,
    pub theme: Theme,
    /// The shape while nothing is happening, and while music plays.
    pub idle: Surface,
    pub music: Surface,
    /// The clock's look shows the weather in place of the date.
    pub clock_weather: bool,
    pub town: Option<Town>,
    pub fahrenheit: bool,
    pub scenes: bool,
    /// What's in the picture behind the clock. `None`: the weather itself.
    pub pet: Option<Pet>,
    pub performance: Performance,
    pub show_lyrics: bool,
    /// Leave to ask the internet for anything.
    pub online: bool,
    /// Another song shows its cover and name for a moment.
    pub show_next_song: bool,
    /// Says when rain or snow is about to start.
    pub rain_warning: bool,
    /// Looks for the song's own cover when the player gives none, or only a video's picture.
    pub find_covers: bool,
    /// How long a paused song keeps its pill. `None`: until its player closes.
    pub rest_after: Option<Duration>,
    pub hours24: bool,
    pub real_bars: bool,
    pub allowed: Allowed,
    pub show_volume: bool,
    pub take_volume_keys: bool,
    pub scroll_volume: bool,
    /// Scrolling changes the player's own volume, not the PC's.
    pub scroll_player: bool,
    pub hide_in_fullscreen: bool,
    /// The full-screen player comes while music plays and nobody's at the PC.
    pub screensaver: bool,
    /// How long nobody has to be there for that.
    pub screensaver_minutes: u32,
    /// Notifications come out of the island.
    pub show_notices: bool,
    /// What they say too, not only who they're from.
    pub show_message: bool,
    /// The island takes them over, so Windows' own pop-up goes.
    pub hide_popups: bool,
    /// They wait while Windows' Do Not Disturb is on.
    pub follow_quiet: bool,
    /// For each `alerts::App`.
    pub notice_from: [bool; 4],
    /// How much was listened to today, on the clock's card, and a notice in the evening.
    pub daily_summary: bool,
    /// Look online for covers the listening page misses.
    pub find_stats_covers: bool,
    /// Keeps text that's copied, for this many hours.
    pub keep_clips: bool,
    pub clip_hours: u32,
    /// Opens copied texts and screenshots from any app. `None`: off.
    pub shelf_keys: Option<Shortcut>,
    pub shelf: bool,
    /// New screenshots go on the shelf.
    pub catch_screenshots: bool,
    pub batteries: bool,
    pub timer_sound: bool,
    pub check_updates: bool,
    /// By themselves, once the island isn't being used.
    pub install_updates: bool,
    apps: Vec<(String, Rule)>,
}

impl Settings {
    /// `None` if the text isn't a settings file. Anything missing or unknown gets Islet's default.
    pub fn read(text: &str) -> Option<Self> {
        let all = parse(text)?;
        let on = |name: &str, default: bool| all.get(name).and_then(Value::as_bool).unwrap_or(default);
        let word = |name: &str| all.get(name).and_then(Value::as_str).unwrap_or("");
        let show_volume = on("ShowSystemStatus", true);
        // In Islet 0 minutes once meant off, before it had a switch.
        let away = all.get("ScreensaverMinutes").and_then(Value::as_i64).unwrap_or(5);
        Some(Self {
            size: match word("Size") {
                "Small" => 0.88,
                "Large" => 1.12,
                _ => 1.0,
            },
            x: all.get("IslandX").and_then(Value::as_f64).unwrap_or(0.5).clamp(0.0, 1.0),
            edge: [Edge::Bottom, Edge::Taskbar].into_iter().find(|e| e.name() == word("IslandEdge")).unwrap_or(Edge::Top),
            theme: match word("Theme") {
                "Graphite" => Theme::Graphite,
                "AlbumTint" => Theme::AlbumTint,
                "Translucent" => Theme::Translucent,
                "Glass" => Theme::Glass,
                _ => Theme::Midnight,
            },
            clock_weather: word("IdleMode") == "ClockWeather",
            town: town(&all),
            fahrenheit: on("UseFahrenheit", false),
            scenes: on("WeatherScene", true),
            pet: match word("ClockPicture") {
                "Cat" => Some(Pet::Cat),
                "Dog" => Some(Pet::Dog),
                _ => None,
            },
            idle: match word("IdleMode") {
                "Hide" => Surface::Hidden,
                "Clock" | "ClockWeather" => Surface::Clock,
                "Circle" => Surface::Circle,
                _ => Surface::TinyClock,
            },
            music: match word("MusicLook") {
                "Disc" => Surface::DiscMusic,
                "Small" => Surface::SmallMusic,
                "Tiny" => Surface::TinyMusic,
                "Line" => Surface::LineMusic,
                _ => Surface::Music,
            },
            performance: match word("Performance") {
                "Low" => Performance::Low,
                "High" => Performance::High,
                _ => Performance::Medium,
            },
            online: on("LookUpOnline", true),
            // They only come from the internet.
            show_lyrics: on("ShowLyrics", true) && on("LookUpOnline", true),
            find_covers: on("FindVideoArt", true) && on("LookUpOnline", true),
            rest_after: Some(all.get("IdleDelaySeconds").and_then(Value::as_i64).unwrap_or(15))
                .filter(|&s| s > 0)
                .map(|s| Duration::from_secs(s.min(86_400) as u64)),
            hours24: on("Use24HourClock", false),
            real_bars: on("RealAudioVisualizer", true),
            show_next_song: on("ShowNextSong", true),
            rain_warning: on("RainWarning", true),
            allowed: Allowed {
                spotify: on("SourceSpotify", true),
                apple_music: on("SourceAppleMusic", true),
                youtube_music: on("SourceYouTubeMusic", true),
                youtube: on("SourceYouTube", true),
                other_sites: on("SourceBrowsers", true),
                web_videos: on("ShowWebVideos", false),
                other_apps: on("SourceOtherApps", false),
            },
            show_volume,
            take_volume_keys: show_volume && on("ReplaceVolumePopup", true),
            scroll_volume: on("ScrollVolumeEnabled", true),
            scroll_player: word("ScrollTarget") != "System",
            hide_in_fullscreen: on("HideInFullscreen", true),
            screensaver: on("ScreensaverEnabled", away > 0),
            screensaver_minutes: if away > 0 { away.min(1_440) as u32 } else { 5 },
            show_notices: on("ShowNotifications", true),
            show_message: on("NotifyShowMessage", true),
            hide_popups: on("HideWindowsPopups", false),
            follow_quiet: on("FollowDoNotDisturb", true),
            notice_from: ["NotifyDiscord", "NotifyWhatsApp", "NotifyMessenger", "NotifyOtherApps"].map(|n| on(n, true)),
            daily_summary: on("DailyMusicSummary", true),
            find_stats_covers: on("FindStatsCovers", true) && on("LookUpOnline", true),
            keep_clips: on("ClipboardHistoryEnabled", true),
            clip_hours: all.get("ClipboardRetentionHours").and_then(Value::as_i64).unwrap_or(168).clamp(1, 87_600) as u32,
            shelf_keys: match word("ShelfShortcut") {
                "WinAlt" => Some(Shortcut::WinAlt),
                "Off" => None,
                _ => Some(Shortcut::Alt),
            },
            shelf: on("ShelfEnabled", true),
            catch_screenshots: on("CatchScreenshots", true),
            batteries: on("ShowDeviceBattery", true),
            timer_sound: on("TimerSound", true),
            check_updates: on("AutoUpdate", true),
            install_updates: on("AutoInstallUpdates", true),
            apps: all.get("FullscreenApps").and_then(Value::as_array).map_or(vec![], |apps| {
                let app = |app: &Value| Some((app["ProcessName"].as_str()?.to_string(), rule_of(app)));
                apps.iter().filter_map(app).collect()
            }),
        })
    }

    pub fn rule_for(&self, process: &str) -> Rule {
        self.apps.iter().find(|a| same(&a.0, process)).map_or(Rule::Default, |a| a.1)
    }

    pub fn hides_for(&self, process: &str) -> bool {
        match self.rule_for(process) {
            Rule::Default => self.hide_in_fullscreen,
            rule => rule == Rule::Hide,
        }
    }
}

/// One thing the island's own menu or the Settings window can change.
#[derive(Clone, Debug)]
pub enum Change {
    Idle(Surface),
    HideInFullscreen(bool),
    /// Where the island was let go: the edge, and how far along it.
    Place(Edge, f64),
    /// Or none, which turns the weather off.
    Town(Option<Town>),
    Rule(String, Rule),
    /// Any other setting, by its name in the file.
    Set(&'static str, Value),
}

/// The file's text with that changed and everything else kept. `None` if it isn't a settings file.
pub fn change(text: &str, change: Change) -> Option<String> {
    let mut all = parse(text)?;
    match change {
        Change::Idle(look) => {
            let name = match look {
                Surface::Hidden => "Hide",
                Surface::Clock => "Clock",
                Surface::Circle => "Circle",
                _ => "Notch",
            };
            all.insert("IdleMode".into(), name.into());
        }
        Change::Set(name, value) => _ = all.insert(name.into(), value),
        Change::HideInFullscreen(hide) => _ = all.insert("HideInFullscreen".into(), hide.into()),
        Change::Place(edge, x) => {
            all.insert("IslandEdge".into(), edge.name().into());
            all.insert("IslandX".into(), x.into());
        }
        Change::Town(town) => {
            let at = |of: fn(&Town) -> f64| town.as_ref().map_or(Value::Null, |t| of(t).into());
            all.insert("WeatherLatitude".into(), at(|t| t.latitude));
            all.insert("WeatherLongitude".into(), at(|t| t.longitude));
            all.insert("WeatherCity".into(), town.map_or(String::new(), |t| t.name).into());
        }
        Change::Rule(process, rule) => {
            let apps = all.entry("FullscreenApps").or_insert_with(|| json!([]));
            if !apps.is_array() {
                *apps = json!([]);
            }
            let apps = apps.as_array_mut()?;
            let known = apps.iter_mut().find(|a| a["ProcessName"].as_str().is_some_and(|name| same(name, &process)));
            match known {
                Some(app) => app["Rule"] = rule.name().into(),
                None => apps.push(json!({ "ProcessName": process, "DisplayName": process, "Rule": rule.name() })),
            }
        }
    }
    serde_json::to_string_pretty(&all).ok()
}

pub(crate) fn town(all: &Map<String, Value>) -> Option<Town> {
    let at = |name: &str, most: f64| all.get(name)?.as_f64().filter(|v| v.abs() <= most);
    let name = all.get("WeatherCity").and_then(Value::as_str).unwrap_or("").chars().take(100).collect();
    Some(Town { name, latitude: at("WeatherLatitude", 90.0)?, longitude: at("WeatherLongitude", 180.0)? })
}

pub(crate) fn rule_of(app: &Value) -> Rule {
    Rule::ALL.into_iter().find(|r| app["Rule"] == r.name()).unwrap_or(Rule::Default)
}

pub(crate) fn parse(text: &str) -> Option<Map<String, Value>> {
    serde_json::from_str(text.trim_start_matches('\u{FEFF}')).ok()
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNERS: &str = r#"{
        "HideInFullscreen": true,
        "FullscreenApps": [
            { "ProcessName": "RocketLeague", "DisplayName": "Rocket League", "Rule": "Default" },
            { "ProcessName": "vlc", "DisplayName": "VLC", "Rule": "Show" }
        ],
        "Size": "Small", "IslandX": 0.98, "IslandEdge": "Bottom", "MusicLook": "Small", "Performance": "High",
        "IdleMode": "Notch", "IdleDelaySeconds": 5, "SourceBrowsers": false, "WeatherCity": "Kathmandu"
    }"#;

    #[test]
    fn no_lyrics_without_leave_to_go_online() {
        let shows = |text| Settings::read(text).unwrap().show_lyrics;
        assert!(shows("{}"));
        assert!(!shows(r#"{ "ShowLyrics": false }"#));
        assert!(!shows(r#"{ "LookUpOnline": false }"#));
        let online = |text| Settings::read(text).unwrap().online;
        assert!(online("{}") && !online(r#"{ "LookUpOnline": false }"#));
        let covers = |text| Settings::read(text).unwrap().find_covers;
        assert!(covers("{}") && !covers(r#"{ "LookUpOnline": false }"#) && !covers(r#"{ "FindVideoArt": false }"#));
    }

    #[test]
    fn each_apps_notices_have_their_own_switch() {
        let s = Settings::read(r#"{ "NotifyWhatsApp": false, "HideWindowsPopups": true }"#).unwrap();
        assert_eq!(s.notice_from, [true, false, true, true]);
        assert!(s.hide_popups && s.show_notices && s.follow_quiet);
    }

    #[test]
    fn reads_islets_names_and_values() {
        let s = Settings::read(OWNERS).unwrap();
        assert_eq!((s.size, s.x, s.edge), (0.88, 0.98, Edge::Bottom));
        assert_eq!((s.idle, s.music, s.performance), (Surface::TinyClock, Surface::SmallMusic, Performance::High));
        assert_eq!(s.rest_after, Some(Duration::from_secs(5)));
        assert!(!s.allowed.other_sites && s.allowed.spotify);
    }

    #[test]
    fn reads_each_music_look() {
        for (name, shape) in [
            ("Pill", Surface::Music),
            ("Disc", Surface::DiscMusic),
            ("Small", Surface::SmallMusic),
            ("Tiny", Surface::TinyMusic),
            ("Line", Surface::LineMusic),
        ] {
            assert_eq!(Settings::read(&format!(r#"{{"MusicLook":"{name}"}}"#)).unwrap().music, shape, "{name}");
        }
    }

    #[test]
    fn the_screensaver_reads_as_islets_does() {
        let reads = |text| Settings::read(text).map(|s| (s.screensaver, s.screensaver_minutes)).unwrap();
        assert_eq!(reads("{}"), (true, 5));
        assert_eq!(reads(r#"{ "ScreensaverEnabled": false, "ScreensaverMinutes": 10 }"#), (false, 10));
        assert_eq!(reads(r#"{ "ScreensaverMinutes": 30 }"#), (true, 30));
        assert_eq!(reads(r#"{ "ScreensaverMinutes": 0 }"#), (false, 5));
        assert_eq!(reads(r#"{ "ScreensaverEnabled": true, "ScreensaverMinutes": 0 }"#), (true, 5));
    }

    #[test]
    fn missing_or_odd_values_get_islets_defaults_and_other_files_are_refused() {
        for text in ["{}", r#"{ "Size": 7, "IslandX": "left", "IdleMode": "New", "FullscreenApps": [3, {}] }"#] {
            let s = Settings::read(text).unwrap();
            assert_eq!((s.size, s.x, s.edge, s.theme), (1.0, 0.5, Edge::Top, Theme::Midnight));
            assert_eq!((s.idle, s.music, s.performance), (Surface::TinyClock, Surface::Music, Performance::Medium));
            assert_eq!(s.rest_after, Some(Duration::from_secs(15)));
            assert!(s.take_volume_keys && s.scroll_player && s.allowed.other_sites);
        }
        assert!(Settings::read("\u{FEFF}{}").is_some());
        assert_eq!(Settings::read(r#"{ "IdleDelaySeconds": 0 }"#).unwrap().rest_after, None);
        for text in ["", "[]", r#"{ "Size": "#] {
            assert!(Settings::read(text).is_none());
        }
    }

    #[test]
    fn places_and_towns_are_kept_as_islet_does() {
        let town = Town { name: "Pokhara".into(), latitude: 28.2, longitude: 83.98 };
        let text = change(OWNERS, Change::Place(Edge::Taskbar, 0.25)).unwrap();
        let text = change(&text, Change::Town(Some(town.clone()))).unwrap();
        let s = Settings::read(&text).unwrap();
        assert_eq!((s.edge, s.x, s.town), (Edge::Taskbar, 0.25, Some(town)));
        let s = Settings::read(&change(&text, Change::Town(None)).unwrap()).unwrap();
        assert_eq!(s.town, None);
        let odd = r#"{ "WeatherCity": "x", "WeatherLatitude": 912, "WeatherLongitude": 3 }"#;
        assert_eq!(Settings::read(odd).unwrap().town, None);
    }

    #[test]
    fn an_apps_rule_wins_over_the_switch() {
        let s = Settings::read(OWNERS).unwrap();
        assert!(s.hides_for("rocketleague") && s.hides_for("chrome") && !s.hides_for("VLC"));
        let off = change(OWNERS, Change::HideInFullscreen(false)).unwrap();
        let off = change(&off, Change::Rule("ROCKETLEAGUE".into(), Rule::Hide)).unwrap();
        let s = Settings::read(&off).unwrap();
        assert!(s.hides_for("RocketLeague") && !s.hides_for("chrome"));
    }

    #[test]
    fn a_change_keeps_what_the_island_does_not_know() {
        let text = change(OWNERS, Change::Idle(Surface::Hidden)).unwrap();
        let text = change(&text, Change::Rule("game".into(), Rule::Show)).unwrap();
        let (before, after) = (parse(OWNERS).unwrap(), parse(&text).unwrap());
        assert_eq!(after["IdleMode"], "Hide");
        assert_eq!(after["WeatherCity"], "Kathmandu");
        assert_eq!(after["FullscreenApps"][0], before["FullscreenApps"][0]);
        assert_eq!(after["FullscreenApps"][2]["ProcessName"], "game");
        assert_eq!(before.len(), after.len());
        assert!(change("oops", Change::Idle(Surface::Clock)).is_none());
    }
}
