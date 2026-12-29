//! The settings file, with the same names and values as Islet's `AppSettings.cs`. Only what the
//! island uses is read. Changes are made to the file's own text, so the rest of it stays.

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
                ..medium
            },
        }
    }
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

#[derive(Debug)]
pub struct Settings {
    /// How many times its usual size the island is.
    pub size: f64,
    /// Where its middle is, as a share of the screen's width.
    pub x: f64,
    pub at_bottom: bool,
    /// The shape while nothing is happening, and while music plays.
    pub idle: Surface,
    pub music: Surface,
    pub performance: Performance,
    pub show_lyrics: bool,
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
        Some(Self {
            size: match word("Size") {
                "Small" => 0.88,
                "Large" => 1.12,
                _ => 1.0,
            },
            x: all.get("IslandX").and_then(Value::as_f64).unwrap_or(0.5).clamp(0.0, 1.0),
            // shortcut: "Taskbar" sits just above the taskbar until step 7 can dock in it.
            at_bottom: matches!(word("IslandEdge"), "Bottom" | "Taskbar"),
            idle: match word("IdleMode") {
                "Hide" => Surface::Hidden,
                "Clock" | "ClockWeather" => Surface::Clock,
                "Circle" => Surface::Circle,
                _ => Surface::TinyClock,
            },
            // shortcut: Islet's circle, tiny and line looks for music show as the nearest pill until they're built.
            music: match word("MusicLook") {
                "Small" | "Tiny" | "Line" => Surface::SmallMusic,
                _ => Surface::Music,
            },
            performance: match word("Performance") {
                "Low" => Performance::Low,
                "High" => Performance::High,
                _ => Performance::Medium,
            },
            // They only come from the internet.
            show_lyrics: on("ShowLyrics", true) && on("LookUpOnline", true),
            rest_after: Some(all.get("IdleDelaySeconds").and_then(Value::as_i64).unwrap_or(15))
                .filter(|&s| s > 0)
                .map(|s| Duration::from_secs(s.min(86_400) as u64)),
            hours24: on("Use24HourClock", false),
            real_bars: on("RealAudioVisualizer", true),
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
            show_notices: on("ShowNotifications", true),
            show_message: on("NotifyShowMessage", true),
            hide_popups: on("HideWindowsPopups", false),
            follow_quiet: on("FollowDoNotDisturb", true),
            notice_from: ["NotifyDiscord", "NotifyWhatsApp", "NotifyMessenger", "NotifyOtherApps"].map(|n| on(n, true)),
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
        assert_eq!((s.size, s.x, s.at_bottom), (0.88, 0.98, true));
        assert_eq!((s.idle, s.music, s.performance), (Surface::TinyClock, Surface::SmallMusic, Performance::High));
        assert_eq!(s.rest_after, Some(Duration::from_secs(5)));
        assert!(!s.allowed.other_sites && s.allowed.spotify);
    }

    #[test]
    fn missing_or_odd_values_get_islets_defaults_and_other_files_are_refused() {
        for text in ["{}", r#"{ "Size": 7, "IslandX": "left", "IdleMode": "New", "FullscreenApps": [3, {}] }"#] {
            let s = Settings::read(text).unwrap();
            assert_eq!((s.size, s.x, s.at_bottom), (1.0, 0.5, false));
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
