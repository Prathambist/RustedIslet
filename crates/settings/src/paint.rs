//! Draws the listening page and its picture to share into memory, without the graphics card. Places and
//! sizes are in units, and colours are alpha, red, green, blue.

use crate::look::write;
use islet_core::cover::blend;
use std::path::Path;
use std::ptr::null_mut;
use windows::Win32::Foundation::{COLORREF, HWND, RECT, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::GdiPlus::*;
use windows::core::{GUID, HSTRING, w};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Area {
    pub fn has(self, x: f64, y: f64) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }

    pub fn inset(self, by: f64) -> Self {
        Self { x: self.x + by, y: self.y + by, w: self.w - 2.0 * by, h: self.h - 2.0 * by }
    }
}

pub fn colour_of(argb: u32) -> COLORREF {
    COLORREF((argb & 0xFF) << 16 | argb & 0xFF00 | argb >> 16 & 0xFF)
}

pub fn argb_of(colour: COLORREF) -> u32 {
    0xFF00_0000 | (colour.0 & 0xFF) << 16 | colour.0 & 0xFF00 | colour.0 >> 16 & 0xFF
}

pub enum Fill<'a> {
    Plain(u32),
    /// Its colours, each with its place from 0 to 1, along a line from the top left corner to that place.
    Shade(&'a [(u32, f32)], (f32, f32)),
    Picture(&'a Picture),
    /// Only its edge, this wide.
    Edge(u32, f64),
}

/// A picture's middle, as a square of a given size in pixels.
pub struct Picture {
    bitmap: *mut GpBitmap,
    size: i32,
}

impl Picture {
    pub fn read(file: &Path, size: i32) -> Option<Self> {
        let (mut from, mut to, mut graphics) = (null_mut(), null_mut(), null_mut());
        // SAFETY: each is used only if it was made; the first and last are freed here, the other in `drop`.
        unsafe {
            if GdipCreateBitmapFromFile(&HSTRING::from(file), &mut from) != Ok {
                return None;
            }
            let (mut w, mut h) = (0, 0);
            GdipGetImageWidth(from.cast(), &mut w);
            GdipGetImageHeight(from.cast(), &mut h);
            let short = w.min(h) as i32;
            if short > 0
                && GdipCreateBitmapFromScan0(size, size, 0, PARGB, None, &mut to) == Ok
                && GdipGetImageGraphicsContext(to.cast(), &mut graphics) == Ok
            {
                GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
                GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
                let (x, y) = ((w as i32 - short) / 2, (h as i32 - short) / 2);
                // One more pixel on each side, as the outermost would be mixed with nothing.
                let (all, none) = (size + 2, std::ptr::null());
                GdipDrawImageRectRectI(graphics, from.cast(), -1, -1, all, all, x, y, short, short, UnitPixel, none, 0, null_mut());
                GdipDeleteGraphics(graphics);
            }
            GdipDisposeImage(from.cast());
        }
        (!to.is_null()).then_some(Self { bitmap: to, size })
    }

    /// The colour it's known by.
    pub fn colour(&self) -> u32 {
        let dots = (0..self.size * self.size).map(|i| {
            let mut dot = 0;
            // SAFETY: the bitmap is live, and the place is inside it.
            unsafe { GdipBitmapGetPixel(self.bitmap, i % self.size, i / self.size, &mut dot) };
            dot
        });
        islet_core::cover::colour(&dots.collect::<Vec<_>>(), self.size as usize)
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: made in `read`, and freed once.
        unsafe { GdipDisposeImage(self.bitmap.cast()) };
    }
}

/// `PixelFormat32bppPARGB`, which the library lacks.
const PARGB: i32 = 0xE_200B;

fn shape(dc: HDC, (x, y, w, h): (f32, f32, f32, f32), radius: f32, fill: &Fill, scale: f64) {
    let inset = if let Fill::Edge(_, width) = fill { (width * scale / 2.0) as f32 } else { 0.0 };
    let (x, y, w, h) = (x + inset, y + inset, w - 2.0 * inset, h - 2.0 * inset);
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let size = (2.0 * radius).min(w).min(h).max(0.01);
    let (mut graphics, mut path) = (null_mut(), null_mut());
    // SAFETY: everything made here is used only if it was made, and freed here.
    unsafe {
        if GdipCreateFromHDC(dc, &mut graphics) != Ok {
            return;
        }
        GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
        if GdipCreatePath(FillModeAlternate, &mut path) == Ok {
            let (right, bottom) = (x + w - size, y + h - size);
            for (left, top, from) in [(x, y, 180.0), (right, y, 270.0), (right, bottom, 0.0), (x, bottom, 90.0)] {
                GdipAddPathArc(path, left, top, size, size, from, 90.0);
            }
            GdipClosePathFigure(path);
            let mut brush: *mut GpBrush = null_mut();
            match fill {
                Fill::Plain(colour) => {
                    let mut made = null_mut();
                    GdipCreateSolidFill(*colour, &mut made);
                    brush = made.cast();
                }
                Fill::Shade(colours, (to_x, to_y)) => {
                    let mut made = null_mut();
                    // The line is that of a square, stretched to this shape. Colours change straight across
                    // the line, so in the shape itself it has another direction.
                    let (across, down) = (to_x / w, to_y / h);
                    let longer = (to_x * to_x + to_y * to_y) / (across * across + down * down);
                    let from = PointF { X: x, Y: y };
                    let to = PointF { X: x + across * longer, Y: y + down * longer };
                    let ends = (colours[0].0, colours[colours.len() - 1].0);
                    if GdipCreateLineBrush(&from, &to, ends.0, ends.1, WrapModeTileFlipXY, &mut made) == Ok {
                        let (all, places): (Vec<_>, Vec<_>) = colours.iter().copied().unzip();
                        GdipSetLinePresetBlend(made, all.as_ptr(), places.as_ptr(), all.len() as i32);
                        brush = made.cast();
                    }
                }
                Fill::Picture(picture) => {
                    let mut made = null_mut();
                    if GdipCreateTexture(picture.bitmap.cast(), WrapModeTileFlipXY, &mut made) == Ok {
                        GdipTranslateTextureTransform(made, x, y, MatrixOrderAppend);
                        brush = made.cast();
                    }
                }
                Fill::Edge(colour, width) => {
                    let mut pen = null_mut();
                    if GdipCreatePen1(*colour, (width * scale) as f32, UnitPixel, &mut pen) == Ok {
                        GdipDrawPath(graphics, pen, path);
                        GdipDeletePen(pen);
                    }
                }
            }
            if !brush.is_null() {
                GdipFillPath(graphics, brush, path);
                GdipDeleteBrush(brush);
            }
            GdipDeletePath(path);
        }
        GdipDeleteGraphics(graphics);
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Middle,
    Right,
}

/// Letters' size, and whether they're semibold.
pub type Face = (f64, bool);
/// Windows' own font of icons.
pub const ICONS: bool = true;

/// How high a line of that size is.
pub fn line(size: f64) -> f64 {
    (size * 1.33).ceil()
}

pub struct Canvas {
    pub dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    pub width: i32,
    pub height: i32,
    pub scale: f64,
    fonts: Vec<((i32, bool, bool), HFONT)>,
    /// For a picture to share, whose letters mustn't be tinted for this screen.
    grey: bool,
}

impl Canvas {
    /// `None` without the memory for it.
    pub fn new(width: f64, height: f64, scale: f64, grey: bool) -> Option<Self> {
        let (width, height) = ((width * scale).round() as i32, (height * scale).round() as i32);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width.max(1),
                biHeight: -height.max(1),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: all live, and given back in `drop`.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let Result::Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut null_mut(), None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            let before = SelectObject(dc, bitmap.into());
            Some(Self { dc, bitmap, before, width, height, scale, fonts: vec![], grey })
        }
    }

    fn font(&mut self, (size, bold): Face, icons: bool) -> HFONT {
        let pixels = (size * self.scale).round() as i32;
        let key = (pixels, bold, icons);
        if let Some(known) = self.fonts.iter().find(|f| f.0 == key) {
            return known.1;
        }
        let name = if icons { w!("Segoe MDL2 Assets") } else { w!("Segoe UI") };
        let weight = if bold && !icons { FW_SEMIBOLD } else { FW_NORMAL };
        let quality = if self.grey { ANTIALIASED_QUALITY } else { CLEARTYPE_QUALITY };
        let (set, out, clip) = (DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS);
        // SAFETY: the name is a constant. The font is deleted in `drop`.
        let font = unsafe { CreateFontW(-pixels, 0, 0, 0, weight.0 as i32, 0, 0, 0, set, out, clip, quality, 0, name) };
        self.fonts.push((key, font));
        font
    }

    fn pixels(&self, area: Area) -> RECT {
        let px = |units: f64| (units * self.scale).round() as i32;
        RECT { left: px(area.x), top: px(area.y), right: px(area.x + area.w), bottom: px(area.y + area.h) }
    }

    pub fn fill(&self, area: Area, radius: f64, fill: &Fill) {
        let r = self.pixels(area);
        // On whole pixels, so edges are sharp.
        let place = (r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32);
        shape(self.dc, place, (radius * self.scale) as f32, fill, self.scale);
    }

    /// Until `anywhere`, only draws within that shape.
    pub fn within(&self, area: Area, radius: f64) {
        let (r, round) = (self.pixels(area), (2.0 * radius * self.scale).round() as i32);
        // SAFETY: the surface is live, and keeps a copy of the region.
        unsafe {
            let region = CreateRoundRectRgn(r.left, r.top, r.right + 1, r.bottom + 1, round, round);
            SelectClipRgn(self.dc, Some(region));
            let _ = DeleteObject(region.into());
        }
    }

    pub fn anywhere(&self) {
        // SAFETY: as above.
        unsafe { SelectClipRgn(self.dc, None) };
    }

    pub fn width_of(&mut self, text: &str, face: Face) -> f64 {
        let font = self.font(face, false);
        let letters: Vec<u16> = text.encode_utf16().collect();
        let mut size = SIZE::default();
        // SAFETY: the surface is live, and gets its font back.
        unsafe {
            let before = SelectObject(self.dc, font.into());
            let _ = GetTextExtentPoint32W(self.dc, &letters, &mut size);
            SelectObject(self.dc, before);
        }
        // One pixel more, as places are rounded.
        f64::from(size.cx + 1) / self.scale
    }

    /// One line, cut short with "…" if it's too long.
    pub fn text(&mut self, text: &str, face: Face, colour: u32, area: Area, align: Align) {
        let how = match align {
            Align::Left => DT_LEFT,
            Align::Middle => DT_CENTER,
            Align::Right => DT_RIGHT,
        };
        let (font, colour) = (self.font(face, false), self.over(colour, area));
        write(self.dc, font, colour, text, self.pixels(area), how | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    }

    pub fn icon(&mut self, icon: char, size: f64, colour: u32, area: Area) {
        let font = self.font((size, false), ICONS);
        write(self.dc, font, colour_of(colour), &icon.to_string(), self.pixels(area), DT_SINGLELINE | DT_CENTER | DT_VCENTER);
    }

    /// Letters can't be see-through, so they get the colour that would come out.
    fn over(&self, colour: u32, area: Area) -> COLORREF {
        let share = f64::from(colour >> 24) / 255.0;
        if share >= 1.0 {
            return colour_of(colour);
        }
        let at = self.pixels(area);
        // SAFETY: a place outside the picture gives a colour that doesn't exist.
        let under = unsafe { GetPixel(self.dc, at.left, (at.top + at.bottom) / 2) };
        let under = if under.0 == CLR_INVALID { 0xFF00_0000 } else { argb_of(under) };
        colour_of(blend(under, colour, share))
    }

    /// Several lines if it needs them, but at most that many. Returns how high they are.
    pub fn wrapped(&mut self, text: &str, face: Face, colour: u32, (x, y, w): (f64, f64, f64), most: u32) -> f64 {
        if text.is_empty() {
            return 0.0;
        }
        let font = self.font(face, false);
        let mut area = self.pixels(Area { x, y, w, h: 0.0 });
        let mut letters: Vec<u16> = text.encode_utf16().collect();
        let how = DT_WORDBREAK | DT_NOPREFIX;
        // SAFETY: the surface is live and gets its font back; the letters aren't changed without DT_MODIFYSTRING.
        unsafe {
            let before = SelectObject(self.dc, font.into());
            DrawTextW(self.dc, &mut letters, &mut area, how | DT_CALCRECT);
            SelectObject(self.dc, before);
        }
        let one = line(face.0);
        let needed = f64::from(area.bottom - area.top) / self.scale;
        let height = if needed <= one * 1.5 { one } else { needed.min(one * f64::from(most)) };
        let colour = self.over(colour, Area { x, y, w, h: one });
        // A little higher than its lines, or Windows cuts the last one short.
        write(self.dc, font, colour, text, self.pixels(Area { x, y, w, h: height + 4.0 }), how | DT_END_ELLIPSIS);
        height
    }

    /// Writes it to a file, as PNG.
    pub fn save(&self, file: &Path) -> bool {
        const PNG: GUID = GUID::from_u128(0x557cf406_1a04_11d3_9a73_0000f81ef32e);
        let mut made = null_mut();
        // SAFETY: GDI has finished drawing before the bitmap is read, and the copy is freed here.
        unsafe {
            let _ = GdiFlush();
            GdipCreateBitmapFromHBITMAP(self.bitmap, HPALETTE::default(), &mut made) == Ok && {
                let saved = GdipSaveImageToFile(made.cast(), &HSTRING::from(file), &PNG, std::ptr::null()) == Ok;
                GdipDisposeImage(made.cast());
                saved
            }
        }
    }

    /// The same as the clipboard wants it: what it is, and then its dots from the bottom up.
    pub fn for_clipboard(&self) -> Vec<u8> {
        let mut header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: self.width,
            biHeight: self.height,
            biPlanes: 1,
            biBitCount: 32,
            biSizeImage: (self.width * self.height * 4) as u32,
            ..Default::default()
        };
        let start = size_of::<BITMAPINFOHEADER>();
        let mut all = vec![0; start + header.biSizeImage as usize];
        // SAFETY: the dots fit exactly behind the header, which is plain numbers.
        unsafe {
            GetDIBits(self.dc, self.bitmap, 0, self.height as u32, Some(all[start..].as_mut_ptr().cast()), (&raw mut header).cast(), DIB_RGB_COLORS);
            all[..start].copy_from_slice(std::slice::from_raw_parts((&raw const header).cast(), start));
        }
        all
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: all made here, and nothing uses them any more.
        unsafe {
            SelectObject(self.dc, self.before);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
            for (_, font) in &self.fonts {
                let _ = DeleteObject((*font).into());
            }
        }
    }
}

/// The part of a window that needs painting, drawn in memory first so nothing flickers.
pub fn paint(window: HWND, canvas: &Canvas, over: impl FnOnce(&dyn Fn(Area, f64, &Fill))) {
    let mut paint = PAINTSTRUCT::default();
    // SAFETY: the window is live and this thread's, and everything made is given back.
    unsafe {
        let to = BeginPaint(window, &mut paint);
        let area = paint.rcPaint;
        let (w, h) = (area.right - area.left, area.bottom - area.top);
        let dc = CreateCompatibleDC(Some(to));
        let bitmap = CreateCompatibleBitmap(to, w.max(1), h.max(1));
        let before = SelectObject(dc, bitmap.into());
        let _ = BitBlt(dc, 0, 0, w, h, Some(canvas.dc), area.left, area.top, SRCCOPY);
        let _ = GdiFlush();
        over(&|place, radius, fill| {
            let r = canvas.pixels(place);
            let at = ((r.left - area.left) as f32, (r.top - area.top) as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32);
            shape(dc, at, (radius * canvas.scale) as f32, fill, canvas.scale);
        });
        let _ = BitBlt(to, area.left, area.top, w, h, Some(dc), 0, 0, SRCCOPY);
        SelectObject(dc, before);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        let _ = EndPaint(window, &paint);
    }
}
