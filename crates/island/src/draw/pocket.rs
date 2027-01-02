//! What the pocket looks like: its button, and the window with the last screenshots or copied texts.

use crate::draw::canvas::{Canvas, Picture, Rect};
use crate::draw::shelf::{Card, GREEN, utf16};
use crate::draw::surfaces::{Look, NowPlaying, SOFT, WHITE, gloss, ground};
use crate::draw::text::{Align, ICONS, REGULAR, SEMIBOLD};
use islet_core::pocket::{Area, BOTTOM, CORNER, GAP, PAD, PICTURES_TOP, Part, Shows, TABS, Tab, WIDTH};
use islet_core::settings::Theme;

pub struct PocketView<'a> {
    pub shows: Shows,
    /// Where the light behind the open tab is: 0 on the first, 1 on the second.
    pub on: f64,
    /// `None` until a screenshot's picture is read.
    pub pictures: &'a [Option<Picture>],
    pub texts: &'a [Card],
    pub query: &'a str,
    /// The search has the keyboard.
    pub typing: bool,
    /// Under the pointer.
    pub hot: Option<Part>,
    /// What the arrow keys are on.
    pub chosen: Option<Part>,
    /// The text or picture that was just copied again.
    pub copied: Option<usize>,
}

/// How wide a text's age is, with some room before it.
const AGE: f64 = 52.0;
/// How far a row's light reaches past its letters.
const PAST: f64 = 6.0;
/// How much of a long search fits.
const SEEN: usize = 28;
/// The thin line round what's chosen, and how far it stands off a picture.
const CHOSEN: u32 = 0xB3FF_FFFF;
const OFF: f64 = 3.0;

/// Draws from where the canvas is placed, and doesn't clear it. `music` gives its colour, as in the island. A button `size` units wide, with a glyph for a screenshot or a text.
pub fn button(canvas: &mut Canvas, look: Look, music: Option<&NowPlaying>, size: f64, radius: f64, screenshot: bool) {
    canvas.on_light = look.on_light && look.docked > 0.5;
    ground(canvas, look, music, (size, size), radius);
    let all = Rect { x: 0.0, y: 0.0, w: size, h: size };
    if look.lit {
        // In the taskbar the ground is brighter already.
        canvas.fill(all, radius, 0x24FF_FFFF, 1.0 - look.docked);
    }
    gloss(canvas, look, (size, size), radius);
    let icon = if screenshot { 0xE722 } else { 0xE8C8 };
    canvas.text(&[icon], (ICONS, (size * 0.42) as f32), all, Align::Centre, WHITE, 1.0);
}

/// The window, as large as `view.shows.size()`, from where the canvas is placed. Doesn't clear it either.
pub fn window(canvas: &mut Canvas, look: Look, music: Option<&NowPlaying>, view: &PocketView) {
    let shows = view.shows;
    let (w, h) = shows.size();
    canvas.on_light = false;
    ground(canvas, Look { docked: 0.0, ..look }, music, (w, h), PAD + TABS / 2.0);
    tabs(canvas, view);

    let empty = match shows.tab {
        Tab::Screens => "No screenshots yet",
        Tab::Clips if view.query.is_empty() => "Nothing copied yet",
        Tab::Clips => "Nothing found",
    };
    if shows.count == 0 {
        let middle = Rect { x: PAD, y: (shows.top() + BOTTOM) / 2.0 - 12.0, w: WIDTH - 2.0 * PAD, h: 24.0 };
        canvas.text(&utf16(empty), (REGULAR, 12.0), middle, Align::Centre, SOFT, 1.0);
    }
    if shows.tab == Tab::Clips {
        search(canvas, view);
        texts(canvas, look, view);
    } else {
        for (i, picture) in view.pictures.iter().enumerate() {
            let part = Part::Picture(i);
            let chosen = view.chosen == Some(part);
            let how = (view.hot == Some(part) || chosen, chosen, view.copied == Some(i));
            thumbnail(canvas, picture.as_ref(), shows.area(part), how);
        }
    }
    canvas.clip(Rect { x: 0.0, y: 0.0, w, h }, 0.0);
    // While searching it would clear more than what shows.
    if shows.count > 0 && view.query.is_empty() {
        clear(canvas, view);
    }
}

fn clear(canvas: &mut Canvas, view: &PocketView) {
    let area = rect(view.shows.area(Part::Clear));
    let over = view.hot == Some(Part::Clear);
    let name = if view.shows.tab == Tab::Screens { "Clear screenshots" } else { "Clear copied texts" };
    canvas.fill(area, CORNER, if over { 0x24FF_FFFF } else { 0x14FF_FFFF }, 1.0);
    canvas.text(&utf16(name), (SEMIBOLD, 11.5), area, Align::Centre, if over { WHITE } else { SOFT }, 1.0);
}

fn rect((x, y, w, h): Area) -> Rect {
    Rect { x, y, w, h }
}

fn tabs(canvas: &mut Canvas, view: &PocketView) {
    let area = |tab| rect(view.shows.area(Part::Tab(tab)));
    let first = area(Tab::Screens);
    canvas.fill(Rect { w: first.w * 2.0, ..first }, TABS / 2.0, 0x14FF_FFFF, 1.0);
    canvas.fill(Rect { x: first.x + first.w * view.on, ..first }, TABS / 2.0, 0x33FF_FFFF, 1.0);
    for (tab, name) in [(Tab::Screens, "Screenshots"), (Tab::Clips, "Clipboard")] {
        let bright = view.shows.tab == tab || view.hot == Some(Part::Tab(tab));
        canvas.text(&utf16(name), (SEMIBOLD, 12.0), area(tab), Align::Centre, if bright { WHITE } else { SOFT }, 1.0);
    }
}

fn search(canvas: &mut Canvas, view: &PocketView) {
    let area = rect(view.shows.area(Part::Search));
    let over = view.typing || view.hot == Some(Part::Search);
    canvas.fill(area, CORNER, if over { 0x24FF_FFFF } else { 0x14FF_FFFF }, 1.0);
    if view.typing {
        canvas.shade(area, CORNER, true, &[(0.0, 0x66FF_FFFF), (1.0, 0x66FF_FFFF)], Some(1.0), 1.0);
    }
    canvas.text(&[0xE721], (ICONS, 11.0), Rect { x: area.x + 9.0, w: 14.0, ..area }, Align::Centre, SOFT, 1.0);
    // The end is where it's typed, so that's what shows of a long one.
    let skipped = view.query.chars().count().saturating_sub(SEEN);
    let mut shown: String = view.query.chars().skip(skipped).collect();
    if view.typing {
        shown.push('|');
    }
    let (shown, argb) = if shown.is_empty() { ("Search".into(), SOFT) } else { (shown, WHITE) };
    canvas.text(&utf16(&shown), (REGULAR, 12.0), Rect { x: area.x + 30.0, w: area.w - 36.0, ..area }, Align::Left, argb, 1.0);
}

fn texts(canvas: &mut Canvas, look: Look, view: &PocketView) {
    // Glass over something bright needs a paler green to be read.
    let green = if look.theme == Theme::Glass { 0xFFB4_F8C4 } else { GREEN };
    let (top, all) = (view.shows.top(), Rect { x: 0.0, y: 0.0, w: WIDTH, h: BOTTOM });
    canvas.clip(Rect { y: top, h: BOTTOM - top, ..all }, 0.0);
    for (i, card) in view.texts.iter().enumerate() {
        let part = Part::Text(i);
        let row = rect(view.shows.area(part));
        // Letters don't keep to the clip, so a row fades before they'd be cut.
        let cut = (top - row.y).max(row.y + row.h - BOTTOM).max(0.0);
        let shows = 1.0 - cut / GAP;
        if shows <= 0.0 {
            continue;
        }
        let lit = Rect { x: row.x - PAST, w: row.w + 2.0 * PAST, ..row };
        let chosen = view.chosen == Some(part);
        if view.hot == Some(part) || chosen {
            canvas.fill(lit, CORNER, 0x24FF_FFFF, shows);
        }
        if chosen {
            canvas.shade(lit, CORNER, true, &[(0.0, CHOSEN), (1.0, CHOSEN)], Some(1.0), shows);
        }
        canvas.text(&card.text, (REGULAR, 12.0), Rect { w: row.w - AGE, ..row }, Align::Left, WHITE, shows);
        if view.copied == Some(i) {
            canvas.text(&utf16("Copied"), (SEMIBOLD, 10.5), row, Align::Right, green, shows);
        } else {
            canvas.text(&card.age, (REGULAR, 10.5), row, Align::Right, SOFT, shows);
        }
    }
}

/// `picture` is a square as wide as the area, with the screenshot in its middle.
fn thumbnail(canvas: &mut Canvas, picture: Option<&Picture>, (x, y, w, h): Area, (over, chosen, copied): (bool, bool, bool)) {
    let (top, bottom) = (PICTURES_TOP, BOTTOM);
    let (from, to) = (y.max(top), (y + h).min(bottom));
    if to - from < 1.0 {
        return;
    }
    // On whole pixels, or the picture would be blurred.
    let scale = canvas.scale;
    let whole = |at: f64| (at * scale).round() / scale;
    let area = Rect { x: whole(x), y: whole(y), w: whole(w), h: whole(h) };
    let seen = Rect { x: 0.0, y: top, w: WIDTH, h: bottom - top };
    canvas.clip(seen, 0.0);
    canvas.fill(area, CORNER, 0x1CFF_FFFF, 1.0);
    match picture {
        Some(picture) => {
            // The clip's edge is jagged, so it's under the line below. Half scrolled away, it has square corners.
            let in_by = 0.5 / scale;
            let cut = to - from < h;
            let (from, to) = if cut { (from, to) } else { (area.y, area.y + area.h) };
            canvas.clip(Rect { x: area.x + in_by, y: from + in_by, w: area.w - in_by * 2.0, h: to - from - in_by * 2.0 }, if cut { 0.0 } else { CORNER - in_by });
            canvas.picture(picture, Rect { y: whole(y - (w - h) / 2.0), h: area.w, ..area }, 1.0);
            canvas.clip(seen, 0.0);
        }
        // Letters don't keep to the clip.
        None if to - from > h * 0.7 => canvas.text(&[0xE91B], (ICONS, 20.0), area, Align::Centre, SOFT, 0.7),
        None => {}
    }
    if over {
        canvas.fill(area, CORNER, 0x24FF_FFFF, 1.0);
    }
    let (thick, argb) = if over { (1.5, 0xE6FF_FFFF) } else { (1.0, 0x33FF_FFFF) };
    canvas.shade(area, CORNER, true, &[(0.0, argb), (1.0, argb)], Some(thick), 1.0);
    // Letters don't keep to the clip.
    if copied && to - from > h * 0.7 {
        canvas.fill(area, CORNER, 0xB000_0000, 1.0);
        canvas.text(&utf16("Copied"), (SEMIBOLD, 12.0), area, Align::Centre, WHITE, 1.0);
    }
    // A line of its own round it, as the one under the pointer has a bright edge already.
    if chosen {
        canvas.clip(Rect { y: top - OFF, h: bottom - top + 2.0 * OFF, ..seen }, 0.0);
        let round = Rect { x: area.x - OFF, y: area.y - OFF, w: area.w + 2.0 * OFF, h: area.h + 2.0 * OFF };
        canvas.shade(round, CORNER + OFF, true, &[(0.0, CHOSEN), (1.0, CHOSEN)], Some(1.0), 1.0);
    }
}

/// Shortened to the one line there is.
pub fn one_line(_canvas: &mut Canvas, text: &str) -> Vec<u16> {
    // More than ever fits, so drawing it always ends it with "…" where the room does.
    let start: String = text.trim_start().chars().take(200).collect();
    utf16(&start.split_whitespace().collect::<Vec<_>>().join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use islet_core::cover::blend;

    const OPEN: Look = Look { theme: Theme::Midnight, docked: 0.0, on_light: false, lit: false, smooth: false };

    /// Lays pictures over a wallpaper, in rows, and saves that to look at.
    fn sheet(name: &str, walls: [u32; 2], rows: &[Vec<Canvas>]) {
        const GAP: i32 = 12;
        let across = rows.iter().map(|r| r.iter().map(|c| c.width + GAP).sum::<i32>()).max().unwrap() + GAP;
        let high = |row: &Vec<Canvas>| row.iter().map(|c| c.height).max().unwrap() + GAP;
        let down = rows.iter().map(high).sum::<i32>() + GAP;
        let mut cells: Vec<u32> = (0..across * down).map(|i| blend(walls[0], walls[1], f64::from(i % across) / f64::from(across))).collect();
        let mut top = GAP;
        for row in rows {
            let mut left = GAP;
            for canvas in row {
                for (x, y) in (0..canvas.height).flat_map(|y| (0..canvas.width).map(move |x| (x, y))) {
                    let (seen, at) = (canvas.pixel(x, y), ((top + y) * across + left + x) as usize);
                    cells[at] = blend(cells[at], seen, f64::from(seen >> 24) / 255.0);
                }
                left += canvas.width + GAP;
            }
            top += high(row);
        }
        let (w, h) = (f64::from(across), f64::from(down));
        let mut all = Canvas::new(w, h, 1.0).unwrap();
        all.clear((0.0, 0.0));
        all.cells(Rect { x: 0.0, y: 0.0, w, h }, 0.0, &cells, across as usize, 1.0, 1.0);
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        all.save(&folder.join(format!("Pocket{name}.png"))).unwrap();
    }

    #[test]
    fn the_pockets_button_is_made_of_what_the_island_is() {
        crate::draw::canvas::start().unwrap();
        let taskbar = Look { docked: 1.0, ..OPEN };
        let smooth = Look { smooth: true, ..taskbar };
        let dark = [OPEN, Look { theme: Theme::Glass, ..OPEN }, Look { theme: Theme::AlbumTint, ..OPEN }, taskbar, smooth];
        let light = [taskbar, smooth].map(|look| Look { on_light: true, ..look });
        for (name, walls, looks) in [("ButtonsDark", [0xFF20_2830, 0xFF3A_3040], &dark[..]), ("ButtonsLight", [0xFFDD_E6F0, 0xFFF0_E4DC], &light[..])] {
            let mut rows = vec![];
            for (scale, size) in [(1.0, 30.0), (1.25, 30.0), (2.0, 38.0)] {
                let mut row = vec![];
                for &look in looks {
                    let radius = if look.docked > 0.0 && !look.smooth { 7.0 } else { size / 2.0 };
                    let mut middles = vec![];
                    for (lit, screenshot) in [(false, false), (true, false), (false, true)] {
                        let mut canvas = Canvas::new(size, size, scale).unwrap();
                        canvas.clear((0.0, 0.0));
                        button(&mut canvas, Look { lit, ..look }, None, size, radius, screenshot);
                        assert_eq!(canvas.pixel(0, 0), 0, "{name}: the corners are round");
                        middles.push(canvas.pixel(canvas.width / 2, canvas.height / 6));
                        row.push(canvas);
                    }
                    assert_ne!(middles[0], middles[1], "{name}: the pointer shows");
                }
                rows.push(row);
            }
            sheet(name, walls, &rows);
        }
    }

    #[test]
    fn the_pockets_window_shows_what_it_holds() {
        crate::draw::canvas::start().unwrap();
        // As they come: a wide one, a high one, a square one and one that isn't read yet.
        let shots = |scale: f64| -> Vec<Option<Picture>> {
            let size = (islet_core::pocket::PICTURE.0 * scale).round() as usize;
            let shot = |wide: f64, high: f64| {
                let inside = |at: usize, part: f64| (at as f64 + 0.5 - size as f64 / 2.0).abs() < size as f64 * part / 2.0;
                let paint = |i: usize| match (i % size, i / size) {
                    (x, y) if !inside(x, wide) || !inside(y, high) => 0,
                    (x, y) if x * 6 / size == 1 || y * 12 / size % 3 == 1 => 0xFFF4_F6FA,
                    (x, y) => blend(0xFF2F_6FD0, 0xFFE0_7A5A, (x + y) as f64 / size as f64 / 2.0),
                };
                Picture::new(size, (0..size * size).map(paint).collect())
            };
            vec![shot(1.0, 0.5625), shot(0.6, 1.0), shot(1.0, 0.4), None, shot(1.0, 0.5625)]
        };
        let mut canvas = Canvas::new(9.0, 9.0, 1.0).unwrap();
        let long = "https://github.com/Prathambist/RustedIslet/releases";
        let texts: Vec<_> = [("Meeting moved to Thursday at 14:30,\r\n\tsame room as last week", "Just now"), (long, "2m ago"), ("क्षितिज and 米津玄師 🎉", "59m ago"), ("short", "23h ago")]
            .map(|(text, age)| Card { text: one_line(&mut canvas, text), age: utf16(age) })
            .into();
        let texts: Vec<_> = texts.iter().cycle().take(8).map(|c: &Card| Card { text: c.text.clone(), age: c.age.clone() }).collect();
        let all = shots(1.5);
        let nothing = |tab| PocketView {
            shows: Shows { tab, count: 0, scroll: 0.0 },
            on: f64::from(tab == Tab::Clips),
            pictures: &[],
            texts: &[],
            query: "",
            typing: false,
            hot: None,
            chosen: None,
            copied: None,
        };
        let draw = |look: Look, scale: f64, view: PocketView| {
            let (w, h) = view.shows.size();
            let mut canvas = Canvas::new(w, h, scale).unwrap();
            canvas.clear((0.0, 0.0));
            window(&mut canvas, look, None, &view);
            assert_eq!(canvas.pixel(0, 0), 0, "the corners are round");
            canvas
        };
        let screens = |pictures, scroll| PocketView { pictures, shows: Shows { tab: Tab::Screens, count: 5, scroll }, ..nothing(Tab::Screens) };
        let clips = |scroll| PocketView { texts: &texts, shows: Shows { tab: Tab::Clips, count: 8, scroll }, ..nothing(Tab::Clips) };
        let walls = [0xFF2A_5FB8, 0xFFC0_6A58];
        for theme in [Theme::Midnight, Theme::Glass, Theme::AlbumTint, Theme::Translucent, Theme::Graphite] {
            let look = Look { theme, ..OPEN };
            let rows = [
                vec![
                    draw(look, 1.5, PocketView { hot: Some(Part::Picture(0)), ..screens(&all, 0.0) }),
                    draw(look, 1.5, PocketView { hot: Some(Part::Text(1)), copied: Some(1), ..clips(0.0) }),
                    draw(look, 1.5, PocketView { query: "meet", typing: true, ..clips(0.0) }),
                ],
                vec![
                    draw(look, 1.5, PocketView { on: 0.4, ..screens(&all, 40.0) }),
                    draw(look, 1.5, PocketView { hot: Some(Part::Clear), ..clips(10.0) }),
                    draw(look, 1.5, PocketView { query: "something longer than the search has room for", ..nothing(Tab::Clips) }),
                ],
                // What the arrow keys are on, beside the one under the pointer.
                vec![
                    draw(look, 1.5, PocketView { hot: Some(Part::Picture(1)), chosen: Some(Part::Picture(0)), ..screens(&all, 0.0) }),
                    draw(look, 1.5, PocketView { hot: Some(Part::Text(2)), chosen: Some(Part::Text(1)), typing: true, ..clips(0.0) }),
                    draw(look, 1.5, PocketView { chosen: Some(Part::Picture(2)), copied: Some(2), ..screens(&all, 0.0) }),
                ],
            ];
            sheet(&format!("{theme:?}"), walls, &rows);
        }
        let scaled = |scale| draw(OPEN, scale, clips(0.0));
        let rows = [vec![scaled(1.0), scaled(1.25), scaled(2.0)]];
        sheet("Scales", walls, &rows);
        // Nothing of a long text reaches its age.
        let canvas = &rows[0][2];
        let (_, y, w, h) = clips(0.0).shows.area(Part::Text(1));
        let gap = ((PAD + w - AGE) * 2.0) as i32;
        assert!(((y * 2.0) as i32..((y + h) * 2.0) as i32).all(|y| (gap..gap + 12).all(|x| canvas.pixel(x, y) == 0xFF00_0000)));
        // Scrolled, no letter is over the search or under the last row.
        let (still, moved) = (draw(OPEN, 1.0, clips(0.0)), draw(OPEN, 1.0, clips(10.0)));
        let rows = (0..islet_core::pocket::TEXTS_TOP as i32).chain(BOTTOM as i32..still.height);
        assert!(rows.flat_map(|y| (0..still.width).map(move |x| (x, y))).all(|(x, y)| still.pixel(x, y) == moved.pixel(x, y)));
    }

    #[test]
    fn a_pockets_text_is_one_line() {
        crate::draw::canvas::start().unwrap();
        let mut canvas = Canvas::new(9.0, 9.0, 1.0).unwrap();
        assert_eq!(one_line(&mut canvas, " \r\n a\r\n\tb  c "), utf16("a b c"));
        assert_eq!(one_line(&mut canvas, &"x".repeat(100_000)).len(), 200);
    }
}
