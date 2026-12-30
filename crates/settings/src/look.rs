//! Colours, letters and rounded shapes. Everything is drawn without the graphics card.

use std::ptr::null_mut;
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::GdiPlus::*;
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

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
    pub off: COLORREF,
    pub accent: COLORREF,
    pub on_accent: COLORREF,
    /// The owner's own colours, which Windows' controls then use too.
    pub contrast: bool,
}

impl Colours {
    fn read() -> Self {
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
                off: of(COLOR_GRAYTEXT),
                accent: of(COLOR_HIGHLIGHT),
                on_accent: of(COLOR_HIGHLIGHTTEXT),
                contrast: true,
            };
        }
        let grey = |level: u32| COLORREF(level << 16 | level << 8 | level);
        Self {
            back: COLORREF(0x1E_1C1C),
            side: COLORREF(0x18_1616),
            card: COLORREF(0x2C_2A2A),
            text: grey(0xF2),
            dim: COLORREF(0xAC_A6A6),
            button: COLORREF(0x40_3C3C),
            hot: COLORREF(0x4F_4A4A),
            hot_row: COLORREF(0x34_3131),
            line: COLORREF(0x3A_3737),
            off: COLORREF(0x6A_6666),
            accent: COLORREF(0xD9_6900),
            on_accent: grey(0xFF),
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
    pub fn new(window: HWND) -> Self {
        // SAFETY: `window` is live, and the names are constants.
        unsafe {
            let scale = f64::from(GetDpiForWindow(window)) / 96.0;
            let font = |size: f64, weight: FONT_WEIGHT, name| {
                let height = -(size * scale).round() as i32;
                let (set, out, clip) = (DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS);
                CreateFontW(height, 0, 0, 0, weight.0 as i32, 0, 0, 0, set, out, clip, CLEARTYPE_QUALITY, 0, name)
            };
            let colours = Colours::read();
            let letters = w!("Segoe UI");
            Self {
                scale,
                title: font(24.0, FW_SEMIBOLD, letters),
                heading: font(13.0, FW_SEMIBOLD, letters),
                text: font(14.0, FW_NORMAL, letters),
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
            for font in [self.title, self.heading, self.text, self.small, self.icons, self.arrow] {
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
    unsafe { GdiplusStartup(&mut token, &input, null_mut()) };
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
