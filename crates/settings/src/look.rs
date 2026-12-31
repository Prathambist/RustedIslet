//! Colours, letters and rounded shapes. Everything is drawn without the graphics card.

use crate::paint::{argb_of, colour_of};
use crate::palette::Palette;
use islet_core::cover::{blend, tone_between};
use std::ptr::null_mut;
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::GdiPlus::*;
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, w};

/// As Windows writes them: blue, green, red.
#[derive(Clone, Copy)]
pub struct Colours {
    pub back: COLORREF,
    pub side: COLORREF,
    pub card: COLORREF,
    pub text: COLORREF,
    pub dim: COLORREF,
    pub button: COLORREF,
    /// The same under the pointer, and a row there.
    pub hot: COLORREF,
    pub hot_row: COLORREF,
    /// Between rows, and around cards.
    pub line: COLORREF,
    /// Around options, buttons and boxes.
    pub edge: COLORREF,
    /// A switch's track, and its knob.
    pub off: COLORREF,
    pub on: COLORREF,
    pub knob: COLORREF,
    pub accent: COLORREF,
    pub on_accent: COLORREF,
    /// Behind a chosen option, and its letters.
    pub picked: COLORREF,
    pub on_picked: COLORREF,
    /// Behind the page that's open, in the list of pages.
    pub chosen: COLORREF,
    pub light: bool,
    /// The owner's own colours, which Windows' controls then use too.
    pub contrast: bool,
}

impl Colours {
    fn read(palette: &Palette) -> Self {
        let mut high = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
        let size = high.cbSize;
        // SAFETY: the structure is live and as long as said.
        let read = unsafe {
            SystemParametersInfoW(SPI_GETHIGHCONTRAST, size, Some((&raw mut high).cast()), Default::default())
        };
        if read.is_ok() && high.dwFlags.contains(HCF_HIGHCONTRASTON) {
            // SAFETY: only reads a colour.
            let of = |index| COLORREF(unsafe { GetSysColor(index) });
            return Self {
                back: of(COLOR_WINDOW),
                side: of(COLOR_WINDOW),
                card: of(COLOR_WINDOW),
                text: of(COLOR_WINDOWTEXT),
                dim: of(COLOR_WINDOWTEXT),
                button: of(COLOR_BTNFACE),
                hot: of(COLOR_BTNFACE),
                hot_row: of(COLOR_WINDOW),
                line: of(COLOR_WINDOWTEXT),
                edge: of(COLOR_WINDOWTEXT),
                off: of(COLOR_GRAYTEXT),
                on: of(COLOR_HIGHLIGHT),
                knob: of(COLOR_HIGHLIGHTTEXT),
                accent: of(COLOR_HIGHLIGHT),
                on_accent: of(COLOR_HIGHLIGHTTEXT),
                picked: of(COLOR_HIGHLIGHT),
                on_picked: of(COLOR_HIGHLIGHTTEXT),
                chosen: of(COLOR_HIGHLIGHT),
                light: false,
                contrast: true,
            };
        }
        let Palette { back, side, card, accent, on, light, .. } = *palette;
        let text = if light { 0x1C_1C1E } else { 0xF5_F5F7 };
        // As far from the card's colour to the letters'.
        let toward = |share| colour_of(blend(card, text, share));
        let [r, g, b] = [accent >> 16, accent >> 8, accent].map(|c| f64::from(c & 0xFF) / 255.0);
        let bright = 0.2126 * r.powf(2.2) + 0.7152 * g.powf(2.2) + 0.0722 * b.powf(2.2);
        let button = if light { blend(card, side, 0.6) } else { blend(card, text, 0.07) };
        Self {
            back: colour_of(back),
            side: colour_of(side),
            card: colour_of(card),
            text: colour_of(text),
            dim: toward(if light { 0.68 } else { 0.6 }),
            // On white, grey would look dull beside a tinted side.
            button: colour_of(button),
            hot: if light { colour_of(side) } else { toward(0.14) },
            hot_row: toward(0.035),
            line: toward(0.07),
            edge: toward(0.12),
            off: toward(0.2),
            on: colour_of(on),
            knob: colour_of(0xFF_FFFF),
            accent: colour_of(accent),
            on_accent: colour_of(if bright > 0.3 { 0x14_1416 } else { 0xFF_FFFF }),
            picked: colour_of(blend(button, accent, if light { 0.18 } else { 0.24 })),
            on_picked: colour_of(tone_between(accent, if light { 0.36 } else { 0.74 }, 0.5, 1.0)),
            chosen: colour_of(blend(side, accent, if light { 0.14 } else { 0.19 })),
            light,
            contrast: false,
        }
    }
}

pub struct Look {
    pub colours: Colours,
    pub scale: f64,
    pub title: HFONT,
    pub heading: HFONT,
    pub text: HFONT,
    pub strong: HFONT,
    pub small: HFONT,
    pub icons: HFONT,
    pub arrow: HFONT,
    pub back: HBRUSH,
    pub side: HBRUSH,
    pub card: HBRUSH,
    pub button: HBRUSH,
    pub line: HBRUSH,
}

impl Look {
    pub fn new(window: HWND, palette: &Palette) -> Self {
        // SAFETY: `window` is live, and the names are constants.
        unsafe {
            let scale = f64::from(GetDpiForWindow(window)) / 96.0;
            let font = |size: f64, weight: FONT_WEIGHT, name| {
                let height = -(size * scale).round() as i32;
                let (set, out, clip) = (DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS);
                CreateFontW(height, 0, 0, 0, weight.0 as i32, 0, 0, 0, set, out, clip, CLEARTYPE_QUALITY, 0, name)
            };
            let colours = Colours::read(palette);
            let letters = w!("Segoe UI");
            Self {
                scale,
                title: font(24.0, FW_SEMIBOLD, letters),
                heading: font(13.0, FW_SEMIBOLD, letters),
                text: font(14.0, FW_NORMAL, letters),
                strong: font(14.0, FW_SEMIBOLD, letters),
                small: font(12.0, FW_NORMAL, letters),
                icons: font(16.0, FW_NORMAL, w!("Segoe MDL2 Assets")),
                arrow: font(10.0, FW_NORMAL, w!("Segoe MDL2 Assets")),
                back: CreateSolidBrush(colours.back),
                side: CreateSolidBrush(colours.side),
                card: CreateSolidBrush(colours.card),
                button: CreateSolidBrush(colours.button),
                line: CreateSolidBrush(colours.line),
                colours,
            }
        }
    }

    pub fn px(&self, units: i32) -> i32 {
        (f64::from(units) * self.scale).round() as i32
    }

    /// What Windows draws itself, like scroll bars, to go with the colours.
    pub fn theme(&self) -> PCWSTR {
        if self.colours.contrast || self.colours.light { w!("Explorer") } else { w!("DarkMode_Explorer") }
    }

    /// The place of options, a button or a box to type in, without what it says. The ring is for the one with the keyboard.
    pub fn field(&self, dc: HDC, area: RECT, fill: COLORREF, ring: bool) {
        let c = &self.colours;
        let edge = if c.contrast { c.text } else if ring { c.accent } else { c.edge };
        round(dc, area, self.px(9), fill, None);
        round(dc, area, self.px(9), edge, Some(self.px(if ring { 2 } else { 1 }) as f32));
    }

    /// How large the text is, wrapped at that width.
    pub fn measure(&self, font: HFONT, text: &str, width: i32) -> (i32, i32) {
        let mut letters: Vec<u16> = text.encode_utf16().collect();
        let mut area = RECT { right: width, ..Default::default() };
        // SAFETY: the screen's own surface, given back here with its font as it was.
        unsafe {
            let dc = GetDC(None);
            let before = SelectObject(dc, font.into());
            DrawTextW(dc, &mut letters, &mut area, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX);
            SelectObject(dc, before);
            ReleaseDC(None, dc);
        }
        (area.right, area.bottom)
    }
}

impl Drop for Look {
    fn drop(&mut self) {
        // SAFETY: all made in `new`, and nothing uses them once the window has its next look.
        unsafe {
            for font in [self.title, self.heading, self.text, self.strong, self.small, self.icons, self.arrow] {
                let _ = DeleteObject(font.into());
            }
            for brush in [self.back, self.side, self.card, self.button, self.line] {
                let _ = DeleteObject(brush.into());
            }
        }
    }
}

pub fn write(dc: HDC, font: HFONT, colour: COLORREF, text: &str, mut area: RECT, how: DRAW_TEXT_FORMAT) {
    // Windows reads the first letter even if there's none.
    if text.is_empty() {
        return;
    }
    let mut letters: Vec<u16> = HSTRING::from(text).to_vec();
    // SAFETY: `dc` is live for this call, and gets its font back.
    unsafe {
        let before = SelectObject(dc, font.into());
        SetTextColor(dc, colour);
        SetBkMode(dc, TRANSPARENT);
        DrawTextW(dc, &mut letters, &mut area, how | DT_NOPREFIX);
        SelectObject(dc, before);
    }
}

/// Call once, before anything is drawn.
pub fn start() {
    let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
    let mut token = 0;
    // SAFETY: both are live. If it fails, shapes stay away and the words still show.
    unsafe {
        GdiplusStartup(&mut token, &input, null_mut());
        let _ = BufferedPaintInit();
    }
}

/// `share` of the way from one colour to another.
pub fn mix(a: COLORREF, b: COLORREF, share: f64) -> COLORREF {
    colour_of(blend(argb_of(a), argb_of(b), share))
}

/// Whether Windows is set to animate.
pub fn moves() -> bool {
    let mut moves = BOOL(1);
    // SAFETY: the flag is live.
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut moves).cast()), Default::default()) };
    moves.as_bool()
}

/// Draws that part in memory first, so nothing flickers.
pub fn buffered(to: HDC, area: RECT, draw: impl FnOnce(HDC)) {
    let mut dc = HDC::default();
    // SAFETY: `to` is live for this call, and so is what's made until it's given back.
    unsafe {
        let buffer = BeginBufferedPaint(to, &area, BPBF_COMPATIBLEBITMAP, None, &mut dc);
        // Without the memory for it, it's drawn right there.
        draw(if buffer == 0 { to } else { dc });
        if buffer != 0 {
            let _ = EndBufferedPaint(buffer, true);
        }
    }
}

/// A shape with round corners, filled, or only its edge.
pub fn round(dc: HDC, area: RECT, radius: i32, colour: COLORREF, edge: Option<f32>) {
    let [b, g, r] = [colour.0 >> 16, colour.0 >> 8, colour.0].map(|c| c & 0xFF);
    let colour = 0xFF00_0000 | r << 16 | g << 8 | b;
    let inset = edge.unwrap_or(0.0) / 2.0;
    let (x, y) = (area.left as f32 + inset, area.top as f32 + inset);
    let (right, bottom) = (area.right as f32 - inset, area.bottom as f32 - inset);
    let size = (2 * radius) as f32;
    let size = size.min(right - x).min(bottom - y);
    // SAFETY: everything made here is used only if it was made, and freed here.
    unsafe {
        let (mut graphics, mut path) = (null_mut(), null_mut());
        if GdipCreateFromHDC(dc, &mut graphics) != Ok {
            return;
        }
        GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
        if GdipCreatePath(FillModeAlternate, &mut path) == Ok {
            for (left, top, from) in [(x, y, 180.0), (right - size, y, 270.0), (right - size, bottom - size, 0.0), (x, bottom - size, 90.0)] {
                GdipAddPathArc(path, left, top, size, size, from, 90.0);
            }
            GdipClosePathFigure(path);
            match edge {
                Some(width) => {
                    let mut pen = null_mut();
                    if GdipCreatePen1(colour, width, UnitPixel, &mut pen) == Ok {
                        GdipDrawPath(graphics, pen, path);
                        GdipDeletePen(pen);
                    }
                }
                None => {
                    let mut brush = null_mut();
                    if GdipCreateSolidFill(colour, &mut brush) == Ok {
                        GdipFillPath(graphics, brush.cast(), path);
                        GdipDeleteBrush(brush.cast());
                    }
                }
            }
            GdipDeletePath(path);
        }
        GdipDeleteGraphics(graphics);
    }
}
