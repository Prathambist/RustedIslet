//! What the slides are made of: looks, type that fits, things that move onto the page, and dot formations.

use super::scenes::WIDE;
use crate::paint::{LETTERS, at, rect, rgba, utf16};
use std::f64::consts::{PI, TAU};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{PCWSTR, Result, w};
use windows_numerics::Matrix3x2;

pub const MARGIN: f64 = 26.0;
pub const SPAN: f64 = WIDE - 2.0 * MARGIN;

/// A slide's colours: flat paper, what's written on it, and one more that stands out.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub paper: u32,
    pub accent: u32,
    pub ink: u32,
}

const fn look(paper: u32, accent: u32, ink: u32) -> Look {
    Look { paper: 0xFF00_0000 | paper, accent: 0xFF00_0000 | accent, ink: 0xFF00_0000 | ink }
}

pub const NIGHT: Look = look(0x121212, 0xC6F432, 0xFFFFFF);
pub const BUBBLEGUM: Look = look(0xFF4F9A, 0x2A0B5E, 0x2A0B5E);
pub const CREAM: Look = look(0xF4EBDD, 0xFF5A1F, 0x121212);
pub const COBALT: Look = look(0x2340FF, 0xFFE14D, 0xFFFFFF);
pub const LIME: Look = look(0xC6F432, 0x121212, 0x121212);
pub const FOREST: Look = look(0x0E5C4A, 0xFFB3D9, 0xFFFFFF);
pub const TANGERINE: Look = look(0xFF6B2C, 0x2A0B5E, 0x121212);
pub const GRAPE: Look = look(0x6A2BE0, 0xC6F432, 0xFFFFFF);
pub const LOOKS: [Look; 8] = [NIGHT, BUBBLEGUM, CREAM, COBALT, LIME, FOREST, TANGERINE, GRAPE];

impl Look {
    /// The accent where letters can be read in it. Orange on cream can't, so there it's only for shapes.
    pub fn loud(self) -> u32 {
        if self == CREAM { self.ink } else { self.accent }
    }
}

// Easing, all from 0 to 1.

pub fn out5(p: f64) -> f64 {
    1.0 - (1.0 - p.clamp(0.0, 1.0)).powi(5)
}

pub fn out3(p: f64) -> f64 {
    1.0 - (1.0 - p.clamp(0.0, 1.0)).powi(3)
}

/// Goes a little past and comes back.
pub fn back(p: f64) -> f64 {
    let q = p.clamp(0.0, 1.0) - 1.0;
    1.0 + 2.70158 * q * q * q + 1.70158 * q * q
}

/// "48,214"
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "1 play", "2,000 plays"
pub fn plural(n: u64, of: &str) -> String {
    format!("{} {of}{}", thousands(n), if n == 1 { "" } else { "s" })
}

/// How a block of letters is set.
#[derive(Clone, Copy, PartialEq)]
pub enum Face {
    /// Enormous things: condensed, heavy, lines close.
    Huge,
    /// Names and headings.
    Bold,
    /// Running words.
    Plain,
}

pub struct Type {
    pub write: IDWriteFactory,
    pub family: PCWSTR,
}

/// A laid out block and how much room it takes.
#[derive(Clone)]
pub struct Block {
    pub layout: IDWriteTextLayout,
    /// The widest line.
    pub w: f64,
    pub h: f64,
    /// The size it came to.
    pub size: f64,
}

#[derive(Clone, Copy)]
pub struct Style {
    pub face: Face,
    pub size: f64,
    /// It shrinks no further than this, and is cut with "…" after that.
    pub least: f64,
    pub lines: u32,
    pub tall: f64,
    pub centre: bool,
}

pub const fn style(face: Face, size: f64, lines: u32) -> Style {
    // Running words shrink little before they're cut, so they stay readable.
    let least = if matches!(face, Face::Plain) { size * 0.8 } else { size * 0.5 };
    Style { face, size, least, lines, tall: 1e4, centre: false }
}

impl Style {
    pub const fn least(self, least: f64) -> Self {
        Self { least, ..self }
    }

    pub const fn tall(self, tall: f64) -> Self {
        Self { tall, ..self }
    }

    pub const fn centred(self) -> Self {
        Self { centre: true, ..self }
    }
}

impl Type {
    fn layout(&self, text: &str, style: Style, size: f64, width: f64) -> Result<IDWriteTextLayout> {
        let (weight, stretch) = match style.face {
            Face::Huge => (DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STRETCH_CONDENSED),
            Face::Bold => (DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STRETCH_SEMI_CONDENSED),
            Face::Plain => (DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_FONT_STRETCH_NORMAL),
        };
        // Scripts with marks above and below need more room between lines than capitals do.
        let latin = text.chars().all(|c| c < '\u{590}' || ('\u{2000}'..'\u{2100}').contains(&c));
        let (apart, base) = match (latin, style.face) {
            (true, Face::Huge) => (0.94, 0.8),
            (true, _) => (1.16, 0.92),
            (false, _) => (1.36, 1.04),
        };
        // SAFETY: the names are constants, the text is copied into the layout, and every object is live.
        unsafe {
            let format = self.write.CreateTextFormat(
                self.family,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                stretch,
                size as f32,
                w!("en-gb"),
            )?;
            let layout = self.write.CreateTextLayout(&utf16(text), &format, width as f32, 4000.0)?;
            if style.centre {
                layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            }
            layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, (apart * size) as f32, (base * size) as f32)?;
            Ok(layout)
        }
    }

    fn measure(layout: &IDWriteTextLayout) -> Result<DWRITE_TEXT_METRICS> {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: only `metrics` is written, and it's live.
        unsafe { layout.GetMetrics(&mut metrics)? };
        Ok(metrics)
    }

    /// The largest the words can be and stay in the width, the lines and the height.
    pub fn fit(&self, text: &str, width: f64, style: Style) -> Result<Block> {
        let block = |layout: IDWriteTextLayout, m: DWRITE_TEXT_METRICS, size| {
            Block { layout, w: f64::from(m.width), h: f64::from(m.height), size }
        };
        let fits = |m: &DWRITE_TEXT_METRICS| m.lineCount <= style.lines && f64::from(m.height) <= style.tall;
        let mut size = style.size;
        while size > style.least {
            let layout = self.layout(text, style, size, width)?;
            let m = Self::measure(&layout)?;
            // SAFETY: a live layout. This is the width of its longest word.
            let word = f64::from(unsafe { layout.DetermineMinWidth()? });
            if fits(&m) && word <= width && f64::from(m.width) <= width + 0.5 {
                return Ok(block(layout, m, size));
            }
            size = (size * 0.93).max(style.least);
        }
        // At its smallest, words may break, and what still doesn't fit is cut.
        let size = style.least;
        let chars: Vec<char> = text.chars().collect();
        let tried = |keep: usize| -> Result<(IDWriteTextLayout, DWRITE_TEXT_METRICS)> {
            let cut: String = if keep < chars.len() {
                let kept: String = chars[..keep].iter().collect();
                format!("{}…", kept.trim_end_matches([' ', '\u{200D}']))
            } else {
                text.into()
            };
            let layout = self.layout(&cut, style, size, width)?;
            // SAFETY: a live layout of this function's own.
            unsafe { layout.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)? };
            let m = Self::measure(&layout)?;
            Ok((layout, m))
        };
        let (mut low, mut high) = (1, chars.len());
        while low < high {
            let middle = (low + high).div_ceil(2);
            if fits(&tried(middle)?.1) { low = middle } else { high = middle - 1 }
        }
        let (layout, m) = tried(low)?;
        Ok(block(layout, m, size))
    }
}

/// How something comes onto the page.
#[derive(Clone, Copy, PartialEq)]
pub enum How {
    /// Up from behind a clip.
    Rise,
    /// Down hard from larger.
    Slam,
    /// Out from its left end.
    Grow,
    Fade,
}

impl How {
    fn long(self) -> f64 {
        match self {
            Self::Rise => 0.7,
            Self::Slam => 0.52,
            Self::Grow => 0.8,
            Self::Fade => 0.4,
        }
    }
}

pub enum Art {
    Words(Block),
    /// Counts up to the number, which is set in the style that the last one fits in.
    Number { to: u64, style: Style, shown: Option<(u64, Block)> },
    /// A filled rectangle with rounded corners, or only its edge.
    Box { round: f64, edge: Option<f64> },
    /// A picture, or for what has none its two colours and initials.
    Picture { brush: Option<(ID2D1BitmapBrush1, f64)>, stand_in: Option<(u32, u32, Block)>, round: f64 },
    /// From the box's left top to its right bottom.
    Line(f64),
}

pub struct Item {
    pub art: Art,
    /// Left, top, width, height.
    pub place: [f64; 4],
    pub colour: u32,
    pub how: How,
    pub delay: f64,
}

impl Item {
    /// Draws it as it is `t` seconds in, on a page whose own transform is `page`.
    pub fn draw(
        &mut self,
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
        page: &Matrix3x2,
        type_: &Type,
        t: f64,
    ) -> Result<()> {
        let p = (t - self.delay) / self.how.long();
        // A number counts on long after it has come in.
        if p <= 0.0 {
            return Ok(());
        }
        let [x, y, w, h] = self.place;
        let mut seen = 1.0;
        let mut clip = None;
        let (mut down, mut scale, mut share) = (0.0, 1.0, 1.0);
        match self.how {
            How::Rise => {
                down = (1.0 - out5(p)) * h * 1.15;
                // Room for the letters that reach past their line.
                clip = (p < 1.0).then(|| rect(0.0, y - 10.0, WIDE, h + 18.0));
            }
            How::Slam => {
                // Wide words start less large, so they stay on the card.
                scale = 1.0 + ((WIDE - 8.0) / w - 1.0).clamp(0.06, 0.35) * (1.0 - back(p));
                seen = (p * 6.0).min(1.0);
            }
            How::Grow => share = out5(p),
            How::Fade => seen = out3(p),
        }
        let colour = |c: u32| {
            // SAFETY: a live brush of this thread, and a live colour.
            unsafe { brush.SetColor(&rgba(c, seen)) };
            brush
        };
        // SAFETY: called between BeginDraw and EndDraw with live objects; the clip is popped again and the
        // page's transform put back.
        unsafe {
            if let Some(clip) = clip {
                dc.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            }
            if scale != 1.0 {
                let centre = at(x + w / 2.0, y + h / 2.0);
                let grown = Matrix3x2::scale_around(scale as f32, scale as f32, centre);
                dc.SetTransform(&(grown * *page));
            }
            let (x, y) = (x, y + down);
            match &mut self.art {
                Art::Words(block) => dc.DrawTextLayout(at(x, y), &block.layout, colour(self.colour), LETTERS),
                Art::Number { to, style, shown } => {
                    let value = (*to as f64 * out3((t - self.delay) / 1.5)).round() as u64;
                    let value = if (t - self.delay) >= 1.5 { *to } else { value };
                    if shown.as_ref().is_none_or(|s| s.0 != value) {
                        let block = type_.fit(&thousands(value), w, *style)?;
                        *shown = Some((value, block));
                    }
                    if let Some((_, block)) = shown {
                        dc.DrawTextLayout(at(x, y), &block.layout, colour(self.colour), LETTERS);
                    }
                }
                Art::Box { round, edge } => {
                    let shape = D2D1_ROUNDED_RECT { rect: rect(x, y, w * share, h), radiusX: *round as f32, radiusY: *round as f32 };
                    match edge {
                        Some(edge) => dc.DrawRoundedRectangle(&shape, colour(self.colour), *edge as f32, None),
                        None => dc.FillRoundedRectangle(&shape, colour(self.colour)),
                    }
                }
                Art::Picture { brush: picture, stand_in, round } => {
                    let radius = *round as f32;
                    let shape = D2D1_ROUNDED_RECT { rect: rect(x, y, w, h), radiusX: radius, radiusY: radius };
                    if let Some((picture, side)) = picture {
                        let grown = (w / *side) as f32;
                        picture.SetTransform(&(Matrix3x2::scale(grown, grown) * Matrix3x2::translation(x as f32, y as f32)));
                        picture.SetOpacity(seen as f32);
                        dc.FillRoundedRectangle(&shape, &*picture);
                    } else if let Some((ring, fill, initials)) = stand_in {
                        dc.FillRoundedRectangle(&shape, colour(*fill));
                        let middle = D2D1_ELLIPSE { point: at(x + w / 2.0, y + h / 2.0), radiusX: (w * 0.36) as f32, radiusY: (w * 0.36) as f32 };
                        dc.DrawEllipse(&middle, colour(*ring), (w * 0.05) as f32, None);
                        let top = y + (h - initials.h) / 2.0;
                        dc.DrawTextLayout(at(x, top), &initials.layout, colour(0xFFFF_FFFF), LETTERS);
                    }
                }
                Art::Line(width) => {
                    let end = at(x + w * share, y + h * share);
                    dc.DrawLine(at(x, y), end, colour(self.colour), *width as f32, None);
                }
            }
            if scale != 1.0 {
                dc.SetTransform(page);
            }
            if clip.is_some() {
                dc.PopAxisAlignedClip();
            }
        }
        Ok(())
    }
}

/// One day's dot.
#[derive(Clone, Copy, Debug, Default)]
pub struct Dot {
    pub x: f64,
    pub y: f64,
    pub r: f64,
}

pub fn dot(x: f64, y: f64, r: f64) -> Dot {
    Dot { x, y, r }
}

/// The same "random" number from 0 to 1 every time.
pub fn chance(i: usize, salt: u32) -> f64 {
    let mut h = (i as u32).wrapping_mul(2_654_435_761) ^ salt.wrapping_mul(0x9E37_79B9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 13;
    f64::from(h % 10_000) / 10_000.0
}

/// Points spread evenly over a ring from `inner` to `outer` round a centre (a disc, if `inner` is 0).
pub fn sunflower(i: usize, n: usize, (cx, cy): (f64, f64), inner: f64, outer: f64) -> (f64, f64) {
    let share = (i as f64 + 0.5) / n as f64;
    let r = (inner * inner + share * (outer * outer - inner * inner)).sqrt();
    let turn = i as f64 * PI * (3.0 - 5.0_f64.sqrt());
    (cx + r * turn.cos(), cy + r * turn.sin())
}

/// A point a share of the way round a square of this half side, from its top middle.
pub fn round_square(share: f64, (cx, cy): (f64, f64), half: f64) -> (f64, f64) {
    let along = (share.rem_euclid(1.0) * 8.0 + 1.0) % 8.0;
    let side = (along / 2.0) as u32;
    let p = (along % 2.0 - 1.0) * half;
    match side {
        0 => (cx + p, cy - half),
        1 => (cx + half, cy + p),
        2 => (cx - p, cy + half),
        _ => (cx - half, cy - p),
    }
}

/// Points evenly along a line through these corners.
pub fn along(corners: &[(f64, f64)], share: f64) -> (f64, f64) {
    let long = |i: usize| (corners[i + 1].0 - corners[i].0).hypot(corners[i + 1].1 - corners[i].1);
    let mut left = share.clamp(0.0, 1.0) * (0..corners.len() - 1).map(long).sum::<f64>();
    for i in 0..corners.len() - 1 {
        let this = long(i);
        if left <= this || i == corners.len() - 2 {
            let p = if this > 0.0 { (left / this).min(1.0) } else { 0.0 };
            let (a, b) = (corners[i], corners[i + 1]);
            return (a.0 + (b.0 - a.0) * p, a.1 + (b.1 - a.1) * p);
        }
        left -= this;
    }
    corners[0]
}

/// The digits as strokes in a box 1 wide and 1 high.
fn strokes(digit: u32) -> &'static [&'static [(f64, f64)]] {
    match digit {
        0 => &[&[(0.28, 0.0), (0.72, 0.0), (1.0, 0.2), (1.0, 0.8), (0.72, 1.0), (0.28, 1.0), (0.0, 0.8), (0.0, 0.2), (0.28, 0.0)]],
        1 => &[&[(0.12, 0.22), (0.58, 0.0), (0.58, 1.0)]],
        2 => &[&[(0.0, 0.2), (0.28, 0.0), (0.72, 0.0), (1.0, 0.2), (1.0, 0.36), (0.0, 1.0), (1.0, 1.0)]],
        3 => &[&[(0.0, 0.0), (1.0, 0.0), (0.44, 0.42), (0.76, 0.44), (1.0, 0.62), (1.0, 0.8), (0.72, 1.0), (0.26, 1.0), (0.0, 0.84)]],
        4 => &[&[(0.74, 1.0), (0.74, 0.0), (0.0, 0.68), (1.0, 0.68)]],
        5 => &[&[(0.96, 0.0), (0.08, 0.0), (0.02, 0.48), (0.7, 0.42), (1.0, 0.6), (1.0, 0.8), (0.72, 1.0), (0.24, 1.0), (0.0, 0.84)]],
        6 => &[&[(0.86, 0.0), (0.36, 0.08), (0.04, 0.46), (0.0, 0.8), (0.28, 1.0), (0.72, 1.0), (1.0, 0.8), (1.0, 0.62), (0.72, 0.44), (0.04, 0.54)]],
        7 => &[&[(0.0, 0.0), (1.0, 0.0), (0.34, 1.0)]],
        8 => &[&[(0.28, 0.0), (0.72, 0.0), (0.94, 0.18), (0.94, 0.3), (0.72, 0.48), (0.28, 0.48), (0.06, 0.3), (0.06, 0.18), (0.28, 0.0)],
            &[(0.28, 0.48), (0.0, 0.66), (0.0, 0.82), (0.28, 1.0), (0.72, 1.0), (1.0, 0.82), (1.0, 0.66), (0.72, 0.48)]],
        _ => &[&[(0.96, 0.46), (0.28, 0.56), (0.0, 0.38), (0.0, 0.2), (0.28, 0.0), (0.72, 0.0), (1.0, 0.2), (0.96, 0.54), (0.64, 0.92), (0.14, 1.0)]],
    }
}

/// The dots as the two last digits of the year, in a regular screen of points, and its spacing.
pub fn digits(year: i32, n: usize, [x, y, w, h]: [f64; 4]) -> (Vec<(f64, f64)>, f64) {
    let (gap, thick) = (w * 0.07, w * 0.14);
    let wide = (w - gap) / 2.0;
    let pair = [(year / 10).rem_euclid(10), year.rem_euclid(10)];
    let near = |px: f64, py: f64| {
        pair.iter().enumerate().any(|(k, &digit)| {
            let (left, inner) = (x + k as f64 * (wide + gap) + thick / 2.0, wide - thick);
            strokes(digit as u32).iter().any(|line| {
                line.windows(2).any(|s| {
                    let point = |p: (f64, f64)| (left + p.0 * inner, y + thick / 2.0 + p.1 * (h - thick));
                    let (a, b) = (point(s[0]), point(s[1]));
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let along = (((px - a.0) * dx + (py - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                    (px - a.0 - dx * along).hypot(py - a.1 - dy * along) <= thick / 2.0
                })
            })
        })
    };
    let screen = |pitch: f64| {
        let (across, downward) = ((w / pitch) as usize + 1, (h / pitch) as usize + 1);
        let points = (0..downward).flat_map(|row| (0..across).map(move |col| (x + col as f64 * pitch, y + row as f64 * pitch)));
        points.filter(|p| near(p.0, p.1)).collect::<Vec<_>>()
    };
    let (mut low, mut high) = (2.0, 40.0);
    for _ in 0..24 {
        let middle = (low + high) / 2.0;
        if screen(middle).len() >= n { low = middle } else { high = middle }
    }
    let all = screen(low);
    // The few too many are left out evenly.
    ((0..n).map(|i| all[i * all.len() / n.max(1)]).collect(), low)
}

/// A point a share of the way round a heart about 2 wide, around 0, 0.
pub fn heart(share: f64) -> (f64, f64) {
    let a = share * TAU;
    let x = 16.0 * a.sin().powi(3);
    let y = 13.0 * a.cos() - 5.0 * (2.0 * a).cos() - 2.0 * (3.0 * a).cos() - (4.0 * a).cos();
    (x / 17.0, -(y + 2.5) / 17.0)
}

