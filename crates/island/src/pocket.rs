//! The pocket on the screen: a button beside the island for a while after something was copied or captured,
//! and the little window it opens. Each is a window of its own that's there only while it shows. What they
//! look like is `draw::pocket`'s, and where things go is `islet_core::pocket`'s.

use crate::draw::canvas::{Canvas, Picture, Rect};
use crate::draw::pocket::{self as draw, PocketView};
use crate::draw::shelf::Card;
use crate::draw::surfaces::{DOCKED_RADIUS, Look, NowPlaying};
use crate::copied::copied;
use crate::place::SMOOTH_GAP;
use crate::watch::files as moving;
use crate::{App, Heard, MARGIN, MK_LBUTTON, WM_MOUSELEAVE, WM_NEWS, open, post};
use islet_core::clips::{Clip, age, find};
use islet_core::dock::{self, Edge, Span};
use islet_core::motion::corner_radius;
use islet_core::pocket::{self as layout, PICTURE, Part, STAYS, Shows, TEXT, Tab, beside, window_at};
use islet_core::pop::{Pop, slide};
use islet_core::spring::Spring;
use islet_core::state::Surface;
use islet_shared::{clipboard, clips};
use std::f64::consts::TAU;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::Builder;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

const NAME: PCWSTR = w!("RustedIsletPocket");
/// How long the window waits for the pointer to come, and stays after it left both.
const COMES: Duration = Duration::from_secs(4);
const LEAVES: Duration = Duration::from_millis(800);
/// How far the pointer moves before it drags, in units.
const DRAGS: f64 = 5.0;
/// Around the button, in units: it swings past its size, and rises under the pointer.
const AROUND: f64 = 10.0;
/// How much the window swings past its size.
const SWINGS: f64 = 1.04;
/// Between the button and the window, in units.
const GAP: f64 = 8.0;
/// How many texts it shows at once. A search looks through all of them.
const TEXTS: usize = 40;
/// How long a search can be, in letters.
const QUERY: usize = 60;
/// The keyboard went to another window. That one is only told straight away, not in the message loop.
const WM_UNFOCUSED: u32 = WM_APP;
/// Alt+F4, which likewise reaches only the window procedure.
const WM_CLOSES: u32 = WM_APP + 1;

/// Where the button is, seen from the island.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Right,
    Left,
    Above,
    /// Where the island would be, which hides.
    Here,
}

/// Where the button belongs now, in pixels.
#[derive(Clone, Copy)]
pub struct Spot {
    side: Side,
    docked: bool,
    /// Its middle, and how large it is.
    x: f64,
    y: f64,
    size: f64,
    /// The nearest to the island its middle can be, or it would touch.
    touches: Option<f64>,
    /// How big a unit is for the button, and for the window.
    unit: f64,
    scale: f64,
    /// In units.
    radius: f64,
    from_bottom: bool,
    /// How Smooth carries it: its size, how far to the side and down, and how much of it shows.
    carried: (f64, f64, f64, f64),
    /// Not while the island is carried, or something lies there.
    out: bool,
    /// Whether the taskbar it's in shows.
    shows: bool,
    look: Look,
    screen: (f64, f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Which {
    Button,
    Window,
}

/// What a click or drag asks of the island.
#[derive(Debug, PartialEq)]
enum Act {
    Nothing,
    /// Fills the window with that tab's things, and opens it if it isn't.
    Read(Tab),
    /// Takes the keyboard.
    Type,
    Paste,
    Copy(usize),
    /// Enter: the text, or that picture's file, goes back to where one was typing.
    Send(usize),
    SendFile(usize, PathBuf),
    /// Tab: to the other tab.
    Turn,
    Clear(Tab),
    Show(PathBuf),
    Drag(PathBuf),
}

/// What the window has in it: only the open tab's things, read anew each time.
struct Contents {
    tab: Tab,
    /// They're being read.
    waits: bool,
    files: Vec<PathBuf>,
    pictures: Vec<Option<Picture>>,
    /// Every text there is, newest first, and the places there of those it shows.
    clips: Vec<Clip>,
    found: Vec<usize>,
    cards: Vec<Card>,
    query: String,
    /// The first half of a letter that comes in two.
    half: Option<u16>,
    /// The keyboard is the window's.
    keys: bool,
    /// A shortcut opened it.
    by_key: bool,
    /// So the first one is chosen as soon as it's there.
    first: bool,
    /// What the arrow keys are on, counted among what shows.
    chosen: Option<usize>,
    /// Whose it was before.
    typed_before: HWND,
    scroll: Spring,
    /// Turns of the wheel that weren't a whole row yet.
    turned: f64,
    /// Where the light behind the open tab is, in percent.
    on: Spring,
    hot: Option<Part>,
    copied: Option<usize>,
    /// Where the pointer was last seen on it.
    pointer: Option<(f64, f64)>,
    /// Its left and top, the point it grows out of, and whether that's below it. Stays put under the pointer.
    at: Option<(f64, f64, f64, bool)>,
}

impl Contents {
    fn new(tab: Tab) -> Self {
        let mut on = slide();
        on.snap(place_of(tab));
        Self {
            tab,
            waits: true,
            files: vec![],
            pictures: vec![],
            clips: vec![],
            found: vec![],
            cards: vec![],
            query: String::new(),
            half: None,
            keys: false,
            by_key: false,
            first: false,
            chosen: None,
            typed_before: HWND::default(),
            scroll: Spring::new(0.0, 0.28, 1.0),
            turned: 0.0,
            on,
            hot: None,
            copied: None,
            pointer: None,
            at: None,
        }
    }

    /// The other tab's things go at once.
    fn turn_to(&mut self, tab: Tab) {
        let before = std::mem::replace(self, Self::new(tab));
        (self.on, self.at, self.typed_before) = (before.on, before.at, before.typed_before);
        (self.keys, self.by_key, self.first) = (before.keys, before.by_key, before.first);
        self.on.target = place_of(tab);
    }

    fn shows(&self) -> Shows {
        let count = if self.tab == Tab::Screens { self.files.len() } else { self.cards.len() };
        // It isn't empty yet, or it would say so for a moment.
        Shows { tab: self.tab, count: count.max(usize::from(self.waits)), scroll: self.scroll.value }
    }

    /// Shows what fits the query.
    fn search(&mut self) {
        let clips = &self.clips;
        self.found = if self.query.trim().is_empty() {
            (0..clips.len().min(TEXTS)).collect() // `find` has the pinned ones first
        } else {
            let found = find(clips, &self.query);
            found.into_iter().take(TEXTS).filter_map(|c| clips.iter().position(|all| std::ptr::eq(all, c))).collect()
        };
        self.scroll.snap(0.0);
        (self.cards, self.hot, self.copied) = (vec![], None, None);
        let Ok(mut canvas) = Canvas::new(1.0, 1.0, 1.0) else { return };
        let now = clips::now();
        let card = |&i: &usize| {
            let c = &self.clips[i];
            Card { text: draw::one_line(&mut canvas, &c.text), age: age(c.copied, now).encode_utf16().collect() }
        };
        self.cards = self.found.iter().map(card).collect();
        let chooses = self.first || !self.query.trim().is_empty();
        self.chosen = (chooses && self.count() > 0).then_some(0);
    }

    /// How many there are to choose from.
    fn count(&self) -> usize {
        if self.tab == Tab::Screens { self.files.len() } else { self.cards.len() }
    }

    fn part(&self, i: usize) -> Part {
        if self.tab == Tab::Screens { Part::Picture(i) } else { Part::Text(i) }
    }

    /// Enter takes the chosen one. A text needs none chosen: the first then.
    fn enter(&self) -> Act {
        if self.tab == Tab::Screens {
            return self.chosen.and_then(|i| Some(Act::SendFile(i, self.files.get(i)?.clone()))).unwrap_or(Act::Nothing);
        }
        let i = self.chosen.unwrap_or(0);
        if i < self.found.len() { Act::Send(i) } else { Act::Nothing }
    }

    fn text(&self, i: usize) -> Option<&str> {
        self.found.get(i).map(|&i| self.clips[i].text.as_str())
    }

    /// Adds to the query, as much as there's room for.
    fn write(&mut self, text: &str) {
        let room = QUERY.saturating_sub(self.query.chars().count());
        self.query.extend(text.chars().filter(|c| !c.is_control()).take(room));
        self.search();
    }
}

/// Of the light behind the open tab.
fn place_of(tab: Tab) -> f64 {
    if tab == Tab::Clips { 100.0 } else { 0.0 }
}

pub struct Pocket {
    /// When the button goes. `None` once it has.
    until: Option<Instant>,
    /// The last one was a screenshot, not a text.
    screenshot: bool,
    button: Option<Face>,
    window: Option<Face>,
    pop: Pop,
    window_pop: Pop,
    x: Spring,
    spot: Option<Spot>,
    /// Where the island was in the taskbar and how high, for while a card is open above it.
    own: Option<(Span, f64)>,
    /// It was out of sight, and comes back whole.
    away: bool,
    /// Answers for the open window. Late ones have nowhere to go.
    open: Option<(Sender<Heard>, Receiver<Heard>)>,
    contents: Option<Contents>,
    close_at: Option<Instant>,
    /// Whether the pointer has come to the window.
    came: bool,
    /// What was pressed, and where. `None` in it is the button.
    pressed: Option<(Option<Part>, (f64, f64))>,
}

impl Default for Pocket {
    fn default() -> Self {
        Self {
            until: None,
            screenshot: false,
            button: None,
            window: None,
            pop: Pop::button(),
            window_pop: Pop::window(),
            x: slide(),
            spot: None,
            own: None,
            away: false,
            open: None,
            contents: None,
            close_at: None,
            came: false,
            pressed: None,
        }
    }
}

impl Pocket {
    /// Something was copied or captured.
    fn renew(&mut self, now: Instant, screenshot: bool) {
        self.until = Some(now + STAYS);
        self.screenshot = screenshot;
        self.redraw();
    }

    /// Nothing that goes in it is kept any more.
    fn end(&mut self) {
        self.until = None;
        self.close();
    }

    pub fn idle(&self) -> bool {
        self.until.is_none() && self.button.is_none() && self.window.is_none() && self.contents.is_none()
    }

    /// When it next has something to do by itself. The open window holds back the end.
    pub fn next(&self) -> [Option<Instant>; 2] {
        [self.until.filter(|_| self.contents.is_none()), self.close_at]
    }

    pub fn windows(&self) -> impl Iterator<Item = HWND> {
        [&self.button, &self.window].into_iter().flatten().map(|f| f.window.0)
    }

    pub fn redraw(&mut self) {
        for face in [&mut self.button, &mut self.window].into_iter().flatten() {
            face.drawn = None;
        }
    }

    /// Shows that tab once what's in it is heard there. Answers for another tab have nowhere to go from then on.
    fn read(&mut self, tab: Tab, now: Instant) -> Sender<Heard> {
        let answers = channel();
        let hears = answers.0.clone();
        if self.open.replace(answers).is_none() {
            (self.close_at, self.came) = (Some(now + COMES), false);
        }
        match &mut self.contents {
            Some(contents) => contents.turn_to(tab),
            None => self.contents = Some(Contents::new(tab)),
        }
        self.redraw();
        hears
    }

    /// The window goes back into the button. What's in it goes once it's out of sight.
    pub fn close(&mut self) {
        (self.open, self.close_at) = (None, None);
        if let Some(contents) = &mut self.contents {
            contents.hot = None;
            contents.pointer = None;
            (contents.keys, contents.first) = (false, false);
            // Also from the other tab, where the keyboard can still be.
            if let Some(face) = self.window.as_ref().filter(|_| !contents.typed_before.is_invalid()) {
                face.window.give_back(contents.typed_before);
            }
        }
        self.redraw();
    }

    fn hear(&mut self, scale: f64) {
        while let Some((hears, Ok(heard))) = self.open.as_ref().map(|o| (&o.0, o.1.try_recv())) {
            let Some(contents) = &mut self.contents else { return };
            match heard {
                Heard::Pocket(files, clips) => {
                    if !files.is_empty() {
                        moving::read_thumbnails(files.clone(), (PICTURE.0 * scale).round() as usize, hears.clone());
                    }
                    contents.pictures = files.iter().map(|_| None).collect();
                    (contents.files, contents.clips, contents.waits) = (files, clips, false);
                    contents.search();
                }
                Heard::Thumbnail(file, (size, pixels)) => {
                    if let Some(i) = contents.files.iter().position(|f| *f == file) {
                        contents.pictures[i] = Picture::new(size, pixels);
                    }
                }
                _ => {}
            }
            self.redraw();
        }
    }

    fn by_key(&self) -> bool {
        self.contents.as_ref().is_some_and(|c| c.by_key)
    }

    /// A shortcut was pressed. On the tab that's open it closes the window. Says whether to show that tab.
    fn shortcut(&mut self, tab: Tab) -> bool {
        let shown = self.open.is_some() && self.contents.as_ref().is_some_and(|c| c.tab == tab);
        if shown {
            self.close();
        }
        !shown
    }

    /// Makes the window for a shortcut, at its place and still unseen, so the keyboard can be taken at once.
    fn appear(&mut self, spot: Spot, music: Option<&NowPlaying>) {
        // With no button, nothing has moved this along.
        if self.pop.gone() {
            self.x.snap(spot.x);
        }
        self.spot = Some(spot);
        if let Some(contents) = &mut self.contents {
            contents.by_key = true;
        }
        self.show_window(spot, music);
    }

    /// Out of sight at once, with what's in it.
    fn put_away(&mut self) {
        self.close();
        self.drop_window();
        self.drop_button();
    }

    fn drop_window(&mut self) {
        self.window_pop.stow();
        (self.window, self.contents) = (None, None);
    }

    fn drop_button(&mut self) {
        self.pop.stow();
        self.button = None;
        // The window can still be in use.
        self.pressed = self.pressed.filter(|p| p.0.is_some());
        self.away = self.until.is_some();
    }

    /// Moves everything along and shows it. No spot means that nothing may show. Says whether it needs another frame.
    pub fn step(&mut self, now: Instant, gap: f64, spot: Option<Spot>, music: Option<&NowPlaying>, lively: bool) -> bool {
        if self.close_at.is_some_and(|at| now >= at) {
            self.close();
        }
        if self.contents.is_none() && self.until.is_some_and(|at| now >= at) {
            self.end();
        }
        let Some(spot) = spot else {
            self.put_away();
            return false;
        };
        if self.contents.is_some() && self.spot.is_some_and(|s| s.scale != spot.scale) {
            // Another screen, or another size of the island.
            self.close();
            self.drop_window();
        }
        self.hear(spot.scale);
        self.step_button(gap, spot, music, lively);
        self.step_window(gap, spot, music, lively);
        if self.until.is_none() && self.button.is_none() && self.contents.is_none() {
            *self = Self { own: self.own, ..Self::default() };
        }
        let inside = self.contents.as_ref().is_some_and(|c| !c.scroll.settled() || !c.on.settled());
        !self.pop.gone() && (self.pop.moving() || !self.x.settled()) || self.window_pop.moving() || self.window.is_some() && inside
    }

    fn step_button(&mut self, gap: f64, spot: Spot, music: Option<&NowPlaying>, lively: bool) {
        let before = self.spot.replace(spot);
        if !spot.shows {
            return self.drop_button();
        }
        let comes = self.until.is_some() && spot.out;
        // At another side it pops up anew, as sliding there would take it across the island.
        let same = |b: Spot| (b.side, b.docked) == (spot.side, spot.docked) && b.out >= spot.out;
        if self.pop.gone() || comes && !before.is_some_and(same) {
            self.pop.stow();
            self.x.snap(spot.x);
        }
        if self.x.target != spot.x {
            // Making room is springy, closing up isn't, as with Smooth's pills.
            let grows = (spot.x > self.x.target) == (spot.side == Side::Right);
            let (omega, damping) = if grows { (15.0, 0.78) } else { (19.0, 1.0) };
            self.x.configure(TAU / omega, damping);
            self.x.target = spot.x;
        }
        if comes {
            self.pop.enter();
            if std::mem::take(&mut self.away) {
                self.pop.rest();
            }
        } else {
            self.pop.leave();
            // One opened by a shortcut doesn't need the button.
            if !self.by_key() {
                self.close();
            }
        }
        if lively {
            self.pop.step(gap);
            self.x.step(gap);
            if self.x.settled() {
                self.x.snap(spot.x); // exactly, so it's sharp
            }
        } else {
            if comes { self.pop.rest() } else { self.pop.stow() }
            self.x.snap(spot.x);
        }
        // The island pushes it along.
        match spot.touches {
            Some(at) if spot.side == Side::Right => self.x.value = self.x.value.max(at),
            Some(at) => self.x.value = self.x.value.min(at),
            None => {}
        }
        if self.pop.gone() {
            self.drop_button();
            self.away = false;
            return;
        }
        self.show_button(spot, music);
    }

    fn show_button(&mut self, spot: Spot, music: Option<&NowPlaying>) {
        let size = spot.size / spot.unit;
        let room = size + 2.0 * AROUND + 2.0;
        let Some(face) = Face::ready(&mut self.button, (room, room), spot.unit) else { return };
        let (grown, aside, down, shows) = spot.carried;
        let (left, top) = (self.x.value + aside - spot.size / 2.0, spot.y + down - spot.size / 2.0);
        face.area = (left, top, spot.unit);
        let around = AROUND * spot.unit;
        let (corner, at) = whole(left - around, top - around);
        let look = Look { lit: face.inside, ..spot.look };
        let pop = self.pop.scale();
        let zoom = (pop * grown).max(0.01);
        let rise = if spot.from_bottom { 1.0 } else { -1.0 } * self.pop.away() * spot.unit;
        let drawn = Drawn { at, zoom, rise, docked: spot.docked, on_light: look.on_light, smooth: look.smooth, colour: colour(music), inside: (0.0, 0.0) };
        if face.changes(drawn) {
            let canvas = &mut face.canvas;
            canvas.clear((0.0, 0.0));
            canvas.place(at.0 + around, at.1 + around, 1.0);
            // Unseen, for the pointer: pressed or risen, it would slip away from under it.
            canvas.fill(Rect { x: 0.0, y: 0.0, w: size, h: size }, 0.0, 0x0100_0000, 1.0);
            // It pops up from the edge of the screen it's at, and is carried around its middle.
            let half = spot.size / 2.0;
            let above = if spot.from_bottom { spot.size * (1.0 - pop) } else { 0.0 } + rise;
            canvas.place(at.0 + around + half * (1.0 - zoom), at.1 + around + half + (above - half) * grown, zoom);
            draw::button(canvas, look, music, size, spot.radius, self.screenshot);
        }
        face.present(corner, self.pop.opacity() * shows);
    }

    fn step_window(&mut self, gap: f64, spot: Spot, music: Option<&NowPlaying>, lively: bool) {
        let Some(contents) = &mut self.contents else { return };
        let is_open = self.open.is_some();
        // Unseen until it's read. Turning to the other tab, it stays.
        let comes = is_open && (!contents.waits || !self.window_pop.gone());
        if comes { self.window_pop.enter() } else { self.window_pop.leave() }
        if lively {
            self.window_pop.step(gap);
        } else if comes {
            self.window_pop.rest();
        } else {
            self.window_pop.stow();
        }
        for spring in [&mut contents.scroll, &mut contents.on] {
            if lively { spring.step(gap) } else { spring.snap(spring.target) }
            if spring.settled() {
                spring.snap(spring.target); // exactly, so its rows are sharp
            }
        }
        if let Some(at) = contents.pointer.filter(|_| !contents.scroll.settled()) {
            // Something else is under the pointer now.
            let hot = self.under(Which::Window, at).flatten();
            self.set_hot(hot);
        }
        if self.window_pop.gone() {
            if !is_open {
                self.drop_window();
            }
            return;
        }
        self.show_window(spot, music);
    }

    fn show_window(&mut self, spot: Spot, music: Option<&NowPlaying>) {
        let Some(contents) = &mut self.contents else { return };
        let (w, h) = contents.shows().size();
        let room = (w * SWINGS + 2.0, h * SWINGS + 2.0);
        let Some(face) = Face::ready(&mut self.window, room, spot.scale) else { return };
        let (w, h) = (w * spot.scale, h * spot.scale);
        let (left, top, from, above) = *contents.at.get_or_insert_with(|| {
            let (left, top, above) = window_at((self.x.value, spot.y), spot.size, (w, h), spot.screen, GAP * spot.scale);
            (left.round(), top.round(), self.x.value.clamp(left, left + w), above)
        });
        let zoom = self.window_pop.scale().clamp(0.01, SWINGS);
        let away = self.window_pop.away() * spot.scale;
        let left = from - (from - left) * zoom;
        let top = if above { top + h * (1.0 - zoom) + away } else { top - away };
        face.area = (left, top, spot.scale * zoom);
        let (corner, at) = whole(left, top);
        // It lies over the taskbar, as the island's cards do.
        let look = Look { docked: 0.0, lit: false, ..spot.look };
        let drawn = Drawn { at, zoom, rise: 0.0, docked: false, on_light: look.on_light, smooth: look.smooth, colour: colour(music), inside: (contents.scroll.value, contents.on.value) };
        if face.changes(drawn) {
            face.canvas.clear((0.0, 0.0));
            face.canvas.place(at.0, at.1, zoom);
            let view = PocketView {
                shows: contents.shows(),
                on: contents.on.value / 100.0,
                pictures: &contents.pictures,
                texts: &contents.cards,
                query: &contents.query,
                typing: contents.keys && contents.tab == Tab::Clips,
                hot: contents.hot,
                chosen: contents.chosen.map(|i| contents.part(i)),
                copied: contents.copied,
            };
            draw::window(&mut face.canvas, look, music, &view);
        }
        face.present(corner, self.window_pop.opacity());
    }

    // ---------- The pointer ----------

    fn face(&mut self, which: Which) -> Option<&mut Face> {
        match which {
            Which::Button => self.button.as_mut(),
            Which::Window => self.window.as_mut(),
        }
    }

    /// `None` if that message isn't for one of its windows, or nothing special.
    fn on_message(&mut self, message: &MSG, now: Instant) -> Option<Act> {
        let which = [Which::Button, Which::Window].into_iter().find(|&w| self.face(w).is_some_and(|f| f.window.0 == message.hwnd))?;
        // On the screen, as the window may have moved since.
        let at = (f64::from(message.pt.x), f64::from(message.pt.y));
        Some(match message.message {
            WM_MOUSEMOVE => {
                if let Some(face) = self.face(which) {
                    face.track();
                }
                self.pointer(which, true, now);
                self.moves(which, at, message.wParam.0 & MK_LBUTTON != 0)
            }
            WM_MOUSELEAVE => {
                if let Some(face) = self.face(which) {
                    face.tracked = false;
                }
                self.pointer(which, false, now);
                Act::Nothing
            }
            WM_LBUTTONDOWN => {
                if self.press(which, at) {
                    // SAFETY: this thread's own window; a quick drag can leave it before the pointer is seen to move.
                    unsafe { SetCapture(message.hwnd) };
                }
                Act::Nothing
            }
            WM_LBUTTONUP => {
                self.let_go(which);
                self.release(which, at)
            }
            // Never the island's, which would change the volume.
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                if which == Which::Window && message.message == WM_MOUSEWHEEL {
                    self.scroll(f64::from((message.wParam.0 >> 16) as i16) / 120.0);
                }
                Act::Nothing
            }
            WM_CHAR => self.typed(message.wParam.0 as u16),
            WM_KEYDOWN => return self.key(VIRTUAL_KEY(message.wParam.0 as u16)),
            WM_CLOSES => {
                self.close();
                Act::Nothing
            }
            WM_UNFOCUSED => {
                if self.contents.as_ref().is_some_and(|c| c.keys) {
                    self.close();
                }
                Act::Nothing
            }
            _ => return None,
        })
    }

    /// The pointer came over one of them or left it.
    fn pointer(&mut self, which: Which, inside: bool, now: Instant) {
        let Some(face) = self.face(which) else { return };
        if std::mem::replace(&mut face.inside, inside) == inside {
            return;
        }
        if which == Which::Button {
            self.pop.hover(inside);
            self.redraw();
        } else if !inside {
            self.set_hot(None);
            if let Some(contents) = &mut self.contents {
                contents.pointer = None;
            }
        }
        if self.open.is_none() {
            return;
        }
        self.came |= inside && which == Which::Window;
        let over = [&self.button, &self.window].into_iter().flatten().any(|f| f.inside);
        let keys = self.contents.as_ref().is_some_and(|c| c.keys);
        self.close_at = match (over, self.came) {
            _ if keys => None,
            (true, true) => None,
            (true, false) => Some(now + COMES),
            (false, _) => Some(now + LEAVES),
        };
    }

    fn set_hot(&mut self, hot: Option<Part>) {
        if let Some(contents) = &mut self.contents
            && std::mem::replace(&mut contents.hot, hot) != hot
        {
            self.redraw();
        }
    }

    /// What's there. The button is `Some(None)`.
    fn under(&self, which: Which, at: (f64, f64)) -> Option<Option<Part>> {
        let on = |f: &Face| ((at.0 - f.area.0) / f.area.2, (at.1 - f.area.1) / f.area.2);
        if which == Which::Window {
            let (x, y) = on(self.window.as_ref()?);
            return self.contents.as_ref().filter(|_| self.open.is_some())?.shows().under(x, y).map(Some);
        }
        let ((x, y), spot) = (on(self.button.as_ref()?), self.spot?);
        let size = spot.size / spot.unit;
        // Risen, it's a little outside its place.
        let near = -AROUND / 2.0..size + AROUND / 2.0;
        (near.contains(&x) && near.contains(&y)).then_some(None)
    }

    fn moves(&mut self, which: Which, at: (f64, f64), button_down: bool) -> Act {
        let under = self.under(which, at).flatten();
        if which == Which::Window {
            self.set_hot(under);
            if let Some(contents) = &mut self.contents {
                contents.pointer = Some(at);
            }
        }
        let Some((what, from)) = self.pressed else { return Act::Nothing };
        if !button_down {
            // It came up somewhere these windows couldn't see.
            self.let_go(which);
            self.unpress();
            return Act::Nothing;
        }
        let scale = self.spot.map_or(1.0, |s| s.scale);
        if let Some(Part::Picture(i)) = what
            && (from.0 - at.0).hypot(from.1 - at.1) >= DRAGS * scale
        {
            self.let_go(which);
            self.unpress();
            return self.contents.as_ref().and_then(|c| c.files.get(i)).map_or(Act::Nothing, |f| Act::Drag(f.clone()));
        }
        Act::Nothing
    }

    /// Says whether there's something to press.
    fn press(&mut self, which: Which, at: (f64, f64)) -> bool {
        self.pressed = self.under(which, at).map(|what| (what, at));
        if which == Which::Button && self.pressed.is_some() {
            self.pop.press(true);
        }
        self.pressed.is_some()
    }

    fn release(&mut self, which: Which, at: (f64, f64)) -> Act {
        let Some((what, _)) = self.unpress().filter(|p| self.under(which, at) == Some(p.0)) else { return Act::Nothing };
        match what {
            None if self.open.is_some() => {
                self.close();
                Act::Nothing
            }
            // On its way out it opens nothing more.
            None if self.until.is_none() => Act::Nothing,
            None => Act::Read(if self.screenshot { Tab::Screens } else { Tab::Clips }),
            Some(Part::Tab(tab)) if self.contents.as_ref().is_some_and(|c| c.tab == tab) => Act::Nothing,
            Some(Part::Tab(tab)) => Act::Read(tab),
            Some(Part::Search) => Act::Type,
            Some(Part::Text(i)) => Act::Copy(i),
            // While searching the button isn't there.
            Some(Part::Clear) => self.contents.as_ref().filter(|c| !c.waits && c.query.is_empty()).map_or(Act::Nothing, |c| Act::Clear(c.tab)),
            Some(Part::Picture(i)) => self.contents.as_ref().and_then(|c| c.files.get(i)).map_or(Act::Nothing, |f| Act::Show(f.clone())),
        }
    }

    fn unpress(&mut self) -> Option<(Option<Part>, (f64, f64))> {
        self.pop.press(false);
        self.pressed.take()
    }

    /// Scrolls that many steps of the wheel up.
    fn scroll(&mut self, steps: f64) {
        if let Some(contents) = &mut self.contents {
            // It rests on whole rows. A touchpad sends many small steps.
            let (row, rows) = if contents.tab == Tab::Screens { (PICTURE.1 + layout::GAP, 1.0) } else { (TEXT, 2.0) };
            let turned = contents.turned - steps * rows;
            contents.turned = turned.fract();
            let farthest = contents.shows().farthest();
            contents.scroll.target = (contents.scroll.target + turned.trunc() * row).clamp(0.0, farthest);
        }
    }

    // ---------- The keyboard ----------

    /// Whether the keyboard is the window's now. While it is, the pointer can go anywhere.
    fn keys(&mut self, on: bool) {
        if let Some(contents) = &mut self.contents {
            contents.keys = on;
            if on {
                self.close_at = None;
            }
            self.redraw();
        }
    }

    /// The window asked for the keyboard. `before` had it until then, or it didn't get it.
    fn took(&mut self, before: Option<HWND>) {
        let own = self.window.as_ref().map(|f| f.window.0);
        if let (Some(contents), Some(before)) = (&mut self.contents, before.filter(|&b| Some(b) != own)) {
            contents.typed_before = before;
        }
        self.keys(before.is_some());
    }

    /// A key that's no letter. `None` if it means nothing here.
    fn key(&mut self, key: VIRTUAL_KEY) -> Option<Act> {
        let contents = self.contents.as_mut().filter(|c| c.keys && self.open.is_some())?;
        if key == VK_TAB {
            return Some(Act::Turn);
        }
        let by = match (contents.tab, key) {
            (Tab::Clips, VK_UP) | (Tab::Screens, VK_LEFT) => -1,
            (Tab::Clips, VK_DOWN) | (Tab::Screens, VK_RIGHT) => 1,
            (Tab::Screens, VK_UP) => -2,
            (Tab::Screens, VK_DOWN) => 2,
            _ => return None,
        };
        contents.chosen = layout::chosen_after(contents.chosen, by, contents.count());
        if let Some(i) = contents.chosen {
            let shows = Shows { scroll: contents.scroll.target, ..contents.shows() };
            contents.scroll.target = shows.scrolled_to(i);
        }
        self.redraw();
        Some(Act::Nothing)
    }

    /// After Enter, with the thing on the clipboard: gives the keyboard back and closes. Says whether the
    /// window one was typing in has it, to be pasted into. If not, the window stays and says "Copied".
    fn hand_back(&mut self, i: usize) -> bool {
        let Some(contents) = &mut self.contents else { return false };
        let before = contents.typed_before;
        if let Some(face) = self.window.as_ref().filter(|_| !before.is_invalid()) {
            face.window.give_back(before);
            // SAFETY: a plain question.
            if unsafe { GetForegroundWindow() } == before {
                self.close();
                return true;
            }
        }
        contents.copied = Some(i);
        self.redraw();
        false
    }

    /// A letter as Windows sends it, or a key that counts as one.
    fn typed(&mut self, letter: u16) -> Act {
        const BACKSPACE: u16 = 8;
        // `key` has it.
        const TAB: u16 = 9;
        const ENTER: u16 = 13;
        const PASTE: u16 = 22;
        const ESCAPE: u16 = 27;
        const CTRL_BACKSPACE: u16 = 127;
        let Some(contents) = self.contents.as_mut().filter(|_| self.open.is_some()) else { return Act::Nothing };
        if letter == ESCAPE && contents.query.is_empty() {
            self.close();
            return Act::Nothing;
        }
        if !contents.keys || letter == TAB {
            return Act::Nothing;
        }
        if letter == ENTER {
            return contents.enter();
        }
        // The other tab has nothing to search.
        if contents.tab != Tab::Clips {
            return Act::Nothing;
        }
        let half = contents.half.take();
        match letter {
            BACKSPACE => {
                contents.query.pop();
                contents.search();
            }
            ESCAPE | CTRL_BACKSPACE => {
                contents.query.clear();
                contents.search();
            }
            PASTE => return Act::Paste,
            0xD800..0xDC00 => contents.half = Some(letter),
            // A half without its other one is no letter.
            _ => char::decode_utf16(half.into_iter().chain([letter])).flatten().for_each(|c| contents.write(c.encode_utf8(&mut [0; 4]))),
        }
        self.redraw();
        Act::Nothing
    }

    /// Gives the pointer back after a press.
    fn let_go(&mut self, which: Which) {
        if self.pressed.is_some()
            && let Some(face) = self.face(which)
        {
            // SAFETY: undoes the capture of the press.
            let _ = unsafe { ReleaseCapture() };
            // The pointer may have left meanwhile. If so, this says it at once.
            face.tracked = false;
            face.track();
        }
    }

    /// Looks where the pointer is, after a menu or a drag took the messages for a while.
    pub fn find_pointer(&mut self, now: Instant) {
        if self.idle() {
            return;
        }
        self.unpress();
        // A menu takes the keyboard, and the message about it.
        let keys = self.contents.as_ref().is_some_and(|c| c.keys);
        // SAFETY: a plain question.
        if keys && self.window.as_ref().is_some_and(|f| f.window.0 != unsafe { GetForegroundWindow() }) {
            self.close();
        }
        let mut at = POINT::default();
        // SAFETY: `at` is live.
        let over = unsafe { GetCursorPos(&mut at).map(|()| WindowFromPoint(at)) }.unwrap_or_default();
        for which in [Which::Button, Which::Window] {
            let Some(face) = self.face(which) else { continue };
            let inside = face.window.0 == over;
            face.tracked = false;
            if inside {
                face.track();
            }
            self.pointer(which, inside, now);
        }
    }
}

/// How something was last drawn.
#[derive(Clone, Copy, PartialEq)]
struct Drawn {
    at: (f64, f64),
    zoom: f64,
    rise: f64,
    docked: bool,
    on_light: bool,
    smooth: bool,
    colour: u32,
    /// How far the window is scrolled, and between its tabs.
    inside: (f64, f64),
}

/// The song's, which some themes take on.
fn colour(music: Option<&NowPlaying>) -> u32 {
    music.and_then(|m| m.song.cover.as_ref()).map_or(0, |c| c.colour)
}

/// One of the two windows, with its picture.
struct Face {
    window: Window,
    canvas: Canvas,
    /// How many units it has room for.
    room: (f64, f64),
    /// `None` if it has to be drawn again.
    drawn: Option<Drawn>,
    /// Where its picture went last, and how much of it showed.
    placed: Option<((i32, i32), u8)>,
    /// Where its units start on the screen, and how big one is.
    area: (f64, f64, f64),
    inside: bool,
    /// Windows will say when the pointer leaves.
    tracked: bool,
}

impl Face {
    /// Makes it, or gives it another size.
    fn ready(face: &mut Option<Self>, room: (f64, f64), scale: f64) -> Option<&mut Self> {
        if face.as_ref().is_none_or(|f| f.room != room || f.canvas.scale != scale) {
            let canvas = Canvas::new(room.0, room.1, scale).ok()?;
            match face {
                Some(face) => (face.canvas, face.room, face.drawn) = (canvas, room, None),
                None => {
                    let window = Window::new()?;
                    *face = Some(Self { window, canvas, room, drawn: None, placed: None, area: (0.0, 0.0, 1.0), inside: false, tracked: false });
                }
            }
        }
        face.as_mut()
    }

    /// Whether it has to be drawn for that.
    fn changes(&mut self, to: Drawn) -> bool {
        let changes = self.drawn.replace(to) != Some(to);
        if changes {
            self.placed = None;
        }
        changes
    }

    fn present(&mut self, corner: (i32, i32), opacity: f64) {
        let to = (corner, (opacity.clamp(0.0, 1.0) * 255.0) as u8);
        if self.placed.replace(to) != Some(to) {
            self.window.picture(&self.canvas, to.0, to.1);
        }
    }

    fn track(&mut self) {
        if self.tracked {
            return;
        }
        let mut track = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: self.window.0,
            ..Default::default()
        };
        // SAFETY: `track` is live and complete.
        self.tracked = unsafe { TrackMouseEvent(&mut track) }.is_ok();
    }
}

/// The whole pixel a window goes to, and the rest, which goes inside it.
fn whole(left: f64, top: f64) -> ((i32, i32), (f64, f64)) {
    ((left.floor() as i32, top.floor() as i32), (left - left.floor(), top - top.floor()))
}

/// Closed when it's dropped.
struct Window(HWND);

impl Window {
    /// In front of the rest, and unseen until it's given a picture.
    fn new() -> Option<Self> {
        // SAFETY: plain calls on the island's own thread. The class is made of what lives as long as the program, and making it again just fails.
        unsafe {
            let instance = GetModuleHandleW(None).ok()?.into();
            let class = WNDCLASSW {
                lpfnWndProc: Some(on_message),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW).ok()?,
                lpszClassName: NAME,
                ..Default::default()
            };
            RegisterClassW(&class);
            let how = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            CreateWindowExW(how, NAME, None, WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None).ok().map(Self)
        }
    }

    /// Takes the keyboard, right after a click on it. Gives whoever had it, or `None` if that failed.
    fn take_keyboard(&self) -> Option<HWND> {
        // SAFETY: this thread's own window, and plain questions.
        unsafe {
            let before = GetForegroundWindow();
            let taken = SetForegroundWindow(self.0).as_bool() && GetForegroundWindow() == self.0;
            taken.then(|| {
                let _ = SetFocus(Some(self.0));
                before
            })
        }
    }

    /// Lets the window that had it before have it again, while this one fades away.
    fn give_back(&self, to: HWND) {
        // SAFETY: plain calls, which do nothing for a window that's gone.
        unsafe {
            if GetForegroundWindow() == self.0 && to != self.0 {
                let _ = SetForegroundWindow(to);
            }
        }
    }

    fn picture(&self, canvas: &Canvas, (x, y): (i32, i32), opacity: u8) {
        let (at, from, size) = (POINT { x, y }, POINT::default(), SIZE { cx: canvas.width, cy: canvas.height });
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: opacity, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
        // SAFETY: every pointer outlives the calls, and the window is this thread's. If it fails, the last picture stays up.
        unsafe {
            let _ = UpdateLayeredWindow(self.0, None, Some(&at), Some(&size), Some(canvas.dc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA);
            let _ = ShowWindow(self.0, SW_SHOWNOACTIVATE);
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: made on this thread, and closed once.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: Windows calls this with a live window, and gets its own answer. Posting only leaves a message.
    unsafe {
        match message {
            WM_KILLFOCUS => {
                let _ = PostMessageW(Some(window), WM_UNFOCUSED, WPARAM(0), LPARAM(0));
            }
            // Alt is still held from the shortcut as the window takes the keyboard. Windows would open a
            // menu when it's let go, which freezes the island. Alt+F4 alone goes on.
            WM_SYSKEYDOWN if w.0 == usize::from(VK_F4.0) => {}
            WM_SYSKEYDOWN | WM_SYSKEYUP | WM_SYSCHAR => return LRESULT(0),
            WM_SYSCOMMAND if w.0 & 0xFFF0 == SC_KEYMENU as usize => return LRESULT(0),
            // Destroyed here, the pocket wouldn't know.
            WM_CLOSE => {
                let _ = PostMessageW(Some(window), WM_CLOSES, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(window, message, w, l)
    }
}

/// The keys that paste, as whether each goes up. First up go those that would make it something else.
fn paste_keys(held: impl Fn(VIRTUAL_KEY) -> bool) -> Vec<(VIRTUAL_KEY, bool)> {
    let spoil = [VK_LMENU, VK_RMENU, VK_LSHIFT, VK_RSHIFT, VK_LWIN, VK_RWIN].into_iter().filter(|&k| held(k));
    let paste = [(VK_CONTROL, false), (VK_V, false), (VK_V, true), (VK_CONTROL, true)];
    spoil.map(|k| (k, true)).chain(paste).collect()
}

/// Presses Ctrl+V for whoever has the keyboard.
fn paste() {
    // SAFETY: a plain question about a key.
    let keys = paste_keys(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0);
    let input = |(key, up): (VIRTUAL_KEY, bool)| {
        let mut flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
        if [VK_RMENU, VK_LWIN, VK_RWIN].contains(&key) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, dwFlags: flags, ..Default::default() } } }
    };
    let inputs: Vec<INPUT> = keys.into_iter().map(input).collect();
    // shortcut: an administrator's window takes no keys from us, and Windows doesn't say so. It's still
    // on the clipboard to paste by hand.
    // SAFETY: every one is a keyboard's, and their size is given.
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
}

impl App {
    /// A text or a screenshot that's kept.
    pub fn pocket_gets(&mut self, screenshot: bool) {
        if self.keeps && if screenshot { self.catches() } else { self.settings.keep_clips } {
            self.pocket.renew(Instant::now(), screenshot);
        }
    }

    /// The settings changed.
    pub fn pocket_follows(&mut self) {
        self.pocket.close();
        if !self.catches() && !self.settings.keep_clips {
            self.pocket.end();
        }
    }

    /// One frame of it. Says whether it needs another.
    pub fn step_pocket(&mut self, now: Instant, gap: f64) -> bool {
        if self.pocket.idle() {
            return false;
        }
        let spot = self.pocket_spot();
        let lively = self.lively();
        self.pocket.step(now, gap, spot, self.playing.as_ref(), lively)
    }

    /// Takes a message for one of its windows. Says whether it did.
    pub fn on_pocket(&mut self, message: &MSG) -> bool {
        if !self.pocket.windows().any(|w| w == message.hwnd) {
            return false;
        }
        match self.pocket.on_message(message, Instant::now()) {
            // SAFETY: the message came from PeekMessageW. Keys become letters, which come as messages of their own.
            None => unsafe {
                let _ = TranslateMessage(message);
                DispatchMessageW(message);
            },
            Some(Act::Nothing) => {}
            Some(Act::Read(tab)) => self.read_pocket(tab, false),
            Some(Act::Clear(tab)) => self.read_pocket(tab, true),
            Some(Act::Type) => self.pocket_takes_keyboard(),
            Some(Act::Turn) => {
                let other = self.pocket.contents.as_ref().map(|c| if c.tab == Tab::Screens { Tab::Clips } else { Tab::Screens });
                if let Some(tab) = other.filter(|&tab| self.pocket_keeps(tab)) {
                    self.read_pocket(tab, false);
                }
            }
            Some(Act::Send(i)) => {
                let text = self.pocket.contents.as_ref().and_then(|c| c.text(i));
                if text.is_some_and(|text| clipboard::copy_text(self.window, text).is_ok()) && self.pocket.hand_back(i) {
                    paste();
                }
            }
            Some(Act::SendFile(i, file)) => {
                if clipboard::copy_file(self.window, &file).is_ok() && self.pocket.hand_back(i) {
                    paste();
                }
            }
            Some(Act::Paste) => {
                let text = copied().unwrap_or_default();
                if let (Some(contents), Some(line)) = (&mut self.pocket.contents, text.trim_start().lines().next()) {
                    contents.write(line);
                    self.pocket.redraw();
                }
            }
            Some(Act::Copy(i)) => {
                if let Some(contents) = &mut self.pocket.contents
                    && contents.text(i).is_some_and(|text| clipboard::copy_text(self.window, text).is_ok())
                {
                    contents.copied = Some(i);
                    self.pocket.redraw();
                }
            }
            Some(Act::Show(file)) => open(&HSTRING::from(file.as_path())),
            Some(Act::Drag(file)) => {
                // If it fails, the file is just where it was.
                let _ = moving::drag_out(message.hwnd, &[file]);
                self.back_to_work();
            }
        }
        true
    }

    fn pocket_keeps(&self, tab: Tab) -> bool {
        match tab {
            Tab::Screens => self.catches(),
            Tab::Clips => self.settings.keep_clips,
        }
    }

    fn pocket_takes_keyboard(&mut self) {
        let before = self.pocket.window.as_ref().and_then(|f| f.window.take_keyboard());
        self.pocket.took(before);
    }

    /// A shortcut was pressed. Opens that tab with the keyboard, or closes it if it's the one open.
    pub fn pocket_key(&mut self, tab: Tab) {
        if self.hidden_for_app || self.place.held || !self.pocket_keeps(tab) || !self.pocket.shortcut(tab) {
            return;
        }
        self.read_pocket(tab, false);
        if let Some(contents) = &mut self.pocket.contents {
            // Before asking where it goes, which for a shortcut is never nowhere.
            contents.by_key = true;
        }
        let Some(spot) = self.pocket_spot() else { return self.pocket.close() };
        self.pocket.appear(spot, self.playing.as_ref());
        // In this same call: Windows only allows it right after the key press.
        self.pocket_takes_keyboard();
        if let Some(contents) = &mut self.pocket.contents {
            contents.first = contents.keys;
        }
    }

    /// Reads that tab's things on a thread that then ends. With `clear` only the pinned texts stay, and no screenshots.
    fn read_pocket(&mut self, tab: Tab, clear: bool) {
        if clear && tab == Tab::Screens {
            self.clear_caught();
        }
        let files = if tab == Tab::Screens && self.catches() { self.parked.caught() } else { vec![] };
        let hours = (tab == Tab::Clips && self.settings.keep_clips).then_some(self.settings.clip_hours);
        let hears = self.pocket.read(tab, Instant::now());
        let read = move || {
            let files = files.into_iter().filter(|f| f.exists()).collect();
            let clips = hours.and_then(|hours| clips::change(hours, |all| all.retain(|c| !clear || c.pinned)).ok()).unwrap_or_default();
            let _ = hears.send(Heard::Pocket(files, clips));
            post(WM_NEWS, 0, 0);
        };
        // Without one, nothing opens.
        let _ = Builder::new().name("pocket".into()).spawn(read);
    }

    /// Where the button belongs now. `None` if nothing may show.
    fn pocket_spot(&mut self) -> Option<Spot> {
        let spot = self.island_spot();
        if self.hidden_for_app || !self.pocket.by_key() || spot.is_some_and(|s| s.shows) {
            return spot;
        }
        // The taskbar is away or full. A window opened by a shortcut comes all the same, without the button.
        Some(Spot { shows: false, ..self.floating_spot() })
    }

    /// The same by the island.
    fn island_spot(&mut self) -> Option<Spot> {
        if self.hidden_for_app {
            return None;
        }
        let last = self.pocket.spot;
        if self.place.held {
            return last.map(|s| Spot { out: false, ..s });
        }
        let (shape, hides) = (self.motion.shape, self.resting().0 == Surface::Hidden);
        let in_taskbar = self.settings.edge == Edge::Taskbar && (self.among || self.taskbar.strip.is_some() && !self.taskbar.lifted);
        if in_taskbar && shape == Surface::Hidden && !hides {
            // The taskbar is away, or its buttons aren't known yet.
            return last.map(|s| Spot { shows: false, ..s });
        }
        if in_taskbar && let Some(spot) = self.spot_in_taskbar(shape, hides) {
            return spot;
        }
        self.pocket.own = None;
        Some(self.floating_spot())
    }

    /// For an island that floats, at the top or bottom of the screen.
    fn floating_spot(&self) -> Spot {
        let shape = self.motion.shape;
        let (scale, wide) = (self.canvas.scale, self.screen.width);
        let size = Surface::Clock.size().1 * scale;
        let margin = (MARGIN * scale / self.settings.size).round();
        let from_bottom = self.settings.edge != Edge::Top;
        let y = if from_bottom { self.floor() - margin - size / 2.0 } else { margin + size / 2.0 };
        let half = self.motion.size_of(shape).0 * scale / 2.0;
        // As the island keeps off the screen's sides.
        let docked = self.docked_at.filter(|_| self.settings.edge == Edge::Taskbar && shape != Surface::Hidden);
        let x = docked.unwrap_or(self.settings.x * wide).min(wide - margin - half).max(margin + half);
        let own = (shape != Surface::Hidden).then_some((x - half, x + half));
        let live = own.filter(|_| self.visible && self.place.docked.value < 0.05).map(|_| self.shown_span());
        self.spot_beside(own.ok_or(x), live, &[], (y, size, SMOOTH_GAP * scale, scale), false)
    }

    /// The same in the taskbar. `None` if there's no room in it for the island.
    fn spot_in_taskbar(&mut self, shape: Surface, hides: bool) -> Option<Option<Spot>> {
        let scale = self.pill_scale();
        let high = Surface::Clock.size().1;
        let span = |x: f64, w: f64| (x - w * scale / 2.0, x + w * scale / 2.0);
        let own = match self.docked {
            Some(x) => Some((span(x, self.motion.size_of(shape).0), if self.among { high } else { shape.size().1 })),
            None if shape == Surface::Hidden => None,
            // A card is open above it.
            None => self.docked_at.and_then(|x| self.pocket.own.or((!hides).then(|| (span(x, Surface::Clock.size().0), high)))),
        };
        self.pocket.own = own;
        let (y, taken, gap, shows) = if self.among {
            let Some(bar) = &self.bar else { return Some(None) };
            (bar.middle, bar.islands.clone(), SMOOTH_GAP * bar.height / 40.0, !self.carrier.gone())
        } else {
            let (strip, Some(buttons)) = (self.taskbar.strip?, &self.taskbar.buttons) else { return Some(None) };
            let shows = !self.taskbar.hidden(self.screen.height) || self.taskbar.slides_until.is_some();
            ((strip.top + strip.bottom) / 2.0, buttons.clone(), dock::PAD * scale, shows)
        };
        let place = match own {
            Some((span, _)) => Ok(span),
            None if hides => {
                // As much room as the button takes.
                let x = self.settings.x * self.screen.width;
                let found = if self.among { self.fit_among(Surface::Circle, x) } else {
                    let bar = (self.screen.width, 2.0 * (y - self.taskbar.strip?.top));
                    dock::fit(Surface::Circle, x, &taken, bar, scale)
                };
                Err(found?.1)
            }
            None => return None,
        };
        let live = self.docked.filter(|_| self.visible && self.place.docked.value > 0.95 && !self.carrier.moving());
        let live = live.map(|_| self.shown_span());
        let size = own.map_or(high, |o| o.1) * scale;
        let spot = self.spot_beside(place, live, &taken, (y, size, gap, scale), true);
        Some(Some(Spot { shows, carried: if self.among && shows { self.carried() } else { spot.carried }, ..spot }))
    }

    fn shown_span(&self) -> Span {
        (self.shown.0, self.shown.0 + self.shown.2)
    }

    /// Beside where the island comes to rest, or in its place. `live` is where it's seen now, on its way there.
    fn spot_beside(&self, own: Result<Span, f64>, live: Option<Span>, taken: &[Span], place: (f64, f64, f64, f64), docked: bool) -> Spot {
        let ((y, size, gap, unit), screen) = (place, (self.screen.width, self.screen.height));
        let from_bottom = self.settings.edge != Edge::Top;
        let (mut y, mut out) = (y, true);
        let (side, x, touches) = match own {
            Err(x) => (Side::Here, x, None),
            Ok(own) => {
                let (middle, live) = ((own.0 + own.1) / 2.0, live.unwrap_or(own));
                match beside(own, taken, screen.0, size, gap) {
                    Some(x) if x > middle => (Side::Right, live.1 + gap + size / 2.0, Some(live.1 + size / 2.0)),
                    Some(_) => (Side::Left, live.0 - gap - size / 2.0, Some(live.0 - size / 2.0)),
                    None => {
                        y += if from_bottom { -1.0 } else { 1.0 } * (size + gap);
                        // An open card lies there.
                        out = self.motion.size_of(self.motion.shape).1 <= Surface::Clock.size().1;
                        (Side::Above, middle, None)
                    }
                }
            }
        };
        // On whole pixels once it rests, so it's sharp.
        let whole = |middle: f64| (middle - size / 2.0).round() + size / 2.0;
        let units = size / unit;
        Spot {
            side,
            docked,
            x: whole(x),
            y: whole(y),
            size,
            touches,
            unit,
            scale: self.canvas.scale,
            radius: if docked && !self.among { DOCKED_RADIUS } else { corner_radius(units, units) },
            from_bottom,
            carried: (1.0, 0.0, 0.0, 1.0),
            out,
            shows: true,
            look: Look { docked: f64::from(docked), lit: false, ..self.look() },
            screen,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use islet_core::settings::Theme;
    use windows::Win32::System::Threading::{GR_GDIOBJECTS, GetCurrentProcess, GetGuiResources};

    const FRAME: Duration = Duration::from_millis(16);

    /// Far off every screen, so nobody sees the tests' windows. Not to the left or above, as it's kept from there.
    fn spot() -> Spot {
        let look = Look { theme: Theme::Midnight, docked: 0.0, on_light: false, lit: false, smooth: false };
        Spot {
            side: Side::Right,
            docked: false,
            x: 19_000.0,
            y: 19_000.0,
            size: 38.0,
            touches: None,
            unit: 1.0,
            scale: 1.0,
            radius: 19.0,
            from_bottom: true,
            carried: (1.0, 0.0, 0.0, 1.0),
            out: true,
            shows: true,
            look,
            screen: (20_000.0, 20_000.0),
        }
    }

    struct Try {
        pocket: Pocket,
        now: Instant,
        spot: Option<Spot>,
    }

    impl Try {
        fn new() -> Self {
            crate::draw::canvas::start().unwrap();
            Self { pocket: Pocket::default(), now: Instant::now(), spot: Some(spot()) }
        }

        fn step(&mut self) -> bool {
            self.now += FRAME;
            self.pocket.step(self.now, FRAME.as_secs_f64(), self.spot, None, true)
        }

        /// Until it stands still.
        fn rest(&mut self) {
            let mut frames = 0;
            while self.step() {
                frames += 1;
                assert!(frames < 200, "it never stops");
            }
        }

        fn wait(&mut self, time: Duration) {
            self.now += time;
            self.rest();
        }

        /// Opens it with its texts.
        fn open(&mut self) {
            self.read(Tab::Clips);
            self.rest();
        }

        /// Reads two pictures, whose files aren't there, or some texts, as the thread would.
        fn read(&mut self, tab: Tab) {
            let hears = self.pocket.read(tab, self.now);
            let clip = |text: &str, pinned| Clip { text: text.into(), copied: clips::now(), pinned };
            let (mut files, mut texts) = (vec![], vec![]);
            match tab {
                Tab::Screens => files = ["a.png", "b.png"].map(|f| PathBuf::from("no such folder").join(f)).into(),
                Tab::Clips => {
                    texts = vec![clip("one", false), clip("two", false), clip("two and one", true)];
                    texts.extend((0..60).map(|n| clip(&format!("more {n} 🎉"), false)));
                }
            }
            hears.send(Heard::Pocket(files, texts)).unwrap();
        }

        fn contents(&self) -> &Contents {
            self.pocket.contents.as_ref().unwrap()
        }

        fn write(&mut self, text: &str) {
            for letter in text.encode_utf16() {
                assert_eq!(self.pocket.typed(letter), Act::Nothing);
            }
        }

        /// The middle of something, on the screen.
        fn at(&self, part: Option<Part>) -> (Which, (f64, f64)) {
            let Some(part) = part else { return (Which::Button, (spot().x, spot().y)) };
            let (left, top, scale) = self.pocket.window.as_ref().unwrap().area;
            let (x, y, w, h) = self.contents().shows().area(part);
            (Which::Window, (left + (x + w / 2.0) * scale, top + (y + h / 2.0) * scale))
        }

        fn click(&mut self, part: Option<Part>) -> Act {
            let (which, at) = self.at(part);
            assert!(self.pocket.press(which, at));
            self.pocket.release(which, at)
        }

        /// Empty, and seen for one frame.
        fn flash(&mut self) {
            let _ = self.pocket.read(Tab::Clips, self.now).send(Heard::Pocket(vec![], vec![]));
            self.step();
            assert!(self.is_open());
        }

        fn is_open(&self) -> bool {
            self.pocket.window.is_some()
        }
    }

    #[test]
    fn the_button_comes_is_renewed_and_goes() {
        let mut t = Try::new();
        assert!(t.pocket.idle() && !t.step());
        t.pocket.renew(t.now, false);
        assert!(t.step());
        t.rest();
        let window = t.pocket.windows().next().unwrap();
        // SAFETY: plain questions about a window.
        let there = || unsafe { IsWindow(Some(window)).as_bool() };
        assert!(there() && t.pocket.pop.scale() == 1.0);
        t.wait(STAYS - Duration::from_secs(10));
        t.pocket.renew(t.now, true);
        t.wait(STAYS - Duration::from_secs(10));
        assert!(!t.pocket.idle() && there());
        t.wait(Duration::from_secs(10));
        assert!(t.pocket.idle() && !there() && t.pocket.next() == [None, None]);
    }

    #[test]
    fn the_open_window_holds_back_the_end() {
        let mut t = Try::new();
        t.pocket.renew(t.now, false);
        t.rest();
        t.open();
        assert!(t.is_open());
        t.pocket.pointer(Which::Window, true, t.now);
        t.wait(2 * STAYS);
        // Also while a taskbar that hides is away.
        t.spot = Some(Spot { shows: false, ..spot() });
        t.step();
        let (which, at) = t.at(Some(Part::Text(0)));
        assert!(t.pocket.press(which, at) && !t.step());
        assert_eq!(t.pocket.release(which, at), Act::Copy(0));
        t.spot = Some(spot());
        t.rest();
        assert!(t.is_open() && t.pocket.next() == [None, None]);
        t.pocket.pointer(Which::Window, false, t.now);
        t.wait(LEAVES / 2);
        assert!(t.is_open());
        // From one to the other in time.
        t.pocket.pointer(Which::Button, true, t.now);
        t.wait(LEAVES * 2);
        assert!(t.is_open());
        t.pocket.pointer(Which::Button, false, t.now);
        t.wait(LEAVES);
        t.rest();
        assert!(t.pocket.idle() && t.pocket.contents.is_none());
    }

    #[test]
    fn it_closes_if_the_pointer_never_comes_and_late_answers_are_dropped() {
        let mut t = Try::new();
        t.pocket.renew(t.now, false);
        t.rest();
        t.open();
        t.wait(COMES);
        assert!(!t.is_open() && t.pocket.button.is_some());
        let hears = t.pocket.read(Tab::Clips, t.now);
        t.pocket.close();
        assert!(hears.send(Heard::Pocket(vec![], vec![])).is_err());
        t.rest();
        assert!(!t.is_open());
    }

    #[test]
    fn clicks_and_drags_do_what_was_pressed() {
        let mut t = Try::new();
        t.pocket.renew(t.now, false);
        t.rest();
        assert_eq!(t.click(None), Act::Read(Tab::Clips));
        t.open();
        let file = PathBuf::from("no such folder").join("b.png");
        assert_eq!(t.click(Some(Part::Text(1))), Act::Copy(1));
        // Let go somewhere else.
        let ((which, from), (_, to)) = (t.at(Some(Part::Text(0))), t.at(Some(Part::Text(1))));
        assert!(t.pocket.press(which, from));
        assert_eq!(t.pocket.release(which, to), Act::Nothing);
        assert_eq!(t.click(Some(Part::Search)), Act::Type);
        assert_eq!(t.click(Some(Part::Tab(Tab::Clips))), Act::Nothing);
        assert_eq!(t.click(Some(Part::Tab(Tab::Screens))), Act::Read(Tab::Screens));
        t.read(Tab::Screens);
        t.rest();
        assert_eq!(t.click(Some(Part::Picture(1))), Act::Show(file.clone()));
        let (which, from) = t.at(Some(Part::Picture(1)));
        assert!(t.pocket.press(which, from));
        assert_eq!(t.pocket.moves(which, (from.0 + 4.0, from.1), true), Act::Nothing);
        assert_eq!(t.pocket.moves(which, (from.0 + 6.0, from.1), true), Act::Drag(file));
        assert_eq!(t.pocket.release(which, from), Act::Nothing);
        // The button came up out of sight.
        assert!(t.pocket.press(which, from));
        assert_eq!(t.pocket.moves(which, (from.0 + 60.0, from.1), false), Act::Nothing);
        assert!(t.pocket.pressed.is_none());
        assert_eq!(t.click(None), Act::Nothing);
        t.rest();
        assert!(!t.is_open());
    }

    #[test]
    fn clears_the_open_tab_but_not_while_searching() {
        let mut t = Try::new();
        t.pocket.renew(t.now, false);
        t.rest();
        t.open();
        assert_eq!(t.click(Some(Part::Clear)), Act::Clear(Tab::Clips));
        t.pocket.keys(true);
        t.write("two");
        t.rest();
        assert_eq!(t.click(Some(Part::Clear)), Act::Nothing);
        t.read(Tab::Screens);
        t.rest();
        assert_eq!(t.click(Some(Part::Clear)), Act::Clear(Tab::Screens));
    }

    #[test]
    fn takes_only_its_own_windows_messages() {
        let mut t = Try::new();
        t.pocket.renew(t.now, false);
        t.rest();
        t.open();
        let (_, at) = t.at(Some(Part::Text(1)));
        let window = t.pocket.window.as_ref().unwrap().window.0;
        let pt = POINT { x: at.0 as i32, y: at.1 as i32 };
        let mut says = |hwnd, message, w| t.pocket.on_message(&MSG { hwnd, message, wParam: WPARAM(w), pt, ..Default::default() }, t.now);
        assert_eq!([says(HWND::default(), WM_MOUSEMOVE, 0), says(window, WM_RBUTTONUP, 0)], [None, None]);
        assert_eq!(says(window, WM_MOUSEMOVE, 0), Some(Act::Nothing));
        // One step down, which also brings something else under the pointer.
        assert_eq!(says(window, WM_MOUSEWHEEL, (-120i16 as u16 as usize) << 16), Some(Act::Nothing));
        assert_eq!((t.contents().hot, t.contents().scroll.target), (Some(Part::Text(1)), 2.0 * TEXT));
        assert!(t.pocket.came && t.pocket.close_at.is_none());
        t.rest();
        assert!(t.contents().hot.is_some_and(|hot| hot != Part::Text(1)));
        (0..5).for_each(|_| t.pocket.scroll(-0.1));
        assert_eq!(t.contents().scroll.target, 3.0 * TEXT);
        t.pocket.scroll(-1000.0);
        t.rest();
        assert_eq!(t.contents().scroll.value, t.contents().shows().farthest());
        let leaves = MSG { hwnd: window, message: WM_MOUSELEAVE, ..Default::default() };
        assert_eq!(t.pocket.on_message(&leaves, t.now), Some(Act::Nothing));
        assert_eq!((t.contents().hot, t.pocket.close_at), (None, Some(t.now + LEAVES)));
    }

    #[test]
    fn typing_searches_and_keeps_it_open() {
        let mut t = Try::new();
        t.pocket.renew(t.now, false);
        t.rest();
        t.open();
        let shown = |t: &Try| (0..t.contents().cards.len()).map(|i| t.contents().text(i).unwrap().to_owned()).collect::<Vec<_>>();
        // Newest first, also before a pinned one.
        assert!(shown(&t).starts_with(&["one".into(), "two".into()]) && shown(&t).len() == TEXTS);
        t.write("one");
        assert_eq!(t.contents().query, "", "it hasn't the keyboard yet");
        t.pocket.keys(true);
        t.pocket.scroll(-3.0);
        t.write("ONE");
        assert_eq!(shown(&t), ["two and one", "one"]);
        assert_eq!((t.contents().scroll.value, t.pocket.typed(13)), (0.0, Act::Send(0)));
        t.pocket.pointer(Which::Window, true, t.now);
        t.pocket.pointer(Which::Window, false, t.now);
        t.wait(COMES * 2);
        assert!(t.is_open());
        // Ctrl+Backspace, then a letter in two halves, and one of them alone.
        t.write("\u{7F}59 🎉");
        assert_eq!(shown(&t), ["more 59 🎉"]);
        assert_eq!((t.pocket.typed(0xD83C), t.pocket.typed(u16::from(b'x'))), (Act::Nothing, Act::Nothing));
        // Nothing found, so nothing to copy.
        assert_eq!(t.pocket.typed(13), Act::Nothing);
        assert_eq!(t.contents().query, "59 🎉x");
        t.write("\u{8}\u{8}\u{8}\u{8}");
        assert_eq!(t.contents().query, "5");
        assert_eq!(t.pocket.typed(22), Act::Paste);
        t.write(&"y".repeat(QUERY * 2));
        assert_eq!(t.contents().query.chars().count(), QUERY);
        // Esc clears it, and then closes.
        t.write("\u{1B}");
        assert!(t.contents().query.is_empty() && shown(&t).len() == TEXTS && t.pocket.open.is_some());
        t.write("\u{1B}");
        t.rest();
        assert!(!t.is_open() && t.pocket.contents.is_none());
        // So does losing the keyboard.
        t.open();
        t.pocket.keys(true);
        let hwnd = t.pocket.window.as_ref().unwrap().window.0;
        t.pocket.on_message(&MSG { hwnd, message: WM_UNFOCUSED, ..Default::default() }, t.now);
        t.rest();
        assert!(!t.is_open());
    }

    #[test]
    fn only_the_open_tabs_things_are_there() {
        let mut t = Try::new();
        t.pocket.renew(t.now, false);
        t.rest();
        t.open();
        t.pocket.keys(true);
        t.write("one");
        let late = t.pocket.open.as_ref().unwrap().0.clone();
        // From the click on, before anything new is read.
        let hears = t.pocket.read(Tab::Screens, t.now);
        let c = t.contents();
        assert!(c.clips.capacity() + c.cards.capacity() + c.found.capacity() + c.query.capacity() == 0 && c.keys);
        assert!(late.send(Heard::Pocket(vec![], vec![])).is_err());
        t.step();
        assert!(t.is_open() && t.contents().on.value > 0.0);
        let file = PathBuf::from("a.png");
        hears.send(Heard::Pocket(vec![file.clone(), "b.png".into()], vec![])).unwrap();
        hears.send(Heard::Thumbnail(file, (2, vec![0; 4]))).unwrap();
        t.rest();
        assert!(t.contents().on.value == 0.0 && t.contents().pictures[0].is_some() && t.contents().pictures[1].is_none());
        t.read(Tab::Clips);
        assert!(t.contents().pictures.capacity() + t.contents().files.capacity() == 0);
        t.rest();
        assert!(t.contents().pictures.is_empty() && t.contents().cards.len() == TEXTS);
        t.pocket.close();
        t.rest();
        assert!(t.pocket.contents.is_none() && !t.is_open());
    }

    /// As a shortcut opens it, without taking the real keyboard.
    fn by_shortcut(t: &mut Try, tab: Tab) -> Sender<Heard> {
        assert!(t.pocket.shortcut(tab));
        let hears = t.pocket.read(tab, t.now);
        t.pocket.appear(spot(), None);
        t.pocket.took(Some(HWND::default()));
        t.pocket.contents.as_mut().unwrap().first = true;
        hears
    }

    fn texts(count: usize) -> Heard {
        Heard::Pocket(vec![], (0..count).map(|n| Clip { text: format!("text {n}"), copied: clips::now(), pinned: false }).collect())
    }

    fn pictures(count: usize) -> Heard {
        Heard::Pocket((0..count).map(|n| PathBuf::from("no such folder").join(format!("{n}.png"))).collect(), vec![])
    }

    fn press(t: &mut Try, key: VIRTUAL_KEY, times: usize) -> Option<usize> {
        for _ in 0..times {
            assert_eq!(t.pocket.key(key), Some(Act::Nothing));
        }
        t.rest();
        t.contents().chosen
    }

    #[test]
    fn a_shortcut_opens_it_unseen_and_loses_nothing_typed() {
        let mut t = Try::new();
        let hears = by_shortcut(&mut t, Tab::Clips);
        let face = t.pocket.window.as_ref().unwrap();
        assert_eq!(face.placed.unwrap().1, 0, "there, and fully see-through");
        t.write("text 7");
        t.wait(COMES * 2);
        assert!(t.is_open() && t.pocket.button.is_none() && t.pocket.window_pop.gone());
        assert_eq!(t.pocket.next(), [None, None]);
        hears.send(texts(20)).unwrap();
        t.rest();
        assert_eq!(t.pocket.typed(13), Act::Send(0));
        assert_eq!((t.contents().query.as_str(), t.contents().chosen), ("text 7", Some(0)));
        assert_eq!(t.contents().text(0), Some("text 7"));
        assert!(t.pocket.button.is_none() && t.pocket.window_pop.opacity() == 1.0);
        // Nor does it mind where a button couldn't be.
        t.spot = Some(Spot { out: false, shows: false, ..spot() });
        t.rest();
        t.spot = Some(Spot { out: false, ..spot() });
        t.rest();
        assert!(t.is_open() && t.pocket.open.is_some());
    }

    #[test]
    fn a_shortcut_closes_its_own_tab_and_turns_to_the_other() {
        let mut t = Try::new();
        by_shortcut(&mut t, Tab::Clips).send(texts(2)).unwrap();
        t.rest();
        // The other one: it turns, and the keyboard stays.
        by_shortcut(&mut t, Tab::Screens).send(pictures(2)).unwrap();
        t.rest();
        assert!(t.contents().keys && t.contents().tab == Tab::Screens && t.contents().chosen == Some(0));
        assert!(!t.pocket.shortcut(Tab::Screens));
        t.rest();
        assert!(!t.is_open() && t.pocket.idle());
    }

    #[test]
    fn arrows_choose_a_text_or_a_picture_and_keep_it_in_sight() {
        let mut t = Try::new();
        by_shortcut(&mut t, Tab::Clips).send(texts(20)).unwrap();
        t.rest();
        assert_eq!(press(&mut t, VK_UP, 1), Some(0));
        assert_eq!((press(&mut t, VK_DOWN, 6), t.contents().scroll.value), (Some(6), 2.0 * TEXT));
        assert_eq!((press(&mut t, VK_DOWN, 30), t.contents().scroll.value), (Some(19), t.contents().shows().farthest()));
        assert_eq!((press(&mut t, VK_UP, 30), t.contents().scroll.value), (Some(0), 0.0));
        assert_eq!(t.pocket.key(VK_LEFT), None);
        // A search chooses its first result.
        press(&mut t, VK_DOWN, 3);
        t.write("text 1");
        assert_eq!(t.contents().chosen, Some(0));
        by_shortcut(&mut t, Tab::Screens).send(pictures(7)).unwrap();
        t.rest();
        assert_eq!(press(&mut t, VK_RIGHT, 1), Some(1));
        assert_eq!((press(&mut t, VK_DOWN, 2), t.contents().scroll.value), (Some(5), PICTURE.1 + layout::GAP));
        assert_eq!((press(&mut t, VK_DOWN, 5), press(&mut t, VK_RIGHT, 5)), (Some(6), Some(6)));
        assert_eq!((press(&mut t, VK_UP, 9), t.contents().scroll.value), (Some(0), 0.0));
        assert_eq!(press(&mut t, VK_LEFT, 2), Some(0));
    }

    #[test]
    fn opened_by_a_click_nothing_is_chosen_until_asked() {
        let mut t = Try::new();
        t.pocket.renew(t.now, true);
        t.rest();
        let _ = t.pocket.read(Tab::Screens, t.now).send(pictures(3));
        t.rest();
        // Without the keyboard no key does anything.
        assert_eq!((t.pocket.key(VK_RIGHT), t.pocket.typed(13), t.contents().chosen), (None, Act::Nothing, None));
        t.pocket.took(Some(HWND::default()));
        assert_eq!((t.pocket.typed(13), press(&mut t, VK_RIGHT, 1)), (Act::Nothing, Some(0)));
    }

    #[test]
    fn enter_sends_the_chosen_one_and_tab_turns() {
        let mut t = Try::new();
        by_shortcut(&mut t, Tab::Screens).send(pictures(2)).unwrap();
        t.rest();
        press(&mut t, VK_RIGHT, 1);
        let file = PathBuf::from("no such folder").join("1.png");
        assert_eq!(t.pocket.typed(13), Act::SendFile(1, file));
        // With nowhere to paste it, the window stays and says "Copied".
        assert!(!t.pocket.hand_back(1));
        assert_eq!((t.contents().copied, t.pocket.open.is_some()), (Some(1), true));
        // Tab turns, and its letter isn't written. The keyboard stays.
        assert_eq!((t.pocket.key(VK_TAB), t.pocket.typed(9)), (Some(Act::Turn), Act::Nothing));
        let _ = t.pocket.read(Tab::Clips, t.now).send(texts(3));
        t.rest();
        t.write("\t");
        assert!(t.contents().keys && t.contents().query.is_empty() && t.pocket.close_at.is_none());
        press(&mut t, VK_DOWN, 2);
        assert_eq!(t.pocket.typed(13), Act::Send(2));
        // On the pictures too, losing the keyboard closes it, and so does Alt+F4.
        for closes in [WM_UNFOCUSED, WM_CLOSES] {
            by_shortcut(&mut t, Tab::Screens).send(pictures(1)).unwrap();
            t.rest();
            let hwnd = t.pocket.window.as_ref().unwrap().window.0;
            t.pocket.on_message(&MSG { hwnd, message: closes, ..Default::default() }, t.now);
            t.rest();
            assert!(!t.is_open());
        }
    }

    #[test]
    fn alt_opens_no_menu_and_alt_f4_only_asks() {
        let mut t = Try::new();
        by_shortcut(&mut t, Tab::Clips);
        let window = t.pocket.window.as_ref().unwrap().window.0;
        let mut heard = MSG::default();
        // SAFETY: this thread's own window, which answers at once, and a message that's live.
        unsafe {
            SendMessageW(window, WM_SYSKEYUP, Some(WPARAM(usize::from(VK_MENU.0))), None);
            SendMessageW(window, WM_SYSCOMMAND, Some(WPARAM(SC_KEYMENU as usize)), None);
            SendMessageW(window, WM_CLOSE, None, None);
            assert!(IsWindow(Some(window)).as_bool());
            assert!(PeekMessageW(&mut heard, Some(window), WM_CLOSES, WM_CLOSES, PM_REMOVE).as_bool());
        }
    }

    #[test]
    fn pasting_lets_go_of_what_would_spoil_it() {
        let paste = [(VK_CONTROL, false), (VK_V, false), (VK_V, true), (VK_CONTROL, true)];
        assert_eq!(paste_keys(|_| false), paste);
        let held = paste_keys(|k| k == VK_LMENU || k == VK_RSHIFT);
        assert_eq!(held[..2], [(VK_LMENU, true), (VK_RSHIFT, true)]);
        assert_eq!(held[2..], paste);
    }

    #[test]
    fn it_steps_aside_and_comes_back() {
        let mut t = Try::new();
        t.pocket.renew(t.now, false);
        t.rest();
        // Picked up: it pops out, and in again after.
        t.spot = Some(Spot { out: false, ..spot() });
        t.rest();
        assert!(t.pocket.button.is_none() && !t.pocket.idle());
        t.spot = Some(spot());
        t.step();
        assert!(t.pocket.button.is_some() && t.pocket.pop.scale() < 1.0);
        t.rest();
        // With its taskbar it's whole at once, and the open window stays.
        t.open();
        t.spot = Some(Spot { shows: false, ..spot() });
        t.step();
        assert!(t.pocket.button.is_none() && t.is_open());
        t.spot = Some(spot());
        t.step();
        assert!(t.pocket.button.is_some() && t.pocket.pop.scale() == 1.0);
        // Nothing stays over a game.
        t.spot = None;
        assert!(!t.step() && t.pocket.windows().next().is_none() && t.pocket.contents.is_none() && !t.pocket.idle());
        t.wait(STAYS);
        assert!(t.pocket.idle());
    }

    #[test]
    fn the_island_pushes_it_along() {
        let mut t = Try::new();
        t.pocket.renew(t.now, false);
        t.rest();
        let x = spot().x;
        t.spot = Some(Spot { x: x + 60.0, touches: Some(x + 52.0), ..spot() });
        t.step();
        assert!(t.pocket.x.value >= x + 52.0);
        t.rest();
        assert_eq!(t.pocket.x.value, x + 60.0);
        // Nothing is drawn or moved while it's still.
        let face = |t: &Try| t.pocket.button.as_ref().map(|f| (f.drawn.unwrap().at, f.placed.unwrap()));
        let before = face(&t);
        assert!(!t.step() && face(&t) == before);
    }

    #[test]
    fn it_leaves_nothing_behind() {
        // SAFETY: only counts what this process has.
        let count = || unsafe { GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS) };
        let mut t = Try::new();
        let mut before = 0;
        for round in 0..300 {
            if round == 10 {
                before = count(); // fonts and such are made once
            }
            t.pocket.renew(t.now, round % 2 == 0);
            t.step();
            t.flash();
            if round % 3 == 0 {
                t.spot = None;
                t.step();
                t.spot = Some(spot());
            }
            t.pocket.end();
            t.rest();
            t.step();
            assert!(t.pocket.idle() && t.pocket.open.is_none() && t.pocket.spot.is_none(), "round {round}");
        }
        // Each round makes two windows' pictures, with two objects each. Other tests draw meanwhile.
        assert!(count() < before + 300, "{before} {}", count());
    }
}
