//! The Listening page: what was played, how much and when, as Islet showed it. It's one control that
//! draws everything itself, with a window over it for a song, artist or album up close.

use crate::look::{self, Look};
use crate::paint::{self, Align, Area, Canvas, Fill, Picture, argb_of, line};
use islet_core::cover::{blend, stand_in, tone_between};
use islet_core::date::{Date, duration, hour_name, tight};
use islet_core::files;
use islet_core::history::{History, Kept, cover_file, cover_name};
use islet_core::listening::{Period, Ranked, What, last_days, totals};
use islet_core::lyrics::Wanted;
use islet_core::settings::Settings;
use islet_core::year::{Year, open_on};
use islet_shared::web::{Limits, Web};
use islet_shared::{PLAYER, beside, clipboard, local_now, show_year, tell_save};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SMONTHDAY};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{FOLDERID_Pictures, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

pub const CLASS: PCWSTR = w!("RustedIsletSettingsListening");
/// To the Settings window: the history was read, or the page has a new height.
pub const WM_READ: u32 = WM_APP + 2;
pub const WM_TALLER: u32 = WM_APP + 3;

const VIEWS: [&str; 6] = ["Day", "Week", "Month", "6 months", "Year", "All time"];
const DAY: usize = 0;
const WEEK: usize = 1;
const MONTH: usize = 2;
const HALF_YEAR: usize = 3;
const YEAR: usize = 4;
const ALL_TIME: usize = 5;

/// Each top list shows five, and opens to ten.
const TOP: usize = 5;
const MORE: usize = 10;

const REFRESH: usize = 1;
const FLASH: usize = 2;
const RISE: usize = 3;
/// How long a bar takes to rise when the page opens, in milliseconds.
const RISING: f64 = 420.0;

/// What a click there does.
#[derive(Clone)]
enum Does {
    Nothing,
    View(usize),
    Day(Date),
    Share,
    /// Opens or closes one of the top lists.
    More(usize),
    Details(Box<Ranked>),
    Close,
    Spotify(String),
    Forget(Box<Ranked>),
    /// Opens the year in music.
    Year,
}

/// A place that answers to the pointer or the keyboard.
struct Hit {
    area: Area,
    radius: f64,
    does: Does,
    /// Shown while the pointer rests there.
    tip: String,
    /// What screen readers say for it.
    name: String,
    /// A chart's bar, which fades a little instead of the place lighting up.
    bar: Option<Area>,
}

#[derive(Clone, Copy)]
struct Inks {
    card: u32,
    line: u32,
    text: u32,
    dim: u32,
    control: u32,
    accent: u32,
    soft: u32,
    accent_text: u32,
    light: bool,
}

impl Inks {
    fn new(look: &Look) -> Self {
        let c = &look.colours;
        let accent = argb_of(c.accent);
        Self {
            card: argb_of(c.card),
            line: argb_of(c.line),
            text: argb_of(c.text),
            dim: argb_of(c.dim),
            // It's on the page itself too, where a light button wouldn't show.
            control: argb_of(if c.light { c.hot } else { c.button }),
            light: c.light,
            accent,
            soft: accent & 0xFF_FFFF | (if c.light { 34 } else { 48 }) << 24,
            accent_text: argb_of(if c.contrast { c.text } else { c.on_picked }),
        }
    }
}

type Pictures = HashMap<(String, i32), Option<Rc<Picture>>>;

/// A drawing in the making. It's made twice: the first time only finds out how high everything is, so
/// that the second time cards can be drawn before what's on them.
struct Sheet<'a> {
    canvas: Canvas,
    pictures: &'a mut Pictures,
    ink: Inks,
    width: f64,
    y: f64,
    cards: Vec<Area>,
    next: usize,
    hits: Vec<Hit>,
    /// Bars that rise as the page opens, and how long each waits.
    rise: Vec<(Area, f64)>,
}

impl Sheet<'_> {
    fn text(&mut self, text: &str, face: paint::Face, colour: u32, (x, y, w): (f64, f64, f64), align: Align) {
        self.canvas.text(text, face, colour, Area { x, y, w, h: line(face.0) }, align);
    }

    fn card(&mut self) {
        let (number, y) = (self.next, self.y);
        self.next += 1;
        if let Some(&area) = self.cards.get(number) {
            self.canvas.fill(area, 12.0, &Fill::Plain(self.ink.card));
            self.canvas.fill(area, 12.0, &Fill::Edge(self.ink.line, 1.0));
        } else {
            self.cards.push(Area { x: 0.0, y, w: self.width, h: 0.0 });
        }
        self.y += 1.0;
    }

    fn end_card(&mut self) {
        self.y += 1.0;
        let y = self.y;
        // One card at a time, so it's the last one begun.
        if let Some(card) = self.cards.get_mut(self.next - 1) {
            card.h = y - card.y;
        }
    }

    fn divider(&mut self) {
        let area = Area { x: 16.0, y: self.y, w: self.width - 32.0, h: 1.0 };
        self.canvas.fill(area, 0.0, &Fill::Plain(self.ink.line));
        self.y += 1.0;
    }

    fn hit(&mut self, area: Area, radius: f64, does: Does, tip: String, name: String) {
        self.hits.push(Hit { area, radius, does, tip, name, bar: None });
    }

    fn picture(&mut self, item: &Ranked, size: f64) -> Option<Rc<Picture>> {
        let (name, pixels) = (item.cover.as_ref()?, (size * self.canvas.scale).round() as i32);
        let read = || Picture::read(&cover_file(name)?, pixels).map(Rc::new);
        self.pictures.entry((name.clone(), pixels)).or_insert_with(read).clone()
    }

    /// An item's picture, or one made from its name.
    fn art(&mut self, item: &Ranked, x: f64, y: f64, size: f64, radius: f64) -> Option<Rc<Picture>> {
        let area = Area { x, y, w: size, h: size };
        let picture = self.picture(item, size);
        match &picture {
            Some(picture) => self.canvas.fill(area, radius, &Fill::Picture(picture)),
            None => {
                let (from, to, initials) = stand_in(&item.name, &item.artist);
                self.canvas.fill(area, radius, &Fill::Shade(&[(from, 0.0), (to, 1.0)], (1.0, 1.0)));
                let share = if initials.chars().count() > 1 { 0.32 } else { 0.4 };
                self.canvas.text(&initials, (size * share, true), 0xEAFF_FFFF, area, Align::Middle);
            }
        }
        picture
    }

    fn shadow(&mut self, area: Area, radius: f64, blur: f64, depth: f64, strength: f64) {
        const STEPS: u32 = 8;
        let alpha = (strength / f64::from(STEPS) * 255.0).round() as u32;
        for i in 0..STEPS {
            let out = blur / 2.0 * (1.0 - 2.0 * f64::from(i) / f64::from(STEPS));
            let area = Area { y: area.y + depth, ..area }.inset(-out);
            self.canvas.fill(area, (radius + out).max(2.0), &Fill::Plain(alpha << 24));
        }
    }

    /// A small pill in the accent's wash. Returns how wide it is.
    fn badge(&mut self, text: &str, x: f64, y: f64) -> f64 {
        let w = self.canvas.width_of(text, (10.5, true)) + 12.0;
        let area = Area { x, y, w, h: 17.0 };
        self.canvas.fill(area, 6.0, &Fill::Plain(self.ink.soft));
        self.canvas.text(text, (10.5, true), self.ink.accent_text, area, Align::Middle);
        w
    }

    /// Returns how wide it is.
    fn pill(&mut self, text: &str, (x, y): (f64, f64), from_right: bool, does: Does, tip: &str) -> f64 {
        let w = self.canvas.width_of(text, (12.5, true)) + 28.0;
        let area = Area { x: if from_right { x - w } else { x }, y, w, h: 29.0 };
        self.canvas.fill(area, 15.0, &Fill::Plain(self.ink.control));
        self.canvas.text(text, (12.5, true), self.ink.text, area, Align::Middle);
        self.hit(area, 15.0, does, tip.into(), format!("{text}, button"));
        w
    }

    /// A chart's name, with a quieter note at its right.
    fn caption(&mut self, title: &str, note: &str, (x, w): (f64, f64)) {
        self.text(title, (12.5, true), self.ink.text, (x, self.y, w), Align::Left);
        self.text(note, (11.5, false), self.ink.dim, (x, self.y, w), Align::Right);
        self.y += line(12.5);
    }

    fn heading(&mut self, title: &str) {
        self.y += 22.0;
        self.text(title, (13.0, true), self.ink.text, (4.0, self.y, self.width - 100.0), Align::Left);
        self.y += line(13.0) + 8.0;
    }

    fn note(&mut self, text: &str) {
        self.y += 14.0;
        self.y += self.canvas.wrapped(text, (12.0, false), self.ink.dim, (17.0, self.y, self.width - 34.0), 3);
        self.y += 14.0;
    }
}

/// Everything the page shows.
struct Shown {
    view: usize,
    /// The picked day, or the last of the days shown.
    day: Date,
    today: Date,
    first: Date,
    last: Date,
    counted: i32,
    period: Period,
    previous: Option<Period>,
    /// Each bar of the chart by days, or else by weeks, months or years.
    bars: Vec<(Date, f64)>,
    stretch: Stretch,
    open: [bool; 3],
    hours24: bool,
    day_first: bool,
    flash: &'static str,
    /// The year in music there is to watch now.
    year: Option<i32>,
}

#[derive(Clone, Copy, PartialEq)]
enum Stretch {
    Days,
    Weeks,
    Months,
    Years,
}

/// The first and last day a view shows.
fn days_of(view: usize, day: Date, today: Date, began: Date) -> (Date, Date) {
    let days = match view {
        DAY => return (day, day),
        WEEK => 7,
        MONTH => 30,
        HALF_YEAR => 182,
        YEAR => 365,
        _ => (today.since(began) + 1).max(1),
    };
    (today.plus(1 - days), today)
}

impl Shown {
    fn new(kept: &Kept, view: usize, day: Date, open: [bool; 3], flash: &'static str) -> Self {
        let today = local_now().date;
        let began = kept.first_day().unwrap_or(today);
        let (first, last) = days_of(view, day, today, began);
        // The same length of time just before, to compare with, unless counting began within it.
        let length = last.since(first) + 1;
        let previous = (view <= WEEK && began <= first.plus(-length)).then(|| kept.period(first.plus(-length), last.plus(-length)));
        let (bars, stretch) = match view {
            DAY | WEEK | MONTH => {
                let days = if view == MONTH { 30 } else { 7 };
                let heard = |d: Date| kept.days.get(&d).map_or(0.0, |d| d.seconds);
                ((0..days).map(|i| today.plus(i - days + 1)).map(|d| (d, heard(d))).collect(), Stretch::Days)
            }
            HALF_YEAR => (totals(&kept.days, (first.max(began), today), Date::week), Stretch::Weeks),
            YEAR => {
                let start = (0..11).fold(today.month(), |month, _| month.plus(-1).month());
                (totals(&kept.days, (start.max(began), today), Date::month), Stretch::Months)
            }
            _ if today.since(first) > 730 => (totals(&kept.days, (first, today), Date::year), Stretch::Years),
            _ => (totals(&kept.days, (first, today), Date::month), Stretch::Months),
        };
        Self {
            view,
            day,
            today,
            first,
            last,
            counted: (last.since(first.max(began)) + 1).max(1),
            period: kept.period(first, last),
            previous,
            bars,
            stretch,
            open,
            hours24: Settings::read(&files::text()).is_some_and(|s| s.hours24),
            day_first: day_first(),
            flash,
            year: None,
        }
    }

    fn name(&self) -> &'static str {
        match self.view {
            WEEK => "Last 7 days",
            MONTH => "Last 30 days",
            HALF_YEAR => "Last 6 months",
            YEAR => "Last 12 months",
            ALL_TIME => "All time",
            _ if self.day == self.today => "Today",
            _ if self.day == self.today.plus(-1) => "Yesterday",
            _ => self.day.weekday_name(),
        }
    }

    fn range(&self) -> String {
        format!("{} \u{2013} {}", self.first.month_day(self.day_first), self.last.month_day(self.day_first))
    }

    fn before(&self) -> &'static str {
        match self.view {
            DAY if self.day == self.today => "yesterday",
            DAY => "the day before",
            _ => "last week",
        }
    }

    fn draw(&self, s: &mut Sheet) {
        self.header(s);
        if let Some(year) = self.year {
            banner(s, year);
        }
        let songs = &self.period.songs;
        if let Some(song) = songs.first() {
            self.hero(s, song);
            s.y += 12.0;
        }
        s.card();
        s.y += 14.0;
        self.tiles(s);
        s.y += 14.0;
        s.divider();
        s.y += 14.0;
        self.chart(s);
        s.y += 14.0;
        s.divider();
        s.y += 14.0;
        self.hours(s);
        s.y += 14.0;
        if !self.period.sources.is_empty() {
            s.divider();
            s.y += 14.0;
            self.sources(s);
            s.y += 14.0;
        }
        s.end_card();
        if songs.is_empty() {
            s.y += 12.0;
            s.card();
            s.note(match self.view {
                WEEK => "No songs played this week yet.",
                MONTH => "No songs played this month yet.",
                HALF_YEAR => "No songs played in the last 6 months yet.",
                YEAR => "No songs played in the last year yet.",
                ALL_TIME => "No songs played yet.",
                _ if self.day == self.today => "No songs yet today. They show up here once they've played for a minute.",
                _ => "No songs played on this day.",
            });
            s.end_card();
            return;
        }
        self.highlights(s);

        let shown = self.top(s, "Top songs", 0, songs);
        s.card();
        for (i, song) in shown.iter().enumerate() {
            if i > 0 {
                s.divider();
            }
            self.song(s, i + 1, song);
        }
        s.end_card();
        for (list, title, items, none) in [
            (1, "Top artists", &self.period.artists, "No artist names on what played."),
            (2, "Top albums", &self.period.albums, "No album names on what played."),
        ] {
            let shown = self.top(s, title, list, items);
            s.card();
            if shown.is_empty() { s.note(none) } else { shelf(s, shown) }
            s.end_card();
        }
    }

    fn header(&self, s: &mut Sheet) {
        let name = self.name();
        s.text(name, (15.0, true), s.ink.text, (4.0, 0.0, 300.0), Align::Left);
        let x = 14.0 + s.canvas.width_of(name, (15.0, true));
        let dates = if self.view == DAY { self.day.short(self.day_first) } else { self.range() };
        s.text(&dates, (12.5, false), s.ink.dim, (x, 2.0, 200.0), Align::Left);
        s.text(self.flash, (11.5, false), s.ink.dim, (4.0, 22.0, 400.0), Align::Left);
        if !self.period.songs.is_empty() {
            let tip = "Copy a picture of this recap, and save it in Pictures";
            s.pill("Share", (s.width - 10.0, 4.0), true, Does::Share, tip);
        }
        let track = Area { x: 0.0, y: 50.0, w: s.width, h: 30.0 };
        s.canvas.fill(track, 9.0, &Fill::Plain(s.ink.control));
        let each = (s.width - 2.0) / VIEWS.len() as f64;
        for (i, view) in VIEWS.iter().enumerate() {
            let area = Area { x: 1.0 + each * i as f64, y: 51.0, w: each, h: 28.0 }.inset(1.0);
            let chosen = i == self.view;
            if chosen {
                s.canvas.fill(area, 7.0, &Fill::Plain(s.ink.soft));
            }
            let colour = if chosen { s.ink.accent_text } else { s.ink.dim };
            s.canvas.text(view, (12.0, chosen), colour, area, Align::Middle);
            let name = format!("{view}{}", if chosen { ", chosen" } else { "" });
            s.hit(area, 7.0, Does::View(i), String::new(), name);
        }
        s.y = 92.0;
    }

    /// The top song, large, over a wash of its cover's colour.
    fn hero(&self, s: &mut Sheet, song: &Ranked) {
        let colour = s.picture(song, 104.0).map_or_else(|| stand_in(&song.name, &song.artist).0, |p| p.colour());
        let tint = tone_between(colour, if s.ink.light { 0.86 } else { 0.2 }, 0.3, 0.75);
        let area = Area { x: 0.0, y: s.y, w: s.width, h: 142.0 };
        s.canvas.fill(area, 14.0, &Fill::Shade(&[(tint, 0.0), (s.ink.card, 1.0)], (1.0, 1.0)));
        s.canvas.fill(area, 14.0, &Fill::Edge(s.ink.line, 1.0));
        s.shadow(Area { x: 19.0, y: s.y + 19.0, w: 104.0, h: 104.0 }, 12.0, 22.0, 6.0, 0.45);
        s.art(song, 19.0, s.y + 19.0, 104.0, 12.0);

        let label = match self.view {
            WEEK => "TOP SONG THIS WEEK".to_string(),
            MONTH => "TOP SONG THIS MONTH".to_string(),
            HALF_YEAR => "TOP SONG \u{B7} LAST 6 MONTHS".to_string(),
            YEAR => "TOP SONG \u{B7} LAST 12 MONTHS".to_string(),
            ALL_TIME => "TOP SONG OF ALL TIME".to_string(),
            _ => format!("TOP SONG \u{B7} {}", self.name().to_uppercase()),
        };
        let artist = if song.artist.is_empty() { 0.0 } else { line(13.5) };
        let high = line(11.0) + 4.0 + line(21.0) + artist + 10.0 + 17.0;
        let (x, w) = (143.0, s.width - 162.0);
        let mut y = s.y + (142.0 - high) / 2.0;
        s.text(&label, (11.0, true), s.ink.accent_text, (x, y, w), Align::Left);
        y += line(11.0) + 4.0;
        s.text(&song.name, (21.0, true), s.ink.text, (x, y, w), Align::Left);
        y += line(21.0);
        s.text(&song.artist, (13.5, false), s.ink.dim, (x, y, w), Align::Left);
        y += artist + 10.0;
        let facts = plays_and_time(song);
        s.text(&facts, (12.0, false), s.ink.dim, (x, y, w), Align::Left);
        let mut at = x + s.canvas.width_of(&facts, (12.0, false)) + 8.0;
        if song.streak >= 3 {
            at += s.badge(&format!("On repeat \u{B7} {}\u{D7} in a row", song.streak), at, y) + 8.0;
        }
        if song.is_new {
            s.badge("New to you", at, y);
        }
        s.hit(area, 14.0, Does::Details(Box::new(song.clone())), String::new(), format!("{label}: {}", spoken(song)));
        s.y += 142.0;
    }

    /// The headline numbers side by side, with how they compare to the time before.
    fn tiles(&self, s: &mut Sheet) {
        let (p, now) = (&self.period, self.period.seconds);
        let mut change = None;
        if let Some(before) = self.previous.as_ref().map(|p| p.seconds).filter(|b| *b >= 60.0) {
            let (more, than) = (now - before, self.before());
            change = Some(match more {
                _ if more.abs() < 60.0 => (format!("Same as {than}"), more >= 0.0),
                _ if more > 0.0 => (format!("\u{2191} {} vs {than}", tight(more)), true),
                _ => (format!("\u{2193} {} vs {than}", tight(-more)), false),
            });
        }
        let count = |n: usize, one: &'static str, many: &'static str| (n.to_string(), if n == 1 { one } else { many });
        let mut tiles = vec![(tight(now), "Listened")];
        if self.view != DAY {
            tiles.push((tight(now / f64::from(self.counted)), "A day, on average"));
        }
        tiles.push(count(p.plays() as usize, "Play", "Plays"));
        if self.view == DAY {
            tiles.push(count(p.songs.len(), "Song", "Songs"));
        }
        tiles.push(count(p.artists.len(), "Artist", "Artists"));
        tiles.push((p.peak_hour().map_or("\u{2013}".into(), |h| hour_name(h, self.hours24)), "Peak hour"));
        numbers(s, &tiles, 17.0, s.width - 34.0, 19.0, 11.5, 1.0);
        if let Some((text, up)) = change {
            let (colour, w) = (if up { s.ink.accent_text } else { s.ink.dim }, (s.width - 34.0) / tiles.len() as f64 - 8.0);
            s.y += 3.0 + s.canvas.wrapped(&text, (11.0, false), colour, (17.0, s.y + 3.0, w), 2);
        }
    }

    /// A bar for each day, or for each week, month or year of the longer views.
    fn chart(&self, s: &mut Sheet) {
        const TALLEST: f64 = 64.0;
        let (month, days) = (self.view == MONTH, self.stretch == Stretch::Days);
        let (title, note) = match self.stretch {
            Stretch::Days => (if month { "This month" } else { "This week" }, "Pick a day to see it"),
            Stretch::Weeks => ("By week", ""),
            Stretch::Months => ("By month", ""),
            Stretch::Years => ("By year", ""),
        };
        s.caption(title, note, (17.0, s.width - 34.0));
        s.y += 10.0;
        let narrow = month || self.stretch == Stretch::Weeks;
        let (gap, radius) = (if narrow { 1.5 } else if days { 7.0 } else { 5.0 }, if narrow { 3.0 } else { 5.0 });
        let most = self.bars.iter().fold(1.0, |most: f64, bar| most.max(bar.1));
        let each = (s.width - 34.0) / self.bars.len().max(1) as f64;
        for (i, &(date, seconds)) in self.bars.iter().enumerate() {
            let x = 17.0 + each * i as f64;
            let picked = self.view == DAY && date == self.day;
            let w = (each - 2.0 * gap).clamp(1.0, 34.0);
            let h = (seconds / most * TALLEST).max(3.0);
            let bar = Area { x: x + (each - w) / 2.0, y: s.y + TALLEST + 16.0 - h, w, h };
            let colour = match () {
                _ if seconds < 60.0 => s.ink.control,
                _ if picked || self.view != DAY => s.ink.accent,
                _ => s.ink.soft,
            };
            s.canvas.fill(bar, radius, &Fill::Plain(colour));
            s.rise.push((bar, i as f64 * if narrow { 10.0 } else if days { 35.0 } else { 30.0 }));
            // Wider than the bar, as the words are too.
            let around = (x - 20.0, each + 40.0);
            if picked && seconds >= 60.0 {
                let y = bar.y - 3.0 - line(10.5);
                s.text(&tight(seconds), (10.5, false), s.ink.accent_text, (around.0, y, around.1), Align::Middle);
            }
            let (year, number, day) = date.ymd();
            let short_month = &date.month_name()[..3];
            let label = match self.stretch {
                Stretch::Days if date == self.today => if month { String::new() } else { "Today".into() },
                Stretch::Days if month => if i % 5 == 4 { day.to_string() } else { String::new() },
                Stretch::Days => date.weekday_name()[..3].into(),
                Stretch::Weeks if i > 0 && self.bars[i - 1].0.month() == date.month() => String::new(),
                Stretch::Weeks => short_month.into(),
                Stretch::Months if number == 1 || i == 0 => format!("{short_month} {year}"),
                Stretch::Months => short_month.into(),
                Stretch::Years => year.to_string(),
            };
            let colour = if picked { s.ink.accent_text } else { s.ink.dim };
            s.text(&label, (11.0, picked), colour, (around.0, s.y + TALLEST + 22.0, around.1), Align::Middle);
            let when = match self.stretch {
                Stretch::Days => date.short(self.day_first),
                Stretch::Weeks => format!("Week of {}", date.short(self.day_first)),
                Stretch::Months => format!("{} {year}", date.month_name()),
                Stretch::Years => year.to_string(),
            };
            let tip = format!("{when}: {}", duration(seconds));
            let area = Area { x, y: s.y, w: each, h: TALLEST + 22.0 + line(11.0) };
            let does = if days { Does::Day(date) } else { Does::Nothing };
            s.hits.push(Hit { area, radius: 4.0, does, name: tip.clone(), tip, bar: Some(bar) });
        }
        s.y += TALLEST + 22.0 + line(11.0);
    }

    /// How the listening spreads over the hours of the day.
    fn hours(&self, s: &mut Sheet) {
        const TALLEST: f64 = 30.0;
        let peak = self.period.peak_hour();
        let note = peak.map_or("No times counted yet".into(), |h| format!("Most around {}", hour_name(h, self.hours24)));
        s.caption("When you listen", &note, (17.0, s.width - 34.0));
        s.y += 10.0;
        let most = self.period.hours.iter().fold(1.0, |most: f64, h| most.max(*h));
        let each = (s.width - 34.0) / 24.0;
        for (hour, &seconds) in self.period.hours.iter().enumerate() {
            let (x, share) = (17.0 + each * hour as f64, seconds / most);
            let h = (share * TALLEST).max(2.0);
            let bar = Area { x: x + 1.5, y: s.y + TALLEST - h, w: each - 3.0, h };
            let strength = if Some(hour) == peak { 1.0 } else { 0.3 + 0.55 * share };
            let colour = if share > 0.0 { blend(s.ink.card, s.ink.accent, strength) } else { s.ink.control };
            s.canvas.fill(bar, 2.0, &Fill::Plain(colour));
            s.rise.push((bar, 120.0 + hour as f64 * 12.0));
            let name = hour_name(hour, self.hours24);
            if hour % 6 == 0 {
                s.text(&name, (10.5, false), s.ink.dim, (x, s.y + TALLEST + 4.0, each * 6.0), Align::Left);
            }
            let tip = format!("{name}: {}", duration(seconds));
            let area = Area { x, y: s.y, w: each, h: TALLEST };
            s.hits.push(Hit { area, radius: 2.0, does: Does::Nothing, name: tip.clone(), tip, bar: Some(bar) });
        }
        s.y += TALLEST + 4.0 + line(10.5);
    }

    /// Each player's share of the time, in its own colour where it has a well-known one.
    fn sources(&self, s: &mut Sheet) {
        let all = &self.period.sources;
        let total = all.iter().map(|s| s.1).sum::<f64>().max(1.0);
        s.caption("Where you listen", &format!("{} on {}", percent(all[0].1 / total), all[0].0), (17.0, s.width - 34.0));
        s.y += 10.0;
        let bar = Area { x: 17.0, y: s.y, w: s.width - 34.0, h: 8.0 };
        let share = |seconds: f64| (seconds / total).max(0.004);
        let shares: f64 = all.iter().map(|s| share(s.1)).sum();
        s.canvas.within(bar, 4.0);
        let mut x = bar.x;
        for (i, (source, seconds)) in all.iter().enumerate() {
            let w = share(*seconds) / shares * bar.w;
            let gap = if i == 0 { 0.0 } else { 1.5 };
            let piece = Area { x: x + gap, w: w - gap, ..bar };
            s.canvas.fill(piece, 0.0, &Fill::Plain(source_colour(source, i).unwrap_or(s.ink.accent)));
            let tip = format!("{source}: {}", duration(*seconds));
            s.hits.push(Hit { area: piece, radius: 0.0, does: Does::Nothing, name: tip.clone(), tip, bar: Some(piece) });
            x += w;
        }
        s.canvas.anywhere();
        s.y += 16.0;
        let mut x = 17.0;
        for (i, (source, seconds)) in all.iter().enumerate() {
            let share = format!(" {}", percent(seconds / total));
            let (name, number) = (s.canvas.width_of(source, (11.5, false)), s.canvas.width_of(&share, (11.5, false)));
            let w = 13.0 + name + number;
            if x + w > s.width - 17.0 && x > 17.0 {
                (x, s.y) = (17.0, s.y + line(11.5) + 2.0);
            }
            let dot = Area { x, y: s.y + 4.5, w: 7.0, h: 7.0 };
            s.canvas.fill(dot, 3.5, &Fill::Plain(source_colour(source, i).unwrap_or(s.ink.accent)));
            s.text(source, (11.5, false), s.ink.text, (x + 13.0, s.y, name), Align::Left);
            s.text(&share, (11.5, false), s.ink.dim, (x + 13.0 + name, s.y, number), Align::Left);
            x += w + 16.0;
        }
        s.y += line(11.5) + 2.0;
    }

    /// The things worth a mention: the longest stretch of music, a song on repeat, what's new, and the
    /// one skipped most.
    fn highlights(&self, s: &mut Sheet) {
        let p = &self.period;
        let by = |item: &Ranked| if item.artist.is_empty() { String::new() } else { format!(" \u{B7} {}", item.artist) };
        let mut spots: Vec<(char, &str, String, String, Option<&Ranked>)> = vec![];
        if let Some(start) = p.longest_start.filter(|_| p.longest >= 600.0) {
            let clock = start.clock(self.hours24);
            let when = if self.view == DAY { format!("From {clock}") } else { format!("{}, from {clock}", start.date.short(self.day_first)) };
            spots.push(('\u{E916}', "Longest session", tight(p.longest), when, None));
        }
        // The first of the highest, as songs are in order of their time.
        let highest = |of: fn(&Ranked) -> u32, least: u32| {
            p.songs.iter().filter(|s| of(s) >= least).rev().max_by_key(|s| of(s))
        };
        if let Some(song) = highest(|s| s.streak, 3) {
            spots.push(('\u{E8EE}', "On repeat", song.name.clone(), format!("{} times in a row{}", song.streak, by(song)), Some(song)));
        }
        let new = |of: &'static str, items: &'_ [Ranked]| {
            let new: Vec<_> = items.iter().filter(|i| i.is_new).cloned().collect();
            (new.len(), new.iter().take(3).map(|i| i.name.clone()).collect::<Vec<_>>().join(", "), format!("{} new {of}", new.len()))
        };
        let (artists, songs) = (new("artists", &p.artists), new("songs", &p.songs));
        if artists.0 == 1 {
            let artist = p.artists.iter().find(|a| a.is_new);
            let heard = artist.and_then(|a| a.first_heard).map(|d| d.short(self.day_first)).unwrap_or_default();
            let heard = if self.view == DAY { "First heard today".into() } else { format!("First heard on {heard}") };
            spots.push(('\u{E734}', "New to you", artists.1, heard, artist));
        } else if artists.0 > 1 {
            spots.push(('\u{E734}', "New to you", artists.2, artists.1, None));
        } else if songs.0 == 1 {
            spots.push(('\u{E734}', "New to you", songs.1.clone(), songs.1, p.songs.iter().find(|s| s.is_new)));
        } else if songs.0 > 1 {
            spots.push(('\u{E734}', "New to you", songs.2, songs.1, None));
        }
        if let Some(song) = highest(|s| s.skips, 2) {
            spots.push(('\u{E893}', "Skipped most", song.name.clone(), format!("Skipped {} times{}", song.skips, by(song)), Some(song)));
        }
        if spots.is_empty() {
            return;
        }
        s.heading("Highlights");
        s.card();
        s.y += 6.0;
        let (w, h) = ((s.width - 14.0) / 2.0, 20.0 + line(11.5) * 2.0 + 1.0 + line(14.0));
        for pair in spots.chunks(2) {
            for (i, (icon, label, value, note, opens)) in pair.iter().enumerate() {
                let area = Area { x: 7.0 + w * i as f64, y: s.y, w, h };
                let tile = Area { x: area.x + 10.0, y: s.y + 10.0, w: 34.0, h: 34.0 };
                s.canvas.fill(tile, 10.0, &Fill::Plain(s.ink.soft));
                s.canvas.icon(*icon, 15.0, s.ink.accent_text, tile);
                let (x, w, y) = (area.x + 56.0, w - 66.0, s.y + 10.0);
                s.text(label, (11.5, false), s.ink.dim, (x, y, w), Align::Left);
                s.text(value, (14.0, true), s.ink.text, (x, y + line(11.5) + 1.0, w), Align::Left);
                s.text(note, (11.5, false), s.ink.dim, (x, y + line(11.5) + 1.0 + line(14.0), w), Align::Left);
                if let Some(item) = opens {
                    let name = format!("{label}: {value}, {note}");
                    s.hit(area, 10.0, Does::Details(Box::new((*item).clone())), String::new(), name);
                }
            }
            s.y += h;
        }
        s.y += 6.0;
        s.end_card();
    }

    /// A top list's title, with "Show 10" beside it if there are more than five. Returns what to show.
    fn top<'i>(&self, s: &mut Sheet, title: &str, list: usize, items: &'i [Ranked]) -> &'i [Ranked] {
        s.heading(title);
        let open = self.open[list];
        if items.len() > TOP {
            let text = if open { "Show less".to_string() } else { format!("Show {}", items.len().min(MORE)) };
            let w = s.canvas.width_of(&text, (12.0, false));
            let area = Area { x: s.width - 8.0 - w, y: s.y - 8.0 - line(13.0), w, h: line(13.0) };
            s.canvas.text(&text, (12.0, false), s.ink.accent_text, area, Align::Right);
            s.hit(area.inset(-4.0), 6.0, Does::More(list), String::new(), format!("{text}, {title}"));
        }
        &items[..items.len().min(if open { MORE } else { TOP })]
    }

    /// A place in the top songs: its rank and how it moved, cover, title and artist, plays and time, and a
    /// bar against the top spot.
    fn song(&self, s: &mut Sheet, rank: usize, song: &Ranked) {
        let artist = if song.artist.is_empty() { 0.0 } else { line(11.5) };
        let words = line(13.0) + artist + 9.0;
        let h = 16.0 + words.max(40.0);
        let (top, ink) = (s.y, s.ink);
        let area = Area { x: 1.0, y: top, w: s.width - 2.0, h };
        let middle = |high: f64| top + (h - high) / 2.0;

        let was = self.previous.as_ref().map(|p| {
            p.songs.iter().position(|x| x.name == song.name && x.artist == song.artist).map_or(0, |i| i + 1)
        });
        let y = middle(line(13.0) + was.map_or(0.0, |_| line(9.5)));
        s.text(&rank.to_string(), (13.0, true), if rank == 1 { ink.accent_text } else { ink.dim }, (15.0, y, 26.0), Align::Left);
        let mut tip = String::new();
        if let Some(was) = was {
            let (text, up) = match was {
                0 => ("NEW".to_string(), true),
                _ if was > rank => (format!("\u{25B2}{}", was - rank), true),
                _ if was < rank => (format!("\u{25BC}{}", rank - was), false),
                _ => ("\u{2013}".to_string(), false),
            };
            s.text(&text, (9.5, true), if up { ink.accent_text } else { ink.dim }, (15.0, y + line(13.0), 26.0), Align::Left);
            tip = if was == 0 { format!("Not among {}'s songs", self.before()) } else { format!("{} {}", ordinal(was), self.before()) };
        }
        s.art(song, 41.0, middle(40.0), 40.0, 7.0);

        let facts = plays_and_time(song);
        let right = s.canvas.width_of(&facts, (11.5, false));
        s.text(&facts, (11.5, false), ink.dim, (s.width - 15.0 - right, middle(line(11.5)), right), Align::Right);
        let (x, w, mut y) = (93.0, s.width - 15.0 - right - 14.0 - 93.0, middle(words));
        let badge = if song.is_new { "New".to_string() } else if song.streak >= 3 { format!("{}\u{D7} in a row", song.streak) } else { String::new() };
        let room = if badge.is_empty() { w } else { w - s.canvas.width_of(&badge, (10.5, true)) - 20.0 };
        let title = s.canvas.width_of(&song.name, (13.0, false)).min(room).min(300.0);
        s.text(&song.name, (13.0, false), ink.text, (x, y, title), Align::Left);
        if !badge.is_empty() {
            s.badge(&badge, x + title + 8.0, y + 0.5);
        }
        y += line(13.0);
        s.text(&song.artist, (11.5, false), ink.dim, (x, y, w), Align::Left);
        y += artist + 5.0;
        let longest = self.period.songs[0].seconds;
        let share = if longest > 0.0 { (song.seconds / longest).clamp(0.02, 1.0) } else { 0.02 };
        s.canvas.fill(Area { x, y, w, h: 3.0 }, 1.5, &Fill::Plain(ink.control));
        s.canvas.fill(Area { x, y, w: w * share, h: 3.0 }, 1.5, &Fill::Plain(ink.accent));
        s.hit(area, 0.0, Does::Details(Box::new(song.clone())), tip, format!("{rank}. {}", spoken(song)));
        s.y += h;
    }

    /// The picture to share: the top song large, the numbers, and the top three artists.
    fn recap(&self, s: &mut Sheet) {
        const FAINT: u32 = 0x78FF_FFFF;
        const SOFT: u32 = 0xB9FF_FFFF;
        const TEXT: u32 = 0xFFFF_FFFF;
        let (x, w, p) = (38.0, 464.0, &self.period);
        let song = p.songs.first();
        let colour = song.map_or(s.ink.accent, |song| {
            s.picture(song, 150.0).map_or_else(|| stand_in(&song.name, &song.artist).0, |p| p.colour())
        });
        let wash = [(tone_between(colour, 0.34, 0.35, 0.8), 0.0), (tone_between(colour, 0.13, 0.3, 0.6), 0.55), (0xFF0A_0A0C, 1.0)];
        s.canvas.fill(Area { x: 0.0, y: 0.0, w: 540.0, h: 675.0 }, 0.0, &Fill::Shade(&wash, (0.6, 1.0)));

        let (title, when) = match self.view {
            WEEK => ("My week in music".into(), None),
            MONTH => ("My month in music".into(), None),
            HALF_YEAR => ("My 6 months in music".into(), None),
            YEAR => ("My year in music".into(), None),
            ALL_TIME => ("My music, all time".into(), None),
            _ if self.day == self.today => ("My day in music".to_string(), Some(self.day)),
            _ => (format!("My {} in music", self.day.weekday_name()), Some(self.day)),
        };
        let when = when.map_or_else(|| format!("{}, {}", self.range(), self.last.ymd().0), |day| day.long(self.day_first));
        s.text("RUSTED ISLET", (11.5, true), FAINT, (x, 36.0, w), Align::Left);
        s.text(&title, (30.0, true), TEXT, (x, 58.0, w), Align::Left);
        s.text(&when, (14.0, false), SOFT, (x, 100.0, w), Align::Left);
        let mut y = 149.0;

        if let Some(song) = song {
            s.shadow(Area { x, y, w: 150.0, h: 150.0 }, 14.0, 24.0, 6.0, 0.45);
            s.art(song, x, y, 150.0, 14.0);
            let (x, w) = (x + 172.0, w - 172.0);
            let lines = if s.canvas.width_of(&song.name, (23.0, true)) > w { 2.0 } else { 1.0 };
            let artist = if song.artist.is_empty() { 0.0 } else { line(15.0) + 2.0 };
            let mut at = y + (150.0 - line(11.0) - 4.0 - lines * line(23.0) - artist - 8.0 - line(13.0)) / 2.0;
            s.text("TOP SONG", (11.0, true), FAINT, (x, at, w), Align::Left);
            at += line(11.0) + 4.0;
            at += s.canvas.wrapped(&song.name, (23.0, true), TEXT, (x, at, w), 2);
            s.text(&song.artist, (15.0, false), SOFT, (x, at + 2.0, w), Align::Left);
            at += artist + 8.0;
            s.text(&plays_and_time(song), (13.0, false), FAINT, (x, at, w), Align::Left);
            y += 180.0;
        }

        let bottom = y + line(40.0);
        let mut number = |value: &str, label: &str, size: f64, at: f64, w: f64| {
            s.text(value, (size, true), TEXT, (at, bottom - line(size), w), Align::Left);
            s.text(label, (13.0, false), SOFT, (at, bottom, w), Align::Left);
        };
        let part = w / 3.4;
        number(&tight(p.seconds), "of music", 40.0, x, part * 1.4);
        number(&p.plays().to_string(), if p.plays() == 1 { "play" } else { "plays" }, 26.0, x + part * 1.4, part);
        if let Some(hour) = p.peak_hour() {
            number(&hour_name(hour, self.hours24), "peak hour", 26.0, x + part * 2.4, part);
        }
        y = bottom + line(13.0) + 30.0;

        if !p.artists.is_empty() {
            s.text("TOP ARTISTS", (11.0, true), FAINT, (x, y, w), Align::Left);
            y += line(11.0) + 14.0;
        }
        for (i, artist) in p.artists.iter().take(3).enumerate() {
            let (x, w) = (x + w / 3.0 * i as f64, w / 3.0);
            s.shadow(Area { x: x + (w - 92.0) / 2.0, y, w: 92.0, h: 92.0 }, 46.0, 24.0, 6.0, 0.45);
            s.art(artist, x + (w - 92.0) / 2.0, y, 92.0, 46.0);
            s.text(&format!("{}. {}", i + 1, artist.name), (14.0, true), TEXT, (x, y + 102.0, w), Align::Middle);
            s.text(&tight(artist.seconds), (12.0, false), FAINT, (x, y + 103.0 + line(14.0), w), Align::Middle);
        }
        s.text("Made with Rusted Islet", (11.0, false), FAINT, (x, 645.0 - line(11.0), w), Align::Right);
    }

    /// A song, artist or album up close.
    fn details(&self, s: &mut Sheet, item: &Ranked, history: &[(Date, f64)]) {
        let (ink, x, w) = (s.ink, 20.0, 380.0);
        let round = item.what == What::Artist;
        let radius = if round { 42.0 } else { 12.0 };
        let from = match item.what {
            What::Song if !item.artist.is_empty() && !item.album.is_empty() => format!("{} \u{B7} {}", item.artist, item.album),
            What::Song if item.artist.is_empty() => item.album.clone(),
            _ => item.artist.clone(),
        };
        let heard = item.first_heard.map(|d| format!("First heard {}", d.with_year(self.day_first)));
        let (left, wide) = (120.0, 244.0);
        let lines = if s.canvas.width_of(&item.name, (18.0, true)) > wide { 2.0 } else { 1.0 };
        let extra = if from.is_empty() { 0.0 } else { line(12.5) } + if heard.is_some() { 4.0 + line(11.5) } else { 0.0 };
        let high = line(10.5) + lines * line(18.0) + extra;
        let tall = high.max(84.0);
        s.shadow(Area { x, y: 20.0 + (tall - 84.0) / 2.0, w: 84.0, h: 84.0 }, radius, 16.0, 4.0, 0.3);
        s.art(item, x, 20.0 + (tall - 84.0) / 2.0, 84.0, radius);
        let mut y = 20.0 + (tall - high) / 2.0;
        let kind = ["SONG", "ARTIST", "ALBUM"][item.what as usize];
        s.text(kind, (10.5, true), ink.accent_text, (left, y, wide), Align::Left);
        y += line(10.5);
        y += s.canvas.wrapped(&item.name, (18.0, true), ink.text, (left, y, wide), 2);
        if !from.is_empty() {
            s.text(&from, (12.5, false), ink.dim, (left, y, wide), Align::Left);
            y += line(12.5);
        }
        if let Some(heard) = heard {
            s.text(&heard, (11.5, false), ink.dim, (left, y + 4.0, wide), Align::Left);
        }
        let close = Area { x: 372.0, y: 20.0, w: 28.0, h: 28.0 };
        s.canvas.icon('\u{E711}', 11.0, ink.dim, close);
        s.hit(close, 7.0, Does::Close, "Close".into(), "Close, button".into());
        s.y = 20.0 + tall + 18.0;

        // Its numbers over the days being looked at.
        let mut tiles = vec![(tight(item.seconds), self.name())];
        if item.plays > 0 {
            tiles.push((item.plays.to_string(), if item.plays == 1 { "Play" } else { "Plays" }));
        }
        if item.what != What::Song {
            tiles.push((format!("{:.0}%", item.seconds / self.period.seconds.max(1.0) * 100.0), "Of your listening"));
        } else {
            if item.streak >= 2 {
                tiles.push((format!("{}\u{D7}", item.streak), "Most in a row"));
            }
            if item.skips > 0 {
                tiles.push((item.skips.to_string(), if item.skips == 1 { "Skip" } else { "Skips" }));
            }
        }
        numbers(s, &tiles, x, w, 17.0, 11.0, 0.0);

        s.y += 18.0;
        let days = history.iter().filter(|h| h.1 >= 60.0).count();
        s.caption("Last two weeks", &format!("{days} of {} days", history.len()), (x, w));
        s.y += 8.0;
        let most = history.iter().fold(1.0, |most: f64, h| most.max(h.1));
        let each = w / history.len() as f64;
        for (i, (date, seconds)) in history.iter().enumerate() {
            let h = (seconds / most * 40.0).max(2.0);
            let bar = Area { x: x + each * i as f64 + 2.0, y: s.y + 40.0 - h, w: each - 4.0, h };
            s.canvas.fill(bar, 2.5, &Fill::Plain(if *seconds >= 60.0 { ink.accent } else { ink.control }));
            let tip = format!("{}: {}", date.short(self.day_first), duration(*seconds));
            let area = Area { x: bar.x - 2.0, y: s.y, w: each, h: 40.0 };
            s.hits.push(Hit { area, radius: 2.5, does: Does::Nothing, name: tip.clone(), tip, bar: Some(bar) });
        }
        s.y += 40.0;

        let theirs = |song: &&Ranked| match item.what {
            What::Song => false,
            What::Artist => song.artist == item.name,
            What::Album => song.artist == item.artist && song.album == item.name,
        };
        let theirs: Vec<_> = self.period.songs.iter().filter(theirs).take(4).collect();
        if !theirs.is_empty() {
            s.y += 16.0;
            let note = if theirs.len() == 1 { String::new() } else { format!("Top {}", theirs.len()) };
            s.caption("Songs you played", &note, (x, w));
        }
        for song in theirs {
            s.y += 8.0;
            s.art(song, x, s.y, 30.0, 5.0);
            let facts = plays_and_time(song);
            let right = s.canvas.width_of(&facts, (11.5, false));
            s.text(&song.name, (12.5, false), ink.text, (x + 40.0, s.y + 6.5, w - 48.0 - right), Align::Left);
            s.text(&facts, (11.5, false), ink.dim, (x, s.y + 7.0, w), Align::Right);
            s.y += 30.0;
        }

        s.y += 20.0;
        let query = if item.artist.is_empty() { item.name.clone() } else { format!("{} {}", item.name, item.artist) };
        let w = s.pill("Open in Spotify", (x, s.y), false, Does::Spotify(query), "");
        if item.what == What::Song {
            s.pill("Remove from my stats", (x + w + 10.0, s.y), false, Does::Forget(Box::new(item.clone())), "");
        }
        s.y += 49.0;
    }
}

/// That the year in music can be watched, and the way to it.
fn banner(s: &mut Sheet, year: i32) {
    let words = line(14.0) + 2.0 + line(11.5);
    let h = words.max(34.0) + 24.0;
    s.card();
    let top = s.y;
    let tile = Area { x: 17.0, y: top + (h - 34.0) / 2.0, w: 34.0, h: 34.0 };
    s.canvas.fill(tile, 10.0, &Fill::Plain(s.ink.soft));
    s.canvas.icon('\u{E8D6}', 15.0, s.ink.accent_text, tile);
    let (y, w) = (top + (h - words) / 2.0, s.width - 63.0 - 110.0);
    s.text(&format!("Your {year} in music"), (14.0, true), s.ink.text, (63.0, y, w), Align::Left);
    s.text("1 January to 4 December. Here until 31 December.", (11.5, false), s.ink.dim, (63.0, y + line(14.0) + 2.0, w), Align::Left);
    s.pill("Watch", (s.width - 15.0, top + (h - 29.0) / 2.0), true, Does::Year, "");
    // "Watch" alone doesn't say what.
    if let Some(hit) = s.hits.last_mut() {
        hit.name = format!("Watch your {year} in music, button");
    }
    s.y += h;
    s.end_card();
    s.y += 12.0;
}

/// Numbers side by side, each with its name under it.
fn numbers(s: &mut Sheet, tiles: &[(String, &str)], x: f64, w: f64, size: f64, small: f64, gap: f64) {
    let each = w / tiles.len() as f64;
    for (i, (value, label)) in tiles.iter().enumerate() {
        let x = x + each * i as f64;
        s.text(value, (size, true), s.ink.text, (x, s.y, each - 4.0), Align::Left);
        s.text(label, (small, false), s.ink.dim, (x, s.y + line(size) + gap, each - 4.0), Align::Left);
    }
    s.y += line(size) + gap + line(small);
}

/// Artists or albums, five in a row: a face or cover each, its name and how long it played.
fn shelf(s: &mut Sheet, items: &[Ranked]) {
    let artist = if items.iter().any(|i| !i.artist.is_empty()) { line(11.0) } else { 0.0 };
    let (w, h) = ((s.width - 18.0) / TOP as f64, 98.0 + line(12.5) + artist + line(11.0));
    s.y += 8.0;
    for row in items.chunks(TOP) {
        for (i, item) in row.iter().enumerate() {
            let area = Area { x: 9.0 + w * i as f64, y: s.y, w, h };
            let (x, wide, mut y) = (area.x + 6.0, w - 12.0, s.y + 8.0);
            s.art(item, area.x + (w - 72.0) / 2.0, y, 72.0, if item.what == What::Artist { 36.0 } else { 9.0 });
            y += 80.0;
            s.text(&item.name, (12.5, true), s.ink.text, (x, y, wide), Align::Middle);
            y += line(12.5);
            if !item.artist.is_empty() {
                s.text(&item.artist, (11.0, false), s.ink.dim, (x, y, wide), Align::Middle);
                y += line(11.0);
            }
            let time = format!("{}{}", tight(item.seconds), if item.is_new { " \u{B7} New" } else { "" });
            s.text(&time, (11.0, false), if item.is_new { s.ink.accent_text } else { s.ink.dim }, (x, y + 2.0, wide), Align::Middle);
            let tip = if item.artist.is_empty() { item.name.clone() } else { format!("{} \u{2014} {}", item.name, item.artist) };
            s.hit(area, 10.0, Does::Details(Box::new(item.clone())), tip, spoken(item));
        }
        s.y += h;
    }
    s.y += 8.0;
}

fn plays_and_time(item: &Ranked) -> String {
    match item.plays {
        0 => tight(item.seconds),
        1 => format!("1 play \u{B7} {}", tight(item.seconds)),
        n => format!("{n} plays \u{B7} {}", tight(item.seconds)),
    }
}

fn spoken(item: &Ranked) -> String {
    let by = if item.artist.is_empty() { String::new() } else { format!(" by {}", item.artist) };
    format!("{}{by}, {}", item.name, plays_and_time(item))
}

fn percent(share: f64) -> String {
    match share {
        _ if share >= 0.995 => "100%".into(),
        _ if share < 0.01 => "<1%".into(),
        _ => format!("{:.0}%", share * 100.0),
    }
}

fn ordinal(n: usize) -> String {
    let end = match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{n}{end}")
}

/// `None` for the accent.
fn source_colour(source: &str, number: usize) -> Option<u32> {
    let colour = match source {
        "Spotify" => 0x1D_B954,
        "Spotify Web" => 0x1E_D760,
        "Apple Music" => 0xFA_2D48,
        "Apple Music Web" => 0xFC_5C7D,
        "YouTube" => 0xFF_0033,
        "YouTube Music" => 0xFF_4E45,
        "SoundCloud" => 0xFF_5500,
        "Deezer" => 0xA2_38FF,
        "Bandcamp" => 0x1D_A0C3,
        "Amazon Music" => 0x25_D1DA,
        "Chrome" => 0x42_85F4,
        "Edge" => 0x2F_9BE8,
        "Firefox" => 0xFF_7139,
        "Brave" => 0xFB_542B,
        "Opera" => 0xFF_1B2D,
        "Vivaldi" => 0xEF_3939,
        _ if number == 0 => return None,
        _ => 0x8E_8E93,
    };
    Some(0xFF00_0000 | colour)
}

/// Whether Windows is set to write "15 November" rather than "November 15".
fn day_first() -> bool {
    let mut order = [0u16; 80];
    // SAFETY: the buffer is as long as it is.
    unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_SMONTHDAY, Some(&mut order)) };
    let place = |letter: u8| order.iter().position(|c| *c == u16::from(letter));
    place(b'd').zip(place(b'M')).is_some_and(|(day, month)| day < month)
}

/// Draws it, at the height it turns out to need.
fn made<'a>(look: &Look, width: f64, pictures: &'a mut Pictures, back: u32, draw: impl Fn(&mut Sheet)) -> Option<Sheet<'a>> {
    let ink = Inks::new(look);
    let new = |canvas, pictures, cards| {
        Sheet { canvas, pictures, ink, width, y: 0.0, cards, next: 0, hits: vec![], rise: vec![] }
    };
    let mut first = new(Canvas::new(width, 1.0, look.scale, false)?, pictures, vec![]);
    draw(&mut first);
    let (height, cards) = (first.y, first.cards);
    let mut sheet = new(Canvas::new(width, height, look.scale, false)?, first.pictures, cards);
    sheet.canvas.fill(Area { x: 0.0, y: 0.0, w: width + 1.0, h: height + 1.0 }, 0.0, &Fill::Plain(back));
    draw(&mut sheet);
    Some(sheet)
}

struct Drawn {
    canvas: Canvas,
    hits: Vec<Hit>,
    rise: Vec<(Area, f64)>,
}

/// One of the two windows: the page, or what's over it.
#[derive(Default)]
struct View {
    window: HWND,
    tips: HWND,
    drawn: Option<Drawn>,
    /// Under the pointer, and where the button went down.
    hot: Option<usize>,
    pressed: Option<usize>,
    chosen: Option<usize>,
    /// Whether the keyboard was used last, so what it's on shows.
    keyboard: bool,
    /// Kept for Windows while it shows it.
    tip: Vec<u16>,
}

impl View {
    fn hits(&self) -> &[Hit] {
        self.drawn.as_ref().map_or(&[], |d| &d.hits)
    }

    fn take(&mut self, sheet: Sheet) {
        self.drawn = Some(Drawn { canvas: sheet.canvas, hits: sheet.hits, rise: sheet.rise });
        let count = self.hits().len();
        (self.hot, self.pressed, self.chosen) = (None, None, self.chosen.filter(|c| *c < count));
        self.again();
    }

    fn again(&self) {
        // SAFETY: a window that's gone is only refused.
        let _ = unsafe { InvalidateRect(Some(self.window), None, false) };
    }

    fn at(&self, l: LPARAM) -> Option<usize> {
        let scale = self.drawn.as_ref()?.canvas.scale;
        let (x, y) = (f64::from(l.0 as i16) / scale, f64::from((l.0 >> 16) as i16) / scale);
        self.hits().iter().position(|h| h.area.has(x, y))
    }

    /// The next place the keyboard can go to from here.
    fn step(&self, back: bool) -> Option<usize> {
        let does = |i: &usize| !matches!(self.hits()[*i].does, Does::Nothing);
        let count = self.hits().len();
        match (self.chosen, back) {
            (None, false) => (0..count).find(does),
            (None, true) => (0..count).rev().find(does),
            (Some(at), false) => (at + 1..count).find(does),
            (Some(at), true) => (0..at).rev().find(does),
        }
    }

    fn paint(&self, look: &Look, opened: Option<Instant>) {
        let Some(Drawn { canvas, hits, rise }) = &self.drawn else {
            // SAFETY: the window is live and this thread's.
            let _ = unsafe { ValidateRect(Some(self.window), None) };
            return;
        };
        let ink = Inks::new(look);
        // SAFETY: a plain question.
        let focused = unsafe { GetFocus() } == self.window;
        paint::paint(self.window, canvas, |fill| {
            if let Some(opened) = opened {
                let now = opened.elapsed().as_secs_f64() * 1000.0;
                for (bar, wait) in rise {
                    // Hides what hasn't risen yet.
                    let left = (1.0 - ((now - wait) / RISING).clamp(0.0, 1.0)).powi(3);
                    if left > 0.0 {
                        fill(Area { h: bar.h * left, ..*bar }, 0.0, &Fill::Plain(ink.card));
                    }
                }
            }
            if let Some(hit) = self.hot.and_then(|i| hits.get(i)) {
                match hit.bar {
                    Some(bar) => fill(bar, 0.0, &Fill::Plain(ink.card & 0xFF_FFFF | 51 << 24)),
                    None => fill(hit.area, hit.radius, &Fill::Plain(ink.text & 0xFF_FFFF | 14 << 24)),
                }
            }
            if let Some(hit) = self.chosen.filter(|_| self.keyboard && focused).and_then(|i| hits.get(i)) {
                fill(hit.area, hit.radius.max(4.0), &Fill::Edge(ink.text, 2.0));
            }
        });
    }
}

struct State {
    owner: HWND,
    look: Rc<Look>,
    width: f64,
    kept: Option<Kept>,
    /// The year in music there was enough for when the history was read.
    year: Option<i32>,
    view: usize,
    day: Date,
    /// The date when it was last drawn.
    today: Date,
    open: [bool; 3],
    pictures: Pictures,
    page: View,
    over: View,
    flash: &'static str,
    /// When the page was opened, while its bars rise.
    opened: Option<Instant>,
    /// Missing covers are looked for once each time the page is opened.
    searched: bool,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Nothing in here may call Windows in a way that calls right back.
fn with<T: Default>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with_borrow_mut(|state| state.as_mut().map(act)).unwrap_or_default()
}

impl State {
    fn shown(&self) -> Option<Shown> {
        let mut shown = Shown::new(self.kept.as_ref()?, self.view, self.day, self.open, self.flash);
        // By today's date, so it's gone on 1 January without reading again.
        shown.year = self.year.filter(|year| open_on(shown.today) == Some(*year));
        Some(shown)
    }

    /// Draws the page again. Returns how high it is now, in pixels.
    fn draw(&mut self) -> i32 {
        let today = local_now().date;
        // Past midnight, "today" is the new day.
        if self.day == self.today {
            self.day = today;
        }
        self.today = today;
        let shown = self.shown();
        let back = argb_of(self.look.colours.back);
        let sheet = made(&self.look, self.width, &mut self.pictures, back, |s| match &shown {
            Some(shown) => shown.draw(s),
            None => {
                s.y = 200.0;
                s.text("Reading your history\u{2026}", (12.0, false), s.ink.dim, (4.0, 0.0, 300.0), Align::Left);
            }
        });
        let Some(sheet) = sheet else { return 0 };
        let height = sheet.canvas.height;
        self.page.take(sheet);
        height
    }

    fn draw_over(&mut self, item: &Ranked) -> Option<(i32, i32)> {
        let shown = self.shown()?;
        let history = last_days(&self.kept.as_ref()?.days, item, shown.today, 14);
        let card = argb_of(self.look.colours.card);
        let sheet = made(&self.look, 420.0, &mut self.pictures, card, |s| shown.details(s, item, &history))?;
        let size = (sheet.canvas.width, sheet.canvas.height);
        self.over = View { chosen: None, ..View::default() };
        self.over.take(sheet);
        Some(size)
    }

    fn view_of(&mut self, window: HWND) -> &mut View {
        if window == self.over.window { &mut self.over } else { &mut self.page }
    }
}

/// Written by the thread that reads the history, read by the window's.
static READ: Mutex<Option<(Kept, Option<i32>)>> = Mutex::new(None);
static READING: AtomicBool = AtomicBool::new(false);
static FINDING: AtomicBool = AtomicBool::new(false);
/// Whether the page is on screen, as covers are only looked for then.
static OPEN: AtomicBool = AtomicBool::new(false);

/// The page is about to be shown anew: today, with its bars rising.
pub fn open() {
    if STATE.with_borrow(|s| s.is_none()) {
        return;
    }
    with(|s| {
        s.day = local_now().date;
        (s.today, s.searched) = (s.day, false);
    });
    let moves = look::moves();
    with(|s| s.opened = moves.then(Instant::now));
    read(true);
}

/// Puts the page's window there. Returns its height.
pub fn put(owner: HWND, page: HWND, id: usize, look: Rc<Look>, (x, y, width): (i32, i32, i32)) -> i32 {
    let units = f64::from(width) / look.scale;
    let first = STATE.with_borrow(|s| s.is_none());
    if first {
        let today = local_now().date;
        let state = State {
            owner,
            look: look.clone(),
            width: units,
            kept: None,
            year: None,
            view: DAY,
            day: today,
            today,
            open: [false; 3],
            pictures: Pictures::new(),
            page: View::default(),
            over: View::default(),
            flash: "",
            opened: None,
            searched: false,
        };
        STATE.set(Some(state));
        open();
    }
    let height = with(|s| {
        if s.look.scale != look.scale {
            s.pictures.clear();
        }
        (s.look, s.width) = (look, units);
        s.draw()
    });
    let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP;
    // SAFETY: the page is live and this thread's.
    unsafe {
        let made = CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, w!("Listening"), style, x, y, width, height, Some(page), Some(HMENU(id as _)), None, None);
        let Ok(window) = made else { return 0 };
        let tips = tips(window);
        with(|s| (s.page.window, s.page.tips) = (window, tips));
        SetTimer(Some(window), REFRESH, 15_000, None);
        if with(|s| s.opened.is_some()) {
            SetTimer(Some(window), RISE, 16, None);
        }
        if with(|s| !s.flash.is_empty()) {
            SetTimer(Some(window), FLASH, 4000, None);
        }
    }
    OPEN.store(true, Ordering::Relaxed);
    height
}

/// Another page is shown now.
pub fn leave() {
    OPEN.store(false, Ordering::Relaxed);
}

/// Windows' own tips, which ask what to say for wherever the pointer is.
fn tips(window: HWND) -> HWND {
    let style = WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX);
    // SAFETY: the window is live and this thread's, and the structure outlives its call.
    unsafe {
        let made = CreateWindowExW(WS_EX_TOPMOST, TOOLTIPS_CLASS, None, style, 0, 0, 0, 0, Some(window), None, None, None);
        let Ok(tips) = made else { return HWND::default() };
        let _ = SetWindowTheme(tips, with(|s| Some(s.look.theme())).unwrap_or(PCWSTR::null()), None);
        let tool = TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_IDISHWND | TTF_SUBCLASS,
            hwnd: window,
            uId: window.0 as usize,
            // Asks for the text each time.
            lpszText: PWSTR(usize::MAX as _),
            ..Default::default()
        };
        SendMessageW(tips, TTM_ADDTOOLW, None, Some(LPARAM(&raw const tool as isize)));
        SendMessageW(tips, TTM_SETMAXTIPWIDTH, None, Some(LPARAM(400)));
        tips
    }
}

/// Reads the history on a thread that then ends. `save` has the island add what it has first.
fn read(save: bool) {
    if READING.swap(true, Ordering::Relaxed) {
        return;
    }
    let owner = with(|s| s.owner.0 as isize);
    if save {
        tell_save(false);
    }
    let work = move || {
        if save {
            // Long enough for the island to have written it. If not, it's there the next time.
            thread::sleep(Duration::from_millis(150));
        }
        let kept = History::open().and_then(|h| h.read());
        // If it can't be read now, what's shown stays.
        if let Ok(kept) = kept {
            hand_over(kept);
        }
        READING.store(false, Ordering::Relaxed);
        post(owner, WM_READ);
    };
    if thread::Builder::new().spawn(work).is_err() {
        READING.store(false, Ordering::Relaxed);
    }
}

/// Leaves it for the window's thread, having worked out here whether there's a year in music to watch.
fn hand_over(kept: Kept) {
    let watch = || beside(PLAYER).is_some_and(|player| player.is_file());
    let year = open_on(local_now().date).filter(|year| watch() && Year::new(&kept, *year).is_some());
    *READ.lock().unwrap_or_else(PoisonError::into_inner) = Some((kept, year));
}

fn post(window: isize, message: u32) {
    // SAFETY: only posts a message; if the window is gone, so is the program.
    let _ = unsafe { PostMessageW(Some(HWND(window as _)), message, WPARAM(0), LPARAM(0)) };
}

/// The history was read.
pub fn news() {
    let kept = READ.lock().unwrap_or_else(PoisonError::into_inner).take();
    let on_page = OPEN.load(Ordering::Relaxed);
    let first = with(|s| {
        let first = s.kept.is_none();
        if let Some((kept, year)) = kept {
            (s.kept, s.year) = (Some(kept), year);
        } else if first {
            s.kept = Some(Kept::default());
        }
        // The bars wait for what they show.
        if s.opened.is_some() && first {
            s.opened = Some(Instant::now());
        }
        first
    });
    if on_page && (first || with(|s| s.over.window.is_invalid())) {
        redraw();
        if !with(|s| std::mem::replace(&mut s.searched, true)) {
            find_covers();
        }
    }
}

fn redraw() {
    let before = with(|s| s.page.drawn.as_ref().map_or(0, |d| d.canvas.height));
    let (now, owner) = with(|s| (s.draw(), s.owner.0 as isize));
    if now != before {
        // What's under it moves too.
        post(owner, WM_TALLER);
    }
}

/// Looks for the covers that are missing, a few at a time: first those of the days shown.
fn find_covers() {
    let wanted = Settings::read(&files::text()).is_none_or(|s| s.find_stats_covers);
    if !wanted || FINDING.swap(true, Ordering::Relaxed) {
        return;
    }
    let (days, owner) = with(|s| Some((s.shown().map(|s| (s.first, s.last)), s.owner.0 as isize))).unwrap_or_default();
    let work = move || {
        while OPEN.load(Ordering::Relaxed) && look_for_some(days) {
            if let Ok(kept) = History::open().and_then(|h| h.read()) {
                hand_over(kept);
                post(owner, WM_READ);
            }
        }
        FINDING.store(false, Ordering::Relaxed);
    };
    if thread::Builder::new().spawn(work).is_err() {
        FINDING.store(false, Ordering::Relaxed);
    }
}

/// Returns whether there may be more to find.
fn look_for_some(days: Option<(Date, Date)>) -> bool {
    let today = local_now().date;
    let Ok(kept) = History::open().and_then(|h| h.read()) else { return false };
    let missing = |(first, last): (Date, Date)| -> Vec<Ranked> {
        let songs = kept.period(first, last).songs.into_iter();
        songs.filter(|s| s.cover.is_none() && kept.may_look_for(&s.key(), today)).take(8).collect()
    };
    let mut songs = days.map(missing).unwrap_or_default();
    if songs.is_empty() {
        songs = missing((kept.first_day().unwrap_or(today), today));
    }
    let Ok(web) = Web::open(w!("rustedislet")) else { return false };
    let (mut found, mut answered) = (vec![], !songs.is_empty());
    for song in songs {
        let name = cover_name(&song.key(), &song.album);
        let Some(file) = cover_file(&name) else { return false };
        if !file.exists() {
            match cover_of(&web, &song, &file) {
                Some(true) => {}
                Some(false) => {
                    found.push((song.key(), None));
                    continue;
                }
                // No answer, so it's left for another time.
                None => {
                    answered = false;
                    break;
                }
            }
        }
        found.push((song.key(), Some(name)));
    }
    let kept = History::open().and_then(|h| {
        h.change(|known| {
            for (song, cover) in &found {
                match cover {
                    Some(name) => known.song_mut(song)["Cover"] = name.as_str().into(),
                    None => known.song_mut(song)["NotFoundOn"] = today.to_string().into(),
                }
            }
        })
    });
    answered && kept.is_ok()
}

/// Fetches a song's cover from Apple into that file. `None` if there was no answer.
fn cover_of(web: &Web, song: &Ranked, file: &Path) -> Option<bool> {
    let (title, artist) = (song.name.clone(), song.artist.clone());
    let wanted = Wanted { artist, title, album: song.album.clone(), duration: 0, clip: false };
    // Apple answers about twenty questions a minute.
    thread::sleep(Duration::from_secs(3));
    let (200, answer) = web.text("itunes.apple.com", &wanted.itunes()).ok()? else { return None };
    let Some((host, path)) = wanted.read_itunes(&answer) else { return Some(false) };
    let (200, picture) = web.get(&host, &path, Limits { bytes: 1 << 20, time: Duration::from_secs(20) }).ok()? else { return None };
    std::fs::write(file, picture).ok()?;
    let good = Picture::read(file, 8).is_some();
    if !good {
        let _ = std::fs::remove_file(file);
    }
    Some(good)
}

fn act(does: Does) {
    match does {
        Does::Nothing => {}
        Does::View(view) => {
            with(|s| (s.view, s.day) = (view, if view == DAY { s.today } else { s.day }));
            redraw();
        }
        Does::Day(day) => {
            with(|s| (s.view, s.day) = (DAY, day));
            redraw();
        }
        Does::More(list) => {
            with(|s| s.open[list] = !s.open[list]);
            redraw();
        }
        Does::Share => {
            let said = if share() { "Copied, and saved in Pictures\\Rusted Islet" } else { "Couldn't make the picture" };
            let page = with(|s| {
                s.flash = said;
                s.page.window
            });
            // SAFETY: the window is live and this thread's.
            unsafe { SetTimer(Some(page), FLASH, 4000, None) };
            redraw();
        }
        Does::Details(item) => details(&item),
        Does::Close => close(),
        Does::Spotify(query) => spotify(&query),
        Does::Forget(song) => forget(&song),
        Does::Year => show_year(),
    }
}

fn details(item: &Ranked) {
    close();
    let Some((width, height)) = with(|s| s.draw_over(item)) else { return };
    let owner = with(|s| s.owner);
    let mut around = RECT::default();
    // SAFETY: the owner is live and this thread's, and every pointer outlives its call.
    unsafe {
        let _ = GetWindowRect(owner, &mut around);
        let (x, y) = ((around.left + around.right - width) / 2, (around.top + around.bottom - height) / 2);
        let name = HSTRING::from(item.name.as_str());
        let Ok(window) = CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, &name, WS_POPUP, x, y.max(0), width, height, Some(owner), None, None, None)
        else {
            return;
        };
        // Windows 10 has neither, and says so.
        let (round, edge) = (DWMWCP_ROUND, with(|s| s.look.colours.line));
        let _ = DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const round).cast(), 4);
        let _ = DwmSetWindowAttribute(window, DWMWA_BORDER_COLOR, (&raw const edge).cast(), 4);
        let tips = tips(window);
        with(|s| (s.over.window, s.over.tips) = (window, tips));
        let _ = ShowWindow(window, SW_SHOW);
    }
}

fn close() {
    let window = with(|s| std::mem::take(&mut s.over.window));
    if !window.is_invalid() {
        // SAFETY: the window is this thread's.
        let _ = unsafe { DestroyWindow(window) };
    }
}

fn spotify(query: &str) {
    let query: String = query.bytes().map(|b| if b.is_ascii_alphanumeric() { char::from(b).into() } else { format!("%{b:02X}") }).collect();
    // SAFETY: the strings outlive their calls.
    let open = |to: String| unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(to), None, None, SW_SHOWNORMAL) }.0 as isize > 32;
    if !open(format!("spotify:search:{query}")) {
        open(format!("https://open.spotify.com/search/{query}"));
    }
}

fn forget(song: &Ranked) {
    let owner = with(|s| s.owner);
    let ask = format!("Take \"{}\" out of your listening stats, from every day it was counted?", song.name);
    // The question's own window comes in front, which closes this one.
    close();
    if !confirm(owner, &ask, MB_ICONQUESTION) {
        return;
    }
    let done = History::open().and_then(|h| h.forget(&song.key()));
    changed(owner, done.is_ok());
}

/// Clears everything, if the owner says so.
pub fn clear(owner: HWND) {
    let ask = "Clear your whole listening history? A copy is kept in Rusted Islet's folder, so it can be put back.";
    if confirm(owner, ask, MB_ICONWARNING) {
        let now = local_now();
        let stamp = format!("{}-{:05}", now.date, now.second as u32);
        let done = History::open().and_then(|h| h.clear(&stamp));
        changed(owner, done.is_ok());
    }
}

pub fn confirm(owner: HWND, ask: &str, icon: MESSAGEBOX_STYLE) -> bool {
    // SAFETY: the window is live, and the texts outlive the call.
    unsafe { MessageBoxW(Some(owner), &HSTRING::from(ask), w!("Rusted Islet"), MB_OKCANCEL | icon) == IDOK }
}

fn changed(owner: HWND, done: bool) {
    // The island forgets it too, instead of adding it again.
    tell_save(true);
    if !done {
        let text = w!("That couldn't be done. The disk may be full, or the history is in use. Try again later.");
        // SAFETY: as above.
        unsafe { MessageBoxW(Some(owner), text, w!("Rusted Islet"), MB_ICONWARNING) };
    }
    read(false);
}

/// Copies a picture of what's shown, and saves it in Pictures.
fn share() -> bool {
    let Some(canvas) = with(|s| {
        let shown = s.shown()?;
        recap(&shown, &s.look, &mut s.pictures)
    }) else {
        return false;
    };
    let Some(folder) = pictures().map(|p| p.join("Rusted Islet")) else { return false };
    let now = local_now();
    let second = now.second as u32;
    let time = format!("{:02}{:02}{:02}", second / 3600, second / 60 % 60, second % 60);
    let file = folder.join(format!("Rusted Islet recap {} {time}.png", now.date));
    let saved = std::fs::create_dir_all(&folder).is_ok() && canvas.save(&file);
    saved && clipboard::copy(with(|s| s.owner), clipboard::PICTURE, &canvas.for_clipboard()).is_ok()
}

fn recap(shown: &Shown, look: &Look, pictures: &mut Pictures) -> Option<Canvas> {
    let canvas = Canvas::new(540.0, 675.0, 2.0, true)?;
    let ink = Inks::new(look);
    let mut sheet = Sheet { canvas, pictures, ink, width: 540.0, y: 0.0, cards: vec![], next: 0, hits: vec![], rise: vec![] };
    shown.recap(&mut sheet);
    Some(sheet.canvas)
}

fn pictures() -> Option<PathBuf> {
    // SAFETY: Windows' text is copied, then given back.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Pictures, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let copy = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        copy.map(PathBuf::from)
    }
}

/// Moves what the keyboard is on, and has screen readers say it.
fn choose(window: HWND, to: Option<usize>) {
    let (name, area) = with(|s| {
        let view = s.view_of(window);
        (view.chosen, view.keyboard) = (to, true);
        view.again();
        let scale = view.drawn.as_ref().map_or(1.0, |d| d.canvas.scale);
        let hit = to.and_then(|i| view.hits().get(i));
        hit.map(|h| (h.name.clone(), h.area.y * scale, (h.area.y + h.area.h) * scale))
    })
    .map_or_else(Default::default, |(name, top, bottom)| (name, Some((top as i32, bottom as i32))));
    // SAFETY: the window is live and this thread's.
    unsafe {
        let _ = SetWindowTextW(window, &HSTRING::from(name));
    }
    if let Some((top, bottom)) = area.filter(|_| with(|s| s.page.window == window)) {
        crate::window::show_part(window, top, bottom);
    }
}

pub unsafe extern "system" fn on_listening(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let is_over = || with(|s| s.over.window == window);
    // SAFETY: Windows calls this with a live window on the thread that made it, and with pointers that
    // are live for the call.
    unsafe {
        match message {
            WM_PAINT => STATE.with_borrow(|state| match state {
                Some(s) if s.over.window == window => s.over.paint(&s.look, None),
                Some(s) if s.page.window == window => s.page.paint(&s.look, s.opened),
                _ => _ = ValidateRect(Some(window), None),
            }),
            WM_ERASEBKGND => return LRESULT(1),
            WM_TIMER if w.0 == REFRESH => {
                if with(|s| s.over.window.is_invalid()) {
                    read(true);
                }
            }
            WM_TIMER if w.0 == FLASH => {
                let _ = KillTimer(Some(window), FLASH);
                with(|s| s.flash = "");
                redraw();
            }
            WM_TIMER => {
                let done = with(|s| {
                    let last = s.page.drawn.as_ref().map_or(0.0, |d| d.rise.iter().fold(0.0, |m: f64, r| m.max(r.1)));
                    let done = s.opened.is_none_or(|o| o.elapsed().as_secs_f64() * 1000.0 > last + RISING);
                    // Until there's something to rise, it waits.
                    if done && s.kept.is_some() {
                        s.opened = None;
                    }
                    s.page.again();
                    s.opened.is_none()
                });
                if done {
                    let _ = KillTimer(Some(window), RISE);
                }
            }
            WM_MOUSEMOVE => {
                let tips = with(|s| {
                    let view = s.view_of(window);
                    let hot = view.at(l);
                    let moved = std::mem::replace(&mut view.hot, hot) != hot;
                    if moved {
                        view.again();
                    }
                    moved.then_some(view.tips)
                });
                if let Some(tips) = tips {
                    SendMessageW(tips, TTM_POP, None, None);
                    let size = size_of::<TRACKMOUSEEVENT>() as u32;
                    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 });
                }
            }
            WM_MOUSELEAVE => with(|s| {
                let view = s.view_of(window);
                view.hot = None;
                view.again();
            }),
            WM_SETCURSOR if l.0 & 0xFFFF == HTCLIENT as isize => {
                let acts = with(|s| {
                    let view = s.view_of(window);
                    view.hot.and_then(|i| view.hits().get(i)).is_some_and(|h| !matches!(h.does, Does::Nothing))
                });
                SetCursor(LoadCursorW(None, if acts { IDC_HAND } else { IDC_ARROW }).ok());
                return LRESULT(1);
            }
            WM_LBUTTONDOWN => {
                let _ = SetFocus(Some(window));
                with(|s| {
                    let view = s.view_of(window);
                    let hit = view.at(l);
                    (view.pressed, view.chosen, view.keyboard) = (hit, hit, false);
                    view.again();
                });
            }
            WM_LBUTTONUP => {
                let does = with(|s| {
                    let view = s.view_of(window);
                    let pressed = view.pressed.take();
                    view.at(l).filter(|h| Some(*h) == pressed).map(|i| view.hits()[i].does.clone())
                });
                act(does.unwrap_or(Does::Nothing));
            }
            WM_GETDLGCODE => {
                // Tab goes through what's on it before it goes on to the next control.
                let mut wants = DLGC_WANTARROWS;
                if l.0 != 0 {
                    let key = (*(l.0 as *const MSG)).wParam.0 as u16;
                    let back = GetKeyState(VK_SHIFT.0.into()) < 0;
                    let more = with(|s| s.view_of(window).step(back).is_some());
                    if key == VK_RETURN.0 || key == VK_TAB.0 && more {
                        wants |= DLGC_WANTMESSAGE;
                    }
                }
                return LRESULT(wants as isize);
            }
            WM_KEYDOWN => {
                let key = VIRTUAL_KEY(w.0 as u16);
                let back = matches!(key, VK_LEFT | VK_UP) || key == VK_TAB && GetKeyState(VK_SHIFT.0.into()) < 0;
                match key {
                    VK_LEFT | VK_UP | VK_RIGHT | VK_DOWN | VK_TAB => {
                        let to = with(|s| s.view_of(window).step(back));
                        if to.is_some() {
                            choose(window, to);
                        } else if is_over() {
                            // Around again.
                            with(|s| s.over.chosen = None);
                            choose(window, with(|s| s.over.step(back)));
                        }
                    }
                    VK_RETURN | VK_SPACE => {
                        let does = with(|s| {
                            let view = s.view_of(window);
                            view.chosen.and_then(|i| view.hits().get(i)).map(|h| h.does.clone())
                        });
                        act(does.unwrap_or(Does::Nothing));
                    }
                    VK_ESCAPE if is_over() => close(),
                    _ => return DefWindowProcW(window, message, w, l),
                }
            }
            WM_SETFOCUS => {
                // Reached by the keyboard, it starts at its first or last place.
                let tabbed = GetKeyState(VK_TAB.0.into()) < 0;
                if tabbed && with(|s| s.page.window == window) {
                    let back = GetKeyState(VK_SHIFT.0.into()) < 0;
                    with(|s| s.page.chosen = None);
                    choose(window, with(|s| s.page.step(back)));
                }
                with(|s| s.view_of(window).again());
            }
            WM_KILLFOCUS => with(|s| s.view_of(window).again()),
            WM_ACTIVATE if w.0 & 0xFFFF == WA_INACTIVE as usize && is_over() => {
                // Not from in here, as Windows is still at it.
                let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            WM_CLOSE if is_over() => close(),
            WM_NOTIFY if (*(l.0 as *const NMHDR)).code == TTN_GETDISPINFOW => {
                let info = &mut *(l.0 as *mut NMTTDISPINFOW);
                info.lpszText = with(|s| {
                    let view = s.view_of(window);
                    let tip = view.hot.and_then(|i| view.hits().get(i)).map_or("", |h| &h.tip);
                    let tip = tip.encode_utf16().chain([0]).collect();
                    view.tip = tip;
                    Some(PWSTR(view.tip.as_mut_ptr()))
                })
                .unwrap_or(PWSTR::null());
            }
            WM_DESTROY => {
                // Its tips go with it.
                with(|s| {
                    let view = s.view_of(window);
                    if view.window == window {
                        view.window = HWND::default();
                    }
                });
            }
            _ => return DefWindowProcW(window, message, w, l),
        }
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_as_people_write_them() {
        assert_eq!([1, 2, 3, 4, 11, 12, 13, 21, 102, 112].map(ordinal), ["1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "102nd", "112th"]);
        assert_eq!([1.0, 0.996, 0.994, 0.624, 0.009, 0.0].map(percent), ["100%", "100%", "99%", "62%", "<1%", "<1%"]);
    }

    /// Draws the picture to share, and the page with the year in music's banner, from a history, to look
    /// at: set `RUSTEDISLET_DATA` and `RECAP`.
    #[test]
    #[ignore = "needs a listening history"]
    fn a_picture_to_look_at() {
        crate::look::start();
        // SAFETY: the desktop's window is always there.
        let look = Look::new(unsafe { GetDesktopWindow() }, &crate::palette::find("", 0));
        let kept = History::open().unwrap().read().unwrap();
        for (view, name) in VIEWS.iter().enumerate() {
            let shown = Shown::new(&kept, view, local_now().date.plus(-2), [false; 3], "");
            let folder = PathBuf::from(std::env::var_os("RECAP").unwrap());
            assert!(recap(&shown, &look, &mut Pictures::new()).unwrap().save(&folder.join(format!("recap {name}.png"))));
        }
        let folder = PathBuf::from(std::env::var_os("RECAP").unwrap());
        let year = local_now().date.ymd().0 - 1;
        let start = Instant::now();
        let enough = Year::new(&kept, year).is_some();
        println!("{year}: enough {enough}, worked out in {:?}", start.elapsed());
        for palette in ["Graphite", "Sky"] {
            // SAFETY: as above.
            let look = Look::new(unsafe { GetDesktopWindow() }, &crate::palette::find(palette, 0));
            let mut shown = Shown::new(&kept, ALL_TIME, local_now().date, [false; 3], "");
            shown.year = Some(year);
            let mut pictures = Pictures::new();
            let page = made(&look, 640.0, &mut pictures, argb_of(look.colours.back), |s| shown.draw(s)).unwrap();
            assert!(page.hits.iter().any(|h| matches!(h.does, Does::Year) && h.name.starts_with("Watch your")));
            assert!(page.canvas.save(&folder.join(format!("page {palette}.png"))));
        }
    }

    #[test]
    fn a_view_covers_its_days() {
        let day = |text| Date::parse(text).unwrap();
        let (today, began) = (day("2026-12-30"), day("2026-11-09"));
        assert_eq!(days_of(DAY, day("2026-12-27"), today, began), (day("2026-12-27"), day("2026-12-27")));
        assert_eq!(days_of(WEEK, today, today, began), (day("2026-12-24"), today));
        assert_eq!(days_of(ALL_TIME, today, today, began), (began, today));
    }
}
