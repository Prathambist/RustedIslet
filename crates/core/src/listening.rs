//! What was listened to: what counts, plays, skips and sessions, and what a stretch of days adds up
//! to. The rules and names are those of Islet's `ListeningStats.cs`; the files are in `history.rs`.

use crate::date::{Date, Moment};
use crate::players::{Source, is_long_mix};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

/// Seconds, or how often, by name.
pub type Times = BTreeMap<String, f64>;
pub type Counts = BTreeMap<String, u32>;

/// A song counts as played after this many seconds, and one left sooner was skipped, unless that
/// was only flicking past.
const PLAY_AFTER: f64 = 30.0;
const SKIP_AT_LEAST: f64 = 3.0;
/// A pause this long ends a session.
const SESSION_BREAK: f64 = 5.0 * 60.0;
const BETWEEN: &str = " — ";

/// Between a song or album and its artist, in the files' names for them.
pub fn key(name: &str, artist: &str) -> String {
    if artist.is_empty() { name.into() } else { format!("{name}{BETWEEN}{artist}") }
}

/// The name and the artist, which is empty if there was none.
pub fn split(key: &str) -> (&str, &str) {
    key.rsplit_once(BETWEEN).unwrap_or((key, ""))
}

/// Something playing, as its player tells it.
#[derive(Clone, Copy)]
pub struct Track<'a> {
    pub source: Source,
    /// The player's name, which the island shows when there's no artist.
    pub player: &'a str,
    /// The website, if it's one that's known.
    pub site: Option<&'a str>,
    pub title: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    /// A video whose title says it's of a song.
    pub is_song: bool,
    /// Has a proper cover, not a video's picture.
    pub square_cover: bool,
    /// In seconds, or 0 if unknown.
    pub length: f64,
}

/// Whether it's a song: not a video, an advert, a long mix, or an edit of one.
pub fn counts(track: &Track) -> bool {
    const LONG: f64 = 15.0 * 60.0;
    let artist = if track.artist == track.player { "" } else { track.artist.trim() };
    match track.source {
        Source::Spotify | Source::AppleMusic => !artist.is_empty() && !track.title.trim().is_empty(),
        source => {
            let named = !track.album.trim().is_empty();
            let long = track.length > LONG || is_long_mix(&track.title.to_lowercase(), track.length);
            let odd = track.length > 0.0 && track.length < 40.0 || !named && (long || is_edit(track.title));
            if track.site == Some("Twitch") || source == Source::Browser && odd {
                return false;
            }
            named || !artist.is_empty() && (track.square_cover || track.is_song)
        }
    }
}

fn is_edit(title: &str) -> bool {
    let title = title.to_lowercase();
    ["sped up", "speed up", "slowed", "nightcore", "8d audio", "daycore"].iter().any(|w| title.contains(w))
}

/// One day, as its month's file has it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Day {
    pub seconds: f64,
    pub artists: Times,
    pub songs: Times,
    pub albums: Times,
    pub sources: Times,
    pub plays: Counts,
    pub skips: Counts,
    pub streaks: Counts,
    pub longest: f64,
    pub longest_start: Option<String>,
    /// Missing from days counted before hours were.
    pub hours: Option<[f64; 24]>,
}

impl Day {
    pub fn read(day: &Value) -> Self {
        let times = |name: &str| -> Times {
            let all = day[name].as_object().into_iter().flatten();
            all.filter_map(|(k, v)| Some((k.clone(), v.as_f64().filter(|s| *s >= 0.0)?))).collect()
        };
        let counts = |name: &str| -> Counts {
            let all = day[name].as_object().into_iter().flatten();
            all.filter_map(|(k, v)| Some((k.clone(), v.as_u64()?.min(u32::MAX.into()) as u32))).collect()
        };
        let hours = day["Hours"].as_array().map(|all| {
            let mut hours = [0.0; 24];
            for (to, from) in hours.iter_mut().zip(all) {
                *to = from.as_f64().unwrap_or(0.0).max(0.0);
            }
            hours
        });
        Self {
            seconds: day["Seconds"].as_f64().unwrap_or(0.0).max(0.0),
            artists: times("Artists"),
            songs: times("Songs"),
            albums: times("Albums"),
            sources: times("Sources"),
            plays: counts("Plays"),
            skips: counts("Skips"),
            streaks: counts("Streaks"),
            longest: day["LongestSession"].as_f64().unwrap_or(0.0).max(0.0),
            longest_start: day["LongestSessionStart"].as_str().map(Into::into),
            hours,
        }
    }

    pub fn write(&self) -> Value {
        json!({
            "Seconds": self.seconds,
            "Artists": self.artists,
            "Songs": self.songs,
            "Albums": self.albums,
            "Sources": self.sources,
            "Plays": self.plays,
            "Skips": self.skips,
            "Streaks": self.streaks,
            "LongestSession": self.longest,
            "LongestSessionStart": self.longest_start,
            "Hours": self.hours,
        })
    }

    /// Adds what was heard later on the same day, or on another.
    pub fn add(&mut self, more: &Day) {
        fn sum<T: Copy + Default + std::ops::AddAssign>(into: &mut BTreeMap<String, T>, from: &BTreeMap<String, T>) {
            for (key, value) in from {
                match into.get_mut(key) {
                    Some(had) => *had += *value,
                    None => _ = into.insert(key.clone(), *value),
                }
            }
        }
        self.seconds += more.seconds;
        sum(&mut self.artists, &more.artists);
        sum(&mut self.songs, &more.songs);
        sum(&mut self.albums, &more.albums);
        sum(&mut self.sources, &more.sources);
        sum(&mut self.plays, &more.plays);
        sum(&mut self.skips, &more.skips);
        for (song, streak) in &more.streaks {
            let most = self.streaks.entry(song.clone()).or_default();
            *most = (*most).max(*streak);
        }
        if more.longest > self.longest {
            (self.longest, self.longest_start) = (more.longest, more.longest_start.clone());
        }
        if let Some(from) = &more.hours {
            let into = self.hours.get_or_insert_default();
            into.iter_mut().zip(from).for_each(|(a, b)| *a += b);
        }
    }

    /// Takes a song out. Its hours aren't known apart from the rest, so they shrink in proportion.
    pub fn forget(&mut self, song: &str) -> bool {
        let Some(seconds) = self.songs.remove(song) else { return false };
        if let Some(hours) = self.hours.as_mut().filter(|_| self.seconds > 0.0) {
            let left = 1.0 - (seconds / self.seconds).min(1.0);
            hours.iter_mut().for_each(|h| *h *= left);
        }
        self.seconds = (self.seconds - seconds).max(0.0);
        let artist = split(song).1;
        if let Some(heard) = self.artists.get_mut(artist) {
            *heard -= seconds;
            if *heard < 1.0 {
                self.artists.remove(artist);
            }
        }
        for counts in [&mut self.plays, &mut self.skips, &mut self.streaks] {
            counts.remove(song);
        }
        true
    }

    pub fn top_artist(&self) -> Option<&str> {
        ranking(&self.artists).first().map(|a| a.0)
    }

    /// The most heard first.
    pub fn songs_by(&self, artist: &str) -> Vec<&str> {
        ranking(&self.songs).into_iter().map(|s| s.0).filter(|s| split(s).1 == artist).collect()
    }
}

/// The longest first.
fn ranking(times: &Times) -> Vec<(&str, f64)> {
    let mut all: Vec<_> = times.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    // Stable, so equals stay in the order of their names.
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    all
}

/// What was heard since the files were last written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Unsaved {
    pub days: BTreeMap<Date, Day>,
    /// Songs that came on, with their album, and the day.
    pub songs: BTreeMap<String, (String, Date)>,
    /// The pictures' files made for songs that had none.
    pub covers: BTreeMap<String, String>,
}

impl Unsaved {
    /// Puts back what couldn't be written, from before this.
    pub fn put_back(&mut self, earlier: Unsaved) {
        for (date, day) in earlier.days {
            self.days.entry(date).or_default().add(&day);
        }
        self.songs.extend(earlier.songs);
        self.covers.extend(earlier.covers);
    }
}

/// Follows what plays. Only this is kept in memory, never the history itself.
#[derive(Default)]
pub struct Listener {
    pub unsaved: Unsaved,
    /// The song and album last told of there, which needn't be again.
    told: (String, String),
    /// The song playing, for how long without a break, whether that's a play yet, and where in it it was.
    song: String,
    seconds: f64,
    counted: bool,
    position: Option<f64>,
    /// The song counted last, and how often in a row.
    streak: (String, u32),
    /// When the session began, when it was last heard, and how much of it was music.
    session: Option<(Moment, f64, f64)>,
}

impl Listener {
    /// `seconds` more of this song were heard until now. `position` is where in it the player is.
    pub fn hear(&mut self, now: Moment, seconds: f64, track: &Track, position: Option<f64>) {
        if seconds <= 0.0 {
            return;
        }
        let artist = if track.artist == track.player { "" } else { track.artist.trim() };
        let (title, album, source) = (track.title.trim(), track.album.trim(), track.site.unwrap_or(track.player));
        let day = self.unsaved.days.entry(now.date).or_default();
        let more = |times: &mut Times, name: String| *times.entry(name).or_default() += seconds;
        day.seconds += seconds;
        day.hours.get_or_insert_default()[now.hour()] += seconds;
        if !source.is_empty() {
            more(&mut day.sources, source.into());
        }
        if !artist.is_empty() {
            more(&mut day.artists, artist.into());
        }
        if !album.is_empty() {
            more(&mut day.albums, key(album, artist));
        }
        if !title.is_empty() {
            let song = key(title, artist);
            more(&mut day.songs, song.clone());
            if (song.as_str(), album) != (self.told.0.as_str(), self.told.1.as_str()) {
                self.told = (song.clone(), album.into());
                self.unsaved.songs.insert(song.clone(), (album.into(), now.date));
            }
            self.count_play(now.date, song, seconds, position);
        }
        self.count_session(now, seconds);
    }

    /// The files were changed by the other program, so what they know of this song may be gone.
    pub fn tell_again(&mut self) {
        self.told = Default::default();
    }

    /// The song playing, once it has gone on for a few seconds. Right as it changes, a player can still
    /// give the last one's cover.
    pub fn settled(&self) -> Option<&str> {
        (self.seconds >= 4.0).then_some(self.song.as_str())
    }

    fn count_play(&mut self, date: Date, song: String, seconds: f64, position: Option<f64>) {
        let day = self.unsaved.days.entry(date).or_default();
        let another = song != self.song;
        let again = matches!((position, self.position), (Some(now), Some(before)) if now < before - 10.0 && now < 15.0);
        if another || again {
            if another && !self.song.is_empty() && !self.counted && self.seconds >= SKIP_AT_LEAST {
                *day.skips.entry(self.song.clone()).or_default() += 1;
            }
            (self.song, self.seconds, self.counted) = (song, 0.0, false);
        }
        self.position = position;
        self.seconds += seconds;
        if self.counted || self.seconds < PLAY_AFTER {
            return;
        }
        self.counted = true;
        *day.plays.entry(self.song.clone()).or_default() += 1;
        if self.streak.0 == self.song {
            self.streak.1 += 1;
        } else {
            self.streak = (self.song.clone(), 1);
        }
        let most = day.streaks.entry(self.song.clone()).or_default();
        *most = (*most).max(self.streak.1);
    }

    /// It's kept on the day it began.
    fn count_session(&mut self, now: Moment, seconds: f64) {
        let on = self.session.filter(|s| now.at() - s.1 <= SESSION_BREAK);
        let (start, _, before) = on.unwrap_or((now.plus(-seconds), 0.0, 0.0));
        let all = before + seconds;
        self.session = Some((start, now.at(), all));
        let day = self.unsaved.days.entry(start.date).or_default();
        if all > day.longest {
            (day.longest, day.longest_start) = (all, Some(start.to_string()));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Song,
    Artist,
    Album,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ranked {
    pub what: What,
    pub name: String,
    /// Empty if there was none, and for artists.
    pub artist: String,
    pub seconds: f64,
    pub plays: u32,
    pub skips: u32,
    pub streak: u32,
    /// A song's.
    pub album: String,
    /// The name of its picture's file.
    pub cover: Option<String>,
    pub is_new: bool,
    pub first_heard: Option<Date>,
}

impl Ranked {
    pub fn key(&self) -> String {
        key(&self.name, &self.artist)
    }
}

/// What a stretch of days adds up to.
#[derive(Clone, Debug, Default)]
pub struct Period {
    pub seconds: f64,
    pub songs: Vec<Ranked>,
    pub artists: Vec<Ranked>,
    pub albums: Vec<Ranked>,
    pub sources: Vec<(String, f64)>,
    pub hours: [f64; 24],
    pub longest: f64,
    pub longest_start: Option<Moment>,
}

impl Period {
    pub fn plays(&self) -> u32 {
        self.songs.iter().map(|s| s.plays).sum()
    }

    pub fn peak_hour(&self) -> Option<usize> {
        let peak = (1..24).fold(0, |peak, h| if self.hours[h] > self.hours[peak] { h } else { peak });
        (self.hours[peak] > 0.0).then_some(peak)
    }
}

/// What's known beyond the days: `listening.json`, as Islet writes it.
#[derive(Clone, Debug, Default)]
pub struct Known(pub Map<String, Value>);

impl Known {
    pub fn text(&self, name: &str) -> Option<&str> {
        self.0.get(name)?.as_str()
    }

    pub fn date(&self, name: &str) -> Option<Date> {
        self.text(name).and_then(Date::parse)
    }

    pub fn first_heard(&self, of: &str, name: &str) -> Option<Date> {
        self.0.get(of)?[name].as_str().and_then(Date::parse)
    }

    pub fn song(&self, song: &str) -> Option<&Value> {
        self.0.get("Songs")?.get(song)
    }

    pub fn album(&self, song: &str) -> &str {
        self.song(song).and_then(|s| s["Album"].as_str()).unwrap_or("")
    }

    /// One of the lists by name in there, made if it's missing.
    pub fn list(&mut self, name: &str) -> &mut Map<String, Value> {
        let list = self.0.entry(name).or_insert_with(|| json!({}));
        if !list.is_object() {
            *list = json!({});
        }
        list.as_object_mut().expect("it was just made one")
    }

    /// The song's own part of the list, made if it's missing.
    pub fn song_mut(&mut self, song: &str) -> &mut Value {
        let known = self.list("Songs").entry(song).or_insert_with(|| json!({ "Album": "", "Cover": null, "NotFoundOn": null }));
        if !known.is_object() {
            *known = json!({ "Album": "", "Cover": null, "NotFoundOn": null });
        }
        known
    }

    /// Takes in songs heard. Returns whether anything here is new.
    pub fn learn(&mut self, songs: &BTreeMap<String, (String, Date)>) -> bool {
        let mut new = false;
        for (song, (album, date)) in songs {
            let day = Value::from(date.to_string());
            if self.text("CountingSince").is_none() {
                self.0.insert("CountingSince".into(), day.clone());
                new = true;
            }
            let artist = split(song).1;
            for (list, name) in [("FirstHeard", song.as_str()), ("FirstHeardArtists", artist)] {
                if !name.is_empty() && !self.list(list).contains_key(name) {
                    self.list(list).insert(name.into(), day.clone());
                    new = true;
                }
            }
            new |= self.song(song).is_none();
            let known = self.song_mut(song);
            if !album.is_empty() && known["Album"] != album.as_str() {
                known["Album"] = album.as_str().into();
                new = true;
            }
        }
        new
    }
}

/// Adds up the days from `first` to `last`. `cover` gives the file of a song's cover, if it's there.
pub fn period(
    days: &BTreeMap<Date, Day>,
    known: &Known,
    (first, last): (Date, Date),
    cover: impl Fn(&str) -> Option<String>,
) -> Period {
    let mut all = Day::default();
    if first <= last {
        days.range(first..=last).for_each(|(_, day)| all.add(day));
    }
    // Only once counting began before these days, or everything would be new.
    let knows = known.date("CountingSince").is_some_and(|since| since < first);
    let is_new = |heard: Option<Date>| knows && heard.is_some_and(|h| (first..=last).contains(&h));
    let ranked = |what, key: &str, seconds: f64, heard: Option<Date>| {
        let (name, artist) = if what == What::Artist { (key, "") } else { split(key) };
        Ranked {
            what,
            name: name.into(),
            artist: artist.into(),
            seconds,
            plays: 0,
            skips: 0,
            streak: 0,
            album: String::new(),
            cover: None,
            is_new: is_new(heard),
            first_heard: heard,
        }
    };
    let count = |counts: &Counts, song: &str| counts.get(song).copied().unwrap_or(0);
    // An artist's picture, or an album's, is that of their most played song that has one.
    let mut of_artist: HashMap<String, (u32, Option<String>)> = HashMap::new();
    let mut of_album = of_artist.clone();
    let songs: Vec<Ranked> = ranking(&all.songs)
        .into_iter()
        .map(|(song, seconds)| {
            let ranked = Ranked {
                plays: count(&all.plays, song),
                skips: count(&all.skips, song),
                streak: count(&all.streaks, song),
                album: known.album(song).into(),
                cover: cover(song),
                ..ranked(What::Song, song, seconds, known.first_heard("FirstHeard", song))
            };
            for (group, name) in [(&mut of_artist, ranked.artist.clone()), (&mut of_album, key(&ranked.album, &ranked.artist))] {
                let (plays, picture) = group.entry(name).or_default();
                *plays += ranked.plays;
                if picture.is_none() {
                    picture.clone_from(&ranked.cover);
                }
            }
            ranked
        })
        .collect();
    let group = |what, times: &Times, of: &HashMap<String, (u32, Option<String>)>| {
        ranking(times)
            .into_iter()
            .map(|(name, seconds)| {
                let heard = if what == What::Artist { known.first_heard("FirstHeardArtists", name) } else { None };
                let (plays, cover) = of.get(name).cloned().unwrap_or_default();
                Ranked { plays, cover, ..ranked(what, name, seconds, heard) }
            })
            .collect()
    };
    Period {
        seconds: all.seconds,
        artists: group(What::Artist, &all.artists, &of_artist),
        albums: group(What::Album, &all.albums, &of_album),
        songs,
        sources: ranking(&all.sources).into_iter().map(|(name, s)| (name.to_string(), s)).collect(),
        hours: all.hours.unwrap_or_default(),
        longest: all.longest,
        longest_start: all.longest_start.as_deref().and_then(Moment::parse),
    }
}

/// The time in each week, month or year from the one `first` is in, also where there was none.
pub fn totals(days: &BTreeMap<Date, Day>, (first, last): (Date, Date), start: fn(Date) -> Date) -> Vec<(Date, f64)> {
    let mut all = vec![];
    let mut from = start(first);
    while from <= last {
        // No stretch is longer than a year.
        let next = (1..=366).map(|n| from.plus(n)).find(|d| start(*d) != from).unwrap_or(last.plus(1));
        let seconds = days.range(from.max(first)..next.min(last.plus(1)).max(from.max(first))).map(|d| d.1.seconds).sum();
        all.push((from, seconds));
        from = next;
    }
    all
}

/// How long that was heard on each of the last days.
pub fn last_days(days: &BTreeMap<Date, Day>, item: &Ranked, last: Date, count: i32) -> Vec<(Date, f64)> {
    let key = item.key();
    let heard = |date: Date| {
        let day = days.get(&date)?;
        let of = match item.what {
            What::Song => &day.songs,
            What::Artist => &day.artists,
            What::Album => &day.albums,
        };
        of.get(&key).copied()
    };
    (0..count).map(|i| last.plus(i - count + 1)).map(|d| (d, heard(d).unwrap_or(0.0))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: f64 = 60.0;

    fn evening() -> Moment {
        Moment::parse("2026-11-09T21:00:00").unwrap()
    }

    fn song<'a>(artist: &'a str, title: &'a str, album: &'a str) -> Track<'a> {
        Track { source: Source::Spotify, player: "Spotify", site: None, title, artist, album, is_song: false, square_cover: true, length: 200.0 }
    }

    #[derive(Default)]
    struct Heard(Listener);

    impl Heard {
        fn add(&mut self, now: Moment, artist: &str, title: &str, seconds: f64) {
            self.0.hear(now, seconds, &song(artist, title, ""), None);
        }

        fn period(&self, first: Date, last: Date) -> Period {
            let mut known = Known::default();
            known.learn(&self.0.unsaved.songs);
            period(&self.0.unsaved.days, &known, (first, last), |_| None)
        }

        fn today(&self) -> Period {
            self.period(evening().date, evening().date)
        }
    }

    fn find<'a>(period: &'a Period, name: &str) -> &'a Ranked {
        period.songs.iter().find(|s| s.name == name).unwrap()
    }

    #[test]
    fn only_songs_count() {
        let base = Track {
            source: Source::Browser,
            player: "Chrome",
            site: None,
            title: "Title",
            artist: "Artist",
            album: "",
            is_song: false,
            square_cover: true,
            length: 270.0,
        };
        assert!(counts(&base));
        for not in [
            // A video: a channel, but a wide picture.
            Track { square_cover: false, ..base },
            // No artist, so the island shows the browser's name.
            Track { artist: "Chrome", ..base },
            // The advert before it, a long mix, and an edit.
            Track { length: 15.0, ..base },
            Track { length: 50.0 * MINUTE, ..base },
            Track { length: 12.0 * MINUTE, title: "Summer mix", is_song: true, ..base },
            // A streamer's face looks like a cover.
            Track { site: Some("Twitch"), ..base },
            Track { title: "Snooze (Sped Up)", ..base },
            Track { source: Source::Other, square_cover: false, ..base },
            // Spotify's adverts name no artist.
            Track { source: Source::Spotify, player: "Spotify", artist: "Spotify", ..base },
        ] {
            assert!(!counts(&not), "{} by {}, {}", not.title, not.artist, not.length);
        }
        assert!(counts(&Track { album: "AM", square_cover: false, length: 20.0 * MINUTE, ..base }));
        assert!(counts(&Track { source: Source::Spotify, square_cover: false, ..base }));
        assert!(counts(&Track { site: Some("YouTube"), is_song: true, square_cover: false, ..base }));
    }

    #[test]
    fn adds_up_the_day_and_ranks_it() {
        let mut heard = Heard::default();
        heard.add(evening(), "Arctic Monkeys", "Do I Wanna Know?", 50.0 * MINUTE);
        heard.add(evening(), "Arctic Monkeys", "505", 40.0 * MINUTE);
        heard.add(evening(), "Tame Impala", "One More — Time", 44.0 * MINUTE);
        heard.add(evening().plus(-86_400.0), "Someone", "Yesterday's", 60.0 * MINUTE);
        let today = heard.today();
        assert_eq!(today.seconds, 134.0 * MINUTE);
        assert_eq!(today.songs.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Do I Wanna Know?", "One More — Time", "505"]);
        assert_eq!((today.artists[0].name.as_str(), today.artists[0].artist.as_str()), ("Arctic Monkeys", ""));
        assert_eq!(today.peak_hour(), Some(21));
        assert_eq!(today.sources, [("Spotify".to_string(), 134.0 * MINUTE)]);
        assert_eq!(heard.period(evening().date.plus(-6), evening().date).seconds, 194.0 * MINUTE);
    }

    #[test]
    fn a_play_counts_after_half_a_minute_and_once_per_listen() {
        let mut heard = Heard::default();
        heard.add(evening(), "A", "505", 20.0);
        assert_eq!(find(&heard.today(), "505").plays, 0);
        heard.add(evening(), "A", "505", 20.0);
        heard.add(evening(), "A", "505", 120.0);
        assert_eq!(find(&heard.today(), "505").plays, 1);
        heard.add(evening(), "B", "Let It Happen", 60.0);
        heard.add(evening(), "A", "505", 60.0);
        let day = heard.today();
        assert_eq!((find(&day, "505").plays, day.plays()), (2, 3));
        assert_eq!(day.artists.iter().find(|a| a.name == "A").unwrap().plays, 2);
    }

    #[test]
    fn switching_away_early_is_a_skip() {
        let mut heard = Heard::default();
        for (title, seconds) in [("Skipped", 8.0), ("Kept", 180.0), ("Skipped", 5.0), ("Kept", 180.0), ("Flicked past", 1.0), ("Kept", 60.0)] {
            heard.add(evening(), "A", title, seconds);
        }
        let day = heard.today();
        assert_eq!(["Skipped", "Flicked past", "Kept"].map(|t| find(&day, t).skips), [2, 0, 0]);
    }

    #[test]
    fn a_song_starting_over_is_another_play_in_a_row() {
        let mut heard = Listener::default();
        let snooze = song("SZA", "Snooze", "");
        for _ in 0..3 {
            for (seconds, position) in [(1.0, 1.0), (100.0, 101.0), (100.0, 201.0)] {
                heard.hear(evening(), seconds, &snooze, Some(position));
            }
        }
        heard.hear(evening(), 120.0, &song("SZA", "Kill Bill", ""), None);
        heard.hear(evening(), 120.0, &snooze, None);
        let day = &heard.unsaved.days[&evening().date];
        assert_eq!((day.plays["Snooze — SZA"], day.streaks["Snooze — SZA"]), (4, 3));
        // The same after being written in between.
        let mut later = Listener { unsaved: Unsaved::default(), ..heard };
        later.hear(evening(), 5.0, &snooze, None);
        assert!(later.unsaved.days[&evening().date].plays.is_empty());
    }

    #[test]
    fn the_longest_session_bears_short_pauses_and_belongs_to_the_day_it_began() {
        let mut heard = Heard::default();
        let start = Moment { second: 23.5 * 3600.0, ..evening() };
        for m in 1..=40 {
            heard.add(start.plus(f64::from(m) * 63.0), "A", "Song", MINUTE);
        }
        heard.add(start.plus(3.0 * 3600.0), "A", "Song", 10.0 * MINUTE);
        let day = heard.today();
        assert_eq!(day.longest, 40.0 * MINUTE);
        assert_eq!(day.longest_start.unwrap().hour(), 23);
    }

    #[test]
    fn tells_whats_new_once_it_has_counted_a_while() {
        let mut heard = Heard::default();
        let before = evening().plus(-10.0 * 86_400.0);
        heard.add(before, "Arctic Monkeys", "505", 300.0);
        let mut known = Known::default();
        assert!(known.learn(&heard.0.unsaved.songs) && !known.learn(&heard.0.unsaved.songs));
        heard.add(evening(), "Arctic Monkeys", "505", 300.0);
        heard.add(evening(), "Arctic Monkeys", "Arabella", 300.0);
        heard.add(evening(), "Tame Impala", "Let It Happen", 300.0);
        known.learn(&heard.0.unsaved.songs);
        let of = |date| period(&heard.0.unsaved.days, &known, (date, date), |_| None);
        let today = of(evening().date);
        assert_eq!(["505", "Arabella"].map(|s| find(&today, s).is_new), [false, true]);
        assert_eq!(find(&today, "505").first_heard, Some(before.date));
        let new: Vec<_> = today.artists.iter().filter(|a| a.is_new).map(|a| a.name.as_str()).collect();
        assert_eq!(new, ["Tame Impala"]);
        assert!(!of(before.date).songs[0].is_new);
    }

    #[test]
    fn artists_and_albums_take_their_top_songs_cover() {
        let mut heard = Listener::default();
        for (title, album, minutes) in [("One", "AM", 9.0), ("Two", "AM", 5.0), ("Three", "Humbug", 4.0)] {
            heard.hear(evening(), minutes * MINUTE, &song("AR", title, album), None);
        }
        let mut known = Known::default();
        known.learn(&heard.unsaved.songs);
        let day = evening().date;
        let period = period(&heard.unsaved.days, &known, (day, day), |s| (!s.starts_with("One")).then(|| format!("{s}.jpg")));
        assert_eq!((period.albums[0].name.as_str(), period.albums[0].seconds), ("AM", 14.0 * MINUTE));
        assert_eq!((period.albums[0].plays, period.albums[1].plays), (2, 1));
        assert_eq!(period.albums[0].cover.as_deref(), Some("Two — AR.jpg"));
        assert_eq!(period.artists[0].cover, period.albums[0].cover);
        assert_eq!(last_days(&heard.unsaved.days, &period.albums[0], day, 3).iter().map(|d| d.1).collect::<Vec<_>>(), [0.0, 0.0, 14.0 * MINUTE]);
    }

    #[test]
    fn a_song_can_be_taken_out() {
        let mut heard = Heard::default();
        heard.add(evening().plus(-3600.0), "Channel", "Cheap phones", 20.0 * MINUTE);
        heard.add(evening(), "AM", "505", 10.0 * MINUTE);
        let day = heard.0.unsaved.days.get_mut(&evening().date).unwrap();
        assert!(day.forget("Cheap phones — Channel") && !day.forget("Cheap phones — Channel"));
        assert_eq!(day.seconds, 10.0 * MINUTE);
        assert_eq!(day.artists.keys().collect::<Vec<_>>(), ["AM"]);
        assert!(day.hours.unwrap().iter().sum::<f64>() <= 10.01 * MINUTE);
        assert_eq!(day.plays.len(), 1);
    }

    #[test]
    fn totals_add_up_by_week_month_and_year() {
        let day = |seconds| Day { seconds, ..Day::default() };
        let on = |text| Date::parse(text).unwrap();
        let days = BTreeMap::from([(on("2026-09-02"), day(10.0)), (on("2026-09-30"), day(20.0)), (on("2026-11-09"), day(30.0))]);
        let of = |from, start| totals(&days, (on(from), on("2026-11-09")), start);
        assert_eq!(of("2026-09-01", Date::month).iter().map(|m| m.1).collect::<Vec<_>>(), [30.0, 0.0, 30.0]);
        assert_eq!(of("2026-11-02", Date::week), [(on("2026-11-02"), 0.0), (on("2026-11-09"), 30.0)]);
        assert_eq!(of("2026-01-01", Date::year), [(on("2026-01-01"), 60.0)]);
        assert_eq!(of("2026-09-10", Date::month)[0], (on("2026-09-01"), 20.0));
    }

    #[test]
    fn a_day_is_written_as_islet_reads_it() {
        let mut heard = Listener::default();
        heard.hear(evening(), 40.0, &song("A", "B", "C"), None);
        let day = &heard.unsaved.days[&evening().date];
        let value = day.write();
        assert_eq!(&Day::read(&value), day);
        assert_eq!(value["Songs"]["B — A"], 40.0);
        assert_eq!(value["LongestSessionStart"], "2026-11-09T20:59:20");
        // What's missing or odd is as good as nothing.
        let odd = Day::read(&json!({ "Seconds": -4, "Songs": { "x": "y", "z": 3 }, "Hours": null, "Plays": 7 }));
        assert_eq!((odd.seconds, odd.songs.len(), odd.hours, odd.plays.len()), (0.0, 1, None, 0));
    }
}
