//! The shelf's card: files to drag out again, or what was copied.

use crate::draw::canvas::{Canvas, Picture, Rect};
use crate::draw::surfaces::{SOFT, WHITE};
use crate::draw::text::{Align, Face, ICONS, REGULAR, SEMIBOLD};
use islet_core::card::{Control, SHELF_BUTTONS};
use islet_core::shelf::{ARROW, CLIP, FILE, Part, ROW, ROW_TOP, Shows, TABS, TOP, TURN_ON};
use islet_core::state::Surface;

pub struct Tile {
    pub name: Vec<u16>,
    pub picture: Option<Picture>,
}

pub struct Card {
    pub text: Vec<u16>,
    /// "5m ago"
    pub age: Vec<u16>,
}

#[derive(Clone, Copy)]
pub struct ShelfView<'a> {
    pub shows: Shows,
    pub files: &'a [Tile],
    pub clips: &'a [Card],
    /// Something is being dragged over it.
    pub dragged: bool,
    /// The text that was just copied.
    pub copied: Option<usize>,
}

/// How big a file's picture is in its box.
pub const PICTURE: f64 = 46.0;
pub(super) const GREEN: u32 = 0xFF30_D158;
/// Behind buttons, and the same under the pointer.
const BUTTON: [u32; 2] = [0x1FFF_FFFF, 0x38FF_FFFF];

const TEXT: (Face, f32) = (REGULAR, 11.5);
/// How wide a text is on its card, and how high at most.
const FITS: (f64, f64) = (CLIP.1 - 20.0, 33.0);

/// Shortened to the two lines there are.
pub fn two_lines(canvas: &mut Canvas, text: &str) -> Vec<u16> {
    let mut letters: Vec<char> = text.chars().collect();
    let mut shown = utf16(text);
    while letters.len() > 4 && canvas.text_height(&shown, TEXT, FITS.0) > FITS.1 {
        letters.truncate(letters.len() - 3);
        shown = utf16(&format!("{}…", letters.iter().collect::<String>().trim_end_matches(['…', ' '])));
    }
    shown
}

pub(super) fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

pub fn shelf_card(canvas: &mut Canvas, view: ShelfView, hot: Option<Control>, opacity: f64) {
    let all = opacity;
    // What's there steps back while something is dragged over it.
    let opacity = if view.dragged { opacity * 0.18 } else { opacity };
    let shows = view.shows;
    let is_hot = |part| hot == Some(Control::Shelf(part));
    let along_top = |from: f64, to: f64| Rect { x: from, y: TOP - 12.0, w: to - from, h: 24.0 };

    canvas.fill(along_top(TABS[0].1, TABS[1].2), 12.0, 0x14FF_FFFF, opacity);
    for (part, from, to) in TABS {
        let (name, count, on) = match part {
            Part::Files => ("Shelf", shows.files, !shows.on_clips),
            _ => ("Clipboard", shows.clips, shows.on_clips),
        };
        if on || is_hot(part) {
            canvas.fill(along_top(from, to), 12.0, if on { 0x33FF_FFFF } else { 0x1AFF_FFFF }, opacity);
        }
        let name = if count > 0 { format!("{name} {count}") } else { name.into() };
        canvas.text(&utf16(&name), (SEMIBOLD, 12.0), along_top(from, to), Align::Centre, if on { WHITE } else { SOFT }, opacity);
    }
    for &(part, from, to) in shows.buttons() {
        let name = match part {
            Part::DragAll => "Drag all",
            Part::SearchAll => "Search all",
            _ => "Clear",
        };
        canvas.fill(along_top(from, to), 12.0, BUTTON[usize::from(is_hot(part))], opacity);
        canvas.text(&utf16(name), (SEMIBOLD, 11.5), along_top(from, to), Align::Centre, WHITE, opacity);
    }

    let row = Rect { x: ROW.0 - 6.0, y: ROW_TOP - 7.0, w: ROW.1 - ROW.0 + 12.0, h: 84.0 };
    canvas.clip(row, 8.0);
    canvas.text_between(Some((row.x, row.x + row.w)));
    if shows.on_clips { clips(canvas, view, hot, opacity) } else { files(canvas, view, hot, opacity) }
    canvas.text_between(None);
    let arrows = [(Part::Back, ARROW.1, 0xE76B), (Part::Forward, 380.0 - ARROW.1, 0xE76C)];
    for ((part, middle, icon), more) in arrows.into_iter().zip(shows.more()) {
        if more {
            let area = Rect { x: middle - ARROW.0 / 2.0, y: ARROW.2 - ARROW.0 / 2.0, w: ARROW.0, h: ARROW.0 };
            canvas.fill(area, ARROW.0 / 2.0, if is_hot(part) { 0xFF48_484A } else { 0xE62C_2C2E }, opacity);
            canvas.text(&[icon], (ICONS, 9.0), area, Align::Centre, WHITE, opacity);
        }
    }

    if view.dragged {
        let zone = Rect { x: 10.0, y: 10.0, w: 360.0, h: 116.0 };
        canvas.clip(Rect { x: 0.0, y: 0.0, w: 380.0, h: 136.0 }, 0.0);
        canvas.fill(zone, 16.0, 0xC70C_0C0E, all);
        canvas.shade(zone, 16.0, true, &[(0.0, 0x99FF_FFFF), (1.0, 0x99FF_FFFF)], Some(1.5), all);
        canvas.text(&[0xE896], (ICONS, 20.0), Rect { y: 34.0, h: 28.0, ..zone }, Align::Centre, WHITE, all);
        canvas.text(&utf16("Keep on the shelf"), (SEMIBOLD, 13.0), Rect { y: 70.0, h: 20.0, ..zone }, Align::Centre, WHITE, all);
    }
}

fn message(canvas: &mut Canvas, text: &str, y: f64, opacity: f64) {
    let area = Rect { x: ROW.0, y, w: ROW.1 - ROW.0, h: 20.0 };
    canvas.text(&utf16(text), (REGULAR, 12.5), area, Align::Centre, SOFT, opacity);
}

fn files(canvas: &mut Canvas, view: ShelfView, hot: Option<Control>, opacity: f64) {
    if view.files.is_empty() {
        return message(canvas, "Drag files onto the island to keep them here.", 74.0, opacity);
    }
    for (i, file) in view.files.iter().enumerate() {
        let left = view.shows.left(i);
        if left + FILE.0 < ROW.0 - 6.0 || left > ROW.1 + 6.0 {
            continue;
        }
        let part = |part| hot == Some(Control::Shelf(part));
        let (over, removes) = (part(Part::File(i)), part(Part::RemoveFile(i)));
        let area = Rect { x: left + 6.0, y: ROW_TOP, w: FILE.1, h: FILE.1 };
        canvas.fill(area, 12.0, if over || removes { 0x30FF_FFFF } else { 0x1CFF_FFFF }, opacity);
        let inset = (FILE.1 - PICTURE) / 2.0;
        match &file.picture {
            Some(picture) => {
                let inside = Rect { x: area.x + inset, y: area.y + inset, w: PICTURE, h: PICTURE };
                canvas.picture(picture, inside, opacity);
            }
            None => canvas.text(&[0xE8A5], (ICONS, 20.0), area, Align::Centre, SOFT, opacity),
        }
        let name = Rect { x: left, y: ROW_TOP + FILE.1 + 4.0, w: 68.0, h: 16.0 };
        canvas.text(&file.name, (REGULAR, 10.5), name, Align::Centre, SOFT, opacity);
        if over || removes {
            let cross = Rect { x: area.x + FILE.1 - 9.0, y: area.y - 6.0, w: 18.0, h: 18.0 };
            canvas.fill(cross, 9.0, if removes { 0xFF6A_6A6E } else { 0xFF3A_3A3C }, opacity);
            canvas.text(&[0xE711], (ICONS, 8.0), cross, Align::Centre, WHITE, opacity);
        }
    }
}

fn clips(canvas: &mut Canvas, view: ShelfView, hot: Option<Control>, opacity: f64) {
    if !view.shows.keeps {
        message(canvas, "Clipboard history is off.", 58.0, opacity);
        let (x, y, w, h) = TURN_ON;
        let area = Rect { x, y, w, h };
        canvas.fill(area, h / 2.0, BUTTON[usize::from(hot == Some(Control::Shelf(Part::TurnOn)))], opacity);
        return canvas.text(&utf16("Turn on clipboard history"), (SEMIBOLD, 11.5), area, Align::Centre, WHITE, opacity);
    }
    if view.clips.is_empty() {
        return message(canvas, "Nothing copied yet. Text you copy shows up here.", 74.0, opacity);
    }
    for (i, clip) in view.clips.iter().enumerate() {
        let left = view.shows.left(i);
        if left + CLIP.1 < ROW.0 - 6.0 || left > ROW.1 + 6.0 {
            continue;
        }
        let area = Rect { x: left, y: ROW_TOP, w: CLIP.1, h: CLIP.2 };
        let over = hot == Some(Control::Shelf(Part::Clip(i)));
        canvas.fill(area, 12.0, if over { 0x30FF_FFFF } else { 0x1CFF_FFFF }, opacity);
        let line = Rect { x: left + 10.0, y: ROW_TOP + 8.0, w: FITS.0, h: FITS.1 };
        canvas.text(&clip.text, TEXT, line, Align::Wrapped, WHITE, opacity);
        let below = Rect { y: ROW_TOP + CLIP.2 - 22.0, h: 16.0, ..line };
        if view.copied == Some(i) {
            canvas.text(&utf16("Copied"), (SEMIBOLD, 10.5), below, Align::Left, GREEN, opacity);
        } else {
            canvas.text(&clip.age, (REGULAR, 10.5), below, Align::Left, SOFT, opacity);
        }
    }
}

/// On the other cards: opens the shelf, and says how many files are there.
pub fn shelf_button(canvas: &mut Canvas, surface: Surface, files: usize, hot: Option<Control>, opacity: f64) {
    let (x, y, size) = SHELF_BUTTONS[usize::from(surface == Surface::MusicCard)];
    let area = Rect { x: x - size / 2.0, y: y - size / 2.0, w: size, h: size };
    if hot == Some(Control::Shelf(Part::Open)) {
        canvas.fill(area, size / 2.0, 0x24FF_FFFF, opacity);
    }
    canvas.text(&[0xE8B7], (ICONS, 14.0), area, Align::Centre, if files > 0 { WHITE } else { 0x99FF_FFFF }, opacity);
    if files > 0 {
        let badge = Rect { x: x + 3.0, y: y - 13.0, w: 14.0, h: 14.0 };
        canvas.fill(badge, 7.0, 0xFF48_484A, opacity);
        canvas.text(&utf16(&files.to_string()), (SEMIBOLD, 9.0), badge, Align::Centre, WHITE, opacity);
    }
}
