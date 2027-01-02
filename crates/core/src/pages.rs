//! What the Settings window offers: only settings the island already follows, under Islet's names.

use crate::settings::{Change, Rule, Town, parse, rule_of, town};
use serde_json::{Map, Value, json};

pub struct Page {
    pub name: &'static str,
    /// In Windows' own font of icons.
    pub icon: char,
    pub about: &'static str,
    pub groups: &'static [Group],
}

pub struct Group {
    pub name: &'static str,
    pub rows: &'static [Row],
}

pub struct Row {
    pub name: &'static str,
    pub about: &'static str,
    pub kind: Kind,
}

pub enum Kind {
    /// The setting, and what it is when the file doesn't say.
    Switch(&'static str, bool),
    /// The setting, its choices, and which of them it is when the file doesn't say.
    Choice(&'static str, &'static [(&'static str, Is)], usize),
    /// A choice for each app the file knows.
    Apps,
    AddApp,
    /// Where the weather is looked up.
    Town,
    StartAtSignIn,
    Update,
    ClearListening,
    /// What was copied, to search, copy again, pin and delete.
    Clips,
    ClearClips,
    /// A button that opens something.
    Open(&'static str, Place),
}

/// What a choice is in the file.
pub enum Is {
    /// The first is what's written. The others are Islet's looks that the island shows as this one.
    Word(&'static [&'static str]),
    Whole(i64),
    /// The nearest one is shown as chosen.
    Near(f64),
}

#[derive(Clone, Copy)]
pub enum Place {
    Data,
    /// Where the shelf keeps its own files.
    Shelf,
    Page(&'static str),
}

const fn switch(name: &'static str, about: &'static str, key: &'static str, usual: bool) -> Row {
    Row { name, about, kind: Kind::Switch(key, usual) }
}

const fn choice(name: &'static str, about: &'static str, key: &'static str, usual: usize, of: &'static [(&'static str, Is)]) -> Row {
    Row { name, about, kind: Kind::Choice(key, of, usual) }
}

/// The page that shows the listening history above its groups.
pub const LISTENING: &str = "Listening";
/// The one the island opens for what was copied.
pub const CLIPBOARD: &str = "Clipboard";

/// The page that says so when Windows has them switched off.
pub const NOTICES: &str = "Notifications";
/// Above its groups, and only then.
pub static NOTICES_OFF: Row = Row {
    name: "Notifications are off in Windows",
    about: "Nothing can show on the island until you turn them on.",
    kind: Kind::Open("Turn on", Place::Page("ms-settings:notifications")),
};

pub const PAGES: &[Page] = &[
    Page {
        name: "Island",
        icon: '\u{E7F4}',
        about: "How the island looks, where it sits, and what it shows when nothing's playing.",
        groups: &[
            Group {
                name: "Look",
                rows: &[
                    choice("Size", "", "Size", 1, &[
                        ("Small", Is::Word(&["Small"])),
                        ("Default", Is::Word(&["Default"])),
                        ("Large", Is::Word(&["Large"])),
                    ]),
                    choice("Theme", "Album tint and Glass use the cover's colour. With Album tint, the open music card shows the cover itself, blurred.", "Theme", 0, &[
                        ("Midnight", Is::Word(&["Midnight"])),
                        ("Graphite", Is::Word(&["Graphite"])),
                        ("Album tint", Is::Word(&["AlbumTint"])),
                        ("Translucent", Is::Word(&["Translucent"])),
                        ("Glass", Is::Word(&["Glass"])),
                    ]),
                    choice("While music plays", "The island's shape when it isn't open. The smallest ones make way for a timer.", "MusicLook", 0, &[
                        ("Pill with song name", Is::Word(&["Pill"])),
                        ("Circle with bars", Is::Word(&["Disc"])),
                        ("Small pill", Is::Word(&["Small"])),
                        ("Tiny", Is::Word(&["Tiny"])),
                        ("Line", Is::Word(&["Line"])),
                    ]),
                ],
            },
            Group {
                name: "Position",
                rows: &[
                    choice("Place on the screen", "Or hold the island for a second, then drag it.", "IslandEdge", 0, &[
                        ("Top", Is::Word(&["Top"])),
                        ("Bottom", Is::Word(&["Bottom"])),
                        ("In the taskbar", Is::Word(&["Taskbar"])),
                    ]),
                    choice("Place along the edge", "", "IslandX", 1, &[
                        ("Left", Is::Near(0.0)),
                        ("Middle", Is::Near(0.5)),
                        ("Right", Is::Near(1.0)),
                    ]),
                ],
            },
            Group {
                name: "When nothing is playing",
                rows: &[
                    choice("Idle look", "For the weather, choose your town on the Weather page.", "IdleMode", 0, &[
                        ("Tiny clock", Is::Word(&["Notch"])),
                        ("Clock", Is::Word(&["Clock"])),
                        ("Clock and weather", Is::Word(&["ClockWeather"])),
                        ("Circle", Is::Word(&["Circle"])),
                        ("Hide", Is::Word(&["Hide"])),
                    ]),
                    choice("Go idle after the music pauses for", "", "IdleDelaySeconds", 1, &[
                        ("5 seconds", Is::Whole(5)),
                        ("15 seconds", Is::Whole(15)),
                        ("1 minute", Is::Whole(60)),
                        ("Only when closed", Is::Whole(0)),
                    ]),
                    switch("24-hour clock", "", "Use24HourClock", false),
                ],
            },
        ],
    },
    Page {
        name: "Music",
        icon: '\u{E8D6}',
        about: "Which players the island follows, and lyrics.",
        groups: &[
            Group {
                name: "Players the island follows",
                rows: &[
                    switch("Spotify app", "", "SourceSpotify", true),
                    switch("Apple Music app", "", "SourceAppleMusic", true),
                    switch("YouTube Music", "In any browser.", "SourceYouTubeMusic", true),
                    switch("Music on YouTube", "Music videos, lyric videos and audio uploads.", "SourceYouTube", true),
                    switch(
                        "Other music in your browser",
                        "Spotify Web, SoundCloud, Apple Music on the web and more.",
                        "SourceBrowsers",
                        true,
                    ),
                    switch(
                        "Videos on other websites",
                        "A video shows once it has played for a few seconds, so previews stay off.",
                        "ShowWebVideos",
                        false,
                    ),
                    switch("Other apps", "Any other app that tells Windows what it plays.", "SourceOtherApps", false),
                ],
            },
            Group {
                name: "Lyrics and bars",
                rows: &[
                    switch("Synced lyrics", "Under the song when you open the island.", "ShowLyrics", true),
                    switch(
                        "Look songs up online",
                        "For lyrics and missing covers. The song's artist, title, album and length go to Better Lyrics and LRCLIB, and the artist and title to Apple's iTunes.",
                        "LookUpOnline",
                        true,
                    ),
                    switch(
                        "Bars that follow the sound",
                        "Off, they stand still, which is lighter.",
                        "RealAudioVisualizer",
                        true,
                    ),
                    switch("Show the next song's name", "When another song comes on, for a moment.", "ShowNextSong", true),
                ],
            },
        ],
    },
    Page {
        name: LISTENING,
        icon: '\u{E9D2}',
        about: "Your songs, kept for all time: what you played, who you played, and when. Videos don't count, and it's all kept on this PC.",
        groups: &[Group {
            name: "Summary",
            rows: &[
                switch(
                    "Daily music summary",
                    "How long you listened today, and to whom, on the idle island at 9 PM; on Sundays, the whole week.",
                    "DailyMusicSummary",
                    true,
                ),
                switch(
                    "Look for missing covers",
                    "Asks Apple for the pictures of songs that were played without one.",
                    "FindStatsCovers",
                    true,
                ),
                Row {
                    name: "Listening history",
                    about: "Kept for all time, on this PC. Clearing it keeps a copy beside it, in case.",
                    kind: Kind::ClearListening,
                },
            ],
        }],
    },
    Page {
        name: CLIPBOARD,
        icon: '\u{E77F}',
        about: "Text you copied. Click one to copy it again. With the keyboard, Enter copies, Space pins and Delete deletes.",
        groups: &[
            Group { name: "", rows: &[Row { name: "Your history", about: "", kind: Kind::Clips }] },
            Group {
                name: "Keeping it",
                rows: &[
                    switch(
                        "Keep a history of text you copy",
                        "Saved on this PC only, encrypted for your Windows account. Passwords copied from password managers are left out.",
                        "ClipboardHistoryEnabled",
                        true,
                    ),
                    choice(
                        "Keep copied text for",
                        "Each entry is deleted this long after it was copied. Pinned entries stay until you delete them.",
                        "ClipboardRetentionHours",
                        2,
                        &[
                            ("24 hours", Is::Whole(24)),
                            ("2 days", Is::Whole(48)),
                            ("7 days", Is::Whole(168)),
                            ("14 days", Is::Whole(336)),
                            ("30 days", Is::Whole(720)),
                        ],
                    ),
                    choice(
                        "Open with the keyboard",
                        "V opens your copied texts and S your screenshots, from any app. Enter pastes the chosen one.",
                        "ShelfShortcut",
                        0,
                        &[
                            ("Alt + V and Alt + S", Is::Word(&["Alt"])),
                            ("Win + Alt + V and Win + Alt + S", Is::Word(&["WinAlt"])),
                            ("Off", Is::Word(&["Off"])),
                        ],
                    ),
                    Row { name: "Clear the history", about: "Deletes every entry.", kind: Kind::ClearClips },
                ],
            },
        ],
    },
    Page {
        name: "File shelf",
        icon: '\u{E8B7}',
        about: "Park files on the island, and drag them out again where you need them.",
        groups: &[Group {
            name: "",
            rows: &[
                switch(
                    "Keep files dropped on the island",
                    "Drag files onto the island to park them, then drag them out into any app or folder. The shelf remembers where your files are rather than copying them.",
                    "ShelfEnabled",
                    true,
                ),
                switch(
                    "Put new screenshots on the shelf",
                    "Screenshots from Win+Shift+S drop out of the island; drag one straight into a chat. They leave the shelf after 24 hours; the files stay in your Screenshots folder.",
                    "CatchScreenshots",
                    true,
                ),
                Row {
                    name: "Shelf folder",
                    about: "Images and links dropped from a web page are saved here.",
                    kind: Kind::Open("Open", Place::Shelf),
                },
            ],
        }],
    },
    Page {
        name: NOTICES,
        icon: '\u{EA8F}',
        about: "Messages that come out of the island, which apps they come from, and quiet times.",
        groups: &[
            Group {
                name: "On the island",
                rows: &[
                    switch("Show notifications on the island", "", "ShowNotifications", true),
                    switch("Show message text", "Off shows only who it's from.", "NotifyShowMessage", true),
                    switch(
                        "Hide Windows' own pop-ups",
                        "Those the island shows won't be in Windows' notification centre afterwards.",
                        "HideWindowsPopups",
                        false,
                    ),
                    switch(
                        "Wait during Do Not Disturb",
                        "While it's on, notifications stay in Windows' notification centre.",
                        "FollowDoNotDisturb",
                        true,
                    ),
                ],
            },
            Group {
                name: "Apps",
                rows: &[
                    switch("Discord", "", "NotifyDiscord", true),
                    switch("WhatsApp", "", "NotifyWhatsApp", true),
                    switch("Messenger", "", "NotifyMessenger", true),
                    switch("Other apps", "Mail, calendars, your browser, Windows itself and the rest.", "NotifyOtherApps", true),
                ],
            },
        ],
    },
    Page {
        name: "Sound and devices",
        icon: '\u{E767}',
        about: "Changing the volume from the island, and what it shows about your devices.",
        groups: &[
            Group {
                name: "Volume",
                rows: &[
                    switch("Scroll over the island to change the volume", "", "ScrollVolumeEnabled", true),
                    choice(
                        "Scrolling controls",
                        "For web players, the player's volume is the whole browser's.",
                        "ScrollTarget",
                        0,
                        &[("Player volume", Is::Word(&["Spotify"])), ("System volume", Is::Word(&["System"]))],
                    ),
                ],
            },
            Group {
                name: "Shown on the island",
                rows: &[
                    switch("Volume, brightness and device changes", "", "ShowSystemStatus", true),
                    switch(
                        "Replace Windows' volume pop-up",
                        "Only with the switch above on.",
                        "ReplaceVolumePopup",
                        true,
                    ),
                    switch(
                        "Wireless device batteries",
                        "When they connect, and a warning at 20% and 10%.",
                        "ShowDeviceBattery",
                        true,
                    ),
                    switch("Sound when the timer ends", "", "TimerSound", true),
                ],
            },
        ],
    },
    Page {
        name: "Weather",
        icon: '\u{E706}',
        about: "The weather on the clock, and when you open the island.",
        groups: &[
            Group {
                name: "Your town",
                rows: &[
                    Row {
                        name: "",
                        about: "Open-Meteo gets the name you type here, and then the town's place, to about a kilometre.",
                        kind: Kind::Town,
                    },
                    switch("Warn me before it rains", "Also before snow, once it's under an hour away.", "RainWarning", true),
                ],
            },
            Group {
                name: "How it looks",
                rows: &[
                    switch(
                        "Moving picture behind the clock",
                        "Behind the open clock on days without music. With Performance on High it moves, and is behind the Clock and weather look too.",
                        "WeatherScene",
                        true,
                    ),
                    choice("What the picture shows", "The cat and the dogs have your weather too.", "ClockPicture", 0, &[
                        ("Weather", Is::Word(&["Weather"])),
                        ("Cat by the fire", Is::Word(&["Cat"])),
                        ("Dogs in a meadow", Is::Word(&["Dog"])),
                    ]),
                    switch("Fahrenheit", "", "UseFahrenheit", false),
                ],
            },
        ],
    },
    Page {
        name: "Full screen",
        icon: '\u{E740}',
        about: "When the island steps aside for games, videos and slide shows, and the screensaver.",
        groups: &[
            Group {
                name: "",
                rows: &[switch(
                    "Hide the island when an app is full screen",
                    "Applies to every app set to Default below.",
                    "HideInFullscreen",
                    true,
                )],
            },
            Group {
                name: "Screensaver",
                rows: &[
                    switch(
                        "Screensaver when you're away",
                        "The song fills the screen. It starts only while music plays. With Performance on Low, nothing full screen is drawn.",
                        "ScreensaverEnabled",
                        true,
                    ),
                    choice("Starts after", "", "ScreensaverMinutes", 1, &[
                        ("2 minutes", Is::Whole(2)),
                        ("5 minutes", Is::Whole(5)),
                        ("10 minutes", Is::Whole(10)),
                    ]),
                ],
            },
            Group {
                name: "Apps with their own rule",
                rows: &[
                    Row { name: "", about: "None yet. Add one here, or right-click the tray icon while it's full screen.", kind: Kind::Apps },
                    Row { name: "Add an app", about: "Its program's name, like vlc or chrome.", kind: Kind::AddApp },
                ],
            },
        ],
    },
    Page {
        name: "General",
        icon: '\u{E713}',
        about: "Performance, starting with Windows, and updates.",
        groups: &[
            Group {
                name: "",
                rows: &[
                    choice(
                        "Performance",
                        "Low has no lyrics or moving bars. High is the smoothest, with the full lyrics view.",
                        "Performance",
                        1,
                        &[
                            ("Low", Is::Word(&["Low"])),
                            ("Medium", Is::Word(&["Medium"])),
                            ("High", Is::Word(&["High"])),
                        ],
                    ),
                    Row { name: "Start when you sign in", about: "", kind: Kind::StartAtSignIn },
                ],
            },
            Group {
                name: "Updates",
                rows: &[
                    Row { name: "", about: "", kind: Kind::Update },
                    switch("Check for updates automatically", "When the island starts, and every hour.", "AutoUpdate", true),
                    switch(
                        "Install updates automatically",
                        "It waits until you're not using the island, which then restarts. Off, it tells you instead.",
                        "AutoInstallUpdates",
                        true,
                    ),
                ],
            },
            Group {
                name: "Help",
                rows: &[
                    Row { name: "Settings file", about: "", kind: Kind::Open("Open folder", Place::Data) },
                    Row {
                        name: "Rusted Islet on GitHub",
                        about: "Releases, the source, and where to report a problem.",
                        kind: Kind::Open("Open page", Place::Page("https://github.com/Prathambist/RustedIslet")),
                    },
                ],
            },
        ],
    },
];

/// Each page's rows that have all of the words, in their name, what they're about, their choices, or their
/// group's or page's name.
pub fn find(query: &str) -> Vec<(&'static Page, Vec<&'static Row>)> {
    let query = query.to_lowercase();
    let has = |page: &Page, group: &Group, row: &Row| {
        let choices = if let Kind::Choice(_, choices, _) = row.kind { choices } else { &[] };
        let texts = [page.name, group.name, row.name, row.about].into_iter().chain(choices.iter().map(|c| c.0));
        let all = texts.collect::<Vec<_>>().join("\n").to_lowercase();
        query.split_whitespace().all(|word| all.contains(word))
    };
    let rows = |page: &'static Page| {
        page.groups.iter().flat_map(move |g| g.rows.iter().filter(move |r| has(page, g, r))).collect::<Vec<_>>()
    };
    PAGES.iter().map(|page| (page, rows(page))).filter(|found| !found.1.is_empty()).collect()
}

/// The settings file as the window shows it.
pub struct Values(Map<String, Value>);

impl Values {
    pub fn read(text: &str) -> Self {
        Self(parse(text).unwrap_or_default())
    }

    pub fn town(&self) -> Option<Town> {
        town(&self.0)
    }

    pub fn word(&self, key: &str) -> &str {
        self.0.get(key).and_then(Value::as_str).unwrap_or("")
    }

    pub fn on(&self, key: &str, usual: bool) -> bool {
        self.0.get(key).and_then(Value::as_bool).unwrap_or(usual)
    }

    /// `None` for a value that isn't among the choices.
    pub fn chosen(&self, key: &str, choices: &[(&str, Is)], usual: usize) -> Option<usize> {
        let Some(value) = self.0.get(key) else { return Some(usual) };
        let near = |is: &Is| if let (Is::Near(at), Some(v)) = (is, value.as_f64()) { (at - v).abs() } else { f64::MAX };
        let nearest = choices.iter().map(|c| near(&c.1)).fold(f64::MAX, f64::min);
        choices.iter().position(|(_, is)| match is {
            Is::Word(words) => value.as_str().is_some_and(|v| words.contains(&v)),
            Is::Whole(number) => value.as_i64() == Some(*number),
            Is::Near(_) => nearest < f64::MAX && near(is) == nearest,
        })
    }

    /// Each app's process, the name to show, and its rule.
    pub fn apps(&self) -> Vec<(String, String, Rule)> {
        let apps = self.0.get("FullscreenApps").and_then(Value::as_array).into_iter().flatten();
        apps.filter_map(|app| {
            let process = app["ProcessName"].as_str()?.to_string();
            let shown = app["DisplayName"].as_str().filter(|n| !n.is_empty()).unwrap_or(&process).to_string();
            Some((process, shown, rule_of(app)))
        })
        .collect()
    }
}

pub fn set_switch(key: &'static str, on: bool) -> Change {
    Change::Set(key, on.into())
}

pub fn set_choice(key: &'static str, is: &Is) -> Change {
    Change::Set(key, match is {
        Is::Word(words) => words[0].into(),
        Is::Whole(number) => (*number).into(),
        Is::Near(number) => json!(number),
    })
}

/// A program's name as typed, the way Windows gives it: `C:\Games\Doom.exe` is `Doom`.
pub fn process_name(typed: &str) -> Option<String> {
    let name = typed.trim().trim_matches('"').rsplit(['\\', '/']).next()?;
    let end = name.len().saturating_sub(4);
    let name = if name.get(end..).is_some_and(|e| e.eq_ignore_ascii_case(".exe")) { &name[..end] } else { name };
    (!name.trim().is_empty()).then(|| name.trim().chars().take(100).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Settings, change};

    fn rows() -> impl Iterator<Item = &'static Row> {
        PAGES.iter().flat_map(|p| p.groups).flat_map(|g| g.rows)
    }

    /// What the island makes of the file once that's changed.
    fn means(change_to: Change) -> String {
        format!("{:?}", Settings::read(&change("{}", change_to).unwrap()).unwrap())
    }

    #[test]
    fn the_island_follows_every_row_and_shares_its_usual_value() {
        let usual = format!("{:?}", Settings::read("{}").unwrap());
        for row in rows() {
            match &row.kind {
                Kind::Switch(key, on) => {
                    assert_eq!(means(set_switch(key, *on)), usual, "{key}");
                    assert_ne!(means(set_switch(key, !on)), usual, "{key}");
                }
                Kind::Choice(key, choices, at) => {
                    let all: Vec<_> = choices.iter().map(|c| means(set_choice(key, &c.1))).collect();
                    assert_eq!(all[*at], usual, "{key}");
                    for (i, one) in all.iter().enumerate() {
                        assert!(!all[..i].contains(one), "{key} {i}");
                    }
                }
                _ => {}
            }
        }
    }

    #[test]
    fn every_choice_reads_back_as_chosen() {
        for row in rows() {
            let Kind::Choice(key, choices, usual) = &row.kind else { continue };
            assert_eq!(Values::read("{}").chosen(key, choices, *usual), Some(*usual));
            for (i, one) in choices.iter().enumerate() {
                let text = change("{}", set_choice(key, &one.1)).unwrap();
                assert_eq!(Values::read(&text).chosen(key, choices, *usual), Some(i), "{key}");
            }
        }
    }

    #[test]
    fn values_from_islet_show_as_what_the_island_makes_of_them() {
        let values = Values::read(r#"{ "MusicLook": "Tiny", "IslandX": 0.98, "IdleDelaySeconds": 30, "Size": 7 }"#);
        let chosen = |wanted: &str| {
            let row = rows().find_map(|r| match &r.kind {
                Kind::Choice(key, choices, usual) if *key == wanted => Some(values.chosen(key, choices, *usual).map(|i| choices[i].0)),
                _ => None,
            });
            row.unwrap()
        };
        assert_eq!(chosen("MusicLook"), Some("Tiny"));
        assert_eq!(chosen("IslandX"), Some("Right"));
        assert_eq!((chosen("IdleDelaySeconds"), chosen("Size")), (None, None));
    }

    #[test]
    fn searching_needs_every_word_and_looks_at_choices_and_groups() {
        let names = |query| find(query).iter().flat_map(|f| f.1.iter().map(|r| r.name)).collect::<Vec<_>>();
        assert_eq!(names("GLASS"), ["Theme"]);
        assert_eq!(names(" cover  missing "), ["Look songs up online", "Look for missing covers"]);
        assert!(names("discord").contains(&"Discord") && names("updates check").contains(&"Check for updates automatically"));
        assert!(names("no such thing").is_empty());
    }

    #[test]
    fn typed_names_become_process_names() {
        for (typed, name) in [(" vlc ", "vlc"), ("Chrome.EXE", "Chrome"), (r#""C:\Games\Doom 3.exe""#, "Doom 3"), ("é", "é")] {
            assert_eq!(process_name(typed).as_deref(), Some(name));
        }
        for nothing in ["", "  ", ".exe", r"C:\"] {
            assert_eq!(process_name(nothing), None);
        }
    }

    #[test]
    fn apps_are_listed_with_their_rule() {
        let text = change("{}", Change::Rule("vlc".into(), Rule::Show)).unwrap();
        assert_eq!(Values::read(&text).apps(), [("vlc".into(), "vlc".into(), Rule::Show)]);
        assert!(Values::read(r#"{ "FullscreenApps": [3, {}] }"#).apps().is_empty());
    }
}
