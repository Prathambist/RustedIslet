//! The year in music: what was heard from 1 January to 4 December, told from the 5th until the month is
//! over. What comes after the 4th never counts. The year before only serves to compare with, over the
//! same days of both years.

use crate::date::{Date, Moment};
use crate::history::Kept;
use crate::listening::{Day, Known, Period, Ranked, What, last_days, totals};
use std::collections::{BTreeMap, HashSet};

/// Less music than this has nothing to tell.
const ENOUGH: f64 = 3600.0;
/// Over fewer days than this, or with less music in either year, nothing is compared.
const DAYS_TO_COMPARE: i32 = 14;
/// How far the countdowns and the lists go.
pub const TOP: usize = 5;

/// The year to tell of on that day, if it's one of those it can be seen on.
pub fn open_on(today: Date) -> Option<i32> {
    let (year, month, day) = today.ymd();
    (month == 12 && day >= 5).then_some(year)
}

/// Its first and last day that count.
pub fn range(year: i32) -> (Date, Date) {
    let day = |month, day| Date::new(year, month, day).expect("every year has these days");
    (day(1, 1), day(12, 4))
}

pub struct Month {
    /// Its first day.
    pub month: Date,
    pub seconds: f64,
    pub song: Option<Ranked>,
}

/// The same days a year apart.
pub struct Before {
    /// The first of them, this year. 1 January, or later if counting only began in the year before.
    pub from: Date,
    pub seconds: (f64, f64),
    pub artists: (usize, usize),
    pub songs: (usize, usize),
    /// Who was heard most on those days of the year before.
    pub artist: Option<Ranked>,
    /// The year before's artists and songs in order, only if all of it was counted.
    order: [Vec<String>; 2],
}

impl Before {
    /// Whether it's all of both years, so "last year" is true without more words.
    pub fn whole(&self) -> bool {
        self.from.year() == self.from
    }

    /// Its place the year before, from 1. `None` where that isn't known for sure.
    pub fn place(&self, item: &Ranked) -> Option<usize> {
        let order = match item.what {
            What::Artist => &self.order[0],
            What::Song => &self.order[1],
            What::Album => return None,
        };
        Some(1 + order.iter().position(|o| *o == item.key())?)
    }
}

/// What kind of listener the year shows, with the number that says so.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// The share of plays that were of the ten most played songs.
    Repeater(f64),
    /// Different songs for each hundred plays.
    Explorer(f64),
    /// The top artist's share of the time.
    Loyal(f64),
    /// The share of the time from 10 at night to 4, and from 5 to 9 in the morning.
    NightOwl(f64),
    EarlyBird(f64),
    /// The longest time without a break, in seconds.
    Marathon(f64),
    AllRounder,
}

pub struct Year {
    pub year: i32,
    pub all: Period,
    /// The time on each day from 1 January.
    pub days: Vec<f64>,
    pub biggest: (Date, f64),
    /// Days with any music, and the most of them in a row with the first of those.
    pub with_music: usize,
    pub run: (Date, usize),
    pub months: Vec<Month>,
    /// The month the top artist was heard most in.
    pub artist_month: Option<Date>,
    pub artist_song: Option<Ranked>,
    /// The most times a song was played on one day.
    pub one_day: Option<(Ranked, Date, u32)>,
    pub kind: Kind,
    pub before: Option<Before>,
}

/// One thing to show. They come one after another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slide {
    Cover,
    Minutes,
    Days,
    Hours,
    Genre,
    Count(What),
    /// One of the countdown, from `TOP` down to 1, and then all of them.
    Place(What, usize),
    List(What),
    OneDay,
    Months,
    Longest,
    LastYear,
    Kind,
    Summary,
}

impl Slide {
    /// How long it stays. The first waits to be started, and the last stays.
    pub fn seconds(self) -> f64 {
        match self {
            Self::Cover | Self::Summary => f64::INFINITY,
            Self::Place(_, 1) => 8.0,
            Self::Place(..) => 5.0,
            Self::Days | Self::Months => 8.5,
            _ => 7.0,
        }
    }

    /// The countdown and its list are one part of the bar at the top.
    fn part(self) -> Self {
        if let Self::Place(what, _) = self { Self::List(what) } else { self }
    }
}

/// How full each part of the bar at the top is, `t` seconds into slide `now`. The first and the last aren't in it.
pub fn bar(slides: &[Slide], now: usize, t: f64) -> Vec<f64> {
    let mut parts: Vec<(Slide, f64, f64)> = vec![];
    for (i, slide) in slides.iter().enumerate().filter(|(_, s)| s.seconds().is_finite()) {
        let long = slide.seconds();
        let seen = if i < now { long } else if i == now { t.clamp(0.0, long) } else { 0.0 };
        match parts.last_mut().filter(|p| p.0 == slide.part()) {
            Some(part) => (part.1, part.2) = (part.1 + seen, part.2 + long),
            None => parts.push((slide.part(), seen, long)),
        }
    }
    parts.iter().map(|p| p.1 / p.2).collect()
}

impl Year {
    /// `None` if there's too little to tell.
    pub fn new(kept: &Kept, year: i32) -> Option<Self> {
        let (first, last) = range(year);
        let mut all = kept.period(first, last);
        if all.seconds < ENOUGH {
            return None;
        }
        (all.longest, all.longest_start) = longest(&kept.days, first, last);
        let days: Vec<f64> = totals(&kept.days, (first, last), |day| day).into_iter().map(|d| d.1).collect();
        let most = (0..days.len()).max_by(|&a, &b| days[a].total_cmp(&days[b]).then(b.cmp(&a)))?;
        let mut run = (0, 0);
        let mut began = 0;
        for (i, seconds) in days.iter().enumerate() {
            if *seconds <= 0.0 {
                began = i + 1;
            } else if i + 1 - began > run.1 {
                run = (began, i + 1 - began);
            }
        }
        let months = totals(&kept.days, (first, last), Date::month).into_iter().map(|(month, seconds)| {
            let end = month.plus(31).month().plus(-1).min(last);
            Month { month, seconds, song: kept.period(month, end).songs.into_iter().next() }
        });
        let artist = all.artists.first();
        let artist_month = artist.and_then(|artist| {
            let mut by_month = BTreeMap::<Date, f64>::new();
            for (day, seconds) in last_days(&kept.days, artist, last, last.since(first) + 1) {
                *by_month.entry(day.month()).or_default() += seconds;
            }
            by_month.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0))).map(|m| m.0)
        });
        let artist_song = artist.and_then(|artist| all.songs.iter().find(|s| s.artist == artist.name).cloned());
        Some(Self {
            year,
            biggest: (first.plus(most as i32), days[most]),
            with_music: days.iter().filter(|s| **s > 0.0).count(),
            run: (first.plus(run.0 as i32), run.1),
            months: months.collect(),
            artist_month,
            artist_song,
            one_day: one_day(&kept.days, &all, (first, last)),
            kind: kind(&all),
            before: before(kept, &all, year),
            days,
            all,
        })
    }

    pub fn new_artists(&self) -> usize {
        self.all.artists.iter().filter(|a| a.is_new).count()
    }

    pub fn new_songs(&self) -> usize {
        self.all.songs.iter().filter(|s| s.is_new).count()
    }

    pub fn top(&self, what: What) -> &[Ranked] {
        let all = match what {
            What::Artist => &self.all.artists,
            What::Song => &self.all.songs,
            What::Album => &self.all.albums,
        };
        &all[..all.len().min(TOP)]
    }

    /// What there is to show. `genre`, whether any is known.
    pub fn slides(&self, genre: bool) -> Vec<Slide> {
        let mut slides = vec![Slide::Cover, Slide::Minutes, Slide::Days];
        let mut add = |when: bool, slide| slides.extend(when.then_some(slide));
        add(self.all.peak_hour().is_some(), Slide::Hours);
        add(genre, Slide::Genre);
        for what in [What::Artist, What::Song] {
            let places = self.top(what).len();
            add(places > 0, Slide::Count(what));
            (1..=places).rev().for_each(|place| add(true, Slide::Place(what, place)));
            add(places > 1, Slide::List(what));
        }
        add(self.one_day.is_some(), Slide::OneDay);
        add(self.top(What::Album).len() > 1, Slide::List(What::Album));
        add(self.months.iter().filter(|m| m.song.is_some()).count() > 1, Slide::Months);
        add(self.all.longest >= 1800.0, Slide::Longest);
        add(self.before.is_some(), Slide::LastYear);
        add(true, Slide::Kind);
        add(true, Slide::Summary);
        slides
    }
}

/// A session is kept whole on the day it began, so one that went on past the last day is cut short here.
fn longest(days: &BTreeMap<Date, Day>, first: Date, last: Date) -> (f64, Option<Moment>) {
    let end = Moment { date: last.plus(1), second: 0.0 }.at();
    let sessions = days.range(first..=last).map(|(_, day)| {
        let start = day.longest_start.as_deref().and_then(Moment::parse);
        (start.map_or(day.longest, |s| day.longest.min((end - s.at()).max(0.0))), start)
    });
    sessions.max_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or_default()
}

/// Only from four times, as many songs are played twice on some day.
fn one_day(days: &BTreeMap<Date, Day>, all: &Period, (first, last): (Date, Date)) -> Option<(Ranked, Date, u32)> {
    let plays = days.range(first..=last).flat_map(|(date, day)| day.plays.iter().map(move |(song, n)| (*n, date, song)));
    let (n, date, song) = plays.max_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(a.1))).filter(|p| p.0 >= 4)?;
    Some((all.songs.iter().find(|s| s.key() == *song)?.clone(), *date, n))
}

fn kind(all: &Period) -> Kind {
    let plays = f64::from(all.plays()).max(1.0);
    let mut by_plays: Vec<u32> = all.songs.iter().map(|s| s.plays).collect();
    by_plays.sort_unstable_by(|a, b| b.cmp(a));
    let hours = |of: &[usize]| of.iter().map(|h| all.hours[*h]).sum::<f64>() / all.hours.iter().sum::<f64>().max(1.0);
    let top = f64::from(by_plays.iter().take(10).sum::<u32>()) / plays;
    // Only those played, as ones just skipped would make it more than one song for each play.
    let different = all.songs.iter().filter(|s| s.plays > 0).count() as f64 / plays;
    let loyal = all.artists.first().map_or(0.0, |a| a.seconds / all.seconds.max(1.0));
    let (night, morning) = (hours(&[22, 23, 0, 1, 2, 3]), hours(&[5, 6, 7, 8]));
    // Each beside what it takes to stand out. The one furthest beyond it wins.
    let all = [
        (top / 0.25, Kind::Repeater(top)),
        (different / 0.6, Kind::Explorer(different * 100.0)),
        (loyal / 0.2, Kind::Loyal(loyal)),
        (night / 0.35, Kind::NightOwl(night)),
        (morning / 0.3, Kind::EarlyBird(morning)),
        (all.longest / (6.0 * 3600.0), Kind::Marathon(all.longest)),
    ];
    let best = all.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).filter(|k| k.0 >= 1.0);
    best.map_or(Kind::AllRounder, |k| k.1)
}

fn before(kept: &Kept, all: &Period, year: i32) -> Option<Before> {
    let ((first, last), (now, end)) = (range(year - 1), range(year));
    let from = kept.first_day()?.max(first);
    if last.since(from) + 1 < DAYS_TO_COMPARE {
        return None;
    }
    let (_, month, day) = from.ymd();
    // 29 February may not be there this year, so then it's left out of both.
    let (from, same) = match Date::new(year, month, day) {
        Some(same) => (from, same),
        None => (from.plus(1), Date::new(year, 3, 1)?),
    };
    let then = kept.period(from, last);
    if then.seconds < ENOUGH {
        return None;
    }
    let part = (same != now).then(|| kept.period(same, end));
    let this = part.as_ref().unwrap_or(all);
    if this.seconds < ENOUGH {
        return None;
    }
    let whole = from == first;
    let order = |of: &[Ranked]| if whole { of.iter().map(Ranked::key).collect() } else { vec![] };
    Some(Before {
        from: same,
        seconds: (then.seconds, this.seconds),
        artists: (then.artists.len(), this.artists.len()),
        songs: (then.songs.len(), this.songs.len()),
        order: [order(&then.artists), order(&then.songs)],
        artist: then.artists.into_iter().next(),
    })
}

/// The time each genre was heard, the most first, by the artists whose genre is known.
pub fn genres(all: &Period, known: &Known) -> Vec<(String, f64)> {
    let of = known.0.get("ArtistGenres");
    let mut times = BTreeMap::<&str, f64>::new();
    for artist in &all.artists {
        // The catalogue's name for what has none.
        if let Some(genre) = of.and_then(|g| g[&artist.name].as_str()).filter(|g| !g.is_empty() && *g != "Music") {
            *times.entry(genre).or_default() += artist.seconds;
        }
    }
    let mut times: Vec<(String, f64)> = times.into_iter().map(|(g, s)| (g.to_string(), s)).collect();
    times.sort_by(|a, b| b.1.total_cmp(&a.1));
    times
}

/// Those of the first artists whose genre isn't known yet.
pub fn without_genre(all: &Period, known: &Known, first: usize) -> Vec<String> {
    let known: HashSet<&str> = known.0.get("ArtistGenres").and_then(|g| g.as_object()).into_iter().flatten().map(|g| g.0.as_str()).collect();
    all.artists.iter().take(first).map(|a| &a.name).filter(|a| !known.contains(a.as_str())).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::listening::split;

    const HOUR: f64 = 3600.0;

    fn day(text: &str) -> Date {
        Date::parse(text).unwrap()
    }

    /// Adds that much of a song on a day, played that often.
    fn hear(kept: &mut Kept, on: &str, song: &str, seconds: f64, plays: u32) {
        let more = kept.days.entry(day(on)).or_default();
        let (_, artist) = split(song);
        more.seconds += seconds;
        *more.songs.entry(song.into()).or_default() += seconds;
        *more.artists.entry(artist.into()).or_default() += seconds;
        *more.albums.entry(format!("Album — {artist}")).or_default() += seconds;
        more.hours.get_or_insert_default()[12] += seconds;
        if plays > 0 {
            *more.plays.entry(song.into()).or_default() += plays;
        }
        kept.known.song_mut(song)["Album"] = "Album".into();
    }

    fn since(kept: &mut Kept, on: &str) {
        kept.known.0.insert("CountingSince".into(), on.into());
    }

    fn session(kept: &mut Kept, on: &str, start: &str, seconds: f64) {
        let day = kept.days.entry(day(on)).or_default();
        (day.longest, day.longest_start) = (seconds, Some(start.into()));
    }

    fn names(of: &[Ranked]) -> Vec<&str> {
        of.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn open_from_the_5th_of_december_to_the_end_of_it() {
        for (on, open) in [("2027-11-30", None), ("2027-12-04", None), ("2027-12-05", Some(2027)), ("2027-12-31", Some(2027)), ("2028-01-01", None)] {
            assert_eq!(open_on(day(on)), open, "{on}");
        }
        assert_eq!(range(2027), (day("2027-01-01"), day("2027-12-04")));
    }

    #[test]
    fn only_1_january_to_4_december_counts_anywhere() {
        let mut kept = Kept::default();
        since(&mut kept, "2026-11-09");
        hear(&mut kept, "2027-01-01", "First — A", HOUR, 2);
        hear(&mut kept, "2027-12-04", "Last — B", 2.0 * HOUR, 5);
        session(&mut kept, "2027-12-04", "2027-12-04T23:00:00", 2.0 * HOUR);
        let only = Year::new(&kept, 2027).unwrap();
        for outside in ["2026-12-31", "2027-12-05", "2027-12-25", "2027-12-31"] {
            hear(&mut kept, outside, "Outside — Z", 90.0 * HOUR, 500);
            session(&mut kept, outside, &format!("{outside}T01:00:00"), 20.0 * HOUR);
        }
        let year = Year::new(&kept, 2027).unwrap();
        assert_eq!(year.all.seconds, 3.0 * HOUR);
        assert_eq!(names(&year.all.songs), ["Last", "First"]);
        assert_eq!(names(&year.all.artists), ["B", "A"]);
        assert_eq!(names(&year.all.albums), ["Album", "Album"]);
        assert_eq!(year.all.plays(), 7);
        assert_eq!(year.all.hours[12], 3.0 * HOUR);
        assert_eq!((year.days.len(), year.days[0], year.days[337]), (338, HOUR, 2.0 * HOUR));
        assert_eq!(year.days.iter().sum::<f64>(), 3.0 * HOUR);
        assert_eq!(year.biggest, (day("2027-12-04"), 2.0 * HOUR));
        assert_eq!((year.with_music, year.run), (2, (day("2027-01-01"), 1)));
        assert_eq!(year.months.len(), 12);
        assert_eq!(year.months.iter().map(|m| m.seconds).sum::<f64>(), 3.0 * HOUR);
        assert_eq!(year.months[11].song.as_ref().unwrap().name, "Last");
        assert_eq!(year.artist_month, Some(day("2027-12-01")));
        assert_eq!(year.artist_song.as_ref().unwrap().name, "Last");
        assert_eq!(year.one_day.as_ref().map(|o| (o.0.name.as_str(), o.1, o.2)), Some(("Last", day("2027-12-04"), 5)));
        assert_eq!(year.kind, only.kind);
        // The session from the evening of the 4th stops at midnight.
        assert_eq!((year.all.longest, year.all.longest_start.map(|m| m.date)), (HOUR, Some(day("2027-12-04"))));
    }

    #[test]
    fn under_an_hour_there_is_no_year() {
        let mut kept = Kept::default();
        hear(&mut kept, "2027-05-01", "S — A", HOUR - 1.0, 1);
        hear(&mut kept, "2027-12-05", "S — A", HOUR, 1);
        assert!(Year::new(&kept, 2027).is_none());
        hear(&mut kept, "2027-05-02", "S — A", 1.0, 0);
        assert!(Year::new(&kept, 2027).is_some());
    }

    #[test]
    fn a_leap_year_has_one_more_day() {
        let mut kept = Kept::default();
        hear(&mut kept, "2028-02-29", "S — A", HOUR, 1);
        let year = Year::new(&kept, 2028).unwrap();
        assert_eq!((year.days.len(), year.biggest.0), (339, day("2028-02-29")));
        assert_eq!(year.months[1].seconds, HOUR);
    }

    #[test]
    fn nothing_to_compare_when_counting_began_this_year() {
        let mut kept = Kept::default();
        since(&mut kept, "2027-01-01");
        hear(&mut kept, "2027-03-01", "S — A", 2.0 * HOUR, 1);
        assert!(Year::new(&kept, 2027).unwrap().before.is_none());
    }

    #[test]
    fn counting_from_november_compares_the_same_dates_of_both_years() {
        let mut kept = Kept::default();
        since(&mut kept, "2026-11-09");
        hear(&mut kept, "2026-11-09", "Old — A", 2.0 * HOUR, 2);
        // Never counts, in either year.
        hear(&mut kept, "2026-12-05", "Old — Z", 50.0 * HOUR, 9);
        hear(&mut kept, "2027-03-01", "Spring — B", 5.0 * HOUR, 1);
        hear(&mut kept, "2027-11-09", "New — A", 3.0 * HOUR, 1);
        let before = Year::new(&kept, 2027).unwrap().before.unwrap();
        assert_eq!((before.from, before.whole()), (day("2027-11-09"), false));
        assert_eq!(before.seconds, (2.0 * HOUR, 3.0 * HOUR));
        assert_eq!((before.artists, before.songs), ((1, 1), (1, 1)));
        assert_eq!(before.artist.as_ref().unwrap().name, "A");
        let year = Year::new(&kept, 2027).unwrap();
        assert_eq!(before.place(&year.all.artists[0]), None);
    }

    #[test]
    fn all_of_last_year_gives_places_and_its_december_never_counts() {
        let mut kept = Kept::default();
        since(&mut kept, "2026-01-01");
        hear(&mut kept, "2026-01-01", "One — A", 3.0 * HOUR, 1);
        hear(&mut kept, "2026-12-04", "Two — B", 2.0 * HOUR, 1);
        hear(&mut kept, "2026-12-31", "Late — Z", 90.0 * HOUR, 1);
        hear(&mut kept, "2027-06-01", "Two — B", 4.0 * HOUR, 1);
        hear(&mut kept, "2027-06-01", "Three — C", HOUR, 1);
        let year = Year::new(&kept, 2027).unwrap();
        let before = year.before.as_ref().unwrap();
        assert!(before.whole());
        assert_eq!(before.seconds, (5.0 * HOUR, 5.0 * HOUR));
        assert_eq!(before.artist.as_ref().unwrap().name, "A");
        assert_eq!(year.all.artists.iter().map(|a| before.place(a)).collect::<Vec<_>>(), [Some(2), None]);
        assert_eq!(before.place(&year.all.songs[0]), Some(2));
        assert_eq!(before.place(&year.all.albums[0]), None);
    }

    #[test]
    fn too_little_before_is_not_compared() {
        let mut kept = Kept::default();
        since(&mut kept, "2026-11-22");
        hear(&mut kept, "2026-11-22", "S — A", 2.0 * HOUR, 1);
        hear(&mut kept, "2027-03-01", "S — A", 2.0 * HOUR, 1);
        // Thirteen days up to the 4th.
        assert!(Year::new(&kept, 2027).unwrap().before.is_none());
        since(&mut kept, "2026-11-21");
        // Nothing on those days this year.
        assert!(Year::new(&kept, 2027).unwrap().before.is_none());
        hear(&mut kept, "2027-11-25", "S — A", HOUR, 1);
        assert!(Year::new(&kept, 2027).unwrap().before.is_some());
        kept.days.remove(&day("2026-11-22"));
        hear(&mut kept, "2026-11-22", "S — A", HOUR - 1.0, 1);
        assert!(Year::new(&kept, 2027).unwrap().before.is_none());
    }

    #[test]
    fn counting_from_29_february_compares_from_1_march_in_both_years() {
        let mut kept = Kept::default();
        since(&mut kept, "2028-02-29");
        hear(&mut kept, "2028-02-29", "Leap — A", 7.0 * HOUR, 1);
        hear(&mut kept, "2028-03-01", "S — A", 2.0 * HOUR, 1);
        hear(&mut kept, "2029-03-01", "S — A", 3.0 * HOUR, 1);
        let before = Year::new(&kept, 2029).unwrap().before.unwrap();
        assert_eq!((before.from, before.seconds), (day("2029-03-01"), (2.0 * HOUR, 3.0 * HOUR)));
    }

    #[test]
    fn days_in_a_row_are_the_longest_and_first_such() {
        let mut kept = Kept::default();
        for on in ["2027-01-01", "2027-01-02", "2027-02-10", "2027-02-11", "2027-02-12", "2027-03-01", "2027-03-02", "2027-03-03", "2027-12-05"] {
            hear(&mut kept, on, "S — A", HOUR, 1);
        }
        let year = Year::new(&kept, 2027).unwrap();
        assert_eq!((year.with_music, year.run), (8, (day("2027-02-10"), 3)));
        // Of equals, the first day.
        assert_eq!(year.biggest.0, day("2027-01-01"));
    }

    #[test]
    fn each_month_has_its_own_song() {
        let mut kept = Kept::default();
        hear(&mut kept, "2027-01-31", "Jan — A", HOUR, 1);
        hear(&mut kept, "2027-02-01", "Feb — B", 2.0 * HOUR, 1);
        hear(&mut kept, "2027-04-30", "Apr — C", HOUR, 1);
        let year = Year::new(&kept, 2027).unwrap();
        let songs: Vec<_> = year.months.iter().map(|m| m.song.as_ref().map(|s| s.name.as_str())).collect();
        assert_eq!(songs[..4], [Some("Jan"), Some("Feb"), None, Some("Apr")]);
        assert_eq!(year.months[11].month, day("2027-12-01"));
    }

    fn ranked(name: &str, seconds: f64, plays: u32) -> Ranked {
        Ranked {
            what: What::Song,
            name: name.into(),
            artist: String::new(),
            seconds,
            plays,
            skips: 0,
            streak: 0,
            album: String::new(),
            cover: None,
            is_new: false,
            first_heard: None,
        }
    }

    /// A hundred songs played twice each, at noon: nothing stands out.
    fn even() -> Period {
        let songs = (0..100).map(|n| ranked(&n.to_string(), 100.0, 2)).collect();
        let mut hours = [0.0; 24];
        hours[12] = 10_000.0;
        Period { seconds: 10_000.0, songs, artists: vec![ranked("A", 500.0, 2)], hours, ..Period::default() }
    }

    #[test]
    fn every_kind_of_listener_can_be_told() {
        let with = |change: fn(&mut Period)| {
            let mut all = even();
            change(&mut all);
            kind(&all)
        };
        assert_eq!(kind(&even()), Kind::AllRounder);
        assert_eq!(with(|p| p.songs[0].plays = 202), Kind::Repeater(220.0 / 400.0));
        assert_eq!(with(|p| p.songs.iter_mut().for_each(|s| s.plays = 1)), Kind::Explorer(100.0));
        assert_eq!(with(|p| p.artists[0].seconds = 5000.0), Kind::Loyal(0.5));
        assert_eq!(with(|p| (p.hours[12], p.hours[23]) = (0.0, 10_000.0)), Kind::NightOwl(1.0));
        assert_eq!(with(|p| (p.hours[12], p.hours[6]) = (0.0, 10_000.0)), Kind::EarlyBird(1.0));
        assert_eq!(with(|p| p.longest = 12.0 * HOUR), Kind::Marathon(12.0 * HOUR));
        // Two that stand out as far: the same one every time.
        assert_eq!(with(|p| (p.artists[0].seconds, p.longest) = (4000.0, 12.0 * HOUR)), Kind::Marathon(12.0 * HOUR));
    }

    /// Songs only skipped have time but no play, and mustn't count as different songs per play.
    #[test]
    fn songs_never_played_are_not_explored() {
        let mut all = even();
        all.songs.extend((0..300).map(|n| ranked(&format!("skipped {n}"), 5.0, 0)));
        assert_eq!(kind(&all), Kind::AllRounder);
    }

    #[test]
    fn a_full_year_has_every_slide_in_order() {
        let mut kept = Kept::default();
        since(&mut kept, "2026-01-01");
        hear(&mut kept, "2026-05-01", "S1 — A1", 2.0 * HOUR, 1);
        for n in 1..=6 {
            hear(&mut kept, &format!("2027-0{n}-01"), &format!("S{n} — A{n}"), HOUR * f64::from(10 - n), 4);
            kept.known.song_mut(&format!("S{n} — A{n}"))["Album"] = format!("L{n}").into();
        }
        session(&mut kept, "2027-01-01", "2027-01-01T10:00:00", HOUR);
        // Albums are counted by their own names in the days.
        kept.days.get_mut(&day("2027-01-01")).unwrap().albums.insert("Other — A1".into(), 5.0);
        let year = Year::new(&kept, 2027).unwrap();
        use Slide::*;
        let countdown = |what| [Count(what), Place(what, 5), Place(what, 4), Place(what, 3), Place(what, 2), Place(what, 1), List(what)];
        let mut all = vec![Cover, Minutes, Days, Hours, Genre];
        all.extend(countdown(What::Artist));
        all.extend(countdown(What::Song));
        all.extend([OneDay, List(What::Album), Months, Longest, LastYear, Kind, Summary]);
        assert_eq!(year.slides(true), all);
        assert!(!year.slides(false).contains(&Genre));
        assert_eq!(year.top(What::Song).len(), TOP);
    }

    #[test]
    fn a_sparse_year_has_only_what_it_can_tell() {
        let mut kept = Kept::default();
        let more = kept.days.entry(day("2027-05-01")).or_default();
        more.seconds = HOUR;
        let year = Year::new(&kept, 2027).unwrap();
        use Slide::*;
        assert_eq!(year.slides(false), [Cover, Minutes, Days, Kind, Summary]);
        assert_eq!(year.kind, crate::year::Kind::AllRounder);
        hear(&mut kept, "2027-05-01", "S — A", HOUR, 1);
        let one = Year::new(&kept, 2027).unwrap().slides(false);
        let (artist, song) = (What::Artist, What::Song);
        assert_eq!(one, [Cover, Minutes, Days, Hours, Count(artist), Place(artist, 1), Count(song), Place(song, 1), Kind, Summary]);
    }

    #[test]
    fn the_bar_has_a_part_for_each_thing_and_one_for_a_countdown() {
        use Slide::*;
        let artist = What::Artist;
        let slides = [Cover, Minutes, Count(artist), Place(artist, 2), Place(artist, 1), List(artist), Kind, Summary];
        assert_eq!(bar(&slides, 0, 3.0), [0.0; 4]);
        assert_eq!(bar(&slides, 1, 3.5), [0.5, 0.0, 0.0, 0.0]);
        // 5 s of the countdown's 5 + 8 + 7.
        assert_eq!(bar(&slides, 4, 0.0), [1.0, 1.0, 5.0 / 20.0, 0.0]);
        assert_eq!(bar(&slides, 7, 100.0), [1.0; 4]);
        assert_eq!(bar(&slides, 1, -1.0), [0.0; 4]);
    }

    #[test]
    fn genres_go_by_time_and_unknown_ones_are_asked_for() {
        let mut kept = Kept::default();
        for (song, hours) in [("a — Rock1", 3.0), ("b — Pop", 5.0), ("c — Rock2", 3.0), ("d — Odd", 9.0), ("e — New", 1.0), ("f — Blank", 1.0)] {
            hear(&mut kept, "2027-05-01", song, hours * HOUR, 1);
        }
        let all = Year::new(&kept, 2027).unwrap().all;
        assert!(genres(&all, &kept.known).is_empty());
        assert_eq!(without_genre(&all, &kept.known, 2), ["Odd", "Pop"]);
        for (artist, genre) in [("Rock1", "Rock"), ("Rock2", "Rock"), ("Pop", "Pop"), ("Odd", "Music"), ("Blank", "")] {
            kept.known.list("ArtistGenres").insert(artist.into(), genre.into());
        }
        assert_eq!(genres(&all, &kept.known), [("Rock".into(), 6.0 * HOUR), ("Pop".into(), 5.0 * HOUR)]);
        assert_eq!(without_genre(&all, &kept.known, 10), ["New"]);
    }
}
