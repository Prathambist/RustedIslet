//! Which player to follow, and which browser tabs are only previews. From Islet's
//! `MediaController.cs` and `BrowserPreviews.cs`.
//!
//! shortcut: YouTube's ordinary music videos aren't shown, as knowing them needs an online lookup;
//! that would go in `net.rs`.

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Spotify,
    AppleMusic,
    Browser,
    Other,
}

/// Which places may show music.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Allowed {
    pub spotify: bool,
    pub apple_music: bool,
    pub youtube_music: bool,
    pub youtube: bool,
    pub other_sites: bool,
    pub web_videos: bool,
    pub other_apps: bool,
}

impl Allowed {
    pub fn source(self, source: Source) -> bool {
        match source {
            Source::Spotify => self.spotify,
            Source::AppleMusic => self.apple_music,
            Source::Browser => self.other_sites || self.youtube_music || self.youtube,
            Source::Other => self.other_apps,
        }
    }

    fn site(self, site: Option<Site>, music: bool) -> bool {
        match site {
            Some(Site::YouTubeMusic) => self.youtube_music,
            Some(Site::YouTube) => self.youtube && music,
            _ => self.other_sites && (music || self.web_videos),
        }
    }
}

/// The kind of player, its name, and the name of its program.
pub fn identify(app_id: &str) -> (Source, &str, &str) {
    let id = app_id.to_lowercase();
    if id.contains("spotify") {
        return (Source::Spotify, "Spotify", "Spotify");
    }
    if id.contains("applemusic") || id.starts_with("appleinc.") {
        return (Source::AppleMusic, "Apple Music", "AppleMusic");
    }
    // Firefox goes by a number.
    if id.contains("firefox") || id == "308046b0af4a39cb" {
        return (Source::Browser, "Firefox", "firefox");
    }
    let browsers = [
        ("msedge", "Edge"),
        ("chrome", "Chrome"),
        ("opera", "Opera"),
        ("brave", "Brave"),
        ("vivaldi", "Vivaldi"),
    ];
    if let Some((process, name)) = browsers.into_iter().find(|b| id.contains(b.0)) {
        return (Source::Browser, name, process);
    }
    let program = app_id.split('!').next().unwrap_or(app_id);
    let program = program.rsplit(['\\', '/']).next().unwrap_or(program);
    let program = program.rsplit_once('.').map_or(program, |(name, _)| name);
    (Source::Other, program, program)
}

/// Stays with the player being shown while it plays, else follows whichever plays, preferring
/// Windows' own pick. With nothing playing, keeps the last one.
pub fn pick<'a, T: PartialEq>(
    sessions: &'a [T],
    playing: impl Fn(&T) -> bool,
    shown: Option<&T>,
    current: Option<&T>,
) -> Option<&'a T> {
    let choose = |only_playing: bool| {
        let among = || sessions.iter().filter(|s| !only_playing || playing(s));
        among().find(|s| Some(*s) == shown).or_else(|| among().find(|s| Some(*s) == current)).or_else(|| among().next())
    };
    choose(true).or_else(|| choose(false))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    YouTubeMusic,
    YouTube,
    /// A streamer's square picture and name look like a cover and an artist, but it's never a song.
    Twitch,
    Other,
}

/// Which site is playing, from its tab's title. `None` when the title doesn't say.
pub fn site_of(window: &str, artist: &str) -> Option<Site> {
    let window = window.to_lowercase();
    let has = |text: &str| window.contains(text);
    if has("youtube music") {
        Some(Site::YouTubeMusic)
    } else if has("- youtube") || has("– youtube") {
        Some(Site::YouTube)
    } else if has("- twitch") || has("– twitch") {
        Some(Site::Twitch)
    } else if ["apple music", "soundcloud", "spotify", "deezer", "tidal", "bandcamp", "amazon music"].into_iter().any(has)
        // Spotify's web player names its tab "Song • Artist" while it plays.
        || !artist.is_empty() && has(&format!(" • {}", artist.to_lowercase()))
    {
        Some(Site::Other)
    } else {
        None
    }
}

/// How long anything from the web plays before it's shown.
const SETTLE: Duration = Duration::from_secs(5);
/// How long it plays first when it isn't the page in front.
const NOT_ON_SCREEN: Duration = Duration::from_secs(30);

/// What a browser tab says it's playing.
pub struct Playing<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    /// The title of the browser window showing it, if one is.
    pub window: Option<&'a str>,
}

/// One browser player, and whether it's worth showing yet. Hovering over a video or scrolling a
/// feed plays things that aren't music you chose.
#[derive(Default)]
pub struct Tab {
    playing_since: Option<Instant>,
    title: Option<String>,
    album: String,
    site: Option<Site>,
    music: bool,
    cover_seen: bool,
    on_screen: bool,
    accepted: bool,
}

impl Tab {
    /// `cover` tells whether the cover is square, or `None` if there isn't one. It's only asked
    /// for when it matters, as reading it is slow.
    pub fn learn(&mut self, now: Instant, playing: bool, what: &Playing, cover: impl FnOnce() -> Option<bool>) {
        self.playing_since = if playing { self.playing_since.or(Some(now)) } else { None };
        self.on_screen = what.window.is_some();
        self.site = what.window.and_then(|w| site_of(w, what.artist)).or(self.site);

        let new_title = self.title.as_deref() != Some(what.title);
        let named_album = !what.album.trim().is_empty();
        // A cover often arrives a moment after the title, so it's asked for until one does.
        if new_title || self.album != what.album || !self.music && !self.cover_seen {
            self.music = named_album || self.site == Some(Site::YouTubeMusic);
            self.cover_seen = false;
            if !self.music && !what.artist.trim().is_empty() {
                let square = cover();
                self.cover_seen = square.is_some();
                self.music = square == Some(true) && self.site != Some(Site::Twitch);
            }
        }
        // Another video in the same tab, and not the page in front: perhaps a preview, so wait again.
        if new_title && self.title.is_some() && !self.on_screen && !named_album {
            self.accepted = false;
            self.playing_since = self.playing_since.map(|_| now);
        }
        if new_title {
            self.title = Some(what.title.into());
        }
        if self.album != what.album {
            self.album = what.album.into();
        }
    }

    /// Whether to show it. If it only has to play longer first, also when to ask again.
    pub fn may_show(&mut self, now: Instant, allowed: Allowed) -> (bool, Option<Instant>) {
        if !allowed.site(self.site, self.music) {
            self.accepted = false;
            return (false, None);
        }
        let trusted = self.accepted || self.site == Some(Site::YouTubeMusic) || !self.album.trim().is_empty();
        if !trusted {
            // One that stopped when the pointer moved on isn't left behind as paused music.
            let Some(since) = self.playing_since else { return (false, None) };
            let shows_at = since + if self.on_screen { SETTLE } else { NOT_ON_SCREEN };
            if now < shows_at {
                return (false, Some(shows_at));
            }
        }
        self.accepted = true;
        (true, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_players() {
        for (id, expected) in [
            ("Spotify.exe", (Source::Spotify, "Spotify", "Spotify")),
            ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", (Source::Spotify, "Spotify", "Spotify")),
            ("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App", (Source::AppleMusic, "Apple Music", "AppleMusic")),
            ("MSEdge", (Source::Browser, "Edge", "msedge")),
            ("Chrome", (Source::Browser, "Chrome", "chrome")),
            ("Brave", (Source::Browser, "Brave", "brave")),
            ("308046B0AF4A39CB", (Source::Browser, "Firefox", "firefox")),
            ("vlc.exe", (Source::Other, "vlc", "vlc")),
        ] {
            assert_eq!(identify(id), expected);
        }
    }

    #[test]
    fn picks_the_right_player() {
        let pick = |sessions: &[&'static str], playing: &[&str], shown, current| {
            super::pick(sessions, |s| playing.contains(s), shown, current).copied()
        };
        // Keeps the shown player while it plays.
        assert_eq!(pick(&["yt", "sp"], &["yt", "sp"], Some(&"sp"), Some(&"yt")), Some("sp"));
        // Switches when it pauses and another plays.
        assert_eq!(pick(&["sp", "yt"], &["yt"], Some(&"sp"), Some(&"sp")), Some("yt"));
        // Prefers Windows' own pick among new players.
        assert_eq!(pick(&["yt", "ytm"], &["yt", "ytm"], Some(&"sp"), Some(&"ytm")), Some("ytm"));
        // Keeps paused music when nothing plays.
        assert_eq!(pick(&["yt", "sp"], &[], Some(&"sp"), Some(&"yt")), Some("sp"));
        // Falls back when the shown player closes.
        assert_eq!(pick(&["ytm", "yt"], &[], Some(&"sp"), Some(&"yt")), Some("yt"));
        assert_eq!(pick(&["ytm", "yt"], &[], Some(&"sp"), None), Some("ytm"));
        assert_eq!(pick(&[], &[], Some(&"sp"), None), None);
    }

    #[test]
    fn tells_the_site_from_its_tab() {
        for (window, artist, site) in [
            ("(3) Arctic Monkeys - Do I Wanna Know? (Official Video) - YouTube - Brave", "Arctic Monkeys", Some(Site::YouTube)),
            ("Let It Happen - YouTube Music - Google Chrome", "Tame Impala", Some(Site::YouTubeMusic)),
            ("Snooze • SZA - Brave", "SZA", Some(Site::Other)),
            ("Spotify – Web Player: Music for everyone - Microsoft Edge", "", Some(Site::Other)),
            ("xQc - Twitch - Google Chrome", "xQc", Some(Site::Twitch)),
            ("Some page - Brave", "Someone", None),
        ] {
            assert_eq!(site_of(window, artist), site, "{window}");
        }
    }

    const ALLOWED: Allowed = Allowed {
        spotify: true,
        apple_music: true,
        youtube_music: true,
        youtube: true,
        other_sites: false,
        web_videos: false,
        other_apps: false,
    };

    const ALL: Allowed = Allowed { other_sites: true, web_videos: true, ..ALLOWED };

    fn shows(tab: &mut Tab, start: Instant, second: u64, allowed: Allowed) -> bool {
        tab.may_show(start + Duration::from_secs(second), allowed).0
    }

    #[test]
    fn a_video_in_front_waits_5_seconds_and_one_behind_waits_30() {
        for (window, wait) in [(Some("Clip - Site - Brave"), 5), (None, 30)] {
            let (mut tab, start) = (Tab::default(), Instant::now());
            tab.learn(start, true, &Playing { title: "Clip", artist: "Someone", album: "", window }, || Some(false));
            assert!(!shows(&mut tab, start, wait - 1, ALL));
            assert_eq!(tab.may_show(start, ALL).1, Some(start + Duration::from_secs(wait)));
            assert!(shows(&mut tab, start, wait, ALL));
            // Once shown, it stays when paused.
            tab.learn(start, false, &Playing { title: "Clip", artist: "Someone", album: "", window }, || Some(false));
            assert!(shows(&mut tab, start, wait, ALL));
        }
    }

    #[test]
    fn a_preview_that_stopped_never_shows_and_a_new_one_waits_again() {
        let (mut tab, start) = (Tab::default(), Instant::now());
        let clip = |title| Playing { title, artist: "Someone", album: "", window: None };
        tab.learn(start, false, &clip("One"), || Some(false));
        assert!(!shows(&mut tab, start, 60, ALL));
        tab.learn(start, true, &clip("One"), || Some(false));
        assert!(shows(&mut tab, start, 30, ALL));
        tab.learn(start + Duration::from_secs(40), true, &clip("Two"), || Some(false));
        assert!(!shows(&mut tab, start, 41, ALL));
        assert!(shows(&mut tab, start, 70, ALL));
    }

    #[test]
    fn music_from_the_web_goes_by_its_site() {
        let start = Instant::now();
        let song = |window, album| Playing { title: "Song", artist: "Artist", album, window: Some(window) };
        // YouTube Music shows at once, even a song's video.
        let mut tab = Tab::default();
        tab.learn(start, true, &song("Song - YouTube Music - Brave", ""), || Some(false));
        assert!(shows(&mut tab, start, 0, ALLOWED));
        // YouTube shows songs but no other videos, even with web videos on.
        let mut tab = Tab::default();
        tab.learn(start, true, &song("Song - YouTube - Brave", ""), || Some(false));
        assert!(!shows(&mut tab, start, 60, ALL));
        let mut tab = Tab::default();
        tab.learn(start, true, &song("Song - YouTube - Brave", "Album"), || None);
        assert!(shows(&mut tab, start, 0, ALLOWED));
        // Other sites have their own switch, and Twitch is never music.
        let mut tab = Tab::default();
        tab.learn(start, true, &song("Song on SoundCloud", ""), || Some(true));
        assert!(!shows(&mut tab, start, 60, ALLOWED));
        assert!(shows(&mut tab, start, 60, Allowed { other_sites: true, ..ALLOWED }));
        let mut tab = Tab::default();
        tab.learn(start, true, &song("Artist - Twitch", ""), || Some(true));
        assert!(!shows(&mut tab, start, 60, Allowed { other_sites: true, ..ALLOWED }));
    }

    #[test]
    fn a_late_cover_is_asked_for_again() {
        let (mut tab, start) = (Tab::default(), Instant::now());
        let song = Playing { title: "Song", artist: "Artist", album: "", window: Some("Song on SoundCloud") };
        let sites = Allowed { other_sites: true, ..ALLOWED };
        tab.learn(start, true, &song, || None);
        assert!(!shows(&mut tab, start, 9, sites));
        tab.learn(start, true, &song, || Some(true));
        assert!(shows(&mut tab, start, 9, sites));
        tab.learn(start, true, &song, || panic!("already known"));
    }
}
