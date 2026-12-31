//! The shelf on the island: what's on it, and what happens when it's used. The list itself is
//! `islet_core::shelf`'s, and what comes and goes is `watch::files`'s.

use crate::draw::canvas::Picture;
use crate::draw::shelf::{Card, PICTURE, ShelfView, Tile, two_lines};
use crate::menu::{self, Row};
use crate::watch::files::{self as moving, Dropped, Screenshots, TAKES};
use crate::watch::media::Square;
use crate::watch::notices::Notice;
use crate::{App, Heard, WM_NEWS, files, open, post, run_settings};
use islet_core::card::Control;
use islet_core::clips::{Clip, age, find, preview};
use islet_core::pages::CLIPBOARD;
use islet_core::settings::Change;
use islet_core::shelf::{Part, Shelf, Shows, as_file};
use islet_core::spring::Spring;
use islet_core::state::Surface;
use islet_shared::{clipboard, clips, local_now};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::thread::Builder;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::core::{HSTRING, Result};

/// How long it stays after the pointer left, or without it ever coming.
pub const STAYS: Duration = Duration::from_millis(450);
const WAITS: Duration = Duration::from_secs(4);
/// How many texts it shows. The Settings window has the rest.
const TEXTS: usize = 40;
/// How far the pointer moves before it drags, in units.
const DRAGS: f64 = 5.0;

pub struct Parked {
    shelf: Shelf,
    /// It was opened, and something is being dragged over it.
    pub is_open: bool,
    dragged: bool,
    on_clips: bool,
    pub scroll: Spring,
    /// For the shelf's files, in their order. Pictures only while it's open.
    tiles: Vec<Tile>,
    clips: Vec<Clip>,
    cards: Vec<Card>,
    copied: Option<usize>,
    /// Where something that can be dragged off was pressed.
    pressed: Option<(f64, f64)>,
    /// `None` if they aren't caught, or their folder isn't there.
    pub screenshots: Option<Screenshots>,
}

impl Parked {
    /// The demo has an empty one.
    pub fn new(real: bool) -> Self {
        let mut shelf = Shelf::open(files::folder().filter(|_| real).unwrap_or_default());
        if real && shelf.prune(clips::now(), true) {
            let _ = shelf.save();
        }
        let mut parked = Self {
            shelf,
            is_open: false,
            dragged: false,
            on_clips: false,
            scroll: Spring::new(0.0, 0.28, 1.0),
            tiles: vec![],
            clips: vec![],
            cards: vec![],
            copied: None,
            pressed: None,
            screenshots: None,
        };
        parked.name_tiles();
        parked
    }

    fn name_tiles(&mut self) {
        let tile = |i: &islet_core::shelf::Item| Tile { name: i.name().encode_utf16().collect(), picture: None };
        self.tiles = self.shelf.items.iter().map(tile).collect();
    }

    fn shows(&self, keeps: bool) -> Shows {
        Shows { on_clips: self.on_clips, files: self.tiles.len(), clips: self.cards.len(), keeps, scroll: self.scroll.value }
    }

    pub fn view(&self, keeps: bool) -> ShelfView<'_> {
        ShelfView { shows: self.shows(keeps), files: &self.tiles, clips: &self.cards, dragged: self.dragged, copied: self.copied }
    }

    /// The screenshots on it, newest first.
    pub fn caught(&self) -> Vec<PathBuf> {
        self.shelf.items.iter().rev().filter(|i| i.caught.is_some()).map(|i| i.path.clone()).collect()
    }

    fn forget_caught(&mut self) {
        self.shelf.items.retain(|i| i.caught.is_none());
    }

    fn has(&self, file: &PathBuf) -> bool {
        self.shelf.items.iter().any(|i| i.path == *file)
    }

    /// Saves the list after a change. If it can't be written, it still counts until the island closes.
    fn changed(&mut self) {
        let _ = self.shelf.save();
    }
}

impl App {
    fn shows(&self) -> Shows {
        self.parked.shows(self.settings.keep_clips)
    }

    /// Whether screenshots go on it.
    pub fn catches(&self) -> bool {
        self.settings.shelf && self.settings.catch_screenshots
    }

    /// Follows the settings.
    pub fn watch_shelf(&mut self) {
        let on = self.settings.shelf;
        TAKES.store(on, Ordering::Relaxed);
        if !self.catches() {
            self.parked.screenshots = None;
        } else if self.parked.screenshots.is_none() {
            self.parked.screenshots = Screenshots::watch().ok();
        }
        if !on {
            self.close_shelf();
        }
    }

    /// Whether it should show now. Once the pointer has left, it's closed.
    pub fn shelf_shows(&mut self) -> bool {
        if (self.parked.is_open || self.parked.dragged) && !self.hovering {
            self.close_shelf();
        }
        self.parked.is_open || self.parked.dragged
    }

    fn close_shelf(&mut self) {
        // Its pictures and texts are read again when it opens.
        self.parked.is_open = false;
        self.parked.dragged = false;
        self.parked.pressed = None;
        self.parked.copied = None;
    }

    /// Once it has faded away, so do its pictures and texts.
    pub fn empty_shelf(&mut self) {
        let p = &mut self.parked;
        if !p.is_open && !p.clips.is_empty() | p.tiles.iter().any(|t| t.picture.is_some()) && self.motion.opacity(Surface::Shelf) <= 0.0 {
            (p.clips, p.cards) = (vec![], vec![]);
            p.name_tiles();
        }
    }

    /// `files` for its files, or else the tab last used, if there's anything on it.
    pub fn open_shelf(&mut self, on_files: bool) {
        if !self.settings.shelf {
            return;
        }
        let p = &mut self.parked;
        // shortcut: a file on a network drive that's gone can hold this up for seconds, look on a thread if that happens.
        if p.shelf.prune(clips::now(), true) {
            p.changed();
        }
        p.name_tiles();
        p.is_open = true;
        p.dragged = false;
        p.on_clips = !on_files && self.settings.keep_clips && (p.on_clips || p.tiles.is_empty());
        p.scroll.snap(0.0);
        self.hovering = true;
        if !self.inside {
            self.wait_for_pointer = true;
            self.hover_change = Some(Instant::now() + WAITS);
        }
        let paths = self.parked.shelf.items.iter().map(|i| i.path.clone()).collect();
        moving::read_thumbnails(paths, (PICTURE * self.canvas.scale).round() as usize, self.hears.clone());
        self.read_clips();
        self.reshape();
    }

    fn read_clips(&self) {
        if self.settings.keep_clips {
            self.change_clips(|_| {});
        }
    }

    /// Changes the history on a thread that then ends, and hears what's in it.
    fn change_clips(&self, how: impl FnOnce(&mut Vec<Clip>) + Send + 'static) {
        let (hours, hears) = (self.settings.clip_hours, self.hears.clone());
        let change = move || {
            if let Ok(all) = clips::change(hours, how) {
                let shown = find(&all, "").into_iter().take(TEXTS).cloned().collect();
                let _ = hears.send(Heard::Clips(shown));
                post(WM_NEWS, 0, 0);
            }
        };
        let _ = Builder::new().name("clips".into()).spawn(change);
    }

    pub fn hear_clips(&mut self, all: Vec<Clip>) {
        let (p, canvas) = (&mut self.parked, &mut self.canvas);
        if !p.is_open {
            return;
        }
        let now = clips::now();
        let mut card = |c: &Clip| {
            let when = if c.pinned { format!("Pinned · {}", age(c.copied, now)) } else { age(c.copied, now) };
            Card { text: two_lines(canvas, &preview(&c.text, 60)), age: when.encode_utf16().collect() }
        };
        p.cards = all.iter().map(&mut card).collect();
        (p.clips, p.copied) = (all, None);
        self.scroll_shelf(0.0);
    }

    pub fn hear_thumbnail(&mut self, file: PathBuf, (size, pixels): Square) {
        let p = &mut self.parked;
        if let Some(i) = p.shelf.items.iter().position(|i| i.path == file).filter(|_| p.is_open)
            && let Some(tile) = p.tiles.get_mut(i)
        {
            tile.picture = Picture::new(size, pixels);
            self.dirty = true;
        }
    }

    // ---------- Coming in ----------

    pub fn dragged_over(&mut self, over: bool) {
        if over {
            (self.parked.dragged, self.hovering, self.hover_change) = (true, true, None);
            self.dirty = true;
            return self.reshape();
        }
        // It changes shape under the pointer, which may come right back.
        (self.inside, self.tracking, self.wait_for_pointer) = (false, false, true);
        self.hover_change = Some(Instant::now() + if self.docked_at.is_some() { WAITS } else { STAYS });
    }

    pub fn hear_dropped(&mut self, what: Option<Dropped>) {
        let shelf = &self.parked.shelf;
        let now = local_now();
        let second = now.second as u32;
        let stamp = format!("{} {:02}.{:02}.{:02}", now.date, second / 3600, second / 60 % 60, second % 60);
        // If its own file can't be written, nothing lands.
        let files = match what {
            Some(Dropped::Files(files)) => files,
            Some(Dropped::Picture(name, picture)) => shelf.keep(&name, &picture).into_iter().collect(),
            Some(Dropped::Text(text)) => {
                as_file(&text, &stamp).and_then(|(name, text)| shelf.keep(&name, text.as_bytes()).ok()).into_iter().collect()
            }
            None => vec![],
        };
        for file in files {
            self.parked.shelf.add(file, None);
        }
        self.parked.changed();
        self.inside = false;
        self.open_shelf(true);
        // Along to the newest.
        self.scroll_shelf(f64::MAX);
    }

    pub fn new_screenshots(&mut self) {
        let Some(Ok(new)) = self.parked.screenshots.as_mut().map(Screenshots::new_ones) else {
            self.parked.screenshots = None; // looked for again later
            return;
        };
        for file in new {
            moving::catch_screenshot(file, self.canvas.scale, self.hears.clone());
        }
    }

    pub fn hear_screenshot(&mut self, file: PathBuf, picture: Square) {
        if self.parked.has(&file) {
            return; // dropped there by hand meanwhile
        }
        let on_shelf = self.parked.shelf.add(file.clone(), Some(clips::now()));
        if on_shelf {
            self.parked.changed();
            self.show_files();
            self.pocket_gets(true);
        }
        self.add_notice(Notice::screenshot(file, picture, on_shelf));
    }

    /// The files changed.
    fn show_files(&mut self) {
        self.dirty = true;
        if self.parked.is_open {
            let (scroll, on_clips) = (self.parked.scroll.value, self.parked.on_clips);
            self.open_shelf(!on_clips);
            self.parked.scroll.snap(scroll);
            self.scroll_shelf(0.0);
        } else {
            self.parked.name_tiles();
        }
    }

    /// Takes the screenshots off it. Their files stay in the Screenshots folder.
    pub fn clear_caught(&mut self) {
        self.parked.forget_caught();
        self.parked.changed();
        self.show_files();
    }

    /// Now and then, for screenshots that have been there for a day, and a folder that wasn't there.
    pub fn tidy_shelf(&mut self) {
        self.watch_shelf();
        if self.keeps && self.parked.shelf.prune(clips::now(), false) {
            self.parked.changed();
            self.show_files();
        }
    }

    // ---------- Using it ----------

    pub fn shelf_under(&self, x: f64, y: f64) -> Option<Control> {
        self.shows().under(x, y).filter(|_| !self.parked.dragged).map(Control::Shelf)
    }

    /// Scrolls that many units further.
    pub fn scroll_shelf(&mut self, more: f64) {
        let farthest = self.shows().farthest();
        let scroll = &mut self.parked.scroll;
        scroll.target = (scroll.target + more).clamp(0.0, farthest);
        if !Self::animates() {
            scroll.snap(scroll.target);
        }
        self.dirty = true;
    }

    pub fn press_shelf(&mut self, part: Part) {
        match part {
            Part::Open => self.open_shelf(false),
            Part::Files | Part::Clips => {
                self.parked.on_clips = part == Part::Clips;
                self.parked.scroll.snap(0.0);
            }
            Part::Clear if self.parked.on_clips => self.change_clips(|all| all.retain(|c| c.pinned)),
            Part::Clear => {
                self.parked.shelf.clear();
                self.parked.changed();
                self.show_files();
            }
            Part::SearchAll => run_settings(&["--page", CLIPBOARD]),
            Part::File(i) => {
                if let Some(file) = self.parked.shelf.items.get(i) {
                    open(&HSTRING::from(file.path.as_path()));
                }
            }
            Part::RemoveFile(i) => {
                self.parked.shelf.remove(i);
                self.parked.changed();
                self.show_files();
            }
            Part::Clip(i) => {
                let copied = self.parked.clips.get(i).is_some_and(|c| clipboard::copy_text(self.window, &c.text).is_ok());
                self.parked.copied = copied.then_some(i);
            }
            Part::Back => self.scroll_shelf(-200.0),
            Part::Forward => self.scroll_shelf(200.0),
            Part::TurnOn => {
                if let Some((saved, _)) = files::save(Change::Set("ClipboardHistoryEnabled", true.into())) {
                    self.apply(saved);
                    self.read_clips();
                }
            }
            Part::DragAll => {}
        }
        self.dirty = true;
    }

    /// The files that would be dragged off from there.
    fn draggable(&self, control: Option<Control>) -> Vec<PathBuf> {
        let items = &self.parked.shelf.items;
        match control {
            Some(Control::Shelf(Part::File(i))) => items.get(i).map(|i| i.path.clone()).into_iter().collect(),
            Some(Control::Shelf(Part::DragAll)) => items.iter().map(|i| i.path.clone()).collect(),
            Some(Control::Notice) => self.notice.as_ref().and_then(|n| n.notice.file.clone()).into_iter().collect(),
            _ => vec![],
        }
    }

    /// Something was pressed that can be dragged off. The rest of the island is held to carry it.
    pub fn press_draggable(&mut self, at: (f64, f64)) -> bool {
        let drags = !self.draggable(self.pressed).is_empty();
        self.parked.pressed = drags.then_some(at);
        if drags {
            // SAFETY: this thread's own window; a quick drag can leave it before the pointer is seen to move.
            unsafe { SetCapture(self.window) };
        }
        drags
    }

    pub fn release_draggable(&mut self) {
        if self.parked.pressed.take().is_some() {
            // SAFETY: undoes the capture above.
            let _ = unsafe { ReleaseCapture() };
            self.track();
        }
    }

    /// Drags the files off once the pointer has moved. Nothing else happens on the island until they're let go.
    pub fn drag_moves(&mut self, to: (f64, f64), button_down: bool) -> bool {
        let Some(from) = self.parked.pressed else { return false };
        if !button_down {
            self.release_draggable();
            return false;
        }
        if (from.0 - to.0).hypot(from.1 - to.1) < DRAGS * self.canvas.scale {
            return true;
        }
        let pressed = self.pressed.take();
        let files = self.draggable(pressed);
        self.release_draggable();
        // If it fails, the files are just where they were.
        let _ = moving::drag_out(self.window, &files);
        if self.notice_until.is_some() {
            self.notice_until = Some(Instant::now() + Duration::from_secs(1));
        }
        self.back_to_work();
        true
    }

    /// A right click there. Returns whether it had a menu of its own.
    pub fn shelf_menu(&mut self, on: Option<Control>) -> Result<bool> {
        let Some(Control::Shelf(part)) = on else { return Ok(false) };
        match part {
            Part::File(i) | Part::RemoveFile(i) => {
                let Some(path) = self.parked.shelf.items.get(i).map(|i| i.path.clone()) else { return Ok(false) };
                match popup(self.window, [("\u{E8E5}", "Open"), ("\u{E838}", "Show in folder"), ("\u{E711}", "Remove from the shelf")])? {
                    1 => self.press_shelf(Part::File(i)),
                    // Explorer reads the quotes itself, and no file has one in its name.
                    2 => _ = Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn(),
                    3 => self.press_shelf(Part::RemoveFile(i)),
                    _ => {}
                }
            }
            Part::Clip(i) => {
                let Some(clip) = self.parked.clips.get(i).cloned() else { return Ok(false) };
                let pin = if clip.pinned { ("\u{E77A}", "Unpin") } else { ("\u{E718}", "Pin") };
                match popup(self.window, [("\u{E8C8}", "Copy"), pin, ("\u{E711}", "Remove")])? {
                    1 => self.press_shelf(Part::Clip(i)),
                    2 => self.change_clips(move |all| all.iter_mut().filter(|c| c.text == clip.text).for_each(|c| c.pinned = !clip.pinned)),
                    3 => self.change_clips(move |all| all.retain(|c| c.text != clip.text)),
                    _ => {}
                }
            }
            _ => return Ok(false),
        }
        self.back_to_work();
        Ok(true)
    }
}

/// Shows a small menu of icons and names at the pointer. Returns which was chosen, from 1.
fn popup(window: HWND, names: [(&'static str, &str); 3]) -> Result<usize> {
    let mut id = 0;
    menu::show(window, &names.map(|(icon, name)| {
        id += 1;
        Row { id, icon, name: name.into(), ..Row::default() }
    }))
}
