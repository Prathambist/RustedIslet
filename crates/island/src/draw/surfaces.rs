//! What each shape looks like.

use crate::draw::canvas::{Canvas, Picture, Rect, fade};
use crate::draw::shelf::{ShelfView, shelf_button, shelf_card};
use crate::watch::media::{COVERS, Song, WASH};
use crate::watch::notices::{BADGE, Notice, Opens};
use crate::draw::text::{Align, Font, ICONS, LIGHT, Light, REGULAR, SEMIBOLD};
use islet_core::alerts::Change;
use islet_core::bars::BARS;
use islet_core::card::*;
use islet_core::clock::Clock;
use islet_core::cover::{NO_COVER, blend, halfway, tone};
use islet_core::lyrics::{Line, sung};
use islet_core::motion::{Motion, corner_radius};
use islet_core::pets::{Pet, Pose, pose, tiny};
use islet_core::playback::{SECOND, TimeText};
use islet_core::settings::Theme;
use islet_core::spring::Spring;
use islet_core::stage::{LEAD, Stage, Style};
use islet_core::state::Surface;
use islet_core::focus::Focus;
use islet_core::timer::{Alert, STRIPS, Timer, brightness, dots, short, strip, whole_seconds};
use windows::Media::MediaPlaybackAutoRepeatMode as Repeat;

const BLACK: u32 = 0xFF00_0000;
pub const WHITE: u32 = 0xFFFF_FFFF;
/// Brighter than Islet's greys, as the owner found those dim.
pub const SOFT: u32 = 0xE0FF_FFFF;
const ACCENT: u32 = 0xFFBE_A5FF;
/// The timer's last tick.
const RED: u32 = 0xFFFF_2D2D;

/// What the island is made of.
#[derive(Clone, Copy)]
pub struct Look {
    pub theme: Theme,
    /// How much it looks like a part of the taskbar, from 0 to 1, whether that's a light one, and
    /// whether the pointer is on it.
    pub docked: f64,
    pub on_light: bool,
    pub lit: bool,
    /// That part looks like the pills of the taskbar replacement Smooth, not like Windows' own buttons.
    pub smooth: bool,
}

/// The weather outside, ready to draw.
pub struct Outside {
    pub icon: u16,
    /// "21°"
    pub temperature: Vec<u16>,
    /// "Rain · Pokhara"
    pub words: Vec<u16>,
}

/// A picture of it, that many cells across, each so many units wide.
pub struct View {
    pub cells: Vec<u32>,
    pub across: usize,
    pub size: f64,
}

/// What's behind the open clock, at least as large as that ever is.
#[derive(Clone, Copy)]
pub struct Behind<'a> {
    pub view: &'a View,
    /// The day's artist: a cover, the name, and how much was listened to. Without one it's the weather.
    pub artist: Option<(&'a Picture, &'a [u16], &'a [u16])>,
    /// It's a pet's room, painted for the shape as it is now, all the way from the pill to the card.
    pub pet: bool,
}

/// How large that is, in units: the card with its timer, and a little for when it bounces.
pub const BEHIND: (f64, f64) = (440.0, 210.0);
/// How much was listened to, under the date.
const TODAY: Rect = Rect { x: 25.0, y: 109.0, w: 350.0, h: 18.0 };
/// The size of the artist's cover, and its corners.
pub const ARTIST: (f64, f64) = (42.0, 7.0);

/// The song on the island.
pub struct NowPlaying {
    pub song: Song,
    covers: Option<[Picture; 3]>,
    pub bars: [f64; BARS],
    /// Where the progress line is being dragged to, from 0 to 1.
    pub seeking: Option<f64>,
    /// The chosen pet, which sits on the progress line.
    pub pet: Option<Pet>,
    /// Where on the line the pet was last drawn, and how, for drawing it again with the bars.
    drawn: std::cell::Cell<Option<(f64, Pose)>>,
}

impl NowPlaying {
    pub fn new(song: Song) -> Self {
        let covers = pictures(&song);
        Self { song, covers, bars: [0.0; BARS], seeking: None, pet: None, drawn: Default::default() }
    }

    pub fn update(&mut self, song: Song) {
        if song.cover != self.song.cover {
            self.covers = pictures(&song);
        }
        self.song = song;
    }

    fn colour(&self) -> u32 {
        self.song.cover.as_ref().map_or(NO_COVER, |c| c.colour)
    }
}

/// A notice, ready to draw.
pub struct Shown {
    pub notice: Notice,
    face: Option<Picture>,
    picture: Option<Picture>,
}

impl Shown {
    pub fn new(mut notice: Notice) -> Self {
        let made = |(size, pixels)| Picture::new(size, pixels);
        let face = notice.face.take().and_then(made);
        let picture = notice.picture.take().and_then(made);
        Self { notice, face, picture }
    }

    /// What a click does, which happens once.
    pub fn take_opens(&mut self) -> Opens {
        std::mem::replace(&mut self.notice.opens, Opens::Nothing)
    }
}

/// The timer, and what the card shows of it.
#[derive(Clone, Copy)]
pub struct TimerView {
    pub timer: Timer,
    /// The minutes chosen on the card.
    pub minutes: u8,
    /// How the light at the end looks.
    pub alert: Alert,
    /// The part of a focus session, and whether that makes it a break now.
    pub focus: Option<Focus>,
    pub on_break: bool,
}

/// The volume or brightness, or a device that came or went, and how it moves on the island.
pub struct Level {
    icon: u16,
    colour: u32,
    /// "50%"
    text: Vec<u16>,
    /// The device's name, if it's one. Then `text` is what became of it.
    device: Option<Vec<u16>>,
    shown: Spring,
    /// How much of the open card's progress line it has taken over.
    pub row: Spring,
}

impl Level {
    pub fn new() -> Self {
        Self { icon: 0, colour: 0, text: vec![], device: None, shown: Spring::new(0.0, 0.22, 0.9), row: Spring::new(0.0, 0.25, 1.0) }
    }

    pub fn volume(&mut self, level: f64, muted: bool) {
        let icon = match level {
            _ if muted => 0xE74F,
            ..=0.001 => 0xE74F,
            ..0.34 => 0xE993,
            ..0.67 => 0xE994,
            _ => 0xE995,
        };
        self.set(icon, 0xFF0A_84FF, level, if muted { 0.0 } else { level });
    }

    pub fn brightness(&mut self, level: f64) {
        self.set(0xE706, 0xFFFF_D60A, level, level);
    }

    pub fn device(&mut self, name: &str, change: Change, battery: Option<(u16, u8)>) {
        let (icon, says) = match change {
            Change::Connected => (0xE702, "Connected"),
            Change::Disconnected => (0xE702, "Disconnected"),
            Change::Output => (0xE7F6, "Now playing"),
        };
        let gone = change == Change::Disconnected;
        self.set(battery.map_or(icon, |b| b.0), if gone { SOFT } else { 0xFF30_D158 }, 1.0, 1.0);
        self.device = Some(name.encode_utf16().take(100).collect());
        let says = battery.map_or(says.to_string(), |b| format!("{says} · {}%", b.1));
        self.text = says.encode_utf16().collect();
    }

    fn set(&mut self, icon: u16, colour: u32, level: f64, shown: f64) {
        self.device = None;
        (self.icon, self.colour, self.shown.target) = (icon, colour, shown);
        self.text = format!("{:.0}%", level * 100.0).encode_utf16().collect();
    }

    pub fn moving(&self) -> bool {
        !self.shown.settled() || !self.row.settled()
    }

    pub fn step(&mut self, dt: f64) {
        self.shown.step(dt);
        self.row.step(dt);
    }

    pub fn finish(&mut self) {
        self.shown.snap(self.shown.target);
        self.row.snap(self.row.target);
    }

    fn part(&self) -> f64 {
        self.shown.value.clamp(0.0, 1.0)
    }
}

fn pictures(song: &Song) -> Option<[Picture; 3]> {
    let [small, large, tiny] = &song.cover.as_ref()?.pictures;
    Some([Picture::new(small.0, small.1.clone())?, Picture::new(large.0, large.1.clone())?, Picture::new(tiny.0, tiny.1.clone())?])
}

/// Everything the island may show.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub motion: &'a Motion,
    pub clock: &'a Clock,
    pub music: Option<&'a NowPlaying>,
    pub level: &'a Level,
    pub notice: Option<&'a Shown>,
    pub timer: TimerView,
    /// The button under the pointer.
    pub hot: Option<Control>,
    /// The song's lines, and how they move.
    pub lyrics: Option<(&'a [Line], &'a Stage)>,
    /// The time, in Windows' ticks.
    pub now: i64,
    /// Where it starts, in pixels.
    pub at: (f64, f64),
    /// It grows upwards, so what's in it keeps its place from the bottom.
    pub from_bottom: bool,
    pub look: Look,
    /// How much longer and thinner it is, from 0.
    pub stretch: f64,
    pub weather: Option<&'a Outside>,
    /// How much was listened to, for the clock's card.
    pub today: &'a [u16],
    pub behind: Option<Behind<'a>>,
    /// The small clock shows the weather in place of the date.
    pub in_clock: bool,
    /// `None` if there's no shelf.
    pub shelf: Option<ShelfView<'a>>,
    /// Whether the song could fill the screen.
    pub can_fill: bool,
}

/// How far down a pet's picture is on a shape `h` high. The pointer finds the pet with it too.
pub fn lift(motion: &Motion, view: &View, h: f64) -> f64 {
    let open = motion.behind_card();
    open * (h + 6.0 * open - (view.cells.len() / view.across) as f64 * view.size)
}

pub fn draw(canvas: &mut Canvas, scene: Scene, view: Option<&mut View>) {
    let Scene { look, stretch, weather, in_clock, today, .. } = scene;
    let Scene { motion, clock, music, level, notice, timer, hot, lyrics, now, at: (left, top), from_bottom, can_fill, .. } = scene;
    let counts = timer.timer != Timer::Idle;
    let (w, h) = stretched(motion, stretch);
    let radius = radius(w, h, look);
    let on_light = look.on_light && look.docked > 0.5;
    canvas.on_light = on_light;
    canvas.clear((left, top));
    let below = room_below(motion.shape);
    if below > 0.0 {
        // Nobody sees this, but Windows lets the pointer through where there's nothing at all.
        canvas.fill(Rect { x: 0.0, y: 0.0, w, h: h + below }, 0.0, 0x0100_0000, 1.0);
    }
    // The pictures behind the clock fill the shape themselves, so nothing dark shows round their edge.
    let all = Rect { x: 0.0, y: 0.0, w, h };
    let view = view.filter(|_| !counts && in_clock && weather.is_some());
    let scenic = view.is_some();
    let shows = motion.behind();
    let turned = shows * motion.behind_card();
    let card = match scene.behind {
        // A pet's takes the pill's place at once, as two rooms of different sizes would show two cats.
        Some(behind) if behind.pet && scenic && turned > 0.003 => shows,
        Some(_) => turned,
        None => 0.0,
    };
    let covers = |opacity: f64| opacity > 0.997;
    let washed = washed(motion, look, music);
    if !covers(card) && !covers(washed) && !(scenic && covers(shows)) {
        ground(canvas, look, music, (w, h), radius);
    }
    if let Some(view) = view.filter(|_| shows > 0.003 && !covers(card)) {
        // As large as covers the shape, from its middle.
        let (own_w, own_h) = Surface::Clock.size();
        let grown = (w / own_w).max(h / own_h).max(1.0);
        let start = (w - own_w * grown) / 2.0;
        canvas.place(left + start * canvas.scale, top, 1.0);
        canvas.cells(Rect { x: -start, ..all }, radius, &view.cells, view.across, view.size * grown, shows);
        canvas.place(left, top, 1.0);
    }
    if let Some(behind) = scene.behind.filter(|_| card > 0.003) {
        let View { cells, across, size } = behind.view;
        // A pet's floor goes from where the pill's picture has it to keeping to the bottom of the card.
        let up = if behind.pet { lift(motion, behind.view, h) } else { 0.0 };
        canvas.place(left, top + up * canvas.scale, 1.0);
        canvas.cells(Rect { y: -up, ..all }, radius, cells, *across, *size, card);
        canvas.place(left, top, 1.0);
        // A pet's room has its own shade behind the words.
        if behind.artist.is_none() && !behind.pet {
            // Darker behind the words, as the sky may be bright.
            let dim = [(0.0, 0xA000_0000), (0.5, 0x5000_0000), (1.0, 0xA000_0000)];
            canvas.shade(all, radius, true, &dim, None, card);
        }
    }
    if let Some(music) = music.filter(|_| washed > 0.003) {
        wash(canvas, music, look, (w, h), (left, top), washed);
    }
    gloss(canvas, look, (w, h), radius);
    let inside = Rect { x: 1.0, y: 1.0, w: w - 2.0, h: h - 2.0 };
    canvas.clip(inside, radius - 1.0);

    for surface in Surface::ALL {
        let opacity = motion.opacity(surface);
        if opacity <= 0.003 {
            continue;
        }
        // Content grows into place as it appears, from its middle, or from the top in the card.
        let (smallest, origin) = match surface {
            Surface::TinyClock => (1.0, 0.0),
            Surface::Hidden => continue,
            Surface::Clock | Surface::SmallClock | Surface::Music | Surface::MusicControls | Surface::SmallMusic | Surface::TinyMusic | Surface::LineMusic | Surface::Level | Surface::SmallLevel => (0.88, 0.5),
            Surface::Timer | Surface::Notice => (0.88, 0.5),
            Surface::Circle | Surface::DiscMusic | Surface::LevelRing => (0.7, 0.5),
            Surface::ClockCard | Surface::MusicCard | Surface::Shelf => (0.9, 0.0),
        };
        let zoom = smallest + (1.0 - smallest) * opacity;
        let (own_w, own_h) = motion.size_of(surface);
        let x = left + (w - own_w * zoom) / 2.0 * canvas.scale;
        let lower = if from_bottom { h - own_h } else { 0.0 };
        let y = top + (lower + own_h * (1.0 - zoom) * origin) * canvas.scale;
        canvas.place(x, y, zoom);
        match (surface, music) {
            (Surface::Music | Surface::MusicControls | Surface::SmallMusic | Surface::TinyMusic, Some(music)) => {
                music_pill(canvas, surface, music, opacity);
                // The timer goes in the same place.
                if surface == Surface::Music && !counts {
                    canvas.text(&music.song.title, (SEMIBOLD, 12.0), PILL_TITLE, Align::Left, WHITE, opacity);
                }
                if surface == Surface::MusicControls && !counts {
                    pill_controls(canvas, music, hot, opacity);
                }
            }
            (Surface::DiscMusic, Some(music)) => bars(canvas, music, DISC_BARS, opacity),
            (Surface::LineMusic, Some(music)) => line_music(canvas, music, now, opacity),
            (Surface::MusicCard, Some(music)) => {
                music_card(canvas, music, can_fill.then_some(hot == Some(Control::Full)), opacity);
                if let Some((lines, stage)) = lyrics {
                    let time = music.song.timeline.at(now) + LEAD;
                    lyrics_on(canvas, lines, stage, time, opacity);
                }
                // The rest makes room for the lyrics.
                canvas.place(x, y + motion.room.value * zoom * canvas.scale, zoom);
                card_controls(canvas, music, level, hot, now, opacity);
            }
            (Surface::Shelf, _) => {
                if let Some(shelf) = scene.shelf {
                    shelf_card(canvas, shelf, hot, opacity);
                }
                canvas.place(left, top, 1.0);
                canvas.clip(inside, radius - 1.0);
            }
            (Surface::Notice, _) => {
                if let Some(shown) = notice {
                    notice_content(canvas, shown, own_w, hot == Some(Control::Dismiss), opacity);
                }
            }
            // The timer alone, and in the circle the ring of its ticks.
            (Surface::Timer, _) => timer_face(canvas, Face::Stacked, (18.0, 5.0, 76.0, 20.0), 12, timer, now, opacity),
            (Surface::SmallClock, _) if counts => timer_face(canvas, Face::Stacked, (18.0, 5.0, 76.0, 20.0), 12, timer, now, opacity),
            (Surface::Circle, _) if counts => {
                timer_face(canvas, Face::Ring, (0.0, 0.0, own_w, own_h), 24, timer, now, opacity);
            }
            (Surface::Level | Surface::SmallLevel, _) => level_pill(canvas, surface, level, opacity),
            (Surface::LevelRing, _) => level_ring(canvas, level, opacity),
            (Surface::ClockCard, _) if scene.behind.is_some() => {
                let Some(behind) = &scene.behind else { continue };
                // Over a picture letters are white, whatever the taskbar's colour.
                canvas.on_light = false;
                match behind.artist {
                    Some(artist) => artist_card(canvas, clock, weather, artist, opacity),
                    None => {
                        if behind.pet {
                            // A shadow, as the room is bright: on a light ground white letters turn black.
                            canvas.on_light = true;
                            canvas.place(x, y + 1.2 * canvas.scale, zoom);
                            clock_content(canvas, surface, clock, counts, weather, false, opacity * 0.6);
                            canvas.text(today, (REGULAR, 12.0), TODAY, Align::Left, SOFT, opacity * 0.6);
                            canvas.on_light = false;
                            canvas.place(x, y, zoom);
                        }
                        clock_content(canvas, surface, clock, counts, weather, false, opacity);
                        canvas.text(today, (REGULAR, 12.0), TODAY, Align::Left, SOFT, opacity);
                    }
                }
            }
            _ => {
                let weather = weather.filter(|_| in_clock || !matches!(surface, Surface::Clock | Surface::SmallClock));
                clock_content(canvas, surface, clock, counts, weather, scenic, opacity);
                if surface == Surface::ClockCard {
                    canvas.text(today, (REGULAR, 12.0), TODAY, Align::Left, SOFT, opacity * 0.8);
                }
            }
        }
        // Beside what's there already.
        let beside = match surface {
            Surface::Music | Surface::MusicControls => Some((Face::Line, (38.0, 12.5, 120.0, 13.0))),
            Surface::SmallMusic => Some((Face::Stacked, (30.0, 5.0, 40.0, 20.0))),
            Surface::Clock => Some((Face::Line, (own_w - 146.0, 12.5, 130.0, 13.0))),
            _ => None,
        };
        if let Some((face, area)) = beside.filter(|_| counts) {
            timer_face(canvas, face, area, 12, timer, now, opacity);
        }
        if surface.is_card() && surface != Surface::Shelf {
            let more = if surface == Surface::MusicCard { motion.room.value } else { 0.0 };
            canvas.place(x, y + more * zoom * canvas.scale, zoom);
            timer_button(canvas, surface, motion.timer_room.target > 0.0, hot, opacity);
            if let Some(shelf) = scene.shelf {
                shelf_button(canvas, surface, shelf.shows.files, hot, opacity);
            }
            let shows = opacity * (motion.timer_room.value / TIMER_ROOM).clamp(0.0, 1.0);
            if shows > 0.003 {
                canvas.place(x, y + (surface.size().1 + more) * zoom * canvas.scale, zoom);
                timer_row(canvas, timer, hot, now, shows);
            }
        }
        canvas.on_light = on_light;
    }
    if let Timer::Ringing { since } = timer.timer {
        canvas.place(left, top, 1.0);
        let seconds = (now - since) as f64 / SECOND as f64;
        lights(canvas, timer.alert, seconds, (w, h), 1.0 - motion.opacity(Surface::Hidden));
    }
}

/// How far under the island the pointer still counts as on it, as the line is hard to hit.
pub fn room_below(shape: Surface) -> f64 {
    if shape == Surface::LineMusic { 16.0 } else { 0.0 }
}

/// How big it is, pulled longer and thinner by that much.
pub fn stretched(motion: &Motion, stretch: f64) -> (f64, f64) {
    let (w, h) = (motion.width.value * (1.0 + stretch), motion.height.value * (1.0 - 0.6 * stretch));
    (w.max(1.0), h.max(1.0))
}

/// The taskbar's own buttons have these corners.
pub const DOCKED_RADIUS: f64 = 7.0;

fn radius(w: f64, h: f64, look: Look) -> f64 {
    let radius = corner_radius(w, h);
    if look.smooth {
        return radius;
    }
    radius + (DOCKED_RADIUS.min(radius) - radius) * look.docked.clamp(0.0, 1.0)
}

/// The island itself, without what's on it.
pub(super) fn ground(canvas: &mut Canvas, look: Look, music: Option<&NowPlaying>, (w, h): (f64, f64), radius: f64) {
    let all = Rect { x: 0.0, y: 0.0, w, h };
    let docked = look.docked.clamp(0.0, 1.0);
    if docked > 0.0 && look.smooth {
        // Smooth's own colours for the owner's orange accent and tint. Theirs are less solid, 52 to 60% in dark
        // and 70 to 76% in light, but they blur what's behind, and a layered window can't.
        // shortcut: another accent in Smooth tints its pills a little differently, read its settings if that shows.
        let (top, bottom) = if look.on_light { (0xC2FA_F7F5, 0xD1F3_ECE7) } else { (0x9E16_1310, 0xB211_0E0B) };
        canvas.shade(all, radius, false, &[(0.0, top), (1.0, bottom)], None, docked);
    } else if docked > 0.0 {
        let tint = match (look.on_light, look.lit) {
            (false, false) => 0x1AFF_FFFF,
            (false, true) => 0x2CFF_FFFF,
            (true, false) => 0x1200_0000,
            (true, true) => 0x2200_0000,
        };
        canvas.shade(all, radius, true, &[(0.0, tint), (1.0, tint)], None, docked);
    }
    let open = 1.0 - docked;
    if open <= 0.0 {
        return;
    }
    let cover = music.and_then(|m| m.song.cover.as_deref());
    let (colour, second) = cover.map_or((NO_COVER, NO_COVER), |c| (c.colour, c.second));
    let flat = |argb| [(0.0, argb), (1.0, argb)];
    match look.theme {
        Theme::Midnight => canvas.fill(all, radius, BLACK, open),
        Theme::Graphite => canvas.fill(all, radius, 0xFF1C_1C1E, open),
        Theme::Translucent => canvas.shade(all, radius, true, &flat(0xD014_1416), None, open),
        // From the cover's colour by its picture to its second by the bars, never far from the same
        // lightness, as a darker middle looks like a patch.
        Theme::AlbumTint => {
            let (left, right) = (tone(colour, 0.24), tone(second, 0.21));
            let middle = halfway(colour, second, 0.19);
            let colours = [(0.0, left), (0.5, middle), (1.0, right)];
            canvas.shade(all, radius, true, &colours, None, open);
        }
        // Lighter at the top, as if lit from above, and dark enough for white letters.
        Theme::Glass => {
            let see_through = |alpha: u32, argb| alpha << 24 | argb & 0xFF_FFFF;
            let top = see_through(150, blend(0xFF4A_4A56, colour, 0.18));
            let bottom = see_through(178, blend(0xFF16_161E, colour, 0.12));
            canvas.shade(all, radius, false, &[(0.0, top), (1.0, bottom)], None, open);
            let rim = [(0.0, 0x70FF_FFFF), (0.5, 0x18FF_FFFF), (1.0, 0x0CFF_FFFF)];
            canvas.shade(all, radius, false, &rim, Some(1.0), open);
        }
    }
}

/// How much the open music card is filled with the cover itself.
fn washed(motion: &Motion, look: Look, music: Option<&NowPlaying>) -> f64 {
    let has = music.and_then(|m| m.song.cover.as_ref()).is_some_and(|c| !c.wash.is_empty());
    if has && look.theme == Theme::AlbumTint { motion.opacity(Surface::MusicCard) } else { 0.0 }
}

fn wash(canvas: &mut Canvas, music: &NowPlaying, look: Look, (w, h): (f64, f64), (left, top): (f64, f64), opacity: f64) {
    let Some(cover) = &music.song.cover else { return };
    // As large as covers the shape, from its middle.
    let side = w.max(h);
    let (x, y) = ((w - side) / 2.0, (h - side) / 2.0);
    canvas.place(left + x * canvas.scale, top + y * canvas.scale, 1.0);
    canvas.cells(Rect { x: -x, y: -y, w, h }, radius(w, h, look), &cover.wash, WASH, side / WASH as f64, opacity);
    canvas.place(left, top, 1.0);
}

/// What lies on Smooth's glass, whatever fills it: a glow under the pointer, and a border a pixel wide, lighter at the top.
pub(super) fn gloss(canvas: &mut Canvas, look: Look, (w, h): (f64, f64), radius: f64) {
    if !look.smooth || look.docked <= 0.0 {
        return;
    }
    let all = Rect { x: 0.0, y: 0.0, w, h };
    let (glow, top, bottom) = if look.on_light { (0x0B00_0000, 0xB3FF_FFFF, 0x36FF_FFFF) } else { (0x11FF_FFFF, 0x29FF_FFFF, 0x0CFF_FFFF) };
    if look.lit {
        canvas.shade(all, radius, false, &[(0.0, glow), (1.0, glow)], None, look.docked);
    }
    canvas.shade(all, radius, false, &[(0.0, top), (1.0, bottom)], Some(1.0 / canvas.scale), look.docked);
}

const NOTICE_TITLE: Font = (SEMIBOLD, 13.0);
const NOTICE_MESSAGE: Font = (REGULAR, 12.0);

/// How wide a notice is, for its words.
pub fn notice_width(canvas: &mut Canvas, shown: &Shown) -> f64 {
    let title = canvas.text_width(&shown.notice.title, NOTICE_TITLE);
    let words = title.max(canvas.text_width(&shown.notice.message, NOTICE_MESSAGE));
    // A unit to spare, or rounding may cut the last letter.
    (NOTICE_WORDS + words.ceil() + 1.0 + NOTICE_END).clamp(NOTICE_WIDTHS.0, NOTICE_WIDTHS.1)
}

/// The sender's face, or else the app's picture, the words, and a button that puts it away.
fn notice_content(canvas: &mut Canvas, shown: &Shown, w: f64, hot: bool, opacity: f64) {
    let h = Surface::Notice.size().1;
    let (size, radius) = BADGE;
    let badge = Rect { x: (h - size) / 2.0 + 2.0, y: (h - size) / 2.0, w: size, h: size };
    match shown.face.as_ref().or(shown.picture.as_ref()) {
        Some(picture) => canvas.picture(picture, badge, opacity),
        None => {
            canvas.fill(badge, radius, shown.notice.colour, opacity);
            canvas.text(&[shown.notice.icon], (ICONS, 16.0), badge, Align::Centre, WHITE, opacity);
        }
    }
    let line = Rect { x: NOTICE_WORDS, y: 9.0, w: w - NOTICE_WORDS - NOTICE_END, h: 18.0 };
    canvas.text(&shown.notice.title, NOTICE_TITLE, line, Align::Left, WHITE, opacity);
    canvas.text(&shown.notice.message, NOTICE_MESSAGE, Rect { y: 28.0, h: 17.0, ..line }, Align::Left, SOFT, opacity);
    let (from_right, across) = CLOSE_BUTTON;
    let close = Rect { x: w - from_right - across / 2.0, y: (h - across) / 2.0, w: across, h: across };
    if hot {
        canvas.fill(close, across / 2.0, 0x24FF_FFFF, opacity);
    }
    canvas.text(&[0xE711], (ICONS, 10.0), close, Align::Centre, if hot { WHITE } else { 0x90FF_FFFF }, opacity);
}

#[derive(Clone, Copy, PartialEq)]
enum Face {
    /// The time, then a row of ticks.
    Line,
    /// The time over them.
    Stacked,
    /// A short reading in a circle of them.
    Ring,
}

/// The timer in dots and ticks. A tick goes out for each part that has passed, and the last is red.
fn timer_face(
    canvas: &mut Canvas,
    face: Face,
    (x, y, w, h): (f64, f64, f64, f64),
    ticks: usize,
    view: TimerView,
    now: i64,
    opacity: f64,
) {
    const ROWS: f64 = 7.0;
    let timer = view.timer;
    let left = timer.left(now);
    let text = if face == Face::Ring {
        short(left)
    } else {
        String::from_utf16_lossy(TimeText::new(whole_seconds(left), false).as_slice())
    };
    let columns: usize = text.chars().filter_map(dots).map(|d| d[0].len() + 1).sum::<usize>().max(2) - 1;
    let columns = columns as f64;
    let ink = if matches!(timer, Timer::Paused { .. }) { 0xB3FF_FFFF } else { WHITE };
    // A break's digits are green, darker on a light ground, where white has turned black.
    let green = if canvas.on_light { 0x1B_7A3E } else { 0x9B_E8AE };
    let digits = if view.on_break { ink & 0xFF00_0000 | green } else { ink };
    // Where the time goes, and how far apart its dots are.
    let row = (h * 0.2).max(4.0);
    let (step, place) = match face {
        Face::Line => {
            let step = (h / ROWS).min(w * 0.62 / columns);
            (step, (x, y + (h - ROWS * step) / 2.0))
        }
        Face::Stacked => {
            let step = ((h - row) / ROWS).min(w / columns);
            (step, (x + (w - columns * step) / 2.0, y))
        }
        Face::Ring => {
            let inside = w * 0.68;
            let step = (inside * 0.72 / ROWS).min(inside / columns);
            (step, (x + (w - columns * step) / 2.0, y + (h - ROWS * step) / 2.0))
        }
    };
    let mut from = place.0;
    for letter in text.chars().filter_map(dots) {
        for (down, line) in letter.iter().enumerate() {
            for (across, _) in line.match_indices('#') {
                let dot = Rect { x: from + across as f64 * step, y: place.1 + down as f64 * step, w: step, h: step };
                canvas.fill(dot, step / 2.0, digits, opacity);
            }
        }
        from += (letter[0].len() + 1) as f64 * step;
    }

    let ringing = matches!(timer, Timer::Ringing { .. });
    let lit = if ringing { ticks } else { (timer.fraction(now) * ticks as f64).ceil() as usize };
    // The row's start and end, its middle, and how long and thick a tick is.
    let (from, to, middle, long, thick) = match face {
        Face::Line => (x + (columns + 3.0) * step, x + w, y + h / 2.0, h * 0.42, (step * 0.8).max(1.5)),
        Face::Stacked => (x, x + w, y + h - row * 0.35, row * 0.5, (step * 0.65).max(1.4)),
        Face::Ring => (0.0, 0.0, 0.0, w * 0.085, (w * 0.085 * 0.45).max(1.2)),
    };
    for i in 0..ticks {
        let colour = match i {
            _ if i >= lit => 0x38FF_FFFF,
            _ if i + 1 == lit && !ringing => RED,
            _ => ink,
        };
        if face == Face::Ring {
            let (sin, cos) = (i as f64 / ticks as f64 * std::f64::consts::TAU).sin_cos();
            let at = |far: f64| (x + w / 2.0 + sin * far, y + h / 2.0 - cos * far);
            let outside = w / 2.0 - 1.0 - thick / 2.0;
            canvas.stroke(&[at(outside - long), at(outside)], thick, colour, opacity);
        } else {
            let gap = (to - from - thick) / (ticks - 1) as f64;
            let tick = Rect { x: from + i as f64 * gap, y: middle - (long + thick) / 2.0, w: thick, h: long + thick };
            canvas.fill(tick, thick / 2.0, colour, opacity);
        }
    }
}

fn timer_button(canvas: &mut Canvas, surface: Surface, open: bool, hot: Option<Control>, opacity: f64) {
    let (x, y, size) = TIMER_BUTTONS[usize::from(surface == Surface::MusicCard)];
    let area = Rect { x: x - size / 2.0, y: y - size / 2.0, w: size, h: size };
    if hot == Some(Control::Timer(TimerButton::Open)) {
        canvas.fill(area, size / 2.0, 0x24FF_FFFF, opacity);
    }
    canvas.text(&[0xE916], (ICONS, 14.0), area, Align::Centre, if open { WHITE } else { 0x99FF_FFFF }, opacity);
}

/// The buttons on the card for a timer like this one.
pub fn timer_buttons(timer: Timer) -> &'static [(TimerButton, f64, f64)] {
    match timer {
        Timer::Idle => &CHOOSING,
        Timer::Ringing { .. } => &[],
        _ => &COUNTING,
    }
}

fn timer_row(canvas: &mut Canvas, view: TimerView, hot: Option<Control>, now: i64, opacity: f64) {
    let timer = view.timer;
    if timer != Timer::Idle {
        timer_face(canvas, Face::Stacked, (22.0, TIMER_Y - 15.0, 132.0, 30.0), 24, view, now, opacity);
    }
    // Which part of a focus session it is, between the time and the buttons.
    if let Some(focus) = view.focus {
        let area = Rect { x: 160.0, y: TIMER_Y - 15.0, w: 70.0, h: 30.0 };
        let text: Vec<u16> = focus.label().encode_utf16().collect();
        canvas.text(&text, (SEMIBOLD, 11.5), area, Align::Centre, SOFT, opacity);
    }
    for &(button, x, w) in timer_buttons(timer) {
        let area = Rect { x: x - w / 2.0, y: TIMER_Y - 15.0, w, h: 30.0 };
        let text = match button {
            TimerButton::Start(minutes) => format!("{minutes}m"),
            TimerButton::Add(minutes) => format!("+{minutes}"),
            TimerButton::Chosen => format!("{}m", view.minutes),
            TimerButton::StartChosen => "Start".into(),
            TimerButton::Focus => "Focus".into(),
            _ => String::new(),
        };
        let is_hot = hot == Some(Control::Timer(button));
        if !text.is_empty() {
            if button != TimerButton::Chosen {
                canvas.fill(area, 15.0, if is_hot { 0x38FF_FFFF } else { 0x1FFF_FFFF }, opacity);
            }
            let text: Vec<u16> = text.encode_utf16().collect();
            canvas.text(&text, (SEMIBOLD, 11.5), area, Align::Centre, WHITE, opacity);
            continue;
        }
        let icon = match button {
            TimerButton::Fewer => 0xE738,
            TimerButton::More => 0xE710,
            TimerButton::Stop => 0xE711,
            _ if matches!(timer, Timer::Paused { .. }) => 0xE768,
            _ => 0xE769,
        };
        if is_hot {
            canvas.fill(area, 15.0, 0x24FF_FFFF, opacity);
        }
        canvas.text(&[icon], (ICONS, 12.0), area, Align::Centre, WHITE, opacity);
    }
}

/// The timer's end: three strips that flicker along the island's edge.
fn lights(canvas: &mut Canvas, alert: Alert, seconds: f64, (w, h): (f64, f64), opacity: f64) {
    const INSIDE: f64 = 1.6;
    const THICK: f64 = 2.6;
    for which in 0..STRIPS {
        let bright = brightness(alert, which, seconds) * opacity;
        if bright <= 0.0 {
            continue;
        }
        let (w, h, radius) = ((w - INSIDE * 2.0).max(1.0), (h - INSIDE * 2.0).max(1.0), corner_radius(w, h) - INSIDE);
        let points = strip(which, w, h, radius).map(|(x, y)| (x + INSIDE, y + INSIDE));
        if alert == Alert::Bloom {
            canvas.stroke(&points, THICK * 2.6, WHITE, bright * 0.28);
        }
        canvas.stroke(&points, THICK, WHITE, bright);
    }
}

/// Draws only the bars again, on a shape at rest, and says where: that saves most of the work.
pub fn redraw_bars(canvas: &mut Canvas, motion: &Motion, look: Look, music: &NowPlaying, (left, top): (f64, f64)) -> Rect {
    let surface = motion.shape;
    let place = bars_on(surface);
    let ((right, middle), (width, gap), grows, count) = place;
    canvas.place(left, top, 1.0);
    let (w, h) = (count as f64 * (width + gap) + 2.0, width + grows + 2.0);
    let area = Rect { x: right - w + 1.0, y: middle - h / 2.0, w, h };
    let all = stretched(motion, 0.0);
    let radius = radius(all.0, all.1, look);
    let washed = washed(motion, look, Some(music));
    let bare = |canvas: &mut Canvas, area: Rect| {
        canvas.wipe(area);
        if washed < 1.0 {
            ground(canvas, look, Some(music), all, radius);
        }
        if washed > 0.0 {
            wash(canvas, music, look, all, (left, top), washed);
        }
        gloss(canvas, look, all, radius);
    };
    bare(canvas, area);
    bars(canvas, music, place, 1.0);
    // The pet on the line moves with the bars too, but only when its pose changes is there anything to do.
    let now = pose(music.song.timeline.playing, &music.bars);
    let was = music.drawn.get().filter(|_| surface == Surface::MusicCard);
    let (Some(pet), Some((done, _))) = (music.pet, was.filter(|was| was.1 != now)) else { return area };
    // Room for the largest its cells can be, and the line under it.
    let (across, cells) = tiny(pet, now);
    let (wide, high) = (across as f64 * PET_MOST, (cells.len() / across) as f64 * PET_MOST);
    let (room, middle) = (motion.room.value, pet_on_line(across, done));
    let own = Rect { x: middle - wide / 2.0, y: LINE_Y - 2.0 - high + room, w: wide, h: high + 5.0 };
    bare(canvas, own);
    canvas.place(left, top + room * canvas.scale, 1.0);
    progress(canvas, done, 1.0);
    canvas.blocks((middle, LINE_Y - 2.0), &cells, across, PET_CELL, 1.0);
    canvas.place(left, top, 1.0);
    music.drawn.set(Some((done, now)));
    // Both, as one area for Windows.
    let (x, y) = (area.x.min(own.x), area.y.min(own.y));
    Rect { x, y, w: (area.x + area.w).max(own.x + own.w) - x, h: (area.y + area.h).max(own.y + own.h) - y }
}

/// A cell of the tiny pet, in units, and the most a whole number of pixels can make of it.
const PET_CELL: f64 = 1.3;
const PET_MOST: f64 = 2.0;

/// The tiny pet's middle: at the end of the played part, but never past the line's ends.
fn pet_on_line(across: usize, done: f64) -> f64 {
    let half = across as f64 * PET_CELL / 2.0;
    (LINE.0 + (LINE.1 - LINE.0) * done).clamp(LINE.0 + half, LINE.1 - half)
}

/// The progress line, played up to `done`, from 0 to 1.
fn progress(canvas: &mut Canvas, done: f64, opacity: f64) {
    let track = Rect { x: LINE.0, y: LINE_Y - 2.5, w: LINE.1 - LINE.0, h: 5.0 };
    canvas.fill(track, 2.5, 0x2EFF_FFFF, opacity);
    if track.w * done > 0.5 {
        canvas.fill(Rect { w: track.w * done, ..track }, 2.5, 0xE6FF_FFFF, opacity);
    }
}

/// The bars' right end and middle, their width and gap, and how much they can grow.
type Bars = ((f64, f64), (f64, f64), f64, usize);
const PILL_BARS: Bars = ((222.0, 19.0), (3.0, 1.5), 17.0, BARS);
/// Between the cover and the bars.
const PILL_TITLE: Rect = Rect { x: 40.0, y: 0.0, w: 144.0, h: 38.0 };
const SMALL_BARS: Bars = ((102.0, 15.0), (2.0, 1.0), 13.0, BARS);
const CARD_BARS: Bars = ((378.0, 48.0), (3.5, 1.75), 22.0, BARS);
const DISC_BARS: Bars = ((24.25, 19.0), (2.0, 1.5), 11.0, 3);
const TINY_BARS: Bars = ((74.0, 12.0), (1.5, 1.5), 9.0, 3);

fn bars_on(surface: Surface) -> Bars {
    match surface {
        Surface::Music | Surface::MusicControls => PILL_BARS,
        Surface::SmallMusic => SMALL_BARS,
        Surface::DiscMusic => DISC_BARS,
        Surface::TinyMusic => TINY_BARS,
        _ => CARD_BARS,
    }
}

fn music_pill(canvas: &mut Canvas, surface: Surface, music: &NowPlaying, opacity: f64) {
    let (which, x, size, radius) = match surface {
        Surface::Music | Surface::MusicControls => (0, 8.0, COVERS[0], 7.0),
        Surface::TinyMusic => (2, 5.0, COVERS[2], 8.0),
        _ => (0, 6.0, 20.0, 6.0),
    };
    let area = Rect { x, y: (surface.size().1 - size) / 2.0, w: size, h: size };
    cover(canvas, music, which, area, radius, opacity);
    bars(canvas, music, bars_on(surface), opacity);
}

fn pill_controls(canvas: &mut Canvas, music: &NowPlaying, hot: Option<Control>, opacity: f64) {
    for (control, x, size) in PILL_BUTTONS {
        let area = Rect { x: x - size / 2.0, y: 19.0 - size / 2.0, w: size, h: size };
        if hot == Some(control) {
            canvas.fill(area, 7.0, 0x24FF_FFFF, opacity);
        }
        let (icon, icon_size) = match control {
            Control::Previous => (0xE892, 12.0),
            Control::Next => (0xE893, 12.0),
            _ if music.song.timeline.playing => (0xE769, 15.0),
            _ => (0xE768, 15.0),
        };
        canvas.text(&[icon], (ICONS, icon_size), area, Align::Centre, WHITE, opacity);
    }
}

/// How far through the song it is.
fn line_music(canvas: &mut Canvas, music: &NowPlaying, now: i64, opacity: f64) {
    let track = Rect { x: 9.0, y: 3.5, w: 102.0, h: 3.0 };
    canvas.fill(track, 1.5, 0x2EFF_FFFF, opacity);
    let duration = music.song.timeline.duration;
    if duration > 0 {
        let done = track.w * music.song.timeline.at(now) as f64 / duration as f64;
        if done > 0.5 {
            let bright = if music.song.timeline.playing { 1.0 } else { 0.45 };
            canvas.fill(Rect { w: done, ..track }, 1.5, music.colour(), opacity * bright);
        }
    }
}

/// The icon, how full it is, and as a number where there's room.
fn level_pill(canvas: &mut Canvas, surface: Surface, level: &Level, opacity: f64) {
    let (w, h) = surface.size();
    let small = surface == Surface::SmallLevel;
    // Where the icon, the line and its end are, and how thick the line is.
    let (icon, from, to, thick) = if small { (12.0, 32.0, 136.0, 4.0) } else { (16.0, 40.0, 214.0, 5.0) };
    let size = if small { 12.0 } else { 14.0 };
    let place = Rect { x: icon, y: 0.0, w: size, h };
    canvas.text(&[level.icon], (ICONS, size as f32), place, Align::Centre, level.colour, opacity);
    if let Some(name) = &level.device {
        let end = if small { w - 12.0 } else { w - 124.0 };
        let font = (SEMIBOLD, if small { 11.0 } else { 12.0 });
        canvas.text(name, font, Rect { x: from, y: 0.0, w: end - from, h }, Align::Left, WHITE, opacity);
        if !small {
            let place = Rect { x: w - 120.0, y: 0.0, w: 104.0, h };
            canvas.text(&level.text, (REGULAR, 11.5), place, Align::Right, SOFT, opacity);
        }
        return;
    }
    filled_line(canvas, Rect { x: from, y: (h - thick) / 2.0, w: to - from, h: thick }, level, 0x33FF_FFFF, opacity);
    if let (false, [number @ .., _]) = (small, &level.text[..]) {
        let place = Rect { x: w - 46.0, y: 0.0, w: 30.0, h };
        canvas.text(number, (SEMIBOLD, 12.0), place, Align::Right, SOFT, opacity);
    }
}

fn level_ring(canvas: &mut Canvas, level: &Level, opacity: f64) {
    let (w, h) = Surface::LevelRing.size();
    canvas.ring((4.0, 4.0), 30.0, 3.0, 1.0, 0x33FF_FFFF, opacity);
    if level.part() >= 0.005 {
        canvas.ring((4.0, 4.0), 30.0, 3.0, level.part(), level.colour, opacity);
    }
    canvas.text(&[level.icon], (ICONS, 12.0), Rect { x: 0.0, y: 0.0, w, h }, Align::Centre, level.colour, opacity);
}

fn filled_line(canvas: &mut Canvas, line: Rect, level: &Level, under: u32, opacity: f64) {
    canvas.fill(line, line.h / 2.0, under, opacity);
    let done = line.w * level.part();
    if done > 0.5 {
        canvas.fill(Rect { w: done, ..line }, line.h / 2.0, level.colour, opacity);
    }
}

/// With the button that fills the screen, and whether the pointer is on it.
fn music_card(canvas: &mut Canvas, music: &NowPlaying, full: Option<bool>, opacity: f64) {
    let song = &music.song;
    cover(canvas, music, 1, Rect { x: 22.0, y: 20.0, w: COVERS[1], h: COVERS[1] }, 13.0, opacity);
    bars(canvas, music, CARD_BARS, opacity);
    if let Some(hot) = full {
        let (x, y, size) = FULL_BUTTON;
        let area = Rect { x: x - size / 2.0, y: y - size / 2.0, w: size, h: size };
        if hot {
            canvas.fill(area, size / 2.0, 0x24FF_FFFF, opacity);
        }
        canvas.text(&[0xE740], (ICONS, 13.0), area, Align::Centre, SOFT, opacity);
    }
    let line = |y| Rect { x: 89.0, y, w: if full.is_some() { 212.0 } else { 243.0 }, h: 24.0 };
    canvas.text(&song.title, (SEMIBOLD, 15.0), line(26.5), Align::Left, WHITE, opacity);
    canvas.text(&song.artist, (REGULAR, 13.0), line(47.0), Align::Left, SOFT, opacity);
}

/// The lyrics' letters, in each style.
pub fn lyrics_font(style: Style) -> Font {
    (SEMIBOLD, if style == Style::Stage { 16.0 } else { 13.5 })
}

fn lyrics_on(canvas: &mut Canvas, lines: &[Line], stage: &Stage, time: i64, opacity: f64) {
    let (x, top, w) = LYRICS;
    let height = stage.style.height();
    let all = stage.style == Style::Stage;
    // The lines around the one being sung fade away at the top and bottom.
    let [full, fading] = if all { [0.2, 0.72] } else { [0.01, 0.99] };
    let edges = [0.0, full, fading, 1.0].map(|part| (top + height * part) as f32);
    for row in &stage.rows {
        let Some((i, line)) = row.line.and_then(|i| Some((i, lines.get(i)?))) else { continue };
        let focus = row.focus.value.clamp(0.0, 1.0);
        let next = lines.get(i + 1).map(|l| l.at);
        let lit = (all && stage.current() == Some(i)).then(|| sung(line, next, time));
        let area = Rect { x, y: top + row.y.value, w, h: row.height };
        let shows = opacity * stage.shown.value.clamp(0.0, 1.0) * (0.3 + 0.7 * focus);
        let zoom = 0.94 + 0.06 * focus;
        let light = Light { edges: Some(edges), sung: lit };
        canvas.lit_text(&line.text, lyrics_font(stage.style), area, Align::Wrapped, fade(WHITE, shows), zoom, light);
    }
}

fn card_controls(canvas: &mut Canvas, music: &NowPlaying, level: &Level, hot: Option<Control>, now: i64, opacity: f64) {
    let song = &music.song;
    let track = Rect { x: LINE.0, y: LINE_Y - 2.5, w: LINE.1 - LINE.0, h: 5.0 };
    let times = Rect { x: 19.0, y: LINE_Y - 10.0, w: 362.0, h: 20.0 };
    // The volume takes the place of the progress line for a moment.
    let row = level.row.value.clamp(0.0, 1.0);
    if row > 0.003 {
        let opacity = opacity * row;
        canvas.text(&[level.icon], (ICONS, 13.0), times, Align::Left, 0xCCFF_FFFF, opacity);
        if let Some(name) = &level.device {
            canvas.text(name, (SEMIBOLD, 11.0), Rect { x: 42.0, w: 220.0, ..times }, Align::Left, WHITE, opacity);
        } else {
            filled_line(canvas, track, level, 0x2EFF_FFFF, opacity);
        }
        canvas.text(&level.text, (SEMIBOLD, 11.0), times, Align::Right, SOFT, opacity);
    }
    let all = opacity;
    let opacity = opacity * (1.0 - row);
    // Live streams have no length.
    let duration = song.timeline.duration;
    let at = music.seeking.map_or(song.timeline.at(now), |place| (place * duration as f64) as i64);
    let done = if duration > 0 { (at as f64 / duration as f64).clamp(0.0, 1.0) } else { 0.0 };
    progress(canvas, done, opacity);
    // The volume takes the line, and the pet on it, away.
    let pose = pose(song.timeline.playing, &music.bars);
    music.drawn.set(music.pet.filter(|_| row <= 0.003).map(|_| (done, pose)));
    if let Some(pet) = music.pet {
        let (across, cells) = tiny(pet, pose);
        canvas.blocks((pet_on_line(across, done), LINE_Y - 2.0), &cells, across, PET_CELL, opacity);
    }
    if duration > 0 {
        for (text, align) in
            [(TimeText::new(at, false), Align::Left), (TimeText::new(duration - at, true), Align::Right)]
        {
            canvas.text(text.as_slice(), (SEMIBOLD, 11.0), times, align, SOFT, opacity);
        }
    }

    let opacity = all;
    for (control, x, size) in BUTTONS {
        let area = Rect { x: x - size / 2.0, y: BUTTONS_Y - size / 2.0, w: size, h: size };
        let (icon, icon_size, on) = match control {
            Control::Shuffle => (0xE8B1, 14.0, song.shuffle),
            Control::Repeat if song.repeat == Some(Repeat::Track) => (0xE8ED, 14.0, Some(true)),
            Control::Repeat => (0xE8EE, 14.0, song.repeat.map(|r| r != Repeat::None)),
            Control::Previous => (0xE892, 17.0, Some(true)),
            Control::Next => (0xE893, 17.0, Some(true)),
            Control::PlayPause if song.timeline.playing => (0xE769, 24.0, Some(true)),
            Control::PlayPause => (0xE768, 24.0, Some(true)),
            _ => continue,
        };
        if hot == Some(control) && on.is_some() {
            canvas.fill(area, size / 2.0, 0x24FF_FFFF, opacity);
        }
        let colour = match on {
            Some(true) => WHITE,
            Some(false) => 0x99FF_FFFF,
            None => 0x4CFF_FFFF, // the player can't
        };
        canvas.text(&[icon], (ICONS, icon_size), area, Align::Centre, colour, opacity);
        if matches!(control, Control::Shuffle | Control::Repeat) && on == Some(true) {
            canvas.fill(Rect { x: x - 1.5, y: BUTTONS_Y + 12.0, w: 3.0, h: 3.0 }, 1.5, WHITE, opacity);
        }
    }
}

fn cover(canvas: &mut Canvas, music: &NowPlaying, which: usize, area: Rect, radius: f64, opacity: f64) {
    if let Some(covers) = &music.covers {
        return canvas.picture(&covers[which], area, opacity);
    }
    canvas.fill(area, radius, 0xFF2A_2A2D, opacity);
    canvas.text(&[0xE8D6], (ICONS, if which == 1 { 20.0 } else { 11.0 }), area, Align::Centre, SOFT, opacity);
}

/// Seven bars, growing both ways from the middle. A still bar is a dot.
fn bars(canvas: &mut Canvas, music: &NowPlaying, place: Bars, opacity: f64) {
    let ((right, middle), (width, gap), grows, count) = place;
    let colour = if canvas.on_light { blend(music.colour(), BLACK, 0.45) } else { music.colour() };
    for (i, level) in music.bars[..count].iter().enumerate() {
        let x = right - gap / 2.0 - width - (count - 1 - i) as f64 * (width + gap);
        let h = width + level * grows;
        canvas.fill(Rect { x, y: middle - h / 2.0, w: width, h }, width / 2.0, colour, opacity);
    }
}

/// Text over the moving picture: cream, with a shadow.
fn over_view(canvas: &mut Canvas, text: &[u16], area: Rect, align: Align, opacity: f64) {
    canvas.text(text, (SEMIBOLD, 14.0), Rect { y: area.y + 1.0, ..area }, align, 0x9000_0000, opacity);
    canvas.text(text, (SEMIBOLD, 14.0), area, align, 0xFFFF_F6E2, opacity);
}

/// The open clock with the artist heard most today, over that artist's cover.
fn artist_card(canvas: &mut Canvas, clock: &Clock, weather: Option<&Outside>, (cover, name, heard): (&Picture, &[u16], &[u16]), opacity: f64) {
    canvas.text(&clock.time, (LIGHT, 38.0), Rect { x: 20.0, y: 10.0, w: 190.0, h: 50.0 }, Align::Left, WHITE, opacity);
    canvas.text(&clock.long, (REGULAR, 13.0), Rect { x: 23.0, y: 60.0, w: 180.0, h: 20.0 }, Align::Left, SOFT, opacity);
    if let Some(weather) = weather {
        // Beside the shelf's and the timer's buttons.
        let above = Rect { x: 200.0, y: 14.0, w: 138.0, h: 44.0 };
        canvas.text(&weather.temperature, (LIGHT, 28.0), above, Align::Right, WHITE, opacity);
        // Clear of "-12°".
        canvas.text(&[weather.icon], (ICONS, 19.0), Rect { w: above.w - 68.0, ..above }, Align::Right, SOFT, opacity);
        canvas.text(&weather.words, (REGULAR, 12.0), Rect { y: 60.0, h: 20.0, ..above }, Align::Right, SOFT, opacity);
    }
    canvas.picture(cover, Rect { x: 22.0, y: 92.0, w: ARTIST.0, h: ARTIST.0 }, opacity);
    canvas.text(name, (SEMIBOLD, 14.0), Rect { x: 75.0, y: 93.0, w: 303.0, h: 21.0 }, Align::Left, WHITE, opacity);
    canvas.text(heard, (REGULAR, 12.0), Rect { x: 75.0, y: 114.0, w: 303.0, h: 18.0 }, Align::Left, SOFT, opacity);
}

/// With a timer counting, that takes the date's place in the pill. `scenic` if the pill is on the view.
fn clock_content(
    canvas: &mut Canvas,
    surface: Surface,
    clock: &Clock,
    counts: bool,
    weather: Option<&Outside>,
    scenic: bool,
    opacity: f64,
) {
    let (w, h) = surface.size();
    match surface {
        Surface::TinyClock => {
            let all = Rect { x: 0.0, y: 0.0, w, h };
            canvas.text(&clock.time, (SEMIBOLD, 12.0), all, Align::Centre, WHITE, opacity);
        }
        Surface::SmallClock => {
            let time = Rect { x: 5.0, y: 0.0, w: 66.0, h };
            canvas.text(&clock.time, (SEMIBOLD, 12.0), time, Align::Left, WHITE, opacity);
            match weather {
                Some(weather) => {
                    if weather.temperature.len() <= 3 {
                        canvas.text(&weather.temperature, (SEMIBOLD, 12.0), Rect { x: 89.0, y: 0.0, w: w - 94.0, h }, Align::Right, WHITE, opacity);
                        canvas.text(&[weather.icon], (ICONS, 12.0), Rect { x: 74.0, y: 0.0, w: 14.0, h }, Align::Centre, SOFT, opacity);
                    } else {
                        canvas.text(&weather.temperature, (SEMIBOLD, 12.0), Rect { x: 76.0, y: 0.0, w: w - 81.0, h }, Align::Right, WHITE, opacity);
                    }
                }
                None => canvas.text(&clock.short, (SEMIBOLD, 11.0), Rect { x: 70.0, y: 0.0, w: w - 75.0, h }, Align::Right, SOFT, opacity),
            }
        }
        Surface::Clock => {
            let inside = Rect { x: 13.0, y: 0.0, w: w - 26.0, h };
            if let Some(weather) = weather.filter(|_| scenic) {
                over_view(canvas, &clock.time, inside, Align::Left, opacity);
                return over_view(canvas, &weather.temperature, inside, Align::Right, opacity);
            }
            canvas.text(&clock.time, (SEMIBOLD, 14.0), inside, Align::Left, WHITE, opacity);
            match weather {
                _ if counts => {}
                Some(weather) => {
                    canvas.text(&weather.temperature, (SEMIBOLD, 13.0), inside, Align::Right, WHITE, opacity);
                    // Clear of "-12°".
                    let icon = Rect { w: inside.w - 36.0, ..inside };
                    canvas.text(&[weather.icon], (ICONS, 14.0), icon, Align::Right, SOFT, opacity);
                }
                None => canvas.text(&clock.short, (SEMIBOLD, 13.0), inside, Align::Right, SOFT, opacity),
            }
        }
        Surface::Circle => {
            // It doesn't turn, so it costs nothing. It's wider around the temperature.
            let size = if weather.is_some() { 30.0 } else { 20.0 };
            let place = (w - size) / 2.0;
            let accent = if canvas.on_light { blend(ACCENT, BLACK, 0.45) } else { ACCENT };
            canvas.ring((place, place), size, 2.0, 1.0, accent, opacity);
            match weather {
                Some(weather) => {
                    let all = Rect { x: 1.0, y: 0.0, w, h };
                    canvas.text(&weather.temperature, (SEMIBOLD, 11.0), all, Align::Centre, WHITE, opacity);
                }
                None => canvas.fill(Rect { x: 16.0, y: 16.0, w: 6.0, h: 6.0 }, 3.0, accent, opacity),
            }
        }
        Surface::ClockCard => {
            let time = Rect { x: 20.0, y: 34.0, w: w - 40.0, h: 54.0 };
            canvas.text(&clock.time, (LIGHT, 40.0), time, Align::Left, WHITE, opacity);
            let date = Rect { x: 25.0, y: 88.0, w: w - 50.0, h: 20.0 };
            canvas.text(&clock.long, (REGULAR, 13.0), date, Align::Left, SOFT, opacity);
            if let Some(weather) = weather {
                // Beside the timer's button.
                let time = Rect { y: 36.0, w: 318.0, ..time };
                canvas.text(&weather.temperature, (LIGHT, 30.0), time, Align::Right, WHITE, opacity);
                // Clear of "-12°".
                canvas.text(&[weather.icon], (ICONS, 22.0), Rect { w: time.w - 74.0, ..time }, Align::Right, SOFT, opacity);
                // Clear of the longest date, too.
                let words = Rect { x: 205.0, w: w - 227.0, ..date };
                canvas.text(&weather.words, (REGULAR, 13.0), words, Align::Right, SOFT, opacity);
            }
        }
        _ => {} // no song yet
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::shelf::{Card, Tile, two_lines};
    use crate::watch::media::Cover;
    use islet_core::alerts::{Battery, Kind};
    use islet_core::clock::Now;
    use islet_core::playback::Timeline;
    use islet_core::shelf::{Part, Shows};

    fn song(title: &str) -> NowPlaying {
        // Red to blue, with rounded corners, as a real cover arrives.
        let cover = [(48, 4.0), (112, 4.0), (32, 2.0)].map(|(size, rounder): (usize, f64)| {
            let mut pixels: Vec<u32> =
                (0..size * size).map(|i| 0xFF00_0000 | (255 - (i % size * 2) as u32) << 16 | (i % size * 2) as u32).collect();
            islet_core::cover::round_corners(&mut pixels, size, size as f64 / rounder);
            (size, pixels)
        });
        let mut music = NowPlaying::new(Song {
            process: String::new(),
            album: String::new(),
            source: islet_core::players::Source::Spotify,
            player: "Spotify".into(),
            site: None,
            is_song: false,
            from_browser: false,
            title: title.encode_utf16().collect(),
            artist: "米津玄師, Beyoncé".encode_utf16().collect(),
            cover: Some(Cover::test(cover, 0xFFFF_8A65).into()),
            timeline: Timeline { playing: true, position: 65 * SECOND, duration: 200 * SECOND, updated: 0, rate: 1.0 },
            shuffle: Some(true),
            repeat: Some(Repeat::None),
        });
        music.bars = [0.9, 1.0, 0.7, 0.5, 0.6, 0.3, 0.0];
        music
    }

    fn half() -> Level {
        let mut level = Level::new();
        level.volume(0.5, false);
        level.finish();
        level
    }

    /// Saves every shape in target/pictures, to look at.
    #[test]
    fn every_shape_is_solid_with_clear_corners_and_shows_something() {
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let mut clock = Clock::default();
        clock.update(Now { month: 10, day: 29, weekday: 3, hour: 22, minute: 42, hours24: false });

        let level = half();
        // The shelf has a test of its own.
        for surface in Surface::ALL.into_iter().filter(|s| !matches!(s, Surface::Hidden | Surface::Shelf)) {
            let (w, h) = surface.size();
            let mut canvas = Canvas::new(w, h, 2.0).unwrap();
            let music = song("A song with a very long name that will not fit on one line");
            let motion = Motion::new(surface, 1.0);
            let notice = Shown::new(Notice::low_battery(&Battery { name: "Buds".into(), percent: 9, kind: Kind::Headphones }));
            draw(&mut canvas, Scene { notice: Some(&notice), ..scene(&motion, &clock, &music, &level) }, None);
            canvas.save(&folder.join(format!("{surface:?}.png"))).unwrap();

            let (w, h) = (canvas.width, canvas.height);
            let clear = if room_below(surface) > 0.0 { 0x0100_0000 } else { 0 };
            assert_eq!(canvas.pixel(0, 0), clear, "{surface:?}");
            assert_eq!(canvas.pixel(w - 1, h - 1), clear, "{surface:?}");
            assert_eq!(canvas.pixel(w / 2, 2) >> 24, 255, "{surface:?}");
            let bright = (0..h).flat_map(|y| (0..w).map(move |x| (x, y)));
            let bright = bright.filter(|&(x, y)| canvas.pixel(x, y) & 0x80_8080 != 0).count();
            assert!(bright > 50, "{surface:?} shows nothing");
        }
    }

    /// Saves the smallest music looks playing and paused, to look at.
    #[test]
    fn the_smallest_music_looks_show_a_pause_and_the_line_can_be_pointed_at_from_below() {
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let clock = Clock::default();
        for surface in [Surface::DiscMusic, Surface::TinyMusic, Surface::LineMusic] {
            for (name, playing) in [("Playing", true), ("Paused", false)] {
                let mut music = song("A song");
                music.song.timeline.playing = playing;
                if !playing {
                    music.bars = [0.0; BARS];
                }
                let motion = Motion::new(surface, 1.0);
                let (w, h) = surface.size();
                let mut canvas = Canvas::new(w, h + room_below(surface), 2.0).unwrap();
                draw(&mut canvas, scene(&motion, &clock, &music, &Level::new()), None);
                canvas.save(&folder.join(format!("{surface:?}{name}.png"))).unwrap();
                if surface == Surface::LineMusic {
                    assert_eq!(canvas.pixel(40, 10) >> 16 & 0xFF > 0xC0, playing);
                    assert_eq!(canvas.pixel(120, 50), 0x0100_0000);
                }
            }
        }
    }

    /// Saves the music pill with short, long and foreign names, to look at.
    #[test]
    fn the_music_pill_names_the_song_clear_of_the_bars_and_makes_way_for_a_timer() {
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let (w, h) = Surface::Music.size();
        let (motion, clock, level) = (Motion::new(Surface::Music, 1.0), Clock::default(), Level::new());
        let docked = Look { docked: 1.0, ..OPEN };
        let looks = [OPEN, Look { theme: Theme::AlbumTint, ..OPEN }, Look { theme: Theme::Glass, ..OPEN }, docked, Look { on_light: true, smooth: true, ..docked }];
        let titles = ["Kingston", "I Should've Known Better Than to Write a Title This Long", "क्षितिज 米津玄師", ""];
        let draw = |title: &str, look, timer| {
            let (mut canvas, music) = (Canvas::new(w, h, 2.0).unwrap(), song(title));
            let timer = TimerView { timer, minutes: 15, alert: Alert::Fade, focus: None, on_break: false };
            draw(&mut canvas, Scene { look, timer, ..scene(&motion, &clock, &music, &level) }, None);
            canvas
        };
        let same = |a: &Canvas, b: &Canvas, from: i32, to: i32| (0..a.height).all(|y| (from..to).all(|x| a.pixel(x, y) == b.pixel(x, y)));
        for (i, look) in looks.into_iter().enumerate() {
            let none = draw("", look, Timer::Idle);
            for (j, title) in titles.iter().enumerate() {
                let canvas = draw(title, look, Timer::Idle);
                canvas.save(&folder.join(format!("PillTitle{i}{j}.png"))).unwrap();
                assert_eq!(same(&canvas, &none, 80, 368), title.is_empty(), "{title}");
                // The cover and the bars are as they were.
                assert!(same(&canvas, &none, 0, 76) && same(&canvas, &none, 372, canvas.width), "{title}");
            }
        }
        let counting = Timer::start(300 * SECOND, 0);
        let [with, without] = ["Kingston", ""].map(|title| draw(title, OPEN, counting));
        assert!(same(&with, &without, 0, with.width));
    }

    #[test]
    fn the_rain_notice_and_another_songs_name_have_pictures() {
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let (clock, level) = (Clock::default(), Level::new());
        let save = |name: &str, surface: Surface, music: &NowPlaying, notice: Option<&Shown>| {
            let (w, h) = surface.size();
            let mut canvas = Canvas::new(w, h, 2.0).unwrap();
            let motion = Motion::new(surface, 1.0);
            draw(&mut canvas, Scene { notice, ..scene(&motion, &clock, music, &level) }, None);
            canvas.save(&folder.join(format!("{name}.png"))).unwrap();
        };
        let music = song("Kingston");
        save("PeekFrom", Surface::TinyMusic, &music, None);
        save("PeekName", Surface::Music, &music, None);
        let notice = Shown::new(Notice::rain("Rain in about 20 minutes", "Kathmandu"));
        save("RainNotice", Surface::Notice, &music, Some(&notice));
    }

    #[test]
    fn small_clock_pictures_cover_weather_timer_light_and_both_clock_formats() {
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let weather = Outside { icon: 0xE9C4, temperature: "-12°".encode_utf16().collect(), words: "Snow · Kathmandu".encode_utf16().collect() };
        let mild = Outside { icon: 0xE9D9, temperature: "8°".encode_utf16().collect(), words: "Clear · Kathmandu".encode_utf16().collect() };
        for (format, hour, hours24) in [("12h", 12, false), ("24h", 0, true)] {
            let mut clock = Clock::default();
            clock.update(Now { month: 10, day: 29, weekday: 3, hour, minute: 42, hours24 });
            for (name, outside, timer, light) in [
                ("WeatherDark", Some(&weather), Timer::Idle, false),
                ("WeatherLight", Some(&weather), Timer::Idle, true),
                ("NoWeather", None, Timer::Idle, false),
                ("Timer", Some(&weather), Timer::Running { ends: 200 * SECOND, total: 300 * SECOND }, false),
            ] {
                let mut motion = Motion::new(Surface::SmallClock, 1.0);
                motion.finish();
                let (w, h) = Surface::SmallClock.size();
                let mut canvas = Canvas::new(w, h, 2.0).unwrap();
                let look = Look { on_light: light, docked: 1.0, theme: Theme::Midnight, lit: false, smooth: false };
                let view = TimerView { timer, minutes: 15, alert: Alert::Bloom, focus: None, on_break: false };
                draw(&mut canvas, Scene { weather: outside, timer: view, look, in_clock: true, ..scene(&motion, &clock, &song("Song"), &Level::new()) }, None);
                canvas.save(&folder.join(format!("SmallClock{name}{format}.png"))).unwrap();
            }
            let motion = Motion::new(Surface::SmallClock, 1.0);
            let (w, h) = Surface::SmallClock.size();
            let mut canvas = Canvas::new(w, h, 2.0).unwrap();
            draw(&mut canvas, Scene { weather: Some(&mild), in_clock: true, ..scene(&motion, &clock, &song("Song"), &Level::new()) }, None);
            canvas.save(&folder.join(format!("SmallClockWeatherIcon{format}.png"))).unwrap();
        }
    }

    /// Saves the timer everywhere it shows, to look at.
    #[test]
    fn the_timer_shows_on_every_look_and_its_buttons_on_the_cards() {
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let mut clock = Clock::default();
        clock.update(Now { month: 10, day: 29, weekday: 3, hour: 22, minute: 42, hours24: false });
        let (music, level) = (song("Song"), Level::new());
        let running = Timer::Running { ends: 200 * SECOND, total: 300 * SECOND };
        let looks = [
            ("", running),
            ("Paused", Timer::Paused { left: 4000 * SECOND, total: 5000 * SECOND }),
            ("Ringing", Timer::Ringing { since: -SECOND * 6 / 10 }),
            ("Choosing", Timer::Idle),
        ];
        for (name, timer) in looks {
            for surface in [Surface::Timer, Surface::Music, Surface::MusicControls, Surface::SmallMusic, Surface::Clock, Surface::Circle, Surface::ClockCard, Surface::MusicCard] {
                if timer == Timer::Idle && !surface.is_card() {
                    continue;
                }
                let mut motion = Motion::new(surface, 1.0);
                motion.make_room(0.0, TIMER_ROOM, false);
                motion.finish();
                let (w, h) = motion.size_of(surface);
                let mut canvas = Canvas::new(w, h, 2.0).unwrap();
                let view = TimerView { timer, minutes: 15, alert: Alert::Bloom, focus: None, on_break: false };
                draw(&mut canvas, Scene { timer: view, ..scene(&motion, &clock, &music, &level) }, None);
                canvas.save(&folder.join(format!("Timer{name}{surface:?}.png"))).unwrap();
                let all = (0..canvas.height).flat_map(|y| (0..canvas.width).map(move |x| (x, y)));
                let red = all.filter(|&(x, y)| canvas.pixel(x, y) == RED).count();
                let counts = matches!(timer, Timer::Running { .. } | Timer::Paused { .. });
                assert_eq!(red > 3, counts, "{name} {surface:?}: {red}");
                // The strip along the bottom is lit in the third flicker. The circle has a tick there.
                if surface == Surface::Circle {
                    continue;
                }
                let edge = canvas.pixel(canvas.width / 2, canvas.height - 4) & 0xFF;
                assert_eq!(edge > 0xF0, name == "Ringing", "{name} {surface:?}: {edge}");
            }
        }
    }

    /// Saves a focus session's button, its parts on the card, and a break in the pill and circle.
    #[test]
    fn a_focus_session_names_its_part_and_a_break_is_green() {
        use islet_core::focus::on_break;
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let mut clock = Clock::default();
        clock.update(Now { month: 10, day: 29, weekday: 3, hour: 22, minute: 42, hours24: false });
        let (music, level) = (song("Song"), Level::new());
        let running = Timer::Running { ends: 270 * SECOND, total: 300 * SECOND };
        let work = Focus { round: 2, rest: false };
        let rest = Focus { round: 2, rest: true };
        let shapes = [Surface::ClockCard, Surface::MusicCard, Surface::Timer, Surface::Circle, Surface::Clock, Surface::SmallMusic];
        for (name, timer, focus) in [("Button", Timer::Idle, None), ("Work", running, Some(work)), ("Break", running, Some(rest))] {
            for surface in shapes {
                if timer == Timer::Idle && !surface.is_card() {
                    continue;
                }
                let mut motion = Motion::new(surface, 1.0);
                motion.make_room(0.0, TIMER_ROOM, false);
                motion.finish();
                let (w, h) = motion.size_of(surface);
                let mut canvas = Canvas::new(w, h, 2.0).unwrap();
                let view = TimerView { timer, minutes: 15, alert: Alert::Fade, focus, on_break: on_break(timer, focus) };
                draw(&mut canvas, Scene { timer: view, ..scene(&motion, &clock, &music, &level) }, None);
                canvas.save(&folder.join(format!("Focus{name}{surface:?}.png"))).unwrap();
                let all = (0..canvas.height).flat_map(|y| (0..canvas.width).map(move |x| (x, y)));
                let green = all.filter(|&(x, y)| canvas.pixel(x, y) == 0xFF9B_E8AE).count();
                assert_eq!(green > 3, name == "Break", "{name} {surface:?}: {green}");
            }
        }
    }

    /// Saves the shelf, to look at.
    #[test]
    fn the_shelf_shows_files_and_texts() {
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let utf16 = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        let picture = || Picture::new(92, (0..92 * 92).map(|i| 0xFF20_4060 + i).collect());
        let files: Vec<_> = ["Report with a long name.docx", "क्षितिज.png", "c.zip", "d", "e", "f", "g", "h"]
            .iter()
            .enumerate()
            .map(|(i, name)| Tile { name: utf16(name), picture: if i % 2 == 1 { picture() } else { None } })
            .collect();
        let clips: Vec<_> = ["A text that goes on for longer than two lines on such a small card would allow it to", "short", "c"]
            .map(|text| Card { text: two_lines(&mut Canvas::new(9.0, 9.0, 1.0).unwrap(), text), age: utf16("5m ago") })
            .into();
        let (clock, music, level) = (Clock::default(), song("Song"), Level::new());
        let shows = Shows { files: 8, clips: 3, keeps: true, ..Default::default() };
        let texts = Shows { on_clips: true, ..shows };
        let view = ShelfView { shows, files: &files, clips: &clips, dragged: false, copied: Some(1) };
        for (name, surface, shelf, hot) in [
            ("Files", Surface::Shelf, view, Part::File(1)),
            ("Scrolled", Surface::Shelf, ShelfView { shows: Shows { scroll: 100.0, ..shows }, ..view }, Part::DragAll),
            ("Dragged", Surface::Shelf, ShelfView { dragged: true, ..view }, Part::Clear),
            ("Texts", Surface::Shelf, ShelfView { shows: texts, ..view }, Part::Clip(0)),
            ("Off", Surface::Shelf, ShelfView { shows: Shows { keeps: false, clips: 0, ..texts }, clips: &[], ..view }, Part::TurnOn),
            ("Empty", Surface::Shelf, ShelfView { shows: Shows { files: 0, clips: 0, ..shows }, files: &[], clips: &[], ..view }, Part::Clips),
            ("OnMusic", Surface::MusicCard, view, Part::Open),
            ("OnClock", Surface::ClockCard, view, Part::Open),
        ] {
            let (w, h) = surface.size();
            let mut canvas = Canvas::new(w, h, 2.0).unwrap();
            let motion = Motion::new(surface, 1.0);
            let hot = Some(Control::Shelf(hot));
            draw(&mut canvas, Scene { shelf: Some(shelf), hot, ..scene(&motion, &clock, &music, &level) }, None);
            canvas.save(&folder.join(format!("Shelf{name}.png"))).unwrap();
            let lit = |x: i32, y: i32| canvas.pixel(x, y) & 0xFF_FFFF != 0;
            assert!((20..canvas.height - 20).any(|y| (20..canvas.width - 20).any(|x| lit(x, y))), "{name} is empty");
            assert!((40..canvas.height - 40).all(|y| !lit(canvas.width - 5, y)), "{name} reaches the edge");
        }
    }

    /// Saves a message and a device, to look at.
    #[test]
    fn a_long_message_and_a_device_fit() {
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let (clock, music, mut level) = (Clock::default(), song("Song"), Level::new());
        let utf16 = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        let message = "An invented message 🎉 क्षितिज that is much longer than the room there is for it on the island";
        let shown = Shown::new(Notice { title: utf16("Someone"), message: utf16(message), icon: 0xE8BD, colour: 0xFF25_D366, face: None, picture: None, opens: Opens::Nothing, file: None });
        level.device("Wireless headphones", Change::Connected, Some((0xE7F6, 100)));
        level.finish();
        level.row.snap(1.0);
        for surface in [Surface::Notice, Surface::Level, Surface::SmallLevel, Surface::LevelRing, Surface::MusicCard] {
            let (w, h) = surface.size();
            let mut canvas = Canvas::new(w, h, 2.0).unwrap();
            let motion = Motion::new(surface, 1.0);
            draw(&mut canvas, Scene { notice: Some(&shown), ..scene(&motion, &clock, &music, &level) }, None);
            canvas.save(&folder.join(format!("Alert{surface:?}.png"))).unwrap();
            // Nothing touches the right end.
            assert!((10..canvas.height - 10).all(|y| canvas.pixel(canvas.width - 5, y) & 0xFF_FFFF == 0 || surface == Surface::LevelRing));
        }

        // Notices, each as wide as its words.
        let chat = |title: &str, message: &str, face: bool, scale: f64| {
            let side = (BADGE.0 * scale).round() as usize;
            let far = |i: usize| ((i % side) as f64 + 0.5 - side as f64 / 2.0).hypot((i / side) as f64 + 0.5 - side as f64 / 2.0);
            // Two colours, cut round.
            let head = (0..side * side).map(|i| match far(i) {
                d if d > side as f64 / 2.0 => 0,
                _ if i / side < side / 2 => 0xFFE8_A87C,
                _ => 0xFF3D_6A8A,
            });
            Notice {
                title: utf16(title),
                message: utf16(message),
                face: face.then(|| (side, head.collect())),
                picture: None,
                icon: 0xE8BD,
                colour: 0xFF25_D366,
                opens: Opens::Nothing,
                file: None,
            }
        };
        for scale in [1.0, 2.0] {
            let long = "An invented title that is far too long to ever fit on the island, however wide";
            let cases = [
                ("Face", chat("Maya Shrestha", "Are we still on for eight tonight?", true, scale), false),
                ("NoFace", chat("Maya Shrestha", "Are we still on for eight tonight?", false, scale), false),
                ("Long", chat(long, message, true, scale), false),
                ("Short", chat("Ma", "ok", true, scale), false),
                ("Hot", chat("Ma", "ok", true, scale), true),
                ("Scripts", chat("क्षितिज श्रेष्ठ 🎉", "مرحبا، هل نلتقي الليلة؟ gjpqy ÅÉ", true, scale), false),
                ("Battery", Notice::low_battery(&Battery { name: "Buds".into(), percent: 9, kind: Kind::Headphones }), false),
                ("Rain", Notice::rain("Rain in about 20 minutes", "Kathmandu"), false),
                ("Update", Notice::update(islet_core::release::Version(0, 4, 3)), false),
                ("Screenshot", Notice::screenshot("a.png".into(), (1, vec![0xFF88_8888]), true), false),
                ("Keys", Notice::keys_taken("Win + V"), false),
                ("Day", Notice { icon: 0xE8D6, colour: 0xFF1D_B954, ..chat("2 h 14 min of music today", "Mostly Faye Webster · top song: Kingston", false, scale) }, false),
                ("Year", Notice { icon: 0xE8D6, colour: 0xFF1D_B954, ..chat("Your 2026 in music is here", "48,214 minutes, mostly Faye Webster", false, scale) }, false),
            ];
            for (name, notice, hot) in cases {
                let shown = Shown::new(notice);
                let mut canvas = Canvas::new(NOTICE_WIDTHS.1, 54.0, scale).unwrap();
                let w = notice_width(&mut canvas, &shown);
                assert!((NOTICE_WIDTHS.0..=NOTICE_WIDTHS.1).contains(&w), "{name} is {w} wide");
                let mut motion = Motion::new(Surface::Notice, 1.0);
                motion.widen(w, false);
                let mut canvas = Canvas::new(w, 54.0, scale).unwrap();
                let hot = hot.then_some(Control::Dismiss);
                draw(&mut canvas, Scene { notice: Some(&shown), hot, ..scene(&motion, &clock, &music, &level) }, None);
                canvas.save(&folder.join(format!("Notice{name}{scale}.png"))).unwrap();
                // Between the words and the button there's nothing.
                let (from_right, across) = CLOSE_BUTTON;
                let gap = ((w - NOTICE_END) * scale).ceil() as i32..((w - from_right - across / 2.0) * scale) as i32;
                assert!(!gap.is_empty(), "no room before the button");
                for (x, y) in gap.flat_map(|x| (8..canvas.height - 8).map(move |y| (x, y))) {
                    assert_eq!(canvas.pixel(x, y) & 0xFF_FFFF, 0, "{name} runs under the button at {x},{y}");
                }
                match name {
                    "Short" => assert_eq!(w, NOTICE_WIDTHS.0),
                    "Long" => assert_eq!(w, NOTICE_WIDTHS.1),
                    _ => println!("{name}: {w}"),
                }
            }
        }
    }

    fn lyric(at: i64, text: &str) -> Line {
        Line { at: at * SECOND, text: text.encode_utf16().collect(), words: vec![] }
    }

    /// Saves the lyrics in both styles, to look at.
    #[test]
    fn lyrics_have_their_own_room_and_light_as_they_are_sung() {
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        // At 65 seconds the second is half sung.
        let lines = [
            lyric(55, "An invented line before it"),
            lyric(63, "HHHHHHHHHHHHHHHHHHHH"),
            lyric(67, "पहाडको बाटो उज्यालो छ 🏔️ and it is long enough for two lines"),
            lyric(70, "作った歌詞の行です 🎵"),
            lyric(73, "سطر مخترع للاختبار"),
        ];
        let (clock, music, level) = (Clock::default(), song("Song"), Level::new());
        for style in [Style::Line, Style::Stage] {
            let mut canvas = Canvas::new(400.0, 172.0 + style.room(), 2.0).unwrap();
            let mut stage = Stage::new(style);
            stage.follow(&lines, 65 * SECOND, |l| canvas.text_height(&l.text, lyrics_font(style), LYRICS.2));
            stage.shown.snap(1.0);
            let mut motion = Motion::new(Surface::MusicCard, 1.0);
            motion.make_room(style.room(), 0.0, false);
            draw(&mut canvas, Scene { lyrics: Some((&lines, &stage)), ..scene(&motion, &clock, &music, &level) }, None);
            canvas.save(&folder.join(format!("Lyrics{style:?}.png"))).unwrap();

            // The line is where the room for it is, and the progress line below.
            let brightest = |x: std::ops::Range<i32>, y: std::ops::Range<i32>| {
                y.flat_map(|y| x.clone().map(move |x| (x, y))).map(|(x, y)| canvas.pixel(x, y) & 0xFF).max().unwrap()
            };
            let top = ((LYRICS.1 + stage.rows[1].y.value) * 2.0) as i32;
            let (sung, ahead) = (brightest(44..80, top..top + 40), brightest(380..440, top..top + 40));
            assert!(sung > 0xF0, "{style:?} {sung}");
            assert!(style == Style::Line || (0x60..0xB0).contains(&ahead), "{ahead}");
            let line = ((LINE_Y + style.room()) * 2.0) as i32;
            assert!(canvas.pixel(LINE.0 as i32 * 2 + 20, line) & 0xFF > 0xD0);
        }
    }

    /// Saves titles in other languages, to look at.
    #[test]
    fn emoji_have_colours_and_every_language_shows() {
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let titles = [
            ("Nepali", "क्षितिज र श्रीको कर्तव्य ज्ञान", false),
            ("Japanese", "打上花火 ひらがなカタカナ", false),
            ("Emoji", "🔥❤️👨‍👩‍👧🇳🇵👍🏽 mix", true),
            ("Others", "한국어 中文 العربية ไทย Ελλ", false),
        ];
        for (name, title, colourful) in titles {
            let mut canvas = Canvas::new(400.0, 172.0, 2.0).unwrap();
            let motion = Motion::new(Surface::MusicCard, 1.0);
            draw(&mut canvas, scene(&motion, &Clock::default(), &song(title), &Level::new()), None);
            canvas.save(&folder.join(format!("Title{name}.png"))).unwrap();
            // The title is right of the cover and above the artist.
            let title = (40..92).flat_map(|y| (164..640).map(move |x| (x, y))).map(|(x, y)| canvas.pixel(x, y));
            let (mut shown, mut coloured) = (0, 0);
            for [b, g, r, _] in title.map(u32::to_le_bytes) {
                shown += u32::from(r.max(g).max(b) > 0x80);
                coloured += u32::from(r.max(g).max(b) - r.min(g).min(b) > 0x40);
            }
            assert!(shown > 200, "{name}: {shown}");
            assert_eq!(coloured > 200, colourful, "{name}: {coloured}");
        }
    }

    fn scene<'a>(motion: &'a Motion, clock: &'a Clock, music: &'a NowPlaying, level: &'a Level) -> Scene<'a> {
        Scene {
            motion,
            clock,
            music: Some(music),
            level,
            notice: None,
            timer: TimerView { timer: Timer::Idle, minutes: 15, alert: Alert::Fade, focus: None, on_break: false },
            hot: Some(Control::PlayPause),
            lyrics: None,
            now: 0,
            at: (0.0, 0.0),
            from_bottom: false,
            look: OPEN,
            stretch: 0.0,
            weather: None,
            in_clock: false,
            today: &[],
            behind: None,
            shelf: None,
            can_fill: true,
        }
    }

    const OPEN: Look = Look { theme: Theme::Midnight, docked: 0.0, on_light: false, lit: false, smooth: false };

    /// Saves every theme, the taskbar's looks and the weather, to look at.
    #[test]
    fn themes_the_taskbar_and_the_weather_show_solid_letters() {
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let mut clock = Clock::default();
        clock.update(Now { month: 9, day: 30, weekday: 3, hour: 22, minute: 42, hours24: true });
        let (music, level) = (song("A song"), Level::new());
        let utf16 = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        let outside = Outside { icon: 0xE753, temperature: utf16("-12°"), words: utf16("Thunderstorm · Llanfairpwllgwyngyll") };
        let weather = islet_core::weather::Weather {
            temperature: -12.0, code: 2, wind: 15.0, cloud: 40.0, is_day: true, sunrise: 21_600, sunset: 64_800,
        };
        let mut looks: Vec<_> = [Theme::Graphite, Theme::AlbumTint, Theme::Translucent, Theme::Glass]
            .map(|theme| (format!("{theme:?}"), Look { theme, ..OPEN }))
            .into();
        looks.push(("Taskbar".into(), Look { docked: 1.0, ..OPEN }));
        looks.push(("LightTaskbar".into(), Look { docked: 1.0, on_light: true, ..OPEN }));
        for (name, look) in looks {
            for surface in [Surface::Clock, Surface::Circle, Surface::Music, Surface::MusicControls, Surface::ClockCard, Surface::MusicCard] {
                let (w, h) = surface.size();
                let (across, motion) = (w as usize * 2, Motion::new(surface, 1.0));
                let mut view = View { cells: vec![0; across * h as usize * 2], across, size: 0.5 };
                islet_core::scene::paint_scene(&mut view.cells, across, &weather, 60_000.0, (90.0, 90.0));
                for scenic in [false, true] {
                    if scenic && surface != Surface::Clock {
                        continue;
                    }
                    let mut canvas = Canvas::new(w, h, 2.0).unwrap();
                    let scene = Scene { look, weather: Some(&outside), in_clock: true, ..scene(&motion, &clock, &music, &level) };
                    draw(&mut canvas, scene, scenic.then_some(&mut view));
                    canvas.save(&folder.join(format!("{name}{surface:?}{}.png", if scenic { "Scene" } else { "" }))).unwrap();
                    assert_eq!((canvas.pixel(0, 0), canvas.pixel(w as i32, 2) >> 24 > 0), (0, true), "{name} {surface:?}");
                    let all = (0..canvas.height).flat_map(|y| (0..canvas.width).map(move |x| (x, y)));
                    let solid = all.filter(|&(x, y)| canvas.pixel(x, y) >> 24 > 0xE0).count();
                    assert!(solid > 60, "{name} {surface:?}: {solid}");
                }
            }
        }
    }

    /// Saves the pills in the album tint of several covers, to look at: one cover a row.
    #[test]
    fn the_album_tint_runs_between_the_covers_two_colours() {
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let mut clock = Clock::default();
        clock.update(Now { month: 9, day: 30, weekday: 3, hour: 22, minute: 42, hours24: true });
        let level = Level::new();
        // Each cover's two colours, the first on most of it. The last row has none.
        let covers = [
            Some((0xFFDC_1E28, 0xFF1E_3CDC)), Some((0xFFEB_7A14, 0xFF0F_9E9A)), Some((0xFF2F_A84F, 0xFF2F_A84F)),
            Some((0xFF11_1111, 0xFFEE_EEEE)), None,
        ];
        let pills = [Surface::Music, Surface::MusicControls, Surface::Clock, Surface::Circle];
        let (wide, high) = pills.iter().map(|p| p.size()).fold((0.0, 0.0_f64), |(w, h), p| (w + p.0 + 12.0, h.max(p.1)));
        let mut sheet = Canvas::new(wide + 12.0, (high + 12.0) * covers.len() as f64 + 12.0, 2.0).unwrap();
        sheet.clear((0.0, 0.0));
        sheet.fill(Rect { x: 0.0, y: 0.0, w: 2000.0, h: 2000.0 }, 0.0, 0xFF6E_7078, 1.0);
        for (row, paint) in covers.into_iter().enumerate() {
            let mut music = song("A song");
            music.song.cover = paint.map(|(most, rest)| {
                let pictures = [48, 112, 32].map(|size: usize| (size, (0..size * size).map(|i| if i % size * 5 < size * 3 { most } else { rest }).collect::<Vec<_>>()));
                let (colour, second) = islet_core::cover::colours(&pictures[1].1, 112);
                Cover { second, ..Cover::test(pictures, colour) }.into()
            });
            let mut music = NowPlaying::new(music.song);
            music.bars = [0.9, 1.0, 0.7, 0.5, 0.6, 0.3, 0.0];
            let mut left = 12.0;
            for surface in pills {
                let (w, h) = surface.size();
                let motion = Motion::new(surface, 1.0);
                let mut canvas = Canvas::new(w, h, 2.0).unwrap();
                let look = Look { theme: Theme::AlbumTint, ..OPEN };
                draw(&mut canvas, Scene { look, ..scene(&motion, &clock, &music, &level) }, None);
                // Over the sheet's grey here, as cells take no notice of what's see-through.
                let all = (0..canvas.height).flat_map(|y| (0..canvas.width).map(move |x| (x, y)));
                let pixels: Vec<u32> = all.map(|(x, y)| canvas.pixel(x, y)).map(|p| blend(0xFF6E_7078, p, f64::from(p >> 24) / 255.0)).collect();
                // Cells start at the units' own corner, so that is moved to the pill's place.
                sheet.place(left * 2.0, (12.0 + row as f64 * (high + 12.0)) * 2.0, 1.0);
                sheet.cells(Rect { x: 0.0, y: 0.0, w, h }, 0.0, &pixels, canvas.width as usize, 0.5, 1.0);
                left += w + 12.0;
            }
        }
        sheet.save(&folder.join("AlbumTintSheet.png")).unwrap();
    }

    /// Saves the open music card on the cover itself, to look at: whole, half open, and with room for lyrics.
    #[test]
    fn the_music_card_is_filled_with_its_cover_and_letters_stay_readable() {
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let (clock, level) = (Clock::default(), Level::new());
        let dusk = |x: f64, y: f64| match () {
            () if y > 0.7 + 0.08 * (x * 6.0).sin() => 0xFF1F_3A78,
            () if (x - 0.65).hypot(y - 0.44) < 0.15 => 0xFFFF_F3D6,
            () => blend(0xFF6B_3FA0, 0xFFE2_734F, y),
        };
        let white = |x: f64, _: f64| if x > 0.7 { 0xFFFF_E9E0 } else { WHITE };
        type Paint<'a> = &'a dyn Fn(f64, f64) -> u32;
        let covers: [(&str, Paint); 2] = [("Dusk", &dusk), ("White", &white)];
        for (name, paint) in covers {
            let cover = [48, 112, 32].map(|size: usize| {
                let at = |i: usize| i as f64 / size as f64;
                (size, (0..size * size).map(|i| paint(at(i % size), at(i / size))).collect::<Vec<_>>())
            });
            let mut music = song("A song");
            let colour = islet_core::cover::colour(&cover[1].1, 112);
            music.song.cover = Some(Cover::test(cover, colour).into());
            let music = NowPlaying::new(music.song);
            for (part, room, steps) in [("", 0.0, 200), ("Lyrics", 120.0, 200), ("Opening", 0.0, 5)] {
                let mut motion = Motion::new(Surface::Music, 1.0);
                motion.change(Surface::MusicCard, true);
                motion.make_room(room, 0.0, false);
                (0..steps).for_each(|_| motion.step(1.0 / 60.0));
                let mut canvas = Canvas::new(440.0, 330.0, 2.0).unwrap();
                let look = Look { theme: Theme::AlbumTint, ..OPEN };
                draw(&mut canvas, Scene { look, ..scene(&motion, &clock, &music, &level) }, None);
                canvas.save(&folder.join(format!("Wash{name}{part}.png"))).unwrap();
                if steps == 200 {
                    // Between the title and the progress line there's only the cover.
                    let light = (400..560).map(|x| canvas.pixel(x, 160) >> 8 & 0xFF).max().unwrap();
                    assert!((8..0x70).contains(&light), "{name}{part}: {light}");
                }
            }
        }
    }

    /// Saves the pills on a wallpaper beside one with Smooth's own numbers (left), to look at. The columns are plain,
    /// with the weather's picture, and both again with the pointer on them.
    #[test]
    fn among_smooths_pills_the_island_looks_like_one_of_them() {
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        const SCALE: f64 = 1.5;
        let mut clock = Clock::default();
        clock.update(Now { month: 9, day: 30, weekday: 3, hour: 22, minute: 42, hours24: true });
        let (music, level) = (song("A song"), Level::new());
        let utf16 = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        let outside = Outside { icon: 0xE753, temperature: utf16("21°"), words: vec![] };
        let weather = islet_core::weather::Weather { temperature: 21.0, code: 2, wind: 15.0, cloud: 40.0, is_day: true, sunrise: 21_600, sunset: 64_800 };
        let running = Timer::Running { ends: 200 * SECOND, total: 300 * SECOND };
        let (across, down) = (1890, 324);
        for (name, on_light, walls) in [("Dark", false, [0xFF2A_5FB8, 0xFFC0_6A58]), ("Light", true, [0xFF8F_B4D8, 0xFFE0_A890])] {
            let mut cells: Vec<u32> = (0..across * down).map(|i| blend(walls[0], walls[1], (i % across % 378) as f64 / 378.0)).collect();
            let mut lay = |canvas: &Canvas, column: usize, row: usize| {
                for (x, y) in (0..canvas.height).flat_map(|y| (0..canvas.width).map(move |x| (x, y))) {
                    let (seen, at) = (canvas.pixel(x, y), (row * 81 + 12 + y as usize) * across + column * 378 + 12 + x as usize);
                    cells[at] = blend(cells[at], seen, f64::from(seen >> 24) / 255.0);
                }
            };
            for (row, surface) in [Surface::Clock, Surface::Music, Surface::SmallClock, Surface::Timer].into_iter().enumerate() {
                let (w, h) = surface.size();
                let mut theirs = Canvas::new(w, h, SCALE).unwrap();
                theirs.on_light = on_light;
                theirs.clear((0.0, 0.0));
                let all = Rect { x: 0.0, y: 0.0, w, h };
                let (body, rim) = if on_light { ([0xB3FA_F7F5, 0xC2F3_ECE7], [0xB3FF_FFFF, 0x36FF_FFFF]) } else { ([0x8416_1310, 0x9811_0E0B], [0x29FF_FFFF, 0x0CFF_FFFF]) };
                theirs.shade(all, h / 2.0, false, &[(0.0, body[0]), (1.0, body[1])], None, 1.0);
                theirs.shade(all, h / 2.0, false, &[(0.0, rim[0]), (1.0, rim[1])], Some(1.0 / SCALE), 1.0);
                theirs.text(&utf16("Smooth"), (SEMIBOLD, 13.0), all, Align::Centre, WHITE, 1.0);
                lay(&theirs, 0, row);
                let mut plain = 0;
                for (column, (scenic, lit)) in [(false, false), (true, false), (false, true), (true, true)].into_iter().enumerate() {
                    let look = Look { docked: 1.0, smooth: true, on_light, lit, ..OPEN };
                    let (wide, high) = ((w * SCALE) as usize, (h * SCALE) as usize);
                    let mut view = View { cells: vec![0; wide * high], across: wide, size: 1.0 / SCALE };
                    islet_core::scene::paint_scene(&mut view.cells, wide, &weather, 60_000.0, (90.0, 90.0));
                    let motion = Motion::new(surface, 1.0);
                    let timer = TimerView { timer: if surface == Surface::Timer { running } else { Timer::Idle }, minutes: 15, alert: Alert::Fade, focus: None, on_break: false };
                    let mut canvas = Canvas::new(w, h, SCALE).unwrap();
                    draw(&mut canvas, Scene { look, timer, weather: Some(&outside), in_clock: true, ..scene(&motion, &clock, &music, &level) }, scenic.then_some(&mut view));
                    lay(&canvas, column + 1, row);
                    let case = format!("{name} {surface:?} {scenic} {lit}");
                    assert_eq!(canvas.pixel(2, 2), 0, "{case}: the ends are round");
                    let middle = canvas.width / 2;
                    let sum = |argb: u32| argb.to_be_bytes()[1..].iter().map(|&c| u32::from(c)).sum::<u32>();
                    assert!(sum(canvas.pixel(middle, 0)) > sum(canvas.pixel(middle, 1)), "{case}: light along the top");
                    let below = canvas.pixel(middle, 3);
                    match (scenic, lit) {
                        (false, false) => plain = below,
                        (false, true) => assert_ne!(below, plain, "{case}: the pointer shows"),
                        _ => {}
                    }
                    if !scenic {
                        assert!((0x90..0xF0).contains(&(below >> 24)), "{case}: it's glass");
                    }
                }
            }
            let mut sheet = Canvas::new(across as f64, down as f64, 1.0).unwrap();
            sheet.clear((0.0, 0.0));
            sheet.cells(Rect { x: 0.0, y: 0.0, w: across as f64, h: down as f64 }, 0.0, &cells, across, 1.0, 1.0);
            sheet.save(&folder.join(format!("AmongSmooth{name}.png"))).unwrap();
        }
    }

    /// Saves the open clock over the day's artist and over the sky, to look at.
    #[test]
    fn the_open_clock_has_the_artist_or_the_sky_behind_it() {
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let mut clock = Clock::default();
        clock.update(Now { month: 9, day: 30, weekday: 3, hour: 22, minute: 42, hours24: true });
        let (music, level, motion) = (song("A song"), Level::new(), Motion::new(Surface::ClockCard, 1.0));
        let utf16 = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        let outside = Outside { icon: 0xE753, temperature: utf16("-12°"), words: utf16("Thunderstorm · Llanfairpwllgwyngyll") };
        let (name, heard) = (utf16("An artist with quite a long name & The Others"), utf16("Most played today · 2 h 14 min of music"));
        let (w, h) = Surface::ClockCard.size();
        // On a light taskbar, where letters are black elsewhere.
        let look = Look { docked: 1.0, on_light: true, ..OPEN };
        let save = |file: &str, behind: Behind| {
            let mut canvas = Canvas::new(w, h, 1.25).unwrap();
            let today = utf16("33 min today · Someone");
            let scene = Scene { look, weather: Some(&outside), today: &today, behind: Some(behind), ..scene(&motion, &clock, &music, &level) };
            draw(&mut canvas, scene, None);
            canvas.save(&folder.join(format!("ClockCard{file}.png"))).unwrap();
            let bright = (0..canvas.width).flat_map(|x| (12..75).map(move |y| (x, y))).filter(|&(x, y)| canvas.pixel(x, y) & 0xFF_FFFF == 0xFF_FFFF);
            assert!(bright.count() > 100, "{file}: the time is white");
        };
        type Paint = fn(i32, i32) -> u32;
        let covers: [(&str, Paint); 2] = [
            ("Artist", |x, y| match () {
                _ if (x - 130).pow(2) + (y - 74).pow(2) < 2500 => 0xFFF6_B25A,
                _ if y > 130 + (x / 8) % 9 => 0xFF6D_2140,
                _ => 0xFFC2_452D,
            }),
            ("ArtistWhite", |x, y| if (x / 24 + y / 24) % 5 == 0 { 0xFF20_2020 } else { 0xFFFF_FFFF }),
        ];
        for (file, colour) in covers {
            let paint = |size: i32| (0..size * size).map(|i| colour(i % size * 192 / size, i / size * 192 / size)).collect::<Vec<_>>();
            let cover = Picture::new(53, paint(53)).unwrap();
            let (across, down) = (BEHIND.0 as usize, BEHIND.1 as usize);
            let view = View { cells: islet_core::cover::backdrop(&paint(192), 192, across, down, crate::keep::BLUR), across, size: 1.0 };
            save(file, Behind { view: &view, artist: Some((&cover, &name, &heard)), pet: false });
        }
        for (file, code, now) in [("SkyDay", 1, 34_000.0), ("SkyDusk", 2, 64_000.0), ("SkyNight", 0, 80_000.0), ("SkyRain", 63, 43_000.0)] {
            let weather = islet_core::weather::Weather { temperature: 9.0, code, wind: 15.0, cloud: 20.0, is_day: now < 64_800.0, sunrise: 21_600, sunset: 64_800 };
            let mut view = View { cells: vec![0; 220 * 105], across: 220, size: 2.0 };
            islet_core::scene::paint_scene(&mut view.cells, 220, &weather, now, (100.0, 45.0));
            save(file, Behind { view: &view, artist: None, pet: false });
        }
    }

    /// Saves the clock with the cat and with the dogs behind it, small and open, to look at.
    #[test]
    fn the_cat_and_the_dogs_are_behind_the_clock() {
        use islet_core::pets::{Pet, paint_pet};
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let mut clock = Clock::default();
        clock.update(Now { month: 9, day: 30, weekday: 3, hour: 22, minute: 42, hours24: true });
        let (music, level) = (song("A song"), Level::new());
        let utf16 = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        let outside = Outside { icon: 0xE753, temperature: utf16("21°"), words: utf16("Clear · Kathmandu") };
        let weather = islet_core::weather::Weather { temperature: 21.0, code: 0, wind: 9.0, cloud: 20.0, is_day: true, sunrise: 21_600, sunset: 64_800 };
        for (name, pet, now) in [("Cat", Pet::Cat, 70_001.0), ("Dogs", Pet::Dog, 43_205.0)] {
            for (surface, cell, clear) in [(Surface::Clock, 2.0 / 1.158, (50.0, 42.0)), (Surface::ClockCard, 4.0 / 1.158, (90.0, 60.0))] {
                let ((w, h), motion) = (surface.size(), Motion::new(surface, 1.0));
                let (across, down) = ((w / cell).ceil() as usize, (h / cell).ceil() as usize);
                let mut view = View { cells: vec![0; across * down], across, size: cell };
                paint_pet(&mut view.cells, across, pet, &weather, now, (clear.0 / cell, clear.1 / cell), Default::default());
                let mut canvas = Canvas::new(w, h, 1.158).unwrap();
                let card = surface == Surface::ClockCard;
                if card {
                    crate::place::paint_card_pet(&mut view, pet, &weather, now, &motion, (1.158, 1.158), Default::default());
                }
                let look = Look { docked: f64::from(!card), smooth: !card, ..OPEN };
                let shown = Scene { look, weather: Some(&outside), in_clock: true, ..scene(&motion, &clock, &music, &level) };
                if card {
                    draw(&mut canvas, Scene { behind: Some(Behind { view: &view, artist: None, pet: true }), ..shown }, None);
                } else {
                    draw(&mut canvas, shown, Some(&mut view));
                }
                canvas.save(&folder.join(format!("{name}{surface:?}.png"))).unwrap();
            }
        }
    }

    /// Saves moments of the pill opening into the card with a pet behind, to look at.
    #[test]
    fn the_pet_opens_with_the_card() {
        use crate::place::paint_card_pet;
        use islet_core::pets::{Pet, paint_pet};
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let mut clock = Clock::default();
        clock.update(Now { month: 9, day: 30, weekday: 3, hour: 22, minute: 42, hours24: true });
        let (music, level) = (song("A song"), Level::new());
        let utf16 = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        let outside = Outside { icon: 0xE753, temperature: utf16("21°"), words: utf16("Clear · Kathmandu") };
        let weather = islet_core::weather::Weather { temperature: 21.0, code: 0, wind: 9.0, cloud: 20.0, is_day: true, sunrise: 21_600, sunset: 64_800 };
        const SCALE: f64 = 1.158;
        const FRAMES: [usize; 6] = [2, 5, 8, 11, 16, 60];
        let (wide, high) = (500, 195);
        let mut sheet = Canvas::new(f64::from(wide * 2), f64::from(high * 6), 1.0).unwrap();
        sheet.clear((0.0, 0.0));
        // The pill's own, as the app paints it.
        let pill = |pet, now| {
            let size = (1.7 * SCALE).round() / SCALE;
            let (across, down) = ((210.0 / size).ceil() as usize, (38.0 / size).ceil() as usize);
            let mut view = View { cells: vec![0; across * down], across, size };
            paint_pet(&mut view.cells, across, pet, &weather, now, (50.0 / size, 42.0 / size), Default::default());
            view
        };
        for (column, (pet, now)) in [(Pet::Cat, 70_001.0), (Pet::Dog, 43_205.0)].into_iter().enumerate() {
            // Before it opens, the one picture is the pill's own, so nothing jumps when it takes over.
            let mut first = View { cells: vec![], across: 0, size: 1.0 };
            paint_card_pet(&mut first, pet, &weather, now, &Motion::new(Surface::Clock, 1.0), (SCALE, SCALE), Default::default());
            assert!(first.cells == pill(pet, now).cells && first.size == pill(pet, now).size);
            let mut canvas = Canvas::new(430.0, 166.0, SCALE).unwrap();
            let mut motion = Motion::new(Surface::Clock, 0.85);
            motion.change(Surface::ClockCard, true);
            let mut row = 0;
            for frame in 1..=60 {
                motion.step(1.0 / 60.0);
                if !FRAMES.contains(&frame) {
                    continue;
                }
                let mut card = View { cells: vec![], across: 0, size: 1.0 };
                paint_card_pet(&mut card, pet, &weather, now, &motion, (SCALE, SCALE), Default::default());
                let mut pill = pill(pet, now);
                let open = motion.behind() * motion.behind_card() > 0.003;
                let view = (motion.behind_card() < 0.997).then_some(&mut pill);
                let at = (((430.0 - motion.width.value) / 2.0 * SCALE).floor(), 4.0);
                let behind = open.then_some(Behind { view: &card, artist: None, pet: true });
                let today = utf16("Most played today · 1 h 12 min of music");
                let shown = Scene { at, behind, weather: Some(&outside), today: &today, in_clock: true, ..scene(&motion, &clock, &music, &level) };
                draw(&mut canvas, shown, view);
                // The pill's picture never shows through: any other in its place looks the same.
                if open && motion.behind_card() < 0.997 {
                    let mut other = View { cells: vec![0xFFFF_00FF; pill.cells.len()], ..pill };
                    let seen: Vec<_> = (0..canvas.width * canvas.height).map(|i| canvas.pixel(i % canvas.width, i / canvas.width)).collect();
                    draw(&mut canvas, shown, Some(&mut other));
                    assert!(seen.iter().enumerate().all(|(i, &p)| canvas.pixel(i as i32 % canvas.width, i as i32 / canvas.width) == p), "frame {frame}");
                }
                // Over grey, so the island's edge shows.
                let cells: Vec<u32> = (0..wide * high).map(|i| {
                    let (x, y) = (i % wide, i / wide);
                    let seen = if x < canvas.width && y < canvas.height { canvas.pixel(x, y) } else { 0 };
                    let [alpha, red, green, blue] = seen.to_be_bytes();
                    let over = |c: u8| (u32::from(c) + 0x80 * u32::from(255 - alpha) / 255).min(255);
                    over(red) << 16 | over(green) << 8 | over(blue)
                }).collect();
                let area = Rect { x: 0.0, y: 0.0, w: f64::from(wide), h: f64::from(high) };
                sheet.place(f64::from(column as i32 * wide), f64::from(row * high), 1.0);
                sheet.cells(area, 0.0, &cells, wide as usize, 1.0, 1.0);
                row += 1;
            }
        }
        sheet.save(&folder.join("PetsOpening.png")).unwrap();
    }

    /// A sheet of pictures, each over grey so the island's edge shows.
    struct Sheet {
        canvas: Canvas,
        cell: (i32, i32),
        across: i32,
    }

    impl Sheet {
        fn new((wide, high): (i32, i32), across: i32, count: i32) -> Self {
            let (w, h) = (wide * across, high * ((count + across - 1) / across));
            let mut canvas = Canvas::new(w.into(), h.into(), 1.0).unwrap();
            canvas.clear((0.0, 0.0));
            canvas.fill(Rect { x: 0.0, y: 0.0, w: w.into(), h: h.into() }, 0.0, 0xFF80_8080, 1.0);
            Self { canvas, cell: (wide, high), across }
        }

        /// The part of `from` that's this many pixels, from `left` and `top`, as the `i`th.
        fn put(&mut self, i: i32, from: &Canvas, (left, top): (i32, i32)) {
            let (wide, high) = self.cell;
            let cells: Vec<u32> = (0..wide * high).map(|n| {
                let (x, y) = (left + n % wide, top + n / wide);
                let seen = if x < from.width && y < from.height { from.pixel(x, y) } else { 0 };
                let [alpha, red, green, blue] = seen.to_be_bytes();
                let over = |c: u8| (u32::from(c) + 0x80 * u32::from(255 - alpha) / 255).min(255);
                over(red) << 16 | over(green) << 8 | over(blue)
            }).collect();
            self.canvas.place(f64::from(i % self.across * wide), f64::from(i / self.across * high), 1.0);
            let area = Rect { x: 0.0, y: 0.0, w: wide.into(), h: high.into() };
            self.canvas.cells(area, 0.0, &cells, wide as usize, 1.0, 1.0);
        }

        fn save(&self, name: &str) {
            let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
            std::fs::create_dir_all(&folder).unwrap();
            self.canvas.save(&folder.join(format!("{name}.png"))).unwrap();
        }
    }

    /// Saves the open clock with each pet asleep, just petted and with the hearts on their way, to look at.
    #[test]
    fn petting_shows_hearts_and_wakes_the_pet() {
        use islet_core::pets::{Mood, Pet};
        crate::draw::canvas::start().unwrap();
        let mut clock = Clock::default();
        clock.update(Now { month: 9, day: 30, weekday: 3, hour: 22, minute: 42, hours24: true });
        let (music, level) = (song("A song"), Level::new());
        let utf16 = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        let outside = Outside { icon: 0xE753, temperature: utf16("21°"), words: utf16("Clear · Kathmandu") };
        let today = utf16("Most played today · 1 h 12 min of music");
        let motion = Motion::new(Surface::ClockCard, 1.0);
        let moods = [(false, None), (true, Some(0.4)), (true, Some(0.9)), (true, None)];
        // By day and by night, as the dog is up or under its tree.
        let looks = [(Pet::Cat, 70_001.0), (Pet::Dog, 43_205.0), (Pet::Dog, 80_000.0), (Pet::Dog, 43_202.0)];
        let mut sheet = Sheet::new((500, 225), 4, 16);
        for (row, (pet, now)) in looks.into_iter().enumerate() {
            let weather = islet_core::weather::Weather { temperature: 21.0, code: 0, wind: 9.0, cloud: 20.0, is_day: now < 64_800.0, sunrise: 21_600, sunset: 64_800 };
            for (column, (awake, hearts)) in moods.into_iter().enumerate() {
                let mut view = View { cells: vec![], across: 0, size: 1.0 };
                crate::place::paint_card_pet(&mut view, pet, &weather, now, &motion, (1.25, 1.25), Mood { awake, hearts });
                let mut canvas = Canvas::new(400.0, 180.0, 1.25).unwrap();
                let behind = Some(Behind { view: &view, artist: None, pet: true });
                // The last without the line about today, which lies over the pet's face.
                let today: &[u16] = if column < 3 { &today } else { &[] };
                draw(&mut canvas, Scene { behind, weather: Some(&outside), today, ..scene(&motion, &clock, &music, &level) }, None);
                sheet.put((row * 4 + column) as i32, &canvas, (0, 0));
            }
        }
        sheet.save("PetHearts");
    }

    /// Saves the tiny pets on the song's line, everywhere they go, to look at.
    #[test]
    fn a_tiny_pet_sits_on_the_songs_line() {
        use islet_core::pets::{Pet, Pose, tiny};
        crate::draw::canvas::start().unwrap();
        let (clock, level) = (Clock::default(), Level::new());
        let lines = [lyric(55, "An invented line before it"), lyric(63, "The line being sung just now"), lyric(70, "And the one after, quite long too")];
        // A white cover makes the brightest wash there can be.
        let white = [48, 112, 32].map(|size: usize| (size, vec![0xFFFF_FFFF; size * size]));
        let white: std::sync::Arc<Cover> = Cover::test(white, 0xFFFF_E080).into();
        for (pet, theme) in [(Pet::Cat, Theme::Midnight), (Pet::Cat, Theme::AlbumTint), (Pet::Dog, Theme::Midnight), (Pet::Dog, Theme::AlbumTint)] {
            let mut sheet = Sheet::new((500, 340), 3, 12);
            let mut i = 0;
            for style in [Style::None, Style::Stage] {
                for playing in [true, false] {
                    for place in [0.03, 0.5, 0.97] {
                        let mut music = song("A song");
                        if theme == Theme::AlbumTint {
                            music.update(Song { cover: Some(white.clone()), ..music.song.clone() });
                        }
                        (music.pet, music.song.timeline.playing) = (Some(pet), playing);
                        music.song.timeline.position = (200.0 * place) as i64 * SECOND;
                        music.bars = if playing { music.bars } else { [0.0; BARS] };
                        let mut canvas = Canvas::new(400.0, 172.0 + style.room(), 1.25).unwrap();
                        let mut motion = Motion::new(Surface::MusicCard, 1.0);
                        motion.make_room(style.room(), 0.0, false);
                        let mut stage = Stage::new(style);
                        if style != Style::None {
                            stage.follow(&lines, 65 * SECOND, |l| canvas.text_height(&l.text, lyrics_font(style), LYRICS.2));
                            stage.shown.snap(1.0);
                        }
                        let lyrics = (style != Style::None).then_some((&lines[..], &stage));
                        draw(&mut canvas, Scene { lyrics, look: Look { theme, ..OPEN }, ..scene(&motion, &clock, &music, &level) }, None);
                        sheet.put(i, &canvas, (0, 0));
                        i += 1;
                    }
                }
            }
            sheet.save(&format!("Line{pet:?}{theme:?}"));
        }
        // The sprites, large.
        let poses = [
            Pose::Sits { nod: false, tail: false },
            Pose::Sits { nod: true, tail: false },
            Pose::Sits { nod: false, tail: true },
            Pose::Asleep,
        ];
        let mut sheet = Sheet::new((200, 130), 4, 16);
        for (row, (pet, under)) in [(Pet::Cat, 0xFF00_0000), (Pet::Dog, 0xFF00_0000), (Pet::Cat, 0xFFD8_D0C0), (Pet::Dog, 0xFFD8_D0C0)].into_iter().enumerate() {
            for (column, pose) in poses.into_iter().enumerate() {
                let mut canvas = Canvas::new(200.0, 130.0, 1.0).unwrap();
                canvas.clear((0.0, 0.0));
                canvas.fill(Rect { x: 0.0, y: 0.0, w: 200.0, h: 130.0 }, 0.0, under, 1.0);
                canvas.fill(Rect { x: 0.0, y: 112.0, w: 200.0, h: 10.0 }, 0.0, 0xFF90_9090, 1.0);
                let (across, cells) = tiny(pet, pose);
                canvas.blocks((100.0, 117.0), &cells, across, 10.0, 1.0);
                sheet.put((row * 4 + column) as i32, &canvas, (0, 0));
            }
        }
        sheet.save("TinyPets");
    }

    /// At several scales, and beginning on part of a pixel.
    #[test]
    fn the_picture_behind_the_clock_fills_it_to_the_edge_all_the_way() {
        crate::draw::canvas::start().unwrap();
        let (clock, music, level) = (Clock::default(), song("Song"), half());
        let outside = Outside { icon: 0xE753, temperature: vec![], words: vec![] };
        // Green, but red at the far sides, which would show if it began again.
        let picture = |across: usize, down: usize| {
            let far = |i: usize| i % across == across - 1 || i / across == down - 1;
            View { cells: (0..across * down).map(|i| if far(i) { 0xFFFF_0000 } else { 0xFF00_FF00 }).collect(), across, size: 1.0 }
        };
        let (mut pill, card) = (picture(214, 42), picture(BEHIND.0 as usize, BEHIND.1 as usize));
        let cover = Picture::new(1, vec![0xFF00_FF00]).unwrap();
        for (scale, part) in [(1.0, 0.0), (1.25, 0.5), (1.5, 0.75), (2.0, 0.25)] {
            let mut canvas = Canvas::new(440.0, 180.0, scale).unwrap();
            let mut motion = Motion::new(Surface::Clock, 1.0);
            for frame in 0..80 {
                match frame {
                    1 => motion.change(Surface::ClockCard, true),
                    40 => motion.change(Surface::Clock, true),
                    _ => {}
                }
                motion.step(1.0 / 60.0);
                let (w, h) = (motion.width.value * scale, motion.height.value * scale);
                let at = (((440.0 * scale - w) / 2.0).floor() + part, 4.0 + part);
                let behind = Some(Behind { view: &card, artist: Some((&cover, &[], &[])), pet: false });
                draw(&mut canvas, Scene { at, behind, weather: Some(&outside), in_clock: true, ..scene(&motion, &clock, &music, &level) }, Some(&mut pill));
                let (left, top) = (at.0 as i32, at.1 as i32);
                let (right, bottom) = ((at.0 + w).floor() as i32 - 1, (at.1 + h).floor() as i32 - 1);
                // Halfway along each side, where the edge is straight and there are no letters.
                let (x, y) = ((left + right) / 2, (top + bottom) / 2);
                for (x, y) in [(x, top), (x, bottom), (left, y), (right, y)] {
                    let seen = canvas.pixel(x, y);
                    let [alpha, red, green, _] = seen.to_be_bytes();
                    // The edge may be soft, but it's as green.
                    assert!(alpha > 0 && red < 0x20 && green > 0xD0, "scale {scale}, frame {frame}, at {x}, {y}: {seen:08X}");
                }
            }
        }
    }

    /// Saves the frames of the README's moving picture in target/preview, for `tools/preview.py`.
    #[test]
    #[ignore = "only for making docs/preview.gif again"]
    fn the_readme_has_a_moving_picture() {
        use crate::draw::pocket::{self, PocketView};
        use islet_core::pets::{Pet, paint_pet};
        use islet_core::pocket::{Part, Tab, window_at};
        use islet_core::pop::{Pop, slide};
        use islet_core::{lyrics::Word, scene::paint_scene};
        crate::draw::canvas::start().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/preview");
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let utf16 = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        const SCALE: f64 = 2.0;
        // SAFETY: for reading the cover. The test's thread ends with it.
        unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) }.unwrap();
        // The album's, which tools/preview.py fetches. It isn't kept with the code, as it isn't ours.
        let file = folder.join("../preview-cover.jpg");
        let bytes = std::fs::read(&file).expect("run tools/preview.py");
        let mut music = song("Kingston");
        music.update(Song {
            artist: utf16("Faye Webster"),
            cover: Some(crate::watch::media::cover_from(&bytes, SCALE).unwrap().into()),
            timeline: Timeline { playing: true, position: 41 * SECOND, duration: 202 * SECOND, updated: 1, rate: 1.0 },
            ..music.song.clone()
        });
        // Not the song's own words, as those aren't ours either.
        let words = |at: f64, text: &str| {
            let (mut start, each) = (0, 2.0 / text.len() as f64);
            let words = text.split(' ').map(|word| {
                let end = start + word.len();
                let time = |place: usize| ((at + place as f64 * each) * SECOND as f64) as i64;
                let word = Word { start, end, begins: time(start), ends: time(end) };
                start = end + 1;
                word
            });
            Line { at: (at * SECOND as f64) as i64, words: words.collect(), text: utf16(text) }
        };
        let lines = [
            words(46.5, "Synced lyrics show up here"),
            words(48.7, "Every word lights up as it is sung"),
            words(50.9, "The lines glide along with the song"),
            words(53.1, "Click a line to jump to it"),
            words(55.3, "And scroll to turn it up"),
        ];
        let mut clock = Clock::default();
        clock.update(Now { month: 9, day: 18, weekday: 5, hour: 18, minute: 24, hours24: false });
        let weather = islet_core::weather::Weather { temperature: 21.0, code: 2, wind: 12.0, cloud: 35.0, is_day: true, sunrise: 25_200, sunset: 68_400 };
        let outside = Outside { icon: weather.icon(), temperature: utf16("21°"), words: utf16("Partly cloudy · Lisbon") };
        let ((size, pixels), cells) = crate::keep::artist_pictures(&file, SCALE).unwrap();
        let (cover, backdrop) = (Picture::new(size, pixels).unwrap(), View { cells, across: BEHIND.0 as usize, size: 1.0 });
        let (name, heard) = (utf16("Faye Webster"), utf16("Most played today · 1 h 12 min of music"));
        let mut notice = Notice::low_battery(&Battery { name: "Maya".into(), percent: 50, kind: Kind::Headphones });
        (notice.message, notice.icon, notice.colour) = (utf16("Dinner at eight? I found a place by the sea."), 0xE8BD, 0xFF30_D158);
        let notice = Shown::new(notice);

        let (mut level, mut stage) = (half(), Stage::new(Style::Stage));
        let mut motion = Motion::new(Surface::Clock, 1.0);
        motion.make_room(Style::Stage.room(), 0.0, true);
        // `tools/preview.py` has the pointer where these cards open and close.
        let changes = [
            (1.0, Surface::ClockCard), (3.6, Surface::Clock), (4.2, Surface::Music), (5.4, Surface::MusicCard), (10.8, Surface::Music),
            (11.3, Surface::Level), (12.8, Surface::Notice), (15.0, Surface::Clock), (17.0, Surface::Music),
            (23.9, Surface::Clock),
        ];
        // The button for what was copied: it comes, is clicked, the other tab is, a text is, and it goes.
        let [comes, click, tab_at, copy, closes, goes] = [17.8, 18.9, 20.7, 21.9, 23.25, 23.65];
        let look = Look { theme: Theme::AlbumTint, ..OPEN };
        let side = (islet_core::pocket::PICTURE.0 * SCALE) as usize;
        let shots: Vec<_> = (0..4).map(|i| {
            let mut cells = vec![0; (side / 2).pow(2)];
            let sky = islet_core::weather::Weather { code: [0, 2, 63, 0][i], is_day: i != 3, ..weather };
            let now = [43_205.0, 66_000.0, 43_000.0, 80_000.0][i];
            if i == 0 { paint_pet(&mut cells, side / 2, Pet::Dog, &sky, now, (0.0, 0.0), Default::default()) } else { paint_scene(&mut cells, side / 2, &sky, now, (0.0, 0.0)) }
            Picture::new(side, (0..side * side).map(|i| 0xFF00_0000 | cells[i / side / 2 * (side / 2) + i % side / 2]).collect())
        }).collect();
        let texts = [
            ("Table for two at eight, by the sea", "Just now"), ("https://github.com/Prathambist/RustedIslet", "4m ago"),
            ("#C4532A", "12m ago"), ("Kingston by Faye Webster", "31m ago"), ("Oat milk, lemons, coffee", "1h ago"),
        ].map(|(text, age)| Card { text: utf16(text), age: utf16(age) });
        let (mut button, mut window, mut on) = (Pop::button(), Pop::window(), slide());
        const FRAMES: f64 = 100.0 / 3.0;
        let (wide, high) = (480.0, 340.0);
        let (mut canvas, mut layer) = (Canvas::new(wide, high, SCALE).unwrap(), Canvas::new(wide, high, SCALE).unwrap());
        let mut view = View { cells: vec![], across: 0, size: 1.0 };
        for frame in 0..(25.0 * FRAMES) as usize {
            let t = frame as f64 / FRAMES;
            let now = (t * SECOND as f64) as i64;
            if let Some(&(_, to)) = changes.iter().rfind(|c| c.0 <= t) {
                motion.change(to, true);
            }
            level.volume(0.4 + 0.06 * ((t - 11.3) / 0.18).clamp(0.0, 5.0).floor(), false);
            let beat = |b: usize| (0.55 + 0.45 * (t * (5.1 + b as f64 * 1.3) + b as f64 * 1.9).sin() * (t * 2.3 + b as f64).cos()) * (1.0 - b as f64 * 0.07);
            islet_core::bars::follow(&mut music.bars, std::array::from_fn(beat), 1.0 / FRAMES);
            stage.follow(&lines, music.song.timeline.at(now) + LEAD, |l| canvas.text_height(&l.text, lyrics_font(Style::Stage), LYRICS.2));
            stage.step(1.0 / FRAMES);
            level.step(1.0 / FRAMES);
            motion.step(1.0 / FRAMES);
            // The cat comes while the clock is out of sight, and moves as often as it really does.
            let (cat, moved) = ((14.0..18.0).contains(&t), 64_800.0 + (t * 20.0).floor() / 20.0);
            (view.across, view.size) = if cat { (140, 1.5) } else { (212, 1.0) };
            view.cells.resize(if cat { 140 * 26 } else { 212 * 40 }, 0);
            if cat {
                paint_pet(&mut view.cells, 140, Pet::Cat, &weather, moved, (33.0, 28.0), Default::default());
            } else {
                paint_scene(&mut view.cells, 212, &weather, 64_800.0 + t, (50.0, 42.0));
            }
            let at = ((wide - motion.width.value) / 2.0 * SCALE, 12.0 * SCALE);
            let scene = Scene {
                at, now, hot: None, in_clock: true, weather: Some(&outside), notice: Some(&notice), lyrics: Some((&lines, &stage)),
                look,
                behind: Some(Behind { view: &backdrop, artist: Some((&cover, &name, &heard)), pet: false }),
                ..scene(&motion, &clock, &music, &level)
            };
            draw(&mut canvas, scene, Some(&mut view));
            canvas.save(&folder.join(format!("{frame:04}.png"))).unwrap();

            // The button and its window fade as a whole, so each has a picture of its own, with its opacity in the name.
            let save = |layer: &Canvas, z: u8, pop: &Pop| layer.save(&folder.join(format!("{frame:04}-{z}-{:.0}.png", pop.opacity() * 100.0))).unwrap();
            if (comes..goes).contains(&t) { button.enter() } else { button.leave() }
            if (click..closes).contains(&t) { window.enter() } else { window.leave() }
            let lit = (18.42..19.8).contains(&t); // as the pointer is, in `tools/preview.py`
            button.hover(lit);
            button.press((click - 0.12..click).contains(&t));
            on.target = if t < tab_at { 0.0 } else { 100.0 };
            button.step(1.0 / FRAMES);
            window.step(1.0 / FRAMES);
            on.step(1.0 / FRAMES);
            let size = Surface::Clock.size().1;
            let middle = ((wide + Surface::Music.size().0) / 2.0 + 8.0 + size / 2.0, 12.0 + size / 2.0);
            if !button.gone() {
                let zoom = button.scale();
                layer.clear((0.0, 0.0));
                layer.place((middle.0 - size / 2.0 * zoom) * SCALE, (12.0 - button.away()) * SCALE, zoom);
                pocket::button(&mut layer, Look { lit, ..look }, Some(&music), size, size / 2.0, t < copy);
                save(&layer, 1, &button);
            }
            if !window.gone() {
                let tab = if t < tab_at { Tab::Screens } else { Tab::Clips };
                let shows = islet_core::pocket::Shows { tab, count: if t < tab_at { 4 } else { 5 }, scroll: 0.0 };
                let (left, top, _) = window_at(middle, size, shows.size(), (wide, high), 8.0);
                let zoom = window.scale();
                layer.clear((0.0, 0.0));
                layer.place((middle.0 - (middle.0 - left) * zoom) * SCALE, (top - window.away()) * SCALE, zoom);
                let hot = match t {
                    20.06..21.18 => Some(Part::Tab(Tab::Clips)),
                    21.25..21.42 => Some(Part::Search),
                    21.47..22.44 => Some(Part::Text(0)),
                    _ => None,
                };
                let copied = (t >= copy).then_some(0);
                let view = PocketView { shows, on: on.value / 100.0, pictures: &shots, texts: &texts, query: "", typing: false, hot, chosen: None, copied };
                pocket::window(&mut layer, look, Some(&music), &view);
                save(&layer, 2, &window);
            }
        }
    }

    #[test]
    fn half_volume_fills_half_the_line_and_takes_over_the_cards_progress() {
        crate::draw::canvas::start().unwrap();
        const BLUE: u32 = 0xFF0A_84FF;
        let (clock, music, mut level) = (Clock::default(), song("Song"), half());
        for (surface, y, from, to) in [(Surface::Level, 19, 40, 214), (Surface::SmallLevel, 15, 32, 136)] {
            let (w, h) = surface.size();
            let mut canvas = Canvas::new(w, h, 1.0).unwrap();
            let motion = Motion::new(surface, 1.0);
            draw(&mut canvas, scene(&motion, &clock, &music, &level), None);
            let middle = (from + to) / 2;
            assert_eq!(canvas.pixel(middle - 4, y), BLUE, "{surface:?}");
            assert_eq!(canvas.pixel(middle + 4, y), 0xFF33_3333, "{surface:?}");
        }
        // A quarter to three on the ring is empty at half, a quarter past is full.
        let mut canvas = Canvas::new(38.0, 38.0, 1.0).unwrap();
        let motion = Motion::new(Surface::LevelRing, 1.0);
        draw(&mut canvas, scene(&motion, &clock, &music, &level), None);
        assert_eq!((canvas.pixel(32, 19), canvas.pixel(5, 19)), (BLUE, 0xFF33_3333));

        level.row.snap(1.0);
        let mut canvas = Canvas::new(400.0, 172.0, 1.0).unwrap();
        let motion = Motion::new(Surface::MusicCard, 1.0);
        draw(&mut canvas, scene(&motion, &clock, &music, &level), None);
        assert_eq!(canvas.pixel(((LINE.0 + LINE.1) / 2.0) as i32 - 4, LINE_Y as i32), BLUE);
    }

    #[test]
    fn at_the_bottom_what_is_inside_keeps_its_place_from_there() {
        crate::draw::canvas::start().unwrap();
        let (clock, music, level) = (Clock::default(), song("Song"), Level::new());
        let mut motion = Motion::new(Surface::MusicCard, 1.0);
        let mut place = |height: f64, from_bottom: bool| {
            motion.height.value = height;
            let mut canvas = Canvas::new(400.0, 200.0, 1.0).unwrap();
            draw(&mut canvas, Scene { from_bottom, ..scene(&motion, &clock, &music, &level) }, None);
            // The top of the cover, down its middle.
            (2..190).find(|&y| canvas.pixel(50, y) & 0xFF_FFFF != 0).unwrap()
        };
        assert_eq!((place(172.0, false), place(190.0, false)), (20, 20));
        assert_eq!((place(172.0, true), place(190.0, true)), (20, 38));
    }

    #[test]
    fn a_long_title_stops_before_the_bars_and_the_line_shows_the_place() {
        crate::draw::canvas::start().unwrap();
        let mut canvas = Canvas::new(400.0, 172.0, 1.0).unwrap();
        let mut music = song(&"W".repeat(200));
        music.bars = [0.0; BARS];
        let motion = Motion::new(Surface::MusicCard, 1.0);
        draw(&mut canvas, scene(&motion, &Clock::default(), &music, &Level::new()), None);
        // Between the text and the bars nothing is drawn.
        assert!((25..75).all(|y| canvas.pixel(336, y) == BLACK));
        // 65 of 200 seconds: white before that place, grey after.
        let place = LINE.0 + (LINE.1 - LINE.0) * 65.0 / 200.0;
        assert!(canvas.pixel(place as i32 - 4, LINE_Y as i32) & 0xFF > 0xD0);
        assert!(canvas.pixel(place as i32 + 4, LINE_Y as i32) & 0xFF < 0x50);
    }

    #[test]
    fn redrawing_only_the_bars_gives_the_same_picture_as_drawing_everything() {
        crate::draw::canvas::start().unwrap();
        let docked = Look { docked: 1.0, ..OPEN };
        let glass = Look { theme: Theme::Glass, ..OPEN };
        let looks = [
            (Surface::Music, OPEN),
            (Surface::SmallMusic, OPEN),
            (Surface::DiscMusic, OPEN),
            (Surface::TinyMusic, OPEN),
            (Surface::MusicCard, OPEN),
            (Surface::Music, docked),
            (Surface::MusicControls, docked),
            (Surface::Music, Look { smooth: true, lit: true, ..docked }),
            (Surface::SmallMusic, Look { smooth: true, on_light: true, ..docked }),
            (Surface::MusicCard, glass),
            (Surface::MusicCard, Look { theme: Theme::AlbumTint, ..OPEN }),
        ];
        // With a pet on the line, also with the lyrics' room above it and at both ends.
        let pets = [(Pet::Cat, 0, 0.0), (Pet::Dog, 65, 94.0), (Pet::Cat, 3600, 48.0)];
        let cases = looks.into_iter().map(|(surface, look)| (surface, look, None));
        let cards = [OPEN, Look { theme: Theme::AlbumTint, ..OPEN }];
        let cases = cases.chain(cards.into_iter().flat_map(|look| pets.map(|pet| (Surface::MusicCard, look, Some(pet)))));
        for (surface, look, pet) in cases {
            let (clock, level) = (Clock::default(), Level::new());
            let at = (0.4, 0.7);
            let mut music = song("Song");
            let mut motion = Motion::new(surface, 1.0);
            if let Some((pet, position, room)) = pet {
                // A song of an hour has the widest times.
                (music.pet, music.song.timeline.position, music.song.timeline.duration) = (Some(pet), position * SECOND, 3600 * SECOND);
                motion.make_room(room, 0.0, false);
            }
            let (w, h) = motion.size_of(surface);
            let mut canvas = [(); 2].map(|()| Canvas::new(w + 1.0, h + 1.0, 1.1).unwrap());
            draw(&mut canvas[0], Scene { at, look, ..scene(&motion, &clock, &music, &level) }, None);
            music.bars = [0.1, 0.0, 1.0, 0.8, 0.2, 0.9, 1.0];
            let area = redraw_bars(&mut canvas[0], &motion, look, &music, at);
            draw(&mut canvas[1], Scene { at, look, ..scene(&motion, &clock, &music, &level) }, None);
            let all = (0..canvas[0].height).flat_map(|y| (0..canvas[0].width).map(move |x| (x, y)));
            for (x, y) in all {
                // The blurred cover may round one step another way when only part of it is painted.
                let [one, other] = [canvas[0].pixel(x, y), canvas[1].pixel(x, y)].map(u32::to_be_bytes);
                let step = u8::from(look.theme == Theme::AlbumTint);
                assert!(one.iter().zip(other).all(|(a, b)| a.abs_diff(b) <= step), "{surface:?} {pet:?} {x},{y}: {one:?} {other:?}");
            }
            assert!(area.x > 0.0 && area.x + area.w < w && area.y > 0.0 && area.y + area.h < h);
        }
    }
}
