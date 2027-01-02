//! Counts what's listened to, and adds it to the files on threads that then end. The rules are in
//! core's `listening.rs`, and the files in its `history.rs`.

use crate::watch::media::{Order, Square, shrink_stream};
use crate::draw::canvas::Picture;
use crate::draw::surfaces::{ARTIST, BEHIND, Behind, View};
use crate::watch::notices::{BADGE, Notice, Opens, line};
use crate::{App, Heard, WM_NEWS, post, ticks_now};
use islet_core::cover::{backdrop, round_corners};
use islet_core::date::{Date, duration};
use islet_core::history::{History, Today, cover_file, cover_name};
use islet_core::listening::{Listener, Track, Unsaved, counts};
use islet_core::lyrics::clean;
use islet_core::playback::SECOND;
use islet_core::year::{Year, open_on};
use islet_shared::local_now;
use std::io;
use std::path::Path;
use std::sync::mpsc::Sender;
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::SHCreateMemStream;

const COUNT_EVERY: Duration = Duration::from_secs(1);
/// Longer than this between two counts, the PC was asleep or busy.
const TOO_LONG: Duration = Duration::from_secs(5);
/// At most this much is lost if the PC loses power.
const SAVE_EVERY: Duration = Duration::from_secs(60);
/// The day's music is told of from this hour, if there was at least this much.
const EVENING: usize = 21;
const ENOUGH: f64 = 600.0;
/// How far the artist's cover is blurred, in units: its shapes still show.
pub const BLUR: usize = 5;

#[derive(Default)]
pub struct Keeper {
    listener: Listener,
    /// When to count next, and when it last did.
    pub count_at: Option<Instant>,
    counted: Option<Instant>,
    pub save_at: Option<Instant>,
    saving: Option<JoinHandle<()>>,
    /// The song last saved because it had just come on.
    came_on: String,
    pub today: Today,
    /// The cover of the day's artist: its file's name, itself, and behind the open clock.
    pub artist: Option<(String, Picture, View)>,
    /// The day whose evening was told of, or needn't be.
    told: Option<Date>,
    /// The day it was last asked whether there's enough for a year in music, the year there is, and
    /// its notice until it can be shown.
    year_asked: Option<Date>,
    pub year: Option<i32>,
    year_notice: Option<Notice>,
}

impl Keeper {
    /// The day's artist behind the open clock, if there's one to show. `heard` is what goes under the name.
    pub fn behind<'a>(&'a self, name: &'a [u16], heard: &'a [u16]) -> Option<Behind<'a>> {
        let (_, cover, view) = self.artist.as_ref().filter(|_| !name.is_empty())?;
        Some(Behind { view, artist: Some((cover, name, heard)), pet: false })
    }
}

impl App {
    /// Counts the time since the last count, if the same player still plays a song.
    pub fn count(&mut self, now: Instant) {
        let before = self.keeper.counted.take();
        self.keeper.count_at = None;
        let Some(playing) = self.playing.as_ref().filter(|p| self.keeps && p.song.timeline.playing) else { return };
        let song = &playing.song;
        let [mut title, mut artist] = [&song.title, &song.artist].map(|t| String::from_utf16_lossy(t));
        let square_cover = song.cover.as_ref().is_some_and(|c| c.square);
        // A video goes by its song's name. The channel's own is the artist until the title says otherwise.
        if song.album.is_empty() && artist != song.player && (song.is_song || song.site == Some("YouTube")) {
            (artist, title) = clean(&artist, &title, true);
        }
        let track = Track {
            source: song.source,
            player: &song.player,
            site: song.site,
            title: &title,
            artist: &artist,
            album: &song.album,
            is_song: song.is_song,
            square_cover,
            length: song.timeline.duration as f64 / SECOND as f64,
        };
        if !counts(&track) {
            return;
        }
        self.keeper.counted = Some(now);
        self.keeper.count_at = Some(now + COUNT_EVERY);
        let Some(gap) = before.map(|at| now - at).filter(|gap| *gap < TOO_LONG) else { return };
        let position = song.timeline.at(ticks_now()) as f64 / SECOND as f64;
        self.keeper.listener.hear(local_now(), gap.as_secs_f64(), &track, Some(position));
        let came_on = self.keeper.listener.settled().is_some_and(|song| song != self.keeper.came_on);
        if came_on {
            self.keeper.came_on = self.keeper.listener.settled().unwrap_or_default().into();
        }
        let due = if came_on { now } else { now + SAVE_EVERY };
        self.keeper.save_at = Some(self.keeper.save_at.map_or(due, |at| at.min(due)));
    }

    /// Adds what was heard to the files. The first time it also brings Islet's over.
    pub fn save_listening(&mut self) {
        self.keeper.save_at = None;
        if !self.keeps {
            return;
        }
        if self.keeper.saving.as_ref().is_some_and(|s| !s.is_finished()) {
            self.keeper.save_at = Some(Instant::now() + COUNT_EVERY);
            return;
        }
        let heard = std::mem::take(&mut self.keeper.listener.unsaved);
        let hears = self.hears.clone();
        // If no thread can be made, that minute isn't counted.
        self.keeper.saving = Builder::new().name("listening".into()).spawn(move || add(heard, &hears)).ok();
    }

    /// On closing: waits for a save that's under way, and adds the rest.
    pub fn save_last(&mut self) {
        if let Some(saving) = self.keeper.saving.take() {
            let _ = saving.join();
        }
        while let Ok(heard) = self.heard.try_recv() {
            if let Heard::Saved(Err(unsaved)) = heard {
                self.keeper.listener.unsaved.put_back(unsaved);
            }
        }
        if self.keeps && !self.keeper.listener.unsaved.days.is_empty() {
            let _ = History::open().and_then(|h| h.add(&self.keeper.listener.unsaved, local_now().date));
        }
    }

    /// The Settings window reads the files now, or (`changed`) took something out of them.
    pub fn history_wanted(&mut self, changed: bool) {
        if changed {
            self.keeper.listener.tell_again();
            // What was taken out may have been the year.
            self.keeper.year_asked = None;
        }
        self.save_listening();
    }

    pub fn hear_saved(&mut self, saved: Result<(Today, Vec<String>), Unsaved>) {
        let (today, bare) = match saved {
            Ok(saved) => saved,
            // Something else has the files open. The next minute has another go.
            Err(unsaved) => {
                self.keeper.listener.unsaved.put_back(unsaved);
                self.keeper.save_at = Some(Instant::now() + SAVE_EVERY);
                return;
            }
        };
        self.dirty |= self.keeper.today != today;
        self.keeper.today = today;
        self.read_artist();
        self.tell_evening();
        self.tell_year();
        let Some(song) = self.keeper.listener.settled().filter(|s| bare.iter().any(|b| b == s)) else { return };
        let Some(playing) = &self.playing else { return };
        // One that was looked up isn't the player's. The Settings window looks for those.
        if self.search.cover.is_some() || playing.song.cover.as_ref().is_none_or(|c| !c.square) {
            return;
        }
        let name = cover_name(song, &playing.song.album);
        let Some(file) = cover_file(&name) else { return };
        let (song, hears) = (song.to_string(), self.hears.clone());
        let done = Box::new(move || {
            let _ = hears.send(Heard::CoverKept(song, name));
            post(WM_NEWS, 0, 0);
        });
        let _ = self.orders.send(Order::KeepCover { title: playing.song.title.clone(), file, done });
    }

    pub fn cover_kept(&mut self, song: String, name: String) {
        self.keeper.listener.unsaved.covers.insert(song, name);
        self.keeper.save_at = self.keeper.save_at.or(Some(Instant::now() + COUNT_EVERY));
    }

    /// Under the date on the clock's card: "2 h 14 min today · Arctic Monkeys".
    pub fn listened_today(&self) -> Vec<u16> {
        let today = &self.keeper.today;
        if !self.settings.daily_summary || today.seconds < 60.0 || today.date != Some(local_now().date) {
            return vec![];
        }
        let by = if today.artist.is_empty() { String::new() } else { format!(" · {}", today.artist) };
        line(&format!("{} today{by}", duration(today.seconds)))
    }

    /// Reads the cover of the day's artist on a thread that then ends, if it isn't the one that's there.
    pub fn read_artist(&mut self) {
        let name = self.keeper.today.cover.clone();
        if self.keeper.artist.as_ref().is_some_and(|a| a.0 == name) {
            return;
        }
        // Gone at once: if the new one can't be read, the old one isn't left under the new name.
        self.keeper.artist = None;
        let Some(file) = cover_file(&name) else { return };
        let (hears, scale) = (self.hears.clone(), self.canvas.scale);
        // If no thread can be made, the clock does without.
        let _ = Builder::new().name("artist".into()).spawn(move || {
            // SAFETY: once, first thing on this thread, for reading the cover. Undone below, when nothing is left of it.
            let ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if let Some((cover, behind)) = artist_pictures(&file, scale) {
                let _ = hears.send(Heard::Artist(name, cover, behind));
                post(WM_NEWS, 0, 0);
            }
            if ready.is_ok() {
                // SAFETY: see above.
                unsafe { CoUninitialize() };
            }
        });
    }

    pub fn hear_artist(&mut self, name: String, (size, pixels): Square, cells: Vec<u32>) {
        let Some(picture) = Picture::new(size, pixels).filter(|_| name == self.keeper.today.cover) else { return };
        self.keeper.artist = Some((name, picture, View { cells, across: BEHIND.0 as usize, size: 1.0 }));
        self.dirty = true;
    }

    pub fn shows_artist(&self) -> bool {
        self.keeper.artist.is_some() && !self.listened_today().is_empty()
    }

    /// The day's artist, and "Most played today · 33 min of music". Empty like `listened_today`.
    pub fn artist_today(&self) -> (Vec<u16>, Vec<u16>) {
        let today = &self.keeper.today;
        if self.listened_today().is_empty() {
            return (vec![], vec![]);
        }
        (line(&today.artist), line(&format!("Most played today · {} of music", duration(today.seconds))))
    }

    /// Once in the evening, sums up the day, or on Sundays the week. Not over a game: then it comes after.
    pub fn tell_evening(&mut self) {
        let (now, today) = (local_now(), &self.keeper.today);
        let enough = today.date == Some(now.date) && today.seconds >= ENOUGH;
        let due = self.keeps && self.settings.daily_summary && now.hour() >= EVENING && enough;
        if !due || self.hidden_for_app || self.keeper.told == Some(now.date) {
            return;
        }
        self.keeper.told = Some(now.date);
        let scale = self.canvas.scale;
        // If no thread can be made, there's no summary today.
        self.work_out("evening", move || evening(now.date, scale).ok().flatten().map(Heard::Notice));
    }

    /// While the year in music can be seen, asks once a day whether there's enough for one, and shows
    /// its notice the first time. Not over a game: then it comes after.
    pub fn tell_year(&mut self) {
        let today = local_now().date;
        let Some(year) = open_on(today) else { return };
        if !self.keeps || !self.has_player || self.hidden_for_app {
            return;
        }
        if let Some(notice) = self.keeper.year_notice.take() {
            self.add_notice(notice);
        }
        if self.keeper.year_asked == Some(today) {
            return;
        }
        self.keeper.year_asked = Some(today);
        let scale = self.canvas.scale;
        // If no thread can be made, it's asked again tomorrow.
        self.work_out("year", move || year_in_music(year, scale).ok().map(|(year, notice)| Heard::Year(year, notice)));
    }

    pub fn hear_year(&mut self, year: Option<i32>, notice: Option<Notice>) {
        self.keeper.year = year;
        if notice.is_some() {
            self.keeper.year_notice = notice;
            self.tell_year();
        }
    }

    /// On a thread that then ends, as it reads the files and maybe a cover.
    fn work_out(&self, name: &str, work: impl FnOnce() -> Option<Heard> + Send + 'static) {
        let hears = self.hears.clone();
        let _ = Builder::new().name(name.into()).spawn(move || {
            // SAFETY: once, first thing on this thread, for reading the cover. Undone below, when nothing is left of it.
            let ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if let Some(heard) = work() {
                let _ = hears.send(heard);
                post(WM_NEWS, 0, 0);
            }
            if ready.is_ok() {
                // SAFETY: see above.
                unsafe { CoUninitialize() };
            }
        });
    }
}

fn add(heard: Unsaved, hears: &Sender<Heard>) {
    let added = History::open().and_then(|h| h.add(&heard, local_now().date));
    let _ = hears.send(Heard::Saved(added.map_err(|_| heard)));
    post(WM_NEWS, 0, 0);
}

/// The cover itself, and a blurred one the size of what's behind the open clock.
pub fn artist_pictures(file: &Path, scale: f64) -> Option<(Square, Vec<u32>)> {
    let file = std::fs::read(file).ok()?;
    // SAFETY: Windows copies the bytes.
    let stream = unsafe { SHCreateMemStream(Some(&file)) }?;
    let [mut cover, large] = shrink_stream(&stream, [ARTIST.0, 192.0 / scale], scale).ok()??.2;
    round_corners(&mut cover.1, cover.0, ARTIST.1 * scale);
    Some((cover, backdrop(&large.1, large.0, BEHIND.0 as usize, BEHIND.1 as usize, BLUR)))
}

/// `None` if Islet or an earlier run of the island already told of it.
fn evening(today: Date, scale: f64) -> io::Result<Option<Notice>> {
    let kept = {
        let history = History::open()?;
        if history.known()?.date("SummaryShownOn") == Some(today) {
            return Ok(None);
        }
        history.change(|known| _ = known.0.insert("SummaryShownOn".into(), today.to_string().into()))?;
        history.read()?
    };
    let week = today.weekday() == 0;
    let period = kept.period(if week { today.plus(-6) } else { today }, today);
    let (song, artist) = (period.songs.first(), period.artists.first());
    let detail = [artist.map(|a| format!("Mostly {}", a.name)), song.map(|s| format!("top song: {}", s.name))];
    let detail = detail.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let picture = badge(song.and_then(|s| s.cover.as_deref()), scale);
    Ok(Some(Notice {
        title: line(&format!("{} of music {}", duration(period.seconds), if week { "this week" } else { "today" })),
        message: line(if detail.is_empty() { "Thanks for the company" } else { &detail }),
        face: None,
        picture,
        icon: 0xE8D6,
        colour: 0xFF1D_B954,
        opens: Opens::Settings("Listening"),
        file: None,
    }))
}

/// A cover for a notice.
fn badge(cover: Option<&str>, scale: f64) -> Option<Square> {
    let file = std::fs::read(cover_file(cover?)?).ok()?;
    // SAFETY: Windows copies the bytes.
    let stream = unsafe { SHCreateMemStream(Some(&file)) }?;
    let [mut picture] = shrink_stream(&stream, [BADGE.0], scale).ok()??.2;
    round_corners(&mut picture.1, picture.0, BADGE.1 * scale);
    Some(picture)
}

/// The year, if there's enough of it to tell, and its notice if Islet or an earlier run of the island
/// didn't show one.
fn year_in_music(year: i32, scale: f64) -> io::Result<(Option<i32>, Option<Notice>)> {
    let told = {
        let history = History::open()?;
        let kept = history.read()?;
        let Some(told) = Year::new(&kept, year) else { return Ok((None, None)) };
        if kept.known.0.get("WrappedShownYear").and_then(|y| y.as_i64()) == Some(year.into()) {
            return Ok((Some(year), None));
        }
        history.change(|known| _ = known.0.insert("WrappedShownYear".into(), year.into()))?;
        told
    };
    let artist = told.all.artists.first();
    let minutes = grouped((told.all.seconds / 60.0) as u64);
    let mostly = artist.map_or_else(|| " of music".into(), |a| format!(", mostly {}", a.name));
    let notice = Notice {
        title: line(&format!("Your {year} in music is here")),
        message: line(&format!("{minutes} minutes{mostly}")),
        face: None,
        picture: badge(artist.and_then(|a| a.cover.as_deref()), scale),
        icon: 0xE8D6,
        colour: 0xFF1D_B954,
        opens: Opens::Year,
        file: None,
    };
    Ok((Some(year), Some(notice)))
}

/// "48,214"
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minutes_are_grouped_in_threes() {
        assert_eq!([0, 60, 999, 1000, 48_214, 1_234_567].map(grouped), ["0", "60", "999", "1,000", "48,214", "1,234,567"]);
    }
}


