//! What's on each slide of the year in music. Sizes are in units: the card is 420 wide and 746 high.
//!
//! Every day of the year is a dot, and the same dots re-form on each slide. On top of them is huge type
//! on flat colour. A slide is laid out once, when it comes on; each frame only moves what's there.

use super::enough_genres;
use super::pieces::*;
use crate::paint::{at, kind, rect, rgba};
use crate::{cover as pictures_of, rows};
use islet_core::cover::stand_in;
use islet_core::date::{Date, duration, hour_name};
use islet_core::listening::{Ranked, What};
use islet_core::year::{Kind, Slide, TOP, Year};
use std::cell::RefCell;
use std::collections::HashMap;
use std::f64::consts::TAU;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::IDWriteFactory;
use windows::core::{Result, w};
use windows_numerics::Matrix3x2;

pub const WIDE: f64 = 420.0;
pub const HIGH: f64 = 746.0;
/// The summary leaves this much free at its foot, for the buttons.
pub const FOOT: f64 = 92.0;

/// A cover's size in units, where it's shown large and small.
const LARGE: f64 = 300.0;
const SMALL: f64 = 100.0;

/// A decoded cover by what it's of, whose it is and whether it's the large one, with its side in pixels.
type Covers = HashMap<(u8, String, bool), (ID2D1BitmapBrush1, f64)>;

struct Prepared {
    slide: Slide,
    look: Look,
    homes: Vec<Dot>,
}

/// The slide that's on, laid out.
struct Page {
    slide: Slide,
    poster: bool,
    items: Vec<Item>,
}

pub struct Scenes {
    year: Year,
    type_: Type,
    brush: ID2D1SolidColorBrush,
    covers: Covers,
    genres: Vec<(String, f64)>,
    slides: Vec<Prepared>,
    page: RefCell<Option<Page>>,
}

/// How a slide looks now.
#[derive(Clone, Copy)]
pub struct Moment {
    pub slide: Slide,
    /// Seconds since it came on. It stops while held.
    pub t: f64,
    /// Nothing moves: everything is where it comes to rest.
    pub calm: bool,
    /// For the picture to share: the summary at rest, with the program's name at its foot.
    pub poster: bool,
}

/// The slide's usual colours. Neighbours never have the same.
fn usual(slide: Slide) -> Look {
    match slide {
        Slide::Cover | Slide::List(What::Artist) | Slide::Months | Slide::Summary => NIGHT,
        Slide::Minutes | Slide::Count(What::Song) => BUBBLEGUM,
        Slide::Days | Slide::List(What::Song) | Slide::LastYear => CREAM,
        Slide::Hours => COBALT,
        Slide::Genre => LIME,
        Slide::Count(_) | Slide::OneDay => FOREST,
        Slide::Place(What::Song, 1) => LIME,
        Slide::Place(_, 1) | Slide::Longest => GRAPE,
        Slide::Place(What::Song, _) | Slide::Kind => COBALT,
        Slide::Place(..) | Slide::List(What::Album) => TANGERINE,
    }
}

/// "31 hours", "45 minutes": the whole of the larger unit only.
fn about(seconds: f64) -> String {
    let seconds = seconds as u64;
    if seconds >= 3600 { plural(seconds / 3600, "hour") } else { plural((seconds / 60).max(1), "minute") }
}

/// "Saturday 14 June"
fn day_name(date: Date) -> String {
    format!("{} {} {}", date.weekday_name(), date.ymd().2, date.month_name())
}

/// A share as a percentage, never "0%" for what there was some of.
fn percent(share: f64) -> String {
    let whole = (share * 100.0).round() as u64;
    if whole == 0 && share > 0.0 { "under 1%".into() } else { format!("{}%", thousands(whole)) }
}

/// Where a day is in the calendar of dots.
fn calendar(date: Date) -> (f64, f64) {
    let (_, month, day) = date.ymd();
    (50.0 + f64::from(day - 1) * 11.4, 266.0 + f64::from(month - 1) * 29.0)
}

/// A month's place in the wall of months: its cover's left top corner.
fn cell(month: usize) -> (f64, f64) {
    let (column, row) = ((month % 3) as f64, (month / 3) as f64);
    (MARGIN + 4.0 + column * 126.0, 102.0 + row * 156.0)
}

/// The side of a month's cover.
const CELL: f64 = 104.0;

/// Where the picture of a countdown's place is: its middle and its side.
fn frame(place: usize) -> ((f64, f64), f64) {
    if place == 1 { ((210.0, 236.0), LARGE) } else { ((210.0, 252.0), 260.0) }
}

impl Scenes {
    /// `unit` is how many pixels a unit is. `cover` gives a picture file's bytes by an item's cover name.
    pub fn new(dc: &ID2D1DeviceContext, write: &IDWriteFactory, year: Year, unit: f64, cover: impl Fn(&Ranked) -> Option<Vec<u8>>) -> Result<Self> {
        let mut covers = Covers::new();
        let mut open = |item: &Ranked, large: bool| {
            let key = (item.what as u8, item.key(), large);
            if covers.contains_key(&key) {
                return;
            }
            let side = (unit * if large { LARGE } else { SMALL }).ceil().max(1.0) as u32;
            // One that can't be read gets its colours and initials.
            let Some(art) = cover(item).and_then(|bytes| pictures_of::open(&bytes, side, (side, 1)).ok()) else { return };
            let size = D2D_SIZE_U { width: art.side, height: art.side };
            // SAFETY: there are `side` rows of `side` pixels, which are copied; every object is live.
            let brush = unsafe {
                dc.CreateBitmap(size, Some(art.pixels.as_ptr().cast()), art.side * 4, &kind(D2D1_BITMAP_OPTIONS_NONE))
                    .and_then(|bitmap| dc.CreateBitmapBrush(&bitmap, None, None))
            };
            if let Ok(brush) = brush {
                // SAFETY: a live brush of this thread.
                unsafe { brush.SetInterpolationMode1(D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC) };
                covers.insert(key, (brush, f64::from(art.side)));
            }
        };
        for what in [What::Artist, What::Song, What::Album] {
            for (i, item) in year.top(what).iter().enumerate() {
                if what != What::Album || i == 0 {
                    open(item, true);
                }
                open(item, false);
            }
        }
        year.months.iter().filter_map(|m| m.song.as_ref()).for_each(|song| open(song, false));
        if let Some((song, ..)) = &year.one_day {
            open(song, true);
        }
        let mut scenes = Self {
            type_: Type { write: write.clone(), family: rows::family(write, [w!("Bahnschrift"), w!("Segoe UI")])? },
            // SAFETY: a live context and a live colour.
            brush: unsafe { dc.CreateSolidColorBrush(&rgba(0xFFFF_FFFF, 1.0), None)? },
            year,
            covers,
            genres: vec![],
            slides: vec![],
            page: RefCell::new(None),
        };
        scenes.prepare();
        Ok(scenes)
    }

    /// The time each genre was heard, the most first.
    pub fn set_genres(&mut self, genres: Vec<(String, f64)>) {
        self.genres = genres;
        self.prepare();
    }

    pub fn year(&self) -> &Year {
        &self.year
    }

    /// What's written on a slide there, and its paper, so the bar and the buttons on top can be read.
    pub fn colours(&self, slide: Slide) -> (u32, u32) {
        let look = self.look(slide);
        (look.ink, look.paper)
    }

    fn look(&self, slide: Slide) -> Look {
        self.slides.iter().find(|s| s.slide == slide).map_or_else(|| usual(slide), |s| s.look)
    }

    /// Works out each slide's colours and where its dots come to rest.
    fn prepare(&mut self) {
        let mut all: Vec<Prepared> = vec![];
        for slide in self.year.slides(!self.genres.is_empty()) {
            let mut look = usual(slide);
            if let Some(last) = all.last() {
                // A countdown stays in its colours until number one.
                let going = matches!((last.slide, slide), (Slide::Place(a, _), Slide::Place(b, n)) if a == b && n > 1);
                if going {
                    look = last.look;
                } else if look == last.look {
                    look = LOOKS.into_iter().find(|l| *l != last.look && *l != usual(slide)).unwrap_or(look);
                }
            }
            all.push(Prepared { slide, look, homes: self.homes(slide) });
        }
        self.slides = all;
        self.page = RefCell::new(None);
    }

    /// How much was heard on a day, beside the most, from 0 to 1. By area, so the dots compare.
    fn level(&self, day: usize) -> f64 {
        (self.year.days[day] / self.year.biggest.1.max(1.0)).clamp(0.0, 1.0).sqrt()
    }

    /// Where each day's dot comes to rest on a slide.
    fn homes(&self, slide: Slide) -> Vec<Dot> {
        let n = self.year.days.len();
        let share = |i: usize| i as f64 / n as f64;
        let sized = |i: usize, (x, y): (f64, f64), base: f64| {
            let r = if self.year.days[i] > 0.0 { base * (0.45 + 0.55 * self.level(i)) } else { 1.2 };
            dot(x, y, r)
        };
        let each = |base: f64, place: &dyn Fn(usize) -> (f64, f64)| (0..n).map(|i| sized(i, place(i), base)).collect();
        let first = self.year.biggest.0.year();
        let date = |i: usize| first.plus(i as i32);
        // A thin strip by day, seven days down, as a fingerprint of the year.
        let strip = |i: usize, top: f64| {
            let place = i + (first.weekday() + 6) % 7;
            let (week, day) = ((place / 7) as f64, (place % 7) as f64);
            let weeks = n.div_ceil(7) as f64;
            (MARGIN + 3.5 + week * (SPAN - 7.0) / weeks.max(1.0), top + day * 7.2)
        };
        let snake = |top: f64, apart: f64, i: usize| {
            let (l, r) = (MARGIN + 6.0, WIDE - MARGIN - 6.0);
            let rows = [top, top + apart, top + 2.0 * apart];
            let corners = [(l, rows[0]), (r, rows[0]), (r, rows[1]), (l, rows[1]), (l, rows[2]), (r, rows[2])];
            along(&corners, i as f64 / (n - 1).max(1) as f64)
        };
        match slide {
            Slide::Cover => {
                let (points, pitch) = digits(self.year.year, n, [MARGIN + 6.0, 74.0, SPAN - 12.0, 320.0]);
                let size = |i: usize| if self.year.days[i] > 0.0 { pitch * (0.27 + 0.33 * self.level(i)) } else { pitch * 0.24 };
                points.into_iter().enumerate().map(|(i, p)| dot(p.0, p.1, size(i))).collect()
            }
            Slide::Minutes => each(8.8, &|i| {
                let (col, row) = (i % 20, i / 20);
                let x = MARGIN + 9.2 + col as f64 * 18.4 + (chance(i, 1) - 0.5) * 3.0;
                (x, 728.0 - row as f64 * 17.6 + (chance(i, 2) - 0.5) * 3.0)
            }),
            Slide::Days => {
                let mut dots: Vec<Dot> = each(5.4, &|i| calendar(date(i)));
                let most = self.year.biggest.0.since(first) as usize;
                if let Some(d) = dots.get_mut(most) {
                    d.r = 8.0;
                }
                dots
            }
            Slide::Hours => each(3.4, &|i| sunflower(i, n, (210.0, 522.0), 40.0, 78.0)),
            Slide::Genre => {
                // A pie: the days go round it in order, so the first share of them is one slice.
                let mut points: Vec<(f64, f64)> = (0..n).map(|i| sunflower(i, n, (104.0, 416.0), 0.0, 70.0)).collect();
                let turn = |p: &(f64, f64)| (p.0 - 104.0).atan2(416.0 - p.1).rem_euclid(TAU);
                points.sort_by(|a, b| turn(a).total_cmp(&turn(b)));
                each(3.3, &|i| points[i])
            }
            Slide::Count(What::Artist) => {
                // Twelve even bunches.
                each(5.2, &|i| {
                    let bunch = i % 12;
                    let centre = (MARGIN + 46.0 + (bunch % 4) as f64 * 92.0, 478.0 + (bunch / 4) as f64 * 99.0);
                    sunflower(i / 12, n.div_ceil(12), centre, 0.0, 39.0)
                })
            }
            // One record, for the songs.
            Slide::Count(_) => each(4.8, &|i| sunflower(i, n, (210.0, 584.0), 32.0, 146.0)),
            Slide::Place(what, place) => {
                let (centre, side) = frame(place);
                let wider = |i: usize| (i % 3) as f64 * 7.0;
                let base = if place == 1 { 4.2 } else { 3.9 };
                each(base, &|i| {
                    if what == What::Artist {
                        let a = share(i) * TAU;
                        let r = side / 2.0 + 12.0 + wider(i);
                        (centre.0 + r * a.sin(), centre.1 - r * a.cos())
                    } else {
                        round_square(share(i), centre, side / 2.0 + 12.0 + wider(i))
                    }
                })
            }
            Slide::List(_) | Slide::LastYear => each(2.2, &|i| strip(i, 692.0)),
            Slide::OneDay => {
                let mut dots: Vec<Dot> = each(3.8, &|i| round_square(share(i), (210.0, 190.0), 113.0 + (i % 3) as f64 * 7.0));
                if let Some((_, day, _)) = &self.year.one_day
                    && let Some(d) = dots.get_mut(day.since(first) as usize)
                {
                    d.r = 10.0;
                }
                dots
            }
            Slide::Months => each(1.8, &|i| {
                let (_, month, day) = date(i).ymd();
                let (x, y) = cell(month as usize - 1);
                let (col, row) = ((day - 1) % 16, (day - 1) / 16);
                (x + 2.0 + f64::from(col) * 6.9, y + CELL + 5.0 + f64::from(row) * 5.0)
            }),
            Slide::Longest => each(5.0, &|i| snake(546.0, 68.0, i)),
            Slide::Kind => self.formation().into_iter().enumerate().map(|(i, p)| sized(i, p, 4.6)).collect(),
            Slide::Summary => each(3.5, &|i| strip(i, 590.0)),
        }
    }

    /// The shape the dots take for the kind of listener.
    fn formation(&self) -> Vec<(f64, f64)> {
        let n = self.year.days.len();
        let (cx, cy) = (210.0, 538.0);
        let share = |i: usize| i as f64 / n as f64;
        let thick = |i: usize| 1.0 - (i % 3) as f64 * 0.07;
        match self.year.kind {
            // A loop that never ends.
            Kind::Repeater(_) => (0..n).map(|i| {
                let a = share(i) * TAU;
                let r = 172.0 * thick(i) / (1.0 + a.sin().powi(2));
                (cx + r * a.cos(), cy + 1.5 * r * a.sin() * a.cos())
            }).collect(),
            Kind::Explorer(_) => (0..n).map(|i| (MARGIN + 8.0 + chance(i, 3) * (SPAN - 16.0), 396.0 + chance(i, 4) * 300.0)).collect(),
            Kind::Loyal(_) => (0..n).map(|i| {
                let (x, y) = heart(share(i));
                (cx + x * 160.0 * thick(i), cy + y * 150.0 * thick(i))
            }).collect(),
            // A moon: a disc with another taken out of it.
            Kind::NightOwl(_) => {
                let inside = |p: &(f64, f64)| (p.0 - cx - 66.0).hypot(p.1 - cy + 44.0) > 128.0;
                let mut all = vec![];
                let mut wanted = n;
                while all.len() < n {
                    wanted += n / 4 + 1;
                    all = (0..wanted).map(|i| sunflower(i, wanted, (cx, cy), 0.0, 150.0)).filter(inside).collect();
                }
                (0..n).map(|i| all[i * all.len() / n]).collect()
            }
            // A sun: a disc and twelve rays.
            Kind::EarlyBird(_) => {
                let disc = n * 3 / 5;
                (0..n).map(|i| {
                    if i < disc {
                        return sunflower(i, disc, (cx, cy), 0.0, 82.0);
                    }
                    let j = i - disc;
                    let (ray, along) = (j % 12, (j / 12) as f64 / ((n - disc) / 12).max(1) as f64);
                    let (a, r) = (ray as f64 / 12.0 * TAU, 100.0 + along * 55.0);
                    (cx + r * a.cos(), cy + r * a.sin())
                }).collect()
            }
            // One long line, on and on.
            Kind::Marathon(_) => {
                let (l, r) = (MARGIN + 6.0, WIDE - MARGIN - 6.0);
                let corners = [(l, 430.0), (r, 480.0), (l, 530.0), (r, 580.0), (l, 630.0), (r, 680.0)];
                (0..n).map(|i| along(&corners, i as f64 / (n - 1).max(1) as f64)).collect()
            }
            Kind::AllRounder => (0..n).map(|i| {
                let (a, r) = (share(i) * TAU, 148.0 - (i % 2) as f64 * 11.0);
                (cx + r * a.sin(), cy - r * a.cos())
            }).collect(),
        }
    }

    /// A day's dot's colour, and how strongly it shows.
    fn tint(&self, slide: Slide, look: Look, day: usize) -> (u32, f64) {
        let shape = matches!(slide, Slide::Cover | Slide::Kind);
        let faint = if self.year.days[day] > 0.0 { 1.0 } else if shape { 0.5 } else { 0.25 };
        let first = self.year.biggest.0.year();
        match slide {
            Slide::Days if first.plus(day as i32) == self.year.biggest.0 => (look.accent, 1.0),
            Slide::Days => (look.ink, faint),
            Slide::OneDay if self.year.one_day.as_ref().is_some_and(|o| o.1 == first.plus(day as i32)) => (look.ink, 1.0),
            Slide::Genre => {
                let share = self.genre_share(0);
                (look.accent, if (day as f64) < share * self.year.days.len() as f64 { 1.0 } else { 0.2 })
            }
            _ => (look.accent, faint),
        }
    }

    /// A genre's share of the time whose genre is known.
    fn genre_share(&self, i: usize) -> f64 {
        let all: f64 = self.genres.iter().map(|g| g.1).sum();
        self.genres.get(i).map_or(0.0, |g| g.1 / all.max(1.0))
    }

    /// Fills the whole card, from 0, 0 to `WIDE`, `HIGH` in units. The caller has set the transform and the
    /// rounded clip, and is between BeginDraw and EndDraw.
    pub fn draw(&self, dc: &ID2D1DeviceContext, now: Moment) -> Result<()> {
        let Some(index) = self.slides.iter().position(|s| s.slide == now.slide) else { return Ok(()) };
        let here = &self.slides[index];
        let still = now.calm || now.poster;
        let t = if still { 1e4 } else { now.t.max(0.0) };
        let mut page = self.page.borrow_mut();
        if page.as_ref().is_none_or(|p| p.slide != now.slide || p.poster != now.poster) {
            *page = Some(Page { slide: now.slide, poster: now.poster, items: self.lay_out(now.slide, here.look, now.poster)? });
        }
        let Some(page) = page.as_mut() else { return Ok(()) };
        let mut base = Matrix3x2::identity();
        // SAFETY: live objects, between BeginDraw and EndDraw; only `base` is written.
        unsafe {
            dc.GetTransform(&mut base);
            self.brush.SetColor(&rgba(here.look.paper, 1.0));
            dc.FillRectangle(&rect(0.0, 0.0, WIDE, HIGH), &self.brush);
        }
        self.draw_dots(dc, index, t, still);
        for item in &mut page.items {
            item.draw(dc, &self.brush, &base, &self.type_, t)?;
        }
        Ok(())
    }

    /// The dots on their way from where the slide before had them.
    fn draw_dots(&self, dc: &ID2D1DeviceContext, index: usize, t: f64, still: bool) {
        let here = &self.slides[index];
        let n = here.homes.len();
        let big = matches!(here.slide, Slide::Place(_, 1));
        for (i, &home) in here.homes.iter().enumerate() {
            let order = i as f64 / n as f64;
            let from = match index.checked_sub(1) {
                Some(last) => self.slides[last].homes[i],
                // They arrive from all over.
                None => dot(chance(i, 7) * WIDE * 1.6 - WIDE * 0.3, chance(i, 8) * HIGH * 1.4 - HIGH * 0.2, home.r * 0.5),
            };
            let between = |a: Dot, b: Dot, p: f64| dot(a.x + (b.x - a.x) * p, a.y + (b.y - a.y) * p, a.r + (b.r - a.r) * p);
            let mut place = if big {
                // Drawn in to the middle, held, and let go as the picture lands.
                let (x, y) = sunflower(i, n, frame(1).0, 0.0, 46.0);
                let held = dot(x, y, 3.0);
                if t < 0.6 { between(from, held, out3(t / 0.5)) } else { between(held, home, out5((t - 0.6 - order * 0.15) / 0.75)) }
            } else {
                between(from, home, out5((t - order * 0.4) / 0.9))
            };
            if here.slide == Slide::Cover && !still {
                let much = ((t - 1.6) / 1.5).clamp(0.0, 1.0) * 1.3;
                place.x += much * (t * 0.9 + i as f64 * 0.7).sin();
                place.y += much * (t * 0.7 + i as f64 * 1.3).cos();
            }
            let (colour, seen) = self.tint(here.slide, here.look, i);
            let shape = D2D1_ELLIPSE { point: at(place.x, place.y), radiusX: place.r as f32, radiusY: place.r as f32 };
            // SAFETY: live objects, between BeginDraw and EndDraw.
            unsafe {
                self.brush.SetColor(&rgba(colour, seen));
                dc.FillEllipse(&shape, &self.brush);
            }
        }
    }

    fn lay_out(&self, slide: Slide, look: Look, poster: bool) -> Result<Vec<Item>> {
        let mut page = Sheet { scenes: self, look, items: vec![] };
        match slide {
            Slide::Cover => page.cover()?,
            Slide::Minutes => page.minutes()?,
            Slide::Days => page.days()?,
            Slide::Hours => page.hours()?,
            Slide::Genre => page.genre()?,
            Slide::Count(what) => page.count(what)?,
            Slide::Place(what, place) => page.place(what, place)?,
            Slide::List(what) => page.list(what)?,
            Slide::OneDay => page.one_day()?,
            Slide::Months => page.months()?,
            Slide::Longest => page.longest()?,
            Slide::LastYear => page.last_year()?,
            Slide::Kind => page.listener()?,
            Slide::Summary => page.summary(poster)?,
        }
        Ok(page.items)
    }
}

/// A slide being laid out.
struct Sheet<'a> {
    scenes: &'a Scenes,
    look: Look,
    items: Vec<Item>,
}

impl Sheet<'_> {
    fn add(&mut self, art: Art, place: [f64; 4], colour: u32, how: How, delay: f64) {
        self.items.push(Item { art, place, colour, how, delay });
    }

    /// Words in a column this wide, their top at `y`. Gives the height they took.
    fn words(&mut self, text: &str, [x, y, w]: [f64; 3], style: Style, colour: u32, how: How, delay: f64) -> Result<f64> {
        let block = self.scenes.type_.fit(text, w, style)?;
        let high = block.h;
        // A slam grows round the middle of the letters, not of the column.
        let left = if style.centre { x + (w - block.w) / 2.0 } else { x };
        let place = if how == How::Slam { [left, y, block.w, high] } else { [x, y, w, high] };
        let mut block = block;
        if how == How::Slam && style.centre {
            // SAFETY: a live layout of this slide's own.
            unsafe { block.layout.SetMaxWidth(block.w as f32 + 1.0)? };
        }
        block.w = block.w.min(w);
        self.add(Art::Words(block), place, colour, how, delay);
        Ok(high)
    }

    /// Lines one under another across the page, rising one after another. Gives where they end.
    fn lines(&mut self, of: &[(String, Style, u32)], mut y: f64, delay: f64) -> Result<f64> {
        for (i, (text, style, colour)) in of.iter().enumerate() {
            y += self.words(text, [MARGIN, y, SPAN], *style, *colour, How::Rise, delay + i as f64 * 0.09)?;
        }
        Ok(y)
    }

    /// An enormous number that counts up.
    fn number(&mut self, to: u64, y: f64, size: f64, delay: f64) -> Result<f64> {
        let mut style = style(Face::Huge, size, 1).least(40.0);
        let block = self.scenes.type_.fit(&thousands(to), SPAN, style)?;
        let high = block.h;
        // The size that fits the last number does for all before it, so each is laid out only once.
        style.size = block.size;
        self.add(Art::Number { to, style, shown: None }, [MARGIN, y, SPAN, high], self.look.ink, How::Slam, delay);
        Ok(high)
    }

    fn block(&mut self, place: [f64; 4], round: f64, colour: u32, how: How, delay: f64) {
        self.add(Art::Box { round, edge: None }, place, colour, how, delay);
    }

    /// An artist's picture is round, and the others nearly square.
    fn picture(&mut self, item: &Ranked, [x, y, side]: [f64; 3], how: How, delay: f64) -> Result<()> {
        let round = if item.what == What::Artist { side / 2.0 } else { side * 0.05 };
        let key = |large| (item.what as u8, item.key(), large);
        let large = side > SMALL * 1.5;
        let brush = self.scenes.covers.get(&key(large)).or_else(|| self.scenes.covers.get(&key(!large))).cloned();
        let stand = match brush {
            Some(_) => None,
            None => {
                let (ring, fill, initials) = stand_in(&item.name, &item.artist);
                let style = style(Face::Huge, side * 0.34, 1).least(8.0).centred();
                Some((ring, fill, self.scenes.type_.fit(&initials, side, style)?))
            }
        };
        self.add(Art::Picture { brush, stand_in: stand, round }, [x, y, side, side], 0, how, delay);
        Ok(())
    }

    fn cover(&mut self) -> Result<()> {
        let year = &self.scenes.year;
        let big = style(Face::Huge, 112.0, 1);
        self.lines(&[(format!("Your {}", year.year), big, self.look.ink), ("in music".into(), big, self.look.accent)], 428.0, 0.9)?;
        Ok(())
    }

    fn minutes(&mut self) -> Result<()> {
        let year = &self.scenes.year;
        let seconds = year.all.seconds;
        let minutes = (seconds / 60.0) as u64;
        let high = self.number(minutes, 64.0, 230.0, 0.15)?;
        let ink = self.look.ink;
        let mut lines = vec![(
            if minutes == 1 { "minute of music".into() } else { "minutes of music".into() },
            style(Face::Bold, 44.0, 1),
            ink,
        )];
        let (days, hours, rest) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
        let long = match (days, hours) {
            (0, hours) if rest > 0 => format!("{} and {}", plural(hours, "hour"), plural(rest, "minute")),
            (0, hours) => plural(hours, "hour"),
            (days, 0) => plural(days, "day"),
            (days, hours) => format!("{} and {}", plural(days, "day"), plural(hours, "hour")),
        };
        let text = style(Face::Plain, 23.0, 3).least(15.0);
        lines.push((format!("That’s {long},\nwithout sleep."), text, ink));
        let y = self.lines(&lines, 70.0 + high, 0.35)? + 14.0;
        // Over only some of the days it takes more words, so that waits for a slide of its own.
        if let Some(before) = year.before.as_ref().filter(|b| b.whole()) {
            let change = before.seconds.1 / before.seconds.0.max(1.0) - 1.0;
            let line = if change.abs() <= 0.03 {
                "About the same as last year.".into()
            } else {
                format!("{} {} than last year.", percent(change.abs()), if change > 0.0 { "more" } else { "less" })
            };
            self.words(&line, [MARGIN, y, SPAN], text, ink, How::Rise, 0.65)?;
        }
        Ok(())
    }

    fn days(&mut self) -> Result<()> {
        let year = &self.scenes.year;
        let (ink, loud) = (self.look.ink, self.look.loud());
        let (day, most) = year.biggest;
        let high = self.words(&duration(most), [MARGIN, 58.0, SPAN], style(Face::Huge, 132.0, 1), loud, How::Slam, 0.5)?;
        let text = style(Face::Plain, 21.0, 2).least(15.0);
        self.lines(&[(format!("Your biggest day was {}.", day_name(day)), text, ink)], 62.0 + high, 0.7)?;
        for month in 0..12 {
            let letter = &["J", "F", "M", "A", "M", "J", "J", "A", "S", "O", "N", "D"][month];
            let y = 266.0 + month as f64 * 29.0 - 9.0;
            self.words(letter, [MARGIN - 2.0, y, 16.0], style(Face::Plain, 14.0, 1), ink, How::Fade, month as f64 * 0.04)?;
        }
        let (x, y) = calendar(day);
        self.add(Art::Box { round: 12.5, edge: Some(2.5) }, [x - 12.5, y - 12.5, 25.0, 25.0], self.look.accent, How::Slam, 1.4);
        let all = year.days.len() as u64;
        let mut lines = vec![(
            format!("Music on {} of {}.", thousands(year.with_music as u64), plural(all, "day")),
            style(Face::Bold, 30.0, 1),
            ink,
        )];
        if year.run.1 > 1 {
            lines.push((format!("{} days in a row at best.", thousands(year.run.1 as u64)), text, ink));
        }
        self.lines(&lines, 620.0, 1.5)?;
        Ok(())
    }

    fn hours(&mut self) -> Result<()> {
        let all = &self.scenes.year.all;
        let Some(peak) = all.peak_hour() else { return Ok(()) };
        let (ink, accent) = (self.look.ink, self.look.accent);
        self.lines(&[("You press play at".into(), style(Face::Bold, 38.0, 1), ink)], 62.0, 0.0)?;
        self.words(&format!("{}.", hour_name(peak, false)), [MARGIN, 106.0, SPAN], style(Face::Huge, 190.0, 1), accent, How::Slam, 0.3)?;
        let (cx, cy) = (210.0, 522.0);
        let most = all.hours[peak].max(1.0);
        for (hour, seconds) in all.hours.iter().enumerate() {
            let a = hour as f64 / 24.0 * TAU;
            let (inner, long) = (88.0, 6.0 + 50.0 * seconds / most);
            let (x, y) = (a.sin(), -a.cos());
            let place = [cx + inner * x, cy + inner * y, long * x, long * y];
            let colour = if hour == peak { accent } else { ink };
            self.add(Art::Line(17.0), place, colour, How::Grow, 0.4 + hour as f64 * 0.03);
        }
        for (hour, x, y) in [(0, 0.0, -1.0), (6, 1.0, 0.0), (12, 0.0, 1.0), (18, -1.0, 0.0)] {
            let r = if hour % 12 == 0 { 164.0 } else { 168.0 };
            let (x, y) = (cx + r * x, cy + r * y);
            let small = style(Face::Bold, 16.0, 1).least(16.0).centred();
            self.words(&hour_name(hour, false), [x - 26.0, y - 10.0, 52.0], small, ink, How::Fade, 0.6)?;
        }
        Ok(())
    }

    fn genre(&mut self) -> Result<()> {
        let genres = &self.scenes.genres;
        let Some((top, _)) = genres.first() else { return Ok(()) };
        let ink = self.look.ink;
        self.lines(&[("It was the year of".into(), style(Face::Bold, 36.0, 1), ink)], 62.0, 0.0)?;
        let huge = style(Face::Huge, 170.0, 3).least(34.0).tall(218.0);
        self.words(&top.to_uppercase(), [MARGIN, 108.0, SPAN], huge, ink, How::Slam, 0.3)?;
        let share = percent(self.scenes.genre_share(0));
        let high = self.words(&share, [196.0, 356.0, WIDE - MARGIN - 196.0], style(Face::Huge, 100.0, 1), ink, How::Rise, 0.55)?;
        self.words("of it.", [198.0, 356.0 + high, 150.0], style(Face::Bold, 28.0, 1), ink, How::Rise, 0.64)?;
        for (i, (name, _)) in genres.iter().enumerate().skip(1).take(4) {
            let y = 508.0 + (i - 1) as f64 * 52.0;
            let delay = 0.8 + i as f64 * 0.09;
            let share = self.scenes.genre_share(i);
            let one = style(Face::Bold, 20.0, 1).least(20.0);
            self.words(name, [MARGIN, y, SPAN - 74.0], one, ink, How::Rise, delay)?;
            let figure = self.scenes.type_.fit(&percent(share), 110.0, one)?;
            let (wide, high) = (figure.w, figure.h);
            self.add(Art::Words(figure), [WIDE - MARGIN - wide, y, wide, high], ink, How::Rise, delay);
            let of_top = share / self.scenes.genre_share(0).max(1e-9);
            self.block([MARGIN, y + 29.0, (SPAN * of_top).max(4.0), 12.0], 2.0, ink, How::Grow, delay);
        }
        Ok(())
    }

    fn count(&mut self, what: What) -> Result<()> {
        let year = &self.scenes.year;
        let (all, new, one) = match what {
            What::Artist => (year.all.artists.len(), year.new_artists(), "artist"),
            _ => (year.all.songs.len(), year.new_songs(), "song"),
        };
        let ink = self.look.ink;
        let high = self.number(all as u64, 62.0, 270.0, 0.15)?;
        let name = format!("different {one}{}", if all == 1 { "" } else { "s" });
        let mut lines = vec![(name, style(Face::Bold, 46.0, 1), ink)];
        if new > 0 {
            let text = format!("{} of them you’d\nnever played before.", thousands(new as u64));
            lines.push((text, style(Face::Plain, 22.0, 2).least(16.0), self.look.loud()));
        }
        self.lines(&lines, 66.0 + high, 0.35)?;
        Ok(())
    }

    fn place(&mut self, what: What, place: usize) -> Result<()> {
        let year = &self.scenes.year;
        let Some(item) = year.top(what).get(place - 1) else { return Ok(()) };
        let (ink, loud, paper) = (self.look.ink, self.look.loud(), self.look.paper);
        let (centre, side) = frame(place);
        let (left, top) = (centre.0 - side / 2.0, centre.1 - side / 2.0);
        let last_year = year.before.as_ref().and_then(|b| b.place(item)).map(|then| match (then, place) {
            (1, 1) => "Number one again.".to_string(),
            _ => format!("Number {then} last year."),
        });
        if place > 1 {
            self.picture(item, [left, top, side], How::Slam, 0.1)?;
            let number = style(Face::Huge, 170.0, 1);
            let block = self.scenes.type_.fit(&place.to_string(), 100.0, number)?;
            let wide = block.w;
            self.add(Art::Words(block), [MARGIN, 438.0, wide, 160.0], loud, How::Slam, 0.3);
            let x = MARGIN + wide + 22.0;
            let mut facts = vec![(about(item.seconds), style(Face::Bold, 32.0, 1))];
            if item.plays > 0 {
                facts.push((plural(u64::from(item.plays), "play"), style(Face::Bold, 32.0, 1)));
            }
            if let Some(line) = last_year {
                facts.push((line, style(Face::Plain, 17.0, 1)));
            }
            let mut y = 468.0;
            for (i, (text, style)) in facts.into_iter().enumerate() {
                y += self.words(&text, [x, y, WIDE - MARGIN - x], style, ink, How::Rise, 0.45 + i as f64 * 0.09)?;
            }
            let huge = style(Face::Huge, 72.0, 2).least(28.0).tall(116.0);
            let high = self.words(&item.name, [MARGIN, 600.0, SPAN], huge, ink, How::Rise, 0.35)?;
            if !item.artist.is_empty() {
                self.words(&item.artist, [MARGIN, 602.0 + high, SPAN], style(Face::Plain, 20.0, 1), ink, How::Rise, 0.45)?;
            }
            return Ok(());
        }
        // Number one: held for a moment, then everything lands.
        self.picture(item, [left, top, side], How::Slam, 0.6)?;
        let (bx, by) = (MARGIN, top + side - 58.0);
        self.block([bx, by, 68.0, 68.0], 34.0, ink, How::Slam, 0.85);
        let one = style(Face::Huge, 54.0, 1).centred();
        self.words("1", [bx, by + 9.0, 68.0], one, paper, How::Slam, 0.85)?;
        let mut facts = vec![];
        let times = (item.plays > 0).then(|| plural(u64::from(item.plays), "play"));
        facts.push(match times {
            Some(plays) => format!("{}, {plays}.", about(item.seconds)),
            None => format!("{}.", about(item.seconds)),
        });
        if what == What::Artist {
            facts.push(format!("{} of everything you played.", percent(item.seconds / year.all.seconds.max(1.0))));
            if let Some(heard) = item.first_heard.filter(|_| item.is_new) {
                facts.push(format!("You first played them on {} {}.", heard.ymd().2, heard.month_name()));
            }
            if let Some(month) = year.artist_month {
                facts.push(format!("You couldn’t stop in {}.", month.month_name()));
            }
            if let Some(song) = &year.artist_song {
                facts.push(format!("Most played: {}", song.name));
            }
        } else if item.streak >= 3 {
            facts.push(format!("{} times in a row.", thousands(u64::from(item.streak))));
        }
        facts.extend(last_year);
        // The name has whatever room the facts leave it: fewer facts, larger everything.
        let size: f64 = if facts.len() > 3 { 19.0 } else { 26.0 };
        let row = size * 1.16 + 4.0;
        let below = if item.artist.is_empty() { 8.0 } else { 38.0 };
        let room = (HIGH - 16.0 - 418.0 - below - row * facts.len() as f64).clamp(92.0, 220.0);
        let huge = style(Face::Huge, 124.0, 3).least(30.0).tall(room);
        let mut y = 418.0 + self.words(&item.name, [MARGIN, 418.0, SPAN], huge, ink, How::Slam, 0.75)?;
        if !item.artist.is_empty() {
            y += self.words(&item.artist, [MARGIN, y, SPAN], style(Face::Bold, 24.0, 1).least(17.0), ink, How::Rise, 1.0)?;
        }
        y += 8.0;
        for (i, fact) in facts.iter().enumerate() {
            let line = style(Face::Plain, size, 1).least(15.0);
            let colour = if i == 0 { loud } else { ink };
            if y + row > HIGH - 8.0 {
                break;
            }
            y += self.words(fact, [MARGIN, y, SPAN], line, colour, How::Rise, 1.2 + i as f64 * 0.3)? + 4.0;
        }
        Ok(())
    }

    fn list(&mut self, what: What) -> Result<()> {
        let year = &self.scenes.year;
        let items = year.top(what);
        let Some(first) = items.first() else { return Ok(()) };
        let (ink, loud) = (self.look.ink, self.look.loud());
        let of = match what {
            What::Artist => "artists",
            What::Song => "songs",
            What::Album => "albums",
        };
        self.lines(&[(format!("Your top {of}"), style(Face::Huge, 60.0, 1), ink)], 60.0, 0.0)?;
        // Albums have had no countdown, so theirs counts down here.
        let delay = |place: usize| {
            if what == What::Album { 0.4 + (items.len() - place) as f64 * 0.45 } else { 0.2 + place as f64 * 0.09 }
        };
        let under = |item: &Ranked| {
            if !item.artist.is_empty() { item.artist.clone() } else { about(item.seconds) }
        };
        let moved = |place: usize, item: &Ranked| year.before.as_ref().and_then(|b| b.place(item)).map(|then| then as i64 - place as i64);

        // Number one, larger.
        let x = MARGIN + 184.0;
        self.picture(first, [MARGIN, 134.0, 168.0], How::Slam, delay(1))?;
        let mut y = 130.0 + self.words("1", [x, 130.0, 60.0], style(Face::Huge, 78.0, 1), loud, How::Rise, delay(1))?;
        let big = style(Face::Bold, 32.0, 3).least(19.0).tall(92.0);
        y += self.words(&first.name, [x, y, WIDE - MARGIN - x], big, ink, How::Rise, delay(1))?;
        self.words(&under(first), [x, y, WIDE - MARGIN - x], style(Face::Plain, 16.0, 1).least(14.0), ink, How::Rise, delay(1))?;
        if let Some(moved) = moved(1, first) {
            self.moved(moved, WIDE - MARGIN - 40.0, 150.0, delay(1) + 0.3)?;
        }
        for (i, item) in items.iter().enumerate().skip(1) {
            let place = i + 1;
            let y = 320.0 + (i - 1) as f64 * 90.0;
            let delay = delay(place);
            self.block([MARGIN, y - 7.0, SPAN, 1.5], 0.0, ink, How::Grow, delay);
            self.words(&place.to_string(), [MARGIN, y + 10.0, 30.0], style(Face::Huge, 42.0, 1), loud, How::Rise, delay)?;
            self.picture(item, [MARGIN + 34.0, y + 2.0, 72.0], How::Fade, delay)?;
            let (x, wide) = (MARGIN + 118.0, SPAN - 118.0 - 46.0);
            let name = self.scenes.type_.fit(&item.name, wide, style(Face::Bold, 22.0, 2).least(17.0).tall(54.0))?;
            let high = name.h;
            // The name and what's under it sit in the middle of the picture's height.
            let top = y + 2.0 + ((72.0 - high - 19.0) / 2.0).max(0.0);
            self.add(Art::Words(name), [x, top, wide, high], ink, How::Rise, delay);
            self.words(&under(item), [x, top + high, wide], style(Face::Plain, 15.0, 1).least(15.0), ink, How::Rise, delay)?;
            if let Some(moved) = moved(place, item) {
                self.moved(moved, WIDE - MARGIN - 40.0, y + 27.0, delay + 0.3)?;
            }
        }
        Ok(())
    }

    /// An arrow up or down, and how many places, since the year before.
    fn moved(&mut self, by: i64, x: f64, y: f64, delay: f64) -> Result<()> {
        if by == 0 {
            return Ok(());
        }
        let ink = self.look.ink;
        let (tip, tail) = if by > 0 { (y, y + 18.0) } else { (y + 18.0, y) };
        let head = if by > 0 { 6.0 } else { -6.0 };
        self.add(Art::Line(2.5), [x + 6.0, tail, 0.0, tip - tail], ink, How::Fade, delay);
        for side in [-6.0, 6.0] {
            self.add(Art::Line(2.5), [x + 6.0, tip, side, head], ink, How::Fade, delay);
        }
        self.words(&thousands(by.unsigned_abs()), [x + 16.0, y - 2.0, 26.0], style(Face::Bold, 17.0, 1).least(9.0), ink, How::Fade, delay)?;
        Ok(())
    }

    fn one_day(&mut self) -> Result<()> {
        let Some((song, day, times)) = &self.scenes.year.one_day else { return Ok(()) };
        let (ink, loud) = (self.look.ink, self.look.loud());
        self.picture(song, [110.0, 90.0, 200.0], How::Slam, 0.1)?;
        let when = format!("On {} {} you played", day.ymd().2, day.month_name());
        let mut y = self.lines(&[(when, style(Face::Bold, 28.0, 1), ink)], 340.0, 0.25)?;
        let big = style(Face::Huge, 60.0, 2).least(28.0).tall(116.0);
        y += self.words(&song.name, [MARGIN, y, SPAN], big, ink, How::Rise, 0.4)?;
        if !song.artist.is_empty() {
            self.words(&song.artist, [MARGIN, y, SPAN], style(Face::Plain, 20.0, 1), ink, How::Rise, 0.5)?;
        }
        // "times" stands beside the number, on its baseline.
        let high = self.number(u64::from(*times), 540.0, 200.0, 0.7)?;
        let wide = self.scenes.type_.fit(&thousands(u64::from(*times)), SPAN, style(Face::Huge, 200.0, 1))?.w.min(SPAN - 120.0);
        let (x, word) = (MARGIN + wide + 16.0, if *times == 1 { "time" } else { "times" });
        self.words(word, [x, 540.0 + high - 66.0, WIDE - MARGIN - x], style(Face::Bold, 44.0, 1), loud, How::Rise, 0.9)?;
        Ok(())
    }

    fn months(&mut self) -> Result<()> {
        let ink = self.look.ink;
        self.lines(&[("Month by month".into(), style(Face::Huge, 40.0, 1), ink)], 55.0, 0.0)?;
        for (i, month) in self.scenes.year.months.iter().enumerate().take(12) {
            let (x, y) = cell(i);
            let delay = 0.3 + i as f64 * 0.3;
            let name = &month.month.month_name()[..3];
            let small = style(Face::Plain, 13.0, 1).least(13.0);
            let Some(song) = &month.song else {
                self.add(Art::Box { round: 5.0, edge: Some(1.5) }, [x, y, CELL, CELL], ink, How::Fade, delay);
                let big = style(Face::Huge, 40.0, 1).centred();
                self.words(name, [x, y + 30.0, CELL], big, ink, How::Fade, delay)?;
                continue;
            };
            self.picture(song, [x, y, CELL], How::Slam, delay)?;
            let short = self.scenes.type_.fit(name, CELL, style(Face::Huge, 24.0, 1))?;
            let (wide, high) = (short.w, short.h);
            self.add(Art::Words(short), [x, y + CELL + 13.0, wide, high], self.look.loud(), How::Rise, delay);
            let beside = x + wide + 6.0;
            self.words(&song.name, [beside, y + CELL + 15.0, x + CELL + 8.0 - beside], small, ink, How::Rise, delay)?;
            if !song.artist.is_empty() {
                let quiet = style(Face::Plain, 12.0, 1).least(12.0);
                self.words(&song.artist, [x, y + CELL + 34.0, CELL + 8.0], quiet, ink, How::Rise, delay)?;
            }
        }
        Ok(())
    }

    fn longest(&mut self) -> Result<()> {
        let all = &self.scenes.year.all;
        let (ink, loud) = (self.look.ink, self.look.loud());
        let head = style(Face::Bold, 34.0, 2);
        let mut y = self.lines(&[("Your longest time\nwithout a stop".into(), head, ink)], 62.0, 0.0)? + 6.0;
        let (hours, minutes) = (all.longest as u64 / 3600, all.longest as u64 / 60 % 60);
        let parts: Vec<String> = [(hours, "h"), (minutes, "min")].iter().filter(|p| p.0 > 0).map(|p| format!("{} {}", p.0, p.1)).collect();
        for (i, part) in parts.iter().enumerate() {
            let huge = style(Face::Huge, 176.0, 1);
            y += self.words(part, [MARGIN, y, SPAN], huge, loud, How::Slam, 0.3 + i as f64 * 0.18)?;
        }
        if let Some(start) = all.longest_start {
            let text = format!("It began on {}\nat {}.", day_name(start.date), start.clock(false));
            self.lines(&[(text, style(Face::Plain, 21.0, 2).least(15.0), ink)], y + 4.0, 0.8)?;
        }
        Ok(())
    }

    fn last_year(&mut self) -> Result<()> {
        let year = &self.scenes.year;
        let Some(before) = &year.before else { return Ok(()) };
        let (ink, accent) = (self.look.ink, self.look.accent);
        let change = before.seconds.1 / before.seconds.0.max(1.0) - 1.0;
        let (huge, way) = if change.abs() <= 0.03 {
            ("Level".to_string(), "about as much")
        } else {
            (percent(change.abs()), if change > 0.0 { "more" } else { "less" })
        };
        let link = if way.starts_with("about") { "as" } else { "than" };
        let rest = format!("{way} music {link} {}.", if before.whole() { "last year" } else { "those weeks last year" });
        let mut y = 54.0 + self.words(&huge, [MARGIN, 54.0, SPAN], style(Face::Huge, 130.0, 1), ink, How::Slam, 0.2)?;
        y = self.lines(&[(rest, style(Face::Bold, 28.0, 1), ink)], y, 0.35)?;
        if !before.whole() {
            let days = format!("{} {} to 4 December, both years.", before.from.ymd().2, before.from.month_name());
            self.lines(&[(days, style(Face::Plain, 16.0, 1), ink)], y, 0.45)?;
        }
        let pairs = [
            ("Time", before.seconds, true),
            ("Artists", (before.artists.0 as f64, before.artists.1 as f64), false),
            ("Songs", (before.songs.0 as f64, before.songs.1 as f64), false),
        ];
        for (i, (name, (then, now), time)) in pairs.into_iter().enumerate() {
            let mut y = 260.0 + i as f64 * 112.0;
            let delay = 0.6 + i as f64 * 0.25;
            self.words(name, [MARGIN, y, SPAN], style(Face::Bold, 24.0, 1), ink, How::Rise, delay)?;
            y += 32.0;
            for (k, (value, of)) in [(then, year.year - 1), (now, year.year)].into_iter().enumerate() {
                let long = (value / then.max(now).max(1.0) * 214.0).max(4.0);
                let figure = match (value < 1.0, time) {
                    (true, _) => "Nothing".into(),
                    (false, true) => about(value),
                    (false, false) => thousands(value as u64),
                };
                // Last year's is only an outline, so the two are told apart without colour.
                let edge = (k == 0).then_some(2.0);
                self.add(Art::Box { round: 3.0, edge }, [MARGIN + 1.0, y + 1.0, long, 26.0], if k == 0 { ink } else { accent }, How::Grow, delay);
                let text = format!("{figure} in {of}");
                let small = style(Face::Plain, 16.0, 1).least(12.0);
                self.words(&text, [MARGIN + long + 12.0, y + 3.0, SPAN - long - 12.0], small, ink, How::Fade, delay + 0.4)?;
                y += 32.0;
            }
        }
        if let (Some(then), Some(now)) = (&before.artist, year.all.artists.first()) {
            let text = if then.name == now.name {
                format!("Still {}.", now.name)
            } else if !before.whole() {
                format!("In those weeks it was {}. This year it’s {}.", then.name, now.name)
            } else {
                format!("Then it was {}. Now it’s {}.", then.name, now.name)
            };
            let line = style(Face::Bold, 26.0, 3).least(17.0).tall(88.0);
            self.lines(&[(text, line, ink)], 596.0, 1.4)?;
        }
        Ok(())
    }

    fn listener(&mut self) -> Result<()> {
        let year = &self.scenes.year;
        let (ink, loud) = (self.look.ink, self.look.loud());
        let name = kind_name(year.kind);
        let sentence = match year.kind {
            Kind::Repeater(share) => format!("{} of your plays were your ten favourite songs.", percent(share)),
            Kind::Explorer(different) => {
                format!("{} for every 100 plays.", plural(different.round() as u64, "different song"))
            }
            Kind::Loyal(share) => {
                let who = year.all.artists.first().map_or("One artist", |a| a.name.as_str());
                format!("{who} was {} of your listening.", percent(share))
            }
            Kind::NightOwl(share) => format!("{} of your music played between 10\u{a0}PM and 4\u{a0}AM.", percent(share)),
            Kind::EarlyBird(share) => format!("{} of your music played between 5 and 9 in the morning.", percent(share)),
            Kind::Marathon(seconds) => format!("You once kept it going for {} without a stop.", duration(seconds)),
            Kind::AllRounder => format!(
                "{} and {}, and no single habit in charge.",
                plural(year.all.artists.len() as u64, "artist"),
                plural(year.all.songs.len() as u64, "song")
            ),
        };
        let mut y = self.lines(&[("You’re".into(), style(Face::Bold, 34.0, 1), ink)], 60.0, 0.0)?;
        let huge = style(Face::Huge, 150.0, 2).least(60.0).tall(220.0);
        y += self.words(name, [MARGIN, y, SPAN], huge, loud, How::Slam, 0.35)?;
        self.lines(&[(sentence, style(Face::Plain, 21.0, 3).least(15.0).tall(80.0), ink)], y + 4.0, 0.8)?;
        Ok(())
    }

    fn summary(&mut self, poster: bool) -> Result<()> {
        let year = &self.scenes.year;
        let (ink, loud) = (self.look.ink, self.look.loud());
        self.lines(&[(format!("{} in music", year.year), style(Face::Bold, 34.0, 1), ink)], 56.0, 0.0)?;
        let minutes = (year.all.seconds / 60.0) as u64;
        let high = self.words(&thousands(minutes), [MARGIN, 94.0, SPAN], style(Face::Huge, 132.0, 1), loud, How::Slam, 0.15)?;
        let of = if minutes == 1 { "minute" } else { "minutes" };
        self.words(of, [MARGIN, 92.0 + high, SPAN], style(Face::Bold, 22.0, 1), ink, How::Rise, 0.3)?;
        // Four covers, of the songs, or of the artists if there are too few.
        let covers = year.top(What::Song).iter().chain(year.top(What::Artist)).take(4);
        for (i, item) in covers.enumerate() {
            self.picture(item, [MARGIN + i as f64 * 94.0, 254.0, 86.0], How::Slam, 0.35 + i as f64 * 0.09)?;
        }
        for (column, (what, title)) in [(What::Artist, "Top artists"), (What::Song, "Top songs")].into_iter().enumerate() {
            let x = MARGIN + column as f64 * 190.0;
            let delay = 0.6 + column as f64 * 0.09;
            self.words(title, [x, 354.0, 178.0], style(Face::Bold, 20.0, 1), loud, How::Rise, delay)?;
            for (i, item) in year.top(what).iter().enumerate().take(TOP) {
                let y = 384.0 + i as f64 * 23.0;
                let small = style(Face::Plain, 15.0, 1).least(15.0);
                self.words(&(i + 1).to_string(), [x, y, 14.0], small, ink, How::Rise, delay + i as f64 * 0.06)?;
                self.words(&item.name, [x + 18.0, y, 160.0], small, ink, How::Rise, delay + i as f64 * 0.06)?;
            }
        }
        let kind = kind_name(year.kind);
        if let Some((genre, _)) = self.scenes.genres.first().filter(|_| enough_genres(year, &self.scenes.genres)) {
            for (column, (title, name)) in [("Top genre", genre.as_str()), ("You’re", kind)].into_iter().enumerate() {
                let (x, delay) = (MARGIN + column as f64 * 190.0, 1.0 + column as f64 * 0.09);
                self.words(title, [x, 512.0, 178.0], style(Face::Bold, 20.0, 1), loud, How::Rise, delay)?;
                self.words(name, [x, 538.0, 178.0], style(Face::Huge, 34.0, 2).least(17.0).tall(44.0), ink, How::Rise, delay + 0.06)?;
            }
        } else {
            self.lines(&[(kind.into(), style(Face::Huge, 52.0, 1), ink)], 512.0, 1.0)?;
        }
        if poster {
            let name = style(Face::Bold, 18.0, 1).centred();
            self.words("Rusted Islet", [MARGIN, HIGH - FOOT / 2.0 - 12.0, SPAN], name, ink, How::Fade, 0.0)?;
        }
        Ok(())
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Repeater(_) => "The Repeater",
        Kind::Explorer(_) => "The Explorer",
        Kind::Loyal(_) => "The Loyal One",
        Kind::NightOwl(_) => "The Night Owl",
        Kind::EarlyBird(_) => "The Early Bird",
        Kind::Marathon(_) => "The Marathoner",
        Kind::AllRounder => "The All-Rounder",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cover::tests::{bmp, com};
    use crate::paint::device;
    use islet_core::history::Kept;
    use islet_core::listening::key;
    use islet_core::year::range;
    use windows::Win32::Graphics::DirectWrite::*;
    use windows::core::Interface;
    use windows::Win32::Graphics::Dxgi::IDXGIDevice;

    const LONG: &str = "The Extraordinarily Long Winded Orchestra of the Northern Lighthouse Keepers Ltd";
    const ARTISTS: [&str; 12] = [
        "Tame Impala",
        "宇多田ヒカル",
        LONG,
        "فيروز",
        "X",
        "The Paper Lanterns",
        "अरिजीत सिंह",
        "Frank Ocean",
        "SZA 🌙",
        "Arctic Monkeys",
        "Sigur Rós",
        "Björk",
    ];
    const SONGS: [&str; 10] = [
        "Let It Happen",
        "道",
        "A Very Long Song Title That Goes On And On About The Sea At Night (Remastered) xx",
        "زهرة المدائن",
        "505",
        "Nights",
        "तुम ही हो",
        "Midnight on the Long Way Home",
        "Hoppípolla",
        "Q",
    ];

    fn artist(i: usize) -> String {
        ARTISTS.get(i).map_or_else(|| format!("Band Number {i}"), |a| a.to_string())
    }

    fn song(artist_at: usize, i: usize) -> (String, String) {
        let title = match SONGS.get((artist_at + i * 3) % 23) {
            Some(title) if i == 0 => title.to_string(),
            _ => format!("Song {i} of {artist_at}"),
        };
        (title, artist(artist_at))
    }

    /// One of so many, the first ones far more often.
    fn favoured(seed: usize, salt: u32, of: usize) -> usize {
        ((chance(seed, salt).powf(2.6) * of as f64) as usize).min(of - 1)
    }

    fn put(kept: &mut Kept, date: Date, (title, artist): (String, String), seconds: f64, plays: u32, hour: usize) {
        let name = key(&title, &artist);
        let day = kept.days.entry(date).or_default();
        day.seconds += seconds;
        *day.songs.entry(name.clone()).or_default() += seconds;
        if !artist.is_empty() {
            *day.artists.entry(artist.clone()).or_default() += seconds;
        }
        *day.albums.entry(key(&format!("{title} and Others"), &artist)).or_default() += seconds;
        *day.plays.entry(name.clone()).or_default() += plays;
        day.hours.get_or_insert([0.0; 24])[hour] += seconds;
        kept.known.song_mut(&name)["Album"] = format!("{title} and Others").into();
        for (list, of) in [("FirstHeard", name), ("FirstHeardArtists", artist)] {
            let list = kept.known.list(list);
            if !list.contains_key(&of) {
                list.insert(of, date.to_string().into());
            }
        }
    }

    fn full() -> Kept {
        let mut kept = Kept::default();
        kept.known.list("x");
        kept.known.0.insert("CountingSince".into(), "2025-12-01".into());
        for year in [2026, 2027] {
            let (first, last) = range(year);
            for d in 0..=last.since(first) as usize {
                let seed = d + year as usize * 1000;
                if chance(seed, 11) < 0.09 && d % 50 != 0 {
                    continue;
                }
                let much = (0.15 + chance(seed, 12).powi(2)) * if year == 2027 { 1.0 } else { 0.8 };
                for k in 0..(much * 12.0) as usize + 1 {
                    let mut a = favoured(seed * 31 + k, 13, 60);
                    // Some are only found this year, and the order changes.
                    if year == 2026 {
                        a = [9, 0, 7, 4, 10, 5][a % 6] + (a / 6) * 6;
                        a = if a == 1 { 7 } else { a };
                    }
                    let s = favoured(seed * 37 + k, 14, 7);
                    let month = first.plus(d as i32).ymd().1 as usize;
                    // A song of the month.
                    let (a, s) = if year == 2027 && k == 0 && month > 1 { (month % 9, 1) } else { (a, s) };
                    let hour = [21, 21, 22, 20, 18, 13, 9, 8, 23, 0, 17, 21][favoured(seed * 41 + k, 15, 12)];
                    put(&mut kept, first.plus(d as i32), song(a, s), 1100.0, 5, (hour + k / 5) % 24);
                }
            }
        }
        let best = Date::new(2027, 6, 14).unwrap();
        for k in 0..23 {
            put(&mut kept, best, song(0, 0), 1200.0, if k == 0 { 23 } else { 0 }, 15);
        }
        let day = kept.days.get_mut(&best).unwrap();
        (day.longest, day.longest_start) = (6.0 * 3600.0 + 14.0 * 60.0, Some("2027-02-07T21:40:00".into()));
        day.streaks.insert(key("Let It Happen", "Tame Impala"), 7);
        kept
    }

    /// A few days, short names, and with `since` a little of the year before.
    fn sparse(since: Option<&str>) -> Kept {
        let mut kept = Kept::default();
        kept.known.0.insert("CountingSince".into(), since.unwrap_or("2027-03-02").into());
        if since.is_some() {
            for d in 0..20 {
                put(&mut kept, Date::new(2026, 11, 10).unwrap().plus(d), ("Q".into(), "X".into()), 400.0, 2, 7);
            }
            put(&mut kept, Date::new(2027, 11, 20).unwrap(), ("Q".into(), "X".into()), 4000.0, 1, 7);
        }
        for (d, (title, by)) in [("Q", "X"), ("道", "X"), ("Only", "")].into_iter().enumerate() {
            put(&mut kept, Date::new(2027, 3, 3 + d as u32).unwrap(), (title.into(), by.into()), 1500.0 + d as f64, 1, 6);
        }
        kept.known.0.insert("CountingSince".into(), since.unwrap_or("2027-03-02").into());
        kept
    }

    fn picture_for(item: &Ranked) -> Option<Vec<u8>> {
        let hash = item.key().bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
        if hash % 5 == 0 {
            return None;
        }
        let colours = [0x00E8_4A5F, 0x0025_6EFF, 0x00F2_B134, 0x0012_8C7E, 0x007B_2CBF, 0x00EE_6C4D, 0x001B_263B, 0x0090_BE6D];
        let (back, front) = (colours[hash as usize % 8], colours[(hash / 8 + 3) as usize % 8]);
        Some(bmp(400, 400, move |x, y| {
            let shape = match hash / 64 % 3 {
                0 => (x - 260).pow(2) + (y - 150).pow(2) < 12_000,
                1 => y > 400 - x && y > 180,
                _ => (x / 50 + y / 50) % 2 == 0 && x > 150,
            };
            if shape { front } else { back }
        }))
    }

    struct Screen {
        dc: ID2D1DeviceContext,
        write: IDWriteFactory,
        target: ID2D1Bitmap1,
        size: (u32, u32),
        unit: f64,
    }

    impl Screen {
        fn new(unit: f64) -> Self {
            com();
            let size = ((WIDE * unit) as u32, (HIGH * unit) as u32);
            // SAFETY: every object is live and stays on this thread.
            unsafe {
                let dxgi: IDXGIDevice = device().unwrap().cast().unwrap();
                let dc = D2D1CreateDevice(&dxgi, None).unwrap().CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE).unwrap();
                let pixels = D2D_SIZE_U { width: size.0, height: size.1 };
                let target = dc.CreateBitmap(pixels, None, 0, &kind(D2D1_BITMAP_OPTIONS_TARGET)).unwrap();
                dc.SetTarget(&target);
                dc.SetDpi(96.0, 96.0);
                dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                Self { write: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap(), dc, target, size, unit }
            }
        }

        fn scenes(&self, kept: &Kept, covers: bool) -> Scenes {
            let year = Year::new(kept, 2027).unwrap();
            let cover = move |item: &Ranked| picture_for(item).filter(|_| covers);
            Scenes::new(&self.dc, &self.write, year, self.unit, cover).unwrap()
        }

        fn draw(&self, scenes: &Scenes, now: Moment) {
            // SAFETY: live objects, drawn between BeginDraw and EndDraw.
            unsafe {
                self.dc.BeginDraw();
                self.dc.SetTransform(&Matrix3x2::scale(self.unit as f32, self.unit as f32));
                scenes.draw(&self.dc, now).unwrap();
                self.dc.EndDraw(None, None).unwrap();
            }
        }

        fn pixels(&self) -> Vec<u32> {
            let (width, height) = self.size;
            // SAFETY: the copy is as large as the target, and what's read stays within its rows.
            unsafe {
                let how = kind(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW);
                let copy = self.dc.CreateBitmap(D2D_SIZE_U { width, height }, None, 0, &how).unwrap();
                copy.CopyFromBitmap(None, &self.target, None).unwrap();
                let map = copy.Map(D2D1_MAP_OPTIONS_READ).unwrap();
                let row = |y: u32| std::slice::from_raw_parts(map.bits.add((y * map.pitch) as usize).cast::<u32>(), width as usize);
                let all = (0..height).flat_map(|y| row(y).iter().copied()).collect();
                copy.Unmap().unwrap();
                all
            }
        }
    }

    fn save(name: &str, pixels: &[u32], (width, height): (u32, u32)) {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let file = bmp(width as i32, height as i32, |x, y| pixels[(y * width as i32 + x) as usize]);
        std::fs::write(folder.join(name), file).unwrap();
    }

    fn name_of(slide: Slide) -> String {
        format!("{slide:?}").replace(['(', ')', ',', ' '], "")
    }

    fn now(slide: Slide, t: f64, calm: bool) -> Moment {
        Moment { slide, t, calm, poster: false }
    }

    /// Cards at half size, six to a row.
    fn sheets(name: &str, cards: &[Vec<u32>], (width, height): (u32, u32)) {
        let (w, h) = (width as usize / 2, height as usize / 2);
        for (n, some) in cards.chunks(12).enumerate() {
            let (across, down) = (6, some.len().div_ceil(6));
            let (sw, sh) = (across * (w + 8) + 8, down * (h + 8) + 8);
            let mut sheet = vec![0xFF80_8080u32; sw * sh];
            for (i, card) in some.iter().enumerate() {
                let (left, top) = (8 + (i % 6) * (w + 8), 8 + (i / 6) * (h + 8));
                for y in 0..h {
                    for x in 0..w {
                        let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(a, b)| card[(y * 2 + b) * width as usize + x * 2 + a]);
                        let mix = [0, 8, 16].iter().fold(0xFF00_0000, |m, s| m | (four.iter().map(|p| p >> s & 0xFF).sum::<u32>() / 4) << s);
                        sheet[(top + y) * sw + left + x] = mix;
                    }
                }
            }
            save(&format!("{name}{}.bmp", n + 1), &sheet, (sw as u32, sh as u32));
        }
    }

    const GENRES: [(&str, f64); 6] =
        [("Hip-Hop/Rap", 41.0), ("Alternative", 22.0), ("Worldwide Traditional Folk & Singer-Songwriter", 14.0), ("J-Pop", 9.0), ("R&B/Soul", 8.0), ("Rock", 6.0)];

    fn genres() -> Vec<(String, f64)> {
        GENRES.iter().map(|g| (g.0.to_string(), g.1 * 1000.0)).collect()
    }

    const KINDS: [Kind; 7] = [
        Kind::Repeater(0.31),
        Kind::Explorer(74.0),
        Kind::Loyal(0.27),
        Kind::NightOwl(0.44),
        Kind::EarlyBird(0.36),
        Kind::Marathon(6.0 * 3600.0 + 840.0),
        Kind::AllRounder,
    ];

    #[test]
    fn pictures_of_the_year_in_music() {
        let screen = Screen::new(1.5);
        let mut scenes = screen.scenes(&full(), true);
        scenes.set_genres(genres());
        let mut cards = vec![];
        for slide in scenes.year().slides(true) {
            screen.draw(&scenes, now(slide, 0.0, true));
            let pixels = screen.pixels();
            save(&format!("Year{}.bmp", name_of(slide)), &pixels, screen.size);
            cards.push(pixels);
        }
        sheets("YearSheet", &cards, screen.size);
        let moving = [
            (Slide::Cover, 0.5),
            (Slide::Minutes, 0.6),
            (Slide::Days, 1.0),
            (Slide::Place(What::Artist, 1), 0.4),
            (Slide::Place(What::Artist, 1), 0.8),
        ];
        for (slide, t) in moving {
            screen.draw(&scenes, now(slide, t, false));
            save(&format!("Year{}At{}.bmp", name_of(slide), (t * 10.0) as u32), &screen.pixels(), screen.size);
        }
        screen.draw(&scenes, Moment { poster: true, ..now(Slide::Summary, 0.0, false) });
        save("YearPoster.bmp", &screen.pixels(), screen.size);

        let mut others = vec![];
        for kind in KINDS {
            scenes.year.kind = kind;
            scenes.prepare();
            screen.draw(&scenes, now(Slide::Kind, 0.0, true));
            others.push(screen.pixels());
        }
        for (since, covers) in [(None, false), (Some("2026-11-09"), false)] {
            let mut scenes = screen.scenes(&sparse(since), covers);
            scenes.set_genres(vec![]);
            let slides = scenes.year().slides(false);
            for slide in slides {
                let seen = since.is_none() || matches!(slide, Slide::Minutes | Slide::LastYear);
                if seen {
                    screen.draw(&scenes, now(slide, 0.0, true));
                    others.push(screen.pixels());
                }
            }
        }
        sheets("YearOther", &others, screen.size);
    }

    /// Names of 80 letters, with and without anywhere to break, heard in both years.
    fn endless() -> Kept {
        let mut kept = Kept::default();
        kept.known.0.insert("CountingSince".into(), "2025-12-01".into());
        let unbroken = "Supercalifragilistic".repeat(4);
        for year in [2026, 2027] {
            for d in 0..20 {
                let (title, by) = match d % 4 {
                    0 | 1 => (unbroken.clone(), LONG.to_string()),
                    2 => ("夜の海について歌い続けるとても長い曲の名前".repeat(4), unbroken.clone()),
                    _ => ("🌙".repeat(80), "زهرة المدائن ".repeat(7)),
                };
                put(&mut kept, Date::new(year, 5, 1).unwrap().plus(d), (title, by), 20_000.0, 900, 23);
            }
        }
        kept
    }

    fn years() -> Vec<(Kept, bool)> {
        vec![(full(), true), (sparse(None), false), (sparse(Some("2026-11-09")), false), (endless(), false)]
    }

    fn genres_of(year: usize) -> Vec<(String, f64)> {
        match year {
            0 => genres(),
            3 => vec![(LONG.to_string(), 2e5), ("Supercalifragilistic".repeat(4), 1e5)],
            _ => vec![],
        }
    }

    #[test]
    fn every_slide_draws_at_every_moment() {
        let screen = Screen::new(1.0);
        for (i, (kept, covers)) in years().into_iter().enumerate() {
            let mut scenes = screen.scenes(&kept, covers);
            scenes.set_genres(genres_of(i));
            assert_eq!(scenes.year.before.is_some(), i != 1);
            for slide in scenes.year().slides(i == 0 || i == 3) {
                for step in 0..=36 {
                    screen.draw(&scenes, now(slide, f64::from(step) * 0.25, false));
                }
                // At rest is where moving ends up, and dots stay on the card.
                let homes = &scenes.slides.iter().find(|s| s.slide == slide).unwrap().homes;
                assert_eq!(homes.len(), scenes.year.days.len());
                assert!(homes.iter().all(|d| d.x >= 0.0 && d.x <= WIDE && d.y >= 52.0 && d.y <= HIGH), "{slide:?}");
            }
            // A slide that isn't in the show draws nothing.
            screen.draw(&scenes, now(Slide::Genre, 1.0, false));
            if i == 3 {
                let mut cards = vec![];
                for slide in scenes.year().slides(true) {
                    screen.draw(&scenes, now(slide, 0.0, true));
                    cards.push(screen.pixels());
                }
                sheets("YearLong", &cards, screen.size);
            }
        }
    }

    fn light(argb: u32) -> f64 {
        let part = |shift: u32| {
            let c = f64::from(argb >> shift & 0xFF) / 255.0;
            if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
    }

    fn contrast(a: u32, b: u32) -> f64 {
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn letters_can_be_read_and_keep_to_themselves() {
        for look in LOOKS {
            assert!(contrast(look.ink, look.paper) >= 4.5, "{look:?}");
            assert!(contrast(look.loud(), look.paper) >= 4.5, "{look:?}");
        }
        let screen = Screen::new(1.0);
        let mut wrong = vec![];
        for (i, (kept, covers)) in years().into_iter().enumerate() {
            let mut scenes = screen.scenes(&kept, covers);
            scenes.set_genres(genres_of(i));
            let slides = scenes.year().slides(i == 0 || i == 3);
            for pair in slides.windows(2) {
                let same = matches!((pair[0], pair[1]), (Slide::Place(a, _), Slide::Place(b, n)) if a == b && n > 1);
                assert_eq!(scenes.look(pair[0]) == scenes.look(pair[1]), same, "{pair:?}");
                assert_eq!(scenes.colours(pair[0]), (scenes.look(pair[0]).ink, scenes.look(pair[0]).paper));
            }
            for slide in slides {
                let look = scenes.look(slide);
                let foot = if matches!(slide, Slide::Cover | Slide::Summary) { HIGH - FOOT } else { HIGH };
                let mut boxes: Vec<[f64; 4]> = vec![];
                for item in scenes.lay_out(slide, look, false).unwrap() {
                    let Art::Words(block) = &item.art else { continue };
                    // On the paper, or in the paper's colour on a disc of ink.
                    let on = if item.colour == look.paper { look.ink } else { look.paper };
                    assert!(contrast(item.colour, on) >= 4.5, "{slide:?}");
                    let mut m = DWRITE_TEXT_METRICS::default();
                    // SAFETY: only `m` is written.
                    unsafe { block.layout.GetMetrics(&mut m).unwrap() };
                    let [x, y, ..] = item.place;
                    let found = [x + f64::from(m.left), y + f64::from(m.top), f64::from(m.width), f64::from(m.height)];
                    let [x, y, w, h] = found;
                    if x < MARGIN - 2.5 || x + w > WIDE - MARGIN + 2.5 || y < 52.0 || y + h > foot + 4.0 {
                        wrong.push(format!("{i} {slide:?} outside: {found:?}"));
                    }
                    for other in &boxes {
                        let [a, b, c, d] = *other;
                        let (over, down) = ((x + w).min(a + c) - x.max(a), (y + h).min(b + d) - y.max(b));
                        if over > 2.0 && down > 3.0 {
                            wrong.push(format!("{i} {slide:?} overlap: {found:?} {other:?}"));
                        }
                    }
                    boxes.push(found);
                    // No dot lies under the letters, unless something solid is between them.
                    if item.colour != look.paper {
                        let under = scenes.slides.iter().find(|s| s.slide == slide).unwrap().homes.iter().filter(|d| {
                            d.r > 1.5 && d.x + d.r > x + 2.0 && d.x - d.r < x + w - 2.0 && d.y + d.r > y + 4.0 && d.y - d.r < y + h - 4.0
                        });
                        let under = under.count();
                        if under > 0 {
                            wrong.push(format!("{i} {slide:?} {under} dots under: {found:?}"));
                        }
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn numbers_and_words_for_them() {
        assert_eq!([0, 999, 1000, 48_214, 1_000_000].map(thousands), ["0", "999", "1,000", "48,214", "1,000,000"]);
        assert_eq!([plural(1, "play"), plural(2000, "play")], ["1 play", "2,000 plays"]);
        assert_eq!([about(59.0), about(3600.0), about(7300.0)], ["1 minute", "1 hour", "2 hours"]);
        assert_eq!([percent(0.001), percent(0.0), percent(0.184)], ["under 1%", "0%", "18%"]);
    }

    /// `cargo test -p player --release how_long_a_frame -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn how_long_a_frame_takes() {
        let screen = Screen::new(2.0);
        let started = std::time::Instant::now();
        let mut scenes = screen.scenes(&full(), true);
        scenes.set_genres(genres());
        println!("new: {:?} at {:?}", started.elapsed(), screen.size);
        // SAFETY: a plain call on a live object.
        let wait = |screen: &Screen| _ = unsafe { screen.dc.Flush(None, None) };
        let (mut all, mut count) = (0.0, 0);
        for slide in scenes.year().slides(true) {
            screen.draw(&scenes, now(slide, 0.0, false));
            screen.pixels();
            let started = std::time::Instant::now();
            for frame in 0..180 {
                screen.draw(&scenes, now(slide, f64::from(frame) / 60.0, false));
                wait(&screen);
            }
            // Reading it back waits for the graphics card to finish.
            screen.pixels();
            let each = started.elapsed().as_secs_f64() * 1000.0 / 180.0;
            println!("{slide:?}: {each:.2} ms");
            (all, count) = (all + each, count + 1);
        }
        println!("mean {:.2} ms a frame", all / f64::from(count));
    }
}
