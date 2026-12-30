//! Which player to follow, and which browser tabs are only previews. From Islet's
//! `MediaController.cs` and `BrowserPreviews.cs`.
//!
//! shortcut: YouTube's songs are known by their title and channel alone. A plain "Artist - Song" on
//! someone else's channel isn't; that would need an online lookup first, in `net.rs`.

use crate::lyrics::plain;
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

/// Which site is playing and its name, from its tab's title. `None` when the title doesn't say.
pub fn site_of(window: &str, artist: &str) -> Option<(Site, &'static str)> {
    const OTHERS: [(&str, &str); 7] = [
        ("apple music", "Apple Music Web"),
        ("soundcloud", "SoundCloud"),
        ("spotify", "Spotify Web"),
        ("deezer", "Deezer"),
        ("tidal", "TIDAL"),
        ("bandcamp", "Bandcamp"),
        ("amazon music", "Amazon Music"),
    ];
    let window = window.to_lowercase();
    let has = |text: &str| window.contains(text);
    if has("youtube music") {
        Some((Site::YouTubeMusic, "YouTube Music"))
    } else if has("- youtube") || has("– youtube") {
        Some((Site::YouTube, "YouTube"))
    } else if has("- twitch") || has("– twitch") {
        Some((Site::Twitch, "Twitch"))
    } else if let Some((_, name)) = OTHERS.into_iter().find(|o| has(o.0)) {
        Some((Site::Other, name))
    } else {
        // Spotify's web player names its tab "Song • Artist" while it plays.
        let spotify = !artist.is_empty() && has(&format!(" • {}", artist.to_lowercase()));
        spotify.then_some((Site::Other, "Spotify Web"))
    }
}

/// Whether a video says it's a song: an official video, audio or lyric video, or one from an artist's
/// or a label's channel. Also a long mix, album or playlist.
fn is_song(channel: &str, title: &str, length: Duration) -> bool {
    const KINDS: [&str; 6] = ["video", "audio", "visualizer", "visualiser", "lyric", "mv"];
    const IN_BRACKETS: [&str; 7] = ["lyric", "lyrics", "audio", "visualizer", "visualiser", "mv", "m/v"];
    const LABELS: [&str; 8] = ["records", "recordings", "music group", "musicgroup", "label", "labels", "lyric", "lyrics"];
    const CURATORS: [&str; 16] = [
        "colors", "colorsxstudios", "lyrical lemonade", "7clouds", "trap nation", "chill nation", "mrsuicidesheep",
        "majestic casual", "proximity", "the vibe guide", "nocopyrightsounds", "mahogany", "sofar sounds", "kexp",
        "npr music", "genius",
    ];
    let (channel, title) = (channel.trim().to_lowercase(), title.trim().to_lowercase());

    let solid: String = title.chars().filter(|c| !c.is_whitespace()).collect();
    let official = solid.split("official").skip(1).any(|after| {
        let after = ["music", "hd", "4k"].iter().find_map(|w| after.strip_prefix(w)).unwrap_or(after);
        KINDS.iter().any(|k| after.starts_with(k))
    });
    let marked = solid.split(['(', '[']).skip(1).any(|b| b.split([')', ']']).next().is_some_and(|b| IN_BRACKETS.contains(&b)));
    let lyrics = solid.contains("lyricvideo") || solid.contains("lyricsvideo");

    let from_artist = channel.ends_with("vevo") || channel.ends_with("- topic");
    let title = title.replace(['–', '—'], "-");
    let halves = title.split_once(" - ");
    let from_label = LABELS.iter().any(|l| channel.ends_with(l)) || CURATORS.contains(&channel.as_str());
    let own = halves.is_some_and(|(left, right)| names(left, &channel) || names(right, &channel));
    let song = official || marked || lyrics || from_artist || own || from_label && halves.is_some();
    song || is_long_mix(&title, length.as_secs_f64())
}

/// Many songs in one video, going by its title in small letters and its length in seconds.
pub(crate) fn is_long_mix(title: &str, seconds: f64) -> bool {
    const LONG: [&str; 14] = [
        "full album", "album stream", "mix", "mixtape", "playlist", "compilation", "nonstop", "non-stop", "megamix",
        "greatest hits", "best of", "songs", "hits", "concert",
    ];
    let whole_word = |word: &str| {
        title.match_indices(word).any(|(at, _)| {
            !title[..at].ends_with(char::is_alphanumeric) && !title[at + word.len()..].starts_with(char::is_alphanumeric)
        })
    };
    seconds >= 600.0 && LONG.iter().any(|w| whole_word(w))
}

/// Whether that channel is one of these artists: "SZA ft. Travis Scott", "Mark Ronson & Bruno Mars".
fn names(artists: &str, channel: &str) -> bool {
    let owner = ["official", "music", "vevo", "channel", "tv"].iter().fold(channel.to_string(), |c, w| c.replace(w, ""));
    let owner = plain(&owner);
    let joined = [" ft. ", " ft ", " feat. ", " feat ", " featuring ", " with ", " and ", " x ", "&"];
    let artists = joined.iter().fold(artists.to_string(), |a, w| a.replace(w, ","));
    owner.chars().count() >= 2 && artists.split(',').any(|a| plain(a) == owner)
}

/// How long anything from the web plays before it's shown.
const SETTLE: Duration = Duration::from_secs(5);
/// How long it plays first when it isn't the page in front.
const NOT_ON_SCREEN: Duration = Duration::from_secs(30);

/// How long after a new length its title may still come.
const LENGTH_SETTLES: Duration = Duration::from_secs(3);

/// What a browser tab says it's playing.
pub struct Playing<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    pub length: Duration,
    /// The title of the browser window showing it, if one is.
    pub window: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    Yes,
    /// Not this, but the song shown before it.
    Last,
    /// Not yet, or never. If it only has to play longer first, when to ask again.
    No(Option<Instant>),
}

/// One browser player, and whether it's worth showing yet. Hovering over a video or scrolling a
/// feed plays things that aren't music you chose.
#[derive(Default)]
pub struct Tab {
    playing_since: Option<Instant>,
    title: Option<String>,
    album: String,
    site: Option<Site>,
    pub site_name: Option<&'static str>,
    music: bool,
    /// A video, but of a song.
    pub song: bool,
    cover_seen: bool,
    on_screen: bool,
    accepted: bool,
    /// The title of what it showed last, unless that's gone.
    shown: Option<String>,
    length: Duration,
    length_since: Option<Instant>,
    /// A video under the pointer gave its title, and nothing else, while the song shown goes on.
    hovered: bool,
}

impl Tab {
    /// Whether it began only just now. Its page's title can be a moment behind.
    pub fn is_new(&self, now: Instant) -> bool {
        self.playing_since.is_some_and(|since| now < since + SETTLE)
    }

    /// `cover` tells whether the cover is square, or `None` if there isn't one. It's only asked
    /// for when it matters, as reading it is slow.
    pub fn learn(&mut self, now: Instant, playing: bool, what: &Playing, cover: impl FnOnce() -> Option<bool>) {
        self.playing_since = if playing { self.playing_since.or(Some(now)) } else { None };
        self.on_screen = what.window.is_some();
        if let Some((site, name)) = what.window.and_then(|w| site_of(w, what.artist)) {
            (self.site, self.site_name) = (Some(site), Some(name));
        }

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
        // Every time, as the length often arrives after the title.
        let after_a_song = self.song;
        self.song = self.site != Some(Site::Twitch) && is_song(what.artist, what.title, what.length);
        if self.length != what.length || self.length_since.is_none() {
            (self.length, self.length_since) = (what.length, Some(now));
        }
        // A real next song brings its own length, within a moment before or after its title. YouTube
        // leaves the wrong title there even once the pointer has moved on.
        let steady = !self.length.is_zero() && self.length_since.is_some_and(|since| now >= since + LENGTH_SETTLES);
        let another = self.shown.as_deref().is_some_and(|shown| shown != what.title);
        let was_hovered = std::mem::replace(&mut self.hovered, another && steady && !self.on_screen);

        // Another video in the same tab, and not the page in front: perhaps a preview, so wait again.
        // One song after another is a playlist.
        if self.shown.is_some() && !another || was_hovered && !self.hovered && self.song {
            self.accepted = true;
        } else if self.hovered || !(after_a_song && self.song) && new_title && self.title.is_some() && !self.on_screen && !named_album {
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

    pub fn may_show(&mut self, now: Instant, allowed: Allowed) -> Shows {
        let shows = self.settled(now, allowed);
        match shows {
            Shows::Yes => self.shown.clone_from(&self.title),
            _ if self.hovered && self.shown.is_some() => return Shows::Last,
            _ => self.shown = None,
        }
        shows
    }

    fn settled(&mut self, now: Instant, allowed: Allowed) -> Shows {
        if !allowed.site(self.site, self.music || self.song) {
            self.accepted = false;
            return Shows::No(None);
        }
        let trusted = self.accepted || self.site == Some(Site::YouTubeMusic) || !self.album.trim().is_empty();
        if !trusted {
            // One that stopped when the pointer moved on isn't left behind as paused music.
            let Some(since) = self.playing_since else { return Shows::No(None) };
            let wait = match self.on_screen {
                true if self.song => Duration::ZERO,
                true => SETTLE,
                false => NOT_ON_SCREEN,
            };
            if now < since + wait {
                return Shows::No(Some(since + wait));
            }
        }
        self.accepted = true;
        Shows::Yes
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
            assert_eq!(site_of(window, artist).map(|s| s.0), site, "{window}");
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
        tab.may_show(start + Duration::from_secs(second), allowed) == Shows::Yes
    }

    #[test]
    fn a_video_in_front_waits_5_seconds_and_one_behind_waits_30() {
        for (window, wait) in [(Some("Clip - Site - Brave"), 5), (None, 30)] {
            let (mut tab, start) = (Tab::default(), Instant::now());
            tab.learn(start, true, &Playing { title: "Clip", artist: "Someone", album: "", length: Duration::ZERO, window }, || Some(false));
            assert!(!shows(&mut tab, start, wait - 1, ALL));
            assert_eq!(tab.may_show(start, ALL), Shows::No(Some(start + Duration::from_secs(wait))));
            assert!(shows(&mut tab, start, wait, ALL));
            // Once shown, it stays when paused.
            tab.learn(start, false, &Playing { title: "Clip", artist: "Someone", album: "", length: Duration::ZERO, window }, || Some(false));
            assert!(shows(&mut tab, start, wait, ALL));
        }
    }

    #[test]
    fn a_preview_that_stopped_never_shows_and_a_new_one_waits_again() {
        let (mut tab, start) = (Tab::default(), Instant::now());
        let clip = |title| Playing { title, artist: "Someone", album: "", length: Duration::ZERO, window: None };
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
        let song = |window, album| Playing { title: "Song", artist: "Artist", album, length: Duration::ZERO, window: Some(window) };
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
    fn knows_songs_from_other_videos() {
        for (channel, title, minutes) in [
            ("Fueled By Ramen", "Paramore: Still Into You [OFFICIAL VIDEO]", 3),
            ("ArcticMonkeysVEVO", "Arctic Monkeys - Do I Wanna Know? (Official Video)", 4),
            ("Some Uploader", "Tame Impala - Let It Happen (Lyrics)", 7),
            ("Some Uploader", "Frank Ocean - Nights [Lyric Video]", 5),
            ("Some Artist", "Song (Official HD Video)", 4),
            ("HYBE LABELS", "BTS (방탄소년단) 'Dynamite' Official MV", 3),
            ("Fleetwood Mac - Topic", "Dreams", 4),
            ("Radiohead Official", "Radiohead - Creep", 4),
            ("arcticmonkeysmusic", "Arctic Monkeys - 505", 4),
            ("SZA", "Love Galore - SZA ft. Travis Scott", 4),
            ("Bruno Mars", "Mark Ronson, Bruno Mars - Uptown Funk", 4),
            ("Atlantic Records", "Ed Sheeran – Shape of You", 4),
            ("7clouds", "Rihanna - Diamonds", 4),
            ("Zinhos", "𝐍𝐎𝐓𝐇𝐈𝐍𝐆 𝐒𝐓𝐀𝐘𝐒 // indie playlist", 62),
            ("Lofi Girl", "lofi hip hop mix - beats to relax/study to", 60),
        ] {
            assert!(is_song(channel, title, Duration::from_secs(minutes * 60)), "{title}");
        }
        for (channel, title, minutes) in [
            ("Mrwhosetheboss", "I bought the cheapest smartphones on the planet.", 20),
            ("Some Vlogger", "Reacting to the new Drake video", 12),
            ("Some Reviewer", "Radiohead - Kid A album review", 9),
            ("Some Reviewer", "Mark Ronson & Bruno Mars - Uptown Funk REACTION", 12),
            ("COLORS", "Behind the scenes at our studio", 5),
            ("Rockstar Games", "Grand Theft Auto VI - Official Trailer", 2),
            ("Some Baker", "How to mix dough", 5),
            ("Some Vlogger", "Mixed feelings about my 2 hour road trip", 120),
            ("", "", 0),
        ] {
            assert!(!is_song(channel, title, Duration::from_secs(minutes * 60)), "{title}");
        }
    }

    #[test]
    fn a_music_video_in_front_shows_at_once() {
        let (mut tab, start) = (Tab::default(), Instant::now());
        let title = "Paramore: Still Into You [OFFICIAL VIDEO]";
        let window = Some("(1) Paramore: Still Into You [OFFICIAL VIDEO] - YouTube - Brave");
        let video = Playing { title, artist: "Fueled By Ramen", album: "", length: Duration::from_secs(217), window };
        tab.learn(start, true, &video, || Some(false));
        assert!(shows(&mut tab, start, 0, ALLOWED));
        assert!(!shows(&mut tab, start, 5, Allowed { youtube: false, ..ALLOWED }));
    }

    #[test]
    fn pointing_at_another_video_keeps_the_song() {
        let (mut tab, start) = (Tab::default(), Instant::now());
        let mut look = |second, title, artist, seconds, window| {
            let now = start + Duration::from_secs(second);
            let length = Duration::from_secs(seconds);
            tab.learn(now, true, &Playing { title, artist, album: "", length, window }, || Some(false));
            tab.may_show(now, ALLOWED)
        };
        const PRINCE: &str = "Prince - Topic";
        const HALLELUJAH: &str = "Jeff Buckley - Hallelujah (Official Video)";
        // As Brave reported it: only the title changes, and stays wrong afterwards.
        assert_eq!(look(0, "Purple Rain", PRINCE, 521, Some("Purple Rain - YouTube - Brave")), Shows::Yes);
        assert_eq!(look(20, HALLELUJAH, "jeffbuckleyVEVO", 521, None), Shows::Last);
        assert_eq!(look(25, "ignorance - paramore cover", "haydenli", 521, None), Shows::Last);
        assert_eq!(look(90, HALLELUJAH, "jeffbuckleyVEVO", 521, None), Shows::Last);
        assert_eq!(look(95, "Purple Rain", PRINCE, 521, None), Shows::Yes);
        // Opening one shows it, whichever comes first.
        assert_eq!(look(100, HALLELUJAH, "jeffbuckleyVEVO", 521, Some("Jeff Buckley - Hallelujah (Official Video) - YouTube")), Shows::Yes);
        // The next song of a playlist behind: its length after its title, then before it.
        assert_eq!(look(200, HALLELUJAH, "jeffbuckleyVEVO", 422, None), Shows::Yes);
        assert_eq!(look(600, "Creep", "Radiohead - Topic", 422, None), Shows::Last);
        assert_eq!(look(601, "Creep", "Radiohead - Topic", 238, None), Shows::Yes);
        assert_eq!(look(839, "Creep", "Radiohead - Topic", 295, None), Shows::Yes);
        assert_eq!(look(840, "No Surprises", "Radiohead - Topic", 295, None), Shows::Yes);
        // Going to a video that's no song ends it.
        assert_eq!(look(900, "A tour diary", "Radiohead", 700, Some("A tour diary - YouTube")), Shows::No(None));
        assert_eq!(look(910, "Another diary", "Radiohead", 700, None), Shows::No(None));
    }

    #[test]
    fn the_next_song_in_a_tab_behind_shows_at_once_but_another_video_waits() {
        let (mut tab, start) = (Tab::default(), Instant::now());
        let video = |title| Playing { title, artist: "Paramore", album: "", length: Duration::ZERO, window: None };
        tab.learn(start, true, &video("Misery Business [OFFICIAL VIDEO]"), || Some(false));
        assert!(!shows(&mut tab, start, 29, ALL) && shows(&mut tab, start, 30, ALL));
        tab.learn(start + Duration::from_secs(200), true, &video("Still Into You [OFFICIAL VIDEO]"), || Some(false));
        assert!(shows(&mut tab, start, 200, ALL));
        tab.learn(start + Duration::from_secs(400), true, &video("A tour diary"), || Some(false));
        assert!(!shows(&mut tab, start, 401, ALL));
    }

    #[test]
    fn a_late_cover_is_asked_for_again() {
        let (mut tab, start) = (Tab::default(), Instant::now());
        let song = Playing { title: "Song", artist: "Artist", album: "", length: Duration::ZERO, window: Some("Song on SoundCloud") };
        let sites = Allowed { other_sites: true, ..ALLOWED };
        tab.learn(start, true, &song, || None);
        assert!(!shows(&mut tab, start, 9, sites));
        tab.learn(start, true, &song, || Some(true));
        assert!(shows(&mut tab, start, 9, sites));
        tab.learn(start, true, &song, || panic!("already known"));
    }
}
