//! All drawing, on the processor, into one picture: shapes with GDI+, letters in `text`. Never loads the graphics card's files.

use crate::draw::text::{Align, Font, Light, Page, Writer};
use std::ffi::c_void;
use std::ptr::null_mut;
use std::result::Result::Ok; // GdiPlus has an `Ok` of its own
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::GdiPlus::*;
use windows::core::{Error, Result};

#[derive(Clone, Copy)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// A square picture, ready to draw.
pub struct Picture {
    image: *mut GpBitmap,
    size: i32,
    /// `image` reads these for as long as it lives.
    _pixels: Vec<u32>,
}

impl Picture {
    /// The pixels are alpha, red, green, blue, already multiplied by alpha.
    pub fn new(size: usize, mut pixels: Vec<u32>) -> Option<Self> {
        if size == 0 || pixels.len() != size * size {
            return None;
        }
        let size = size as i32;
        let mut image = null_mut();
        let start = pixels.as_mut_ptr().cast();
        // SAFETY: the pixels fill the size given, and moving the Vec doesn't move them.
        let made = unsafe {
            GdipCreateBitmapFromScan0(size, size, size * 4, PREMULTIPLIED_ARGB, Some(start), &mut image)
        };
        check(made).ok()?;
        Some(Self { image, size, _pixels: pixels })
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: made in `new` and deleted once, before the pixels it reads.
        unsafe { GdipDisposeImage(self.image.cast()) };
    }
}

const PREMULTIPLIED_ARGB: i32 = 0xE200B;
const OPAQUE_RGB: i32 = 0x22009;

/// Sizes are in units; the scale turns them into pixels.
pub struct Canvas {
    pub dc: HDC,
    pub width: i32,
    pub height: i32,
    pub scale: f64,
    /// It's on something light, so what's white elsewhere is black.
    pub on_light: bool,
    dib: HBITMAP,
    replaced: HGDIOBJ,
    image: *mut GpBitmap,
    graphics: *mut GpGraphics,
    // Kept, so drawing a frame allocates nothing.
    brush: *mut GpSolidFill,
    path: *mut GpPath,
    fading: *mut GpImageAttributes,
    /// The picture's own pixels, `width` * `height` of them.
    pixels: *mut u32,
    /// Where the units start, in pixels, and how big one is.
    placed: (f64, f64, f64),
    /// The columns of pixels that text may touch, as `clip` only holds for the rest.
    sides: (i32, i32),
    writer: Writer,
}

/// Starts GDI+ for the life of the program.
pub fn start() -> Result<()> {
    let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
    let mut token = 0;
    // SAFETY: both pointers are live; the output is only needed without the background thread.
    check(unsafe { GdiplusStartup(&mut token, &input, null_mut()) })
}

fn check(status: Status) -> Result<()> {
    if status == GOOD { Ok(()) } else { Err(Error::new(E_FAIL, format!("GDI+ status {}", status.0))) }
}

const GOOD: Status = Status(0);

impl Canvas {
    pub fn new(width: f64, height: f64, scale: f64) -> Result<Self> {
        let (width, height) = ((width * scale).ceil() as i32, (height * scale).ceil() as i32);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top row first
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = null_mut();
        // SAFETY: `bits` stays valid until `dib` is deleted in `drop`, after the image using it.
        // Anything not made yet when `?` returns early is null, which every delete call ignores.
        unsafe {
            let dib = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            let mut canvas = Self {
                dc,
                width,
                height,
                scale,
                on_light: false,
                dib,
                replaced: SelectObject(dc, dib.into()),
                image: null_mut(),
                graphics: null_mut(),
                brush: null_mut(),
                path: null_mut(),
                fading: null_mut(),
                pixels: bits.cast(),
                placed: (0.0, 0.0, scale),
                sides: (0, width),
                writer: Writer::new()?,
            };
            check(GdipCreateBitmapFromScan0(
                width,
                height,
                width * 4,
                PREMULTIPLIED_ARGB,
                Some(bits.cast()),
                &mut canvas.image,
            ))?;
            check(GdipGetImageGraphicsContext(canvas.image.cast(), &mut canvas.graphics))?;
            check(GdipSetSmoothingMode(canvas.graphics, SmoothingModeAntiAlias))?;
            check(GdipSetPixelOffsetMode(canvas.graphics, PixelOffsetModeHalf))?;
            check(GdipSetTextRenderingHint(canvas.graphics, TextRenderingHintAntiAlias))?;
            check(GdipCreateSolidFill(0, &mut canvas.brush))?;
            check(GdipCreatePath(FillModeAlternate, &mut canvas.path))?;
            check(GdipCreateImageAttributes(&mut canvas.fading))?;
            Ok(canvas)
        }
    }

    /// Empties the picture. The units start at `left` and `top`, in pixels.
    pub fn clear(&mut self, (left, top): (f64, f64)) {
        // SAFETY: `graphics` is live until `drop`.
        unsafe {
            GdipResetClip(self.graphics);
            GdipGraphicsClear(self.graphics, 0);
        }
        self.place(left, top, 1.0);
    }

    /// Draws what follows from this place, in pixels, at `zoom` times its size.
    pub fn place(&mut self, x: f64, y: f64, zoom: f64) {
        self.placed = (x, y, self.scale * zoom);
        let zoom = self.placed.2 as f32;
        // SAFETY: as above.
        unsafe {
            GdipResetWorldTransform(self.graphics);
            GdipTranslateWorldTransform(self.graphics, x as f32, y as f32, MatrixOrderPrepend);
            GdipScaleWorldTransform(self.graphics, zoom, zoom, MatrixOrderPrepend);
        }
    }

    pub fn fill(&mut self, area: Rect, radius: f64, argb: u32, opacity: f64) {
        self.round(area, radius);
        // SAFETY: as above, for `brush` and `path` too.
        unsafe {
            GdipSetSolidFillColor(self.brush, self.ink(argb, opacity));
            GdipFillPath(self.graphics, self.brush.cast(), self.path);
        }
    }

    /// A shape in colours that turn into each other, from the left or the top, each with its place
    /// from 0 to 1. With `edge` only a line along its inside, that thick.
    pub fn shade(&mut self, area: Rect, radius: f64, across: bool, colours: &[(f32, u32)], edge: Option<f64>, opacity: f64) {
        let half = edge.unwrap_or(0.0) / 2.0;
        self.round(Rect { x: area.x + half, y: area.y + half, w: area.w - half * 2.0, h: area.h - half * 2.0 }, radius - half);
        let start = PointF { X: area.x as f32, Y: area.y as f32 };
        let end = if across {
            PointF { X: (area.x + area.w) as f32, ..start }
        } else {
            PointF { Y: (area.y + area.h) as f32, ..start }
        };
        let argb: Vec<u32> = colours.iter().map(|c| fade(c.1, opacity)).collect();
        let places: Vec<f32> = colours.iter().map(|c| c.0).collect();
        let (mut brush, mut pen) = (null_mut(), null_mut());
        // SAFETY: as above. Both are deleted once, and what can't be made each call refuses as null.
        unsafe {
            GdipCreateLineBrush(&start, &end, 0, 0, WrapModeTileFlipXY, &mut brush);
            GdipSetLinePresetBlend(brush, argb.as_ptr(), places.as_ptr(), argb.len() as i32);
            match edge {
                Some(width) => {
                    GdipCreatePen2(brush.cast(), width as f32, UnitWorld, &mut pen);
                    GdipDrawPath(self.graphics, pen, self.path);
                    GdipDeletePen(pen);
                }
                None => _ = GdipFillPath(self.graphics, brush.cast(), self.path),
            }
            GdipDeleteBrush(brush.cast());
        }
    }

    /// A shape filled with a picture `across` cells wide, from its top left. Each cell is `size` units.
    pub fn cells(&mut self, area: Rect, radius: f64, cells: &[u32], across: usize, size: f64, opacity: f64) {
        self.fill_with(area, radius, cells, across, size, opacity, InterpolationModeNearestNeighbor);
    }

    /// The same, but the cells flow into each other.
    pub fn soft_cells(&mut self, area: Rect, radius: f64, cells: &[u32], across: usize, size: f64, opacity: f64) {
        self.fill_with(area, radius, cells, across, size, opacity, InterpolationModeBilinear);
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_with(&mut self, area: Rect, radius: f64, cells: &[u32], across: usize, size: f64, opacity: f64, how: InterpolationMode) {
        let down = cells.len() / across.max(1);
        if down == 0 {
            return;
        }
        self.fading(opacity);
        self.round(area, radius);
        let (across, down) = (across as i32, down as i32);
        let (mut image, mut brush) = (null_mut(), null_mut());
        // SAFETY: as above. The cells fill the size given, are only read and outlive the image, and what can't be
        // made each call refuses as null.
        unsafe {
            GdipCreateBitmapFromScan0(across, down, across * 4, OPAQUE_RGB, Some(cells.as_ptr().cast_mut().cast()), &mut image);
            GdipCreateTextureIA(image.cast(), self.fading, 0.0, 0.0, across as f32, down as f32, &mut brush);
            GdipScaleTextureTransform(brush, size as f32, size as f32, MatrixOrderPrepend);
            // Mirrored past its sides, so the soft ones don't mix with the opposite side.
            GdipSetTextureWrapMode(brush, WrapModeTileFlipXY);
            GdipSetInterpolationMode(self.graphics, how);
            GdipFillPath(self.graphics, brush.cast(), self.path);
            GdipSetInterpolationMode(self.graphics, InterpolationModeDefault);
            GdipDeleteBrush(brush.cast());
            GdipDisposeImage(image.cast());
        }
    }

    /// Part of a ring, from 0 to 1, clockwise from the top. `size` is across its outside.
    pub fn ring(&mut self, (x, y): (f64, f64), size: f64, width: f64, part: f64, argb: u32, opacity: f64) {
        let sweep = (part.clamp(0.0, 1.0) * 360.0) as f32;
        let (x, y, size, width) = (x as f32, y as f32, size as f32, width as f32);
        let inner = size - width * 2.0;
        // SAFETY: as above.
        unsafe {
            GdipResetPath(self.path);
            GdipAddPathArc(self.path, x, y, size, size, -90.0, sweep);
            GdipAddPathArc(self.path, x + width, y + width, inner, inner, sweep - 90.0, -sweep);
            GdipClosePathFigure(self.path);
            GdipSetSolidFillColor(self.brush, self.ink(argb, opacity));
            GdipFillPath(self.graphics, self.brush.cast(), self.path);
        }
    }

    /// A line through these points, with round ends.
    pub fn stroke(&mut self, points: &[(f64, f64)], width: f64, argb: u32, opacity: f64) {
        let points: Vec<PointF> = points.iter().map(|p| PointF { X: p.0 as f32, Y: p.1 as f32 }).collect();
        let mut pen = null_mut();
        // SAFETY: as above. The pen is deleted once, and if it can't be made each call refuses null.
        unsafe {
            GdipCreatePen1(self.ink(argb, opacity), width as f32, UnitWorld, &mut pen);
            GdipSetPenLineCap197819(pen, LineCapRound, LineCapRound, DashCapRound);
            GdipSetPenLineJoin(pen, LineJoinRound);
            GdipDrawLines(self.graphics, pen, points.as_ptr(), points.len() as i32);
            GdipDeletePen(pen);
        }
    }

    /// Empties an area, and keeps what follows inside it instead of the last `clip`.
    pub fn wipe(&mut self, area: Rect) {
        let (x, y, w, h) = (area.x as f32, area.y as f32, area.w as f32, area.h as f32);
        // SAFETY: as above.
        unsafe {
            GdipSetClipRect(self.graphics, x, y, w, h, CombineModeReplace);
            GdipGraphicsClear(self.graphics, 0);
        }
    }

    /// Keeps what follows inside a shape. Its edge is jagged, so give one just inside the visible edge.
    pub fn clip(&mut self, area: Rect, radius: f64) {
        self.round(area, radius);
        // SAFETY: as above.
        unsafe { GdipSetClipPath(self.graphics, self.path, CombineModeReplace) };
    }

    /// Keeps the text that follows between two places, or with `None` only on the picture.
    pub fn text_between(&mut self, sides: Option<(f64, f64)>) {
        let (start, _, scale) = self.placed;
        let pixel = |x: f64| ((start + x * scale).round() as i32).clamp(0, self.width);
        self.sides = sides.map_or((0, self.width), |(from, to)| (pixel(from), pixel(to)));
    }

    pub fn picture(&mut self, picture: &Picture, area: Rect, opacity: f64) {
        let mut fading = null_mut();
        if opacity < 1.0 {
            self.fading(opacity);
            fading = self.fading;
        }
        let size = picture.size as f32;
        let (x, y, w, h) = (area.x as f32, area.y as f32, area.w as f32, area.h as f32);
        // SAFETY: both are live; the callback is optional.
        unsafe {
            GdipDrawImageRectRect(
                self.graphics,
                picture.image.cast(),
                x,
                y,
                w,
                h,
                0.0,
                0.0,
                size,
                size,
                UnitPixel,
                fading,
                0,
                null_mut(),
            );
        }
    }

    /// Sets how much pictures show.
    fn fading(&mut self, opacity: f64) {
        let mut m = [0.0; 25];
        (m[0], m[6], m[12], m[18], m[24]) = (1.0, 1.0, 1.0, opacity.clamp(0.0, 1.0) as f32, 1.0);
        let (matrix, kind) = (ColorMatrix { m }, ColorAdjustTypeDefault);
        // SAFETY: `fading` is live until `drop`, and the matrix is copied.
        unsafe { GdipSetImageAttributesColorMatrix(self.fading, kind, true, &matrix, null_mut(), ColorMatrixFlagsDefault) };
    }

    fn ink(&self, argb: u32, opacity: f64) -> u32 {
        let turned = self.on_light && argb & 0xFF_FFFF == 0xFF_FFFF;
        fade(if turned { argb & 0xFF00_0000 } else { argb }, opacity)
    }

    /// One line of text, cut short if too long, centred on the area's height.
    pub fn text(&mut self, text: &[u16], font: Font, area: Rect, align: Align, argb: u32, opacity: f64) {
        self.lit_text(text, font, area, align, fade(argb, opacity), 1.0, Light::default());
    }

    /// How high text is, on as many lines as it needs.
    pub fn text_height(&mut self, text: &[u16], font: Font, width: f64) -> f64 {
        self.writer.height(text, font, width as f32).map_or(0.0, f64::from)
    }

    /// `zoom` grows it from the top left corner of its area. The light's edges are in units.
    #[allow(clippy::too_many_arguments)]
    pub fn lit_text(&mut self, text: &[u16], font: Font, area: Rect, align: Align, argb: u32, zoom: f64, light: Light) {
        let argb = self.ink(argb, 1.0);
        let (x, y, scale) = self.placed;
        // SAFETY: `graphics` is live, and once flushed nothing else touches the pixels, which are
        // as many as the picture was made with.
        let pixels = unsafe {
            GdipFlush(self.graphics, FlushIntentionSync);
            std::slice::from_raw_parts_mut(self.pixels, (self.width * self.height) as usize)
        };
        let light = Light { edges: light.edges.map(|e| e.map(|at| (y + f64::from(at) * scale) as f32)), ..light };
        // A line that moves would shake if its letters kept to whole rows.
        let still = scale == self.scale && light.edges.is_none();
        let origin = (x + area.x * scale, y + area.y * scale);
        let page = Page { pixels, width: self.width as usize, sides: self.sides, origin, scale: scale * zoom, still };
        let area = (0.0, 0.0, area.w as f32, area.h as f32);
        // If it fails, that text is missing until the next drawing.
        let _ = self.writer.write(page, text, font, area, align, argb, light);
    }

    fn round(&mut self, area: Rect, radius: f64) {
        let d = (radius.min(area.w.min(area.h) / 2.0) * 2.0).max(0.01) as f32;
        let (left, top) = (area.x as f32, area.y as f32);
        let (right, bottom) = ((area.x + area.w) as f32 - d, (area.y + area.h) as f32 - d);
        // SAFETY: as above.
        unsafe {
            GdipResetPath(self.path);
            GdipAddPathArc(self.path, left, top, d, d, 180.0, 90.0);
            GdipAddPathArc(self.path, right, top, d, d, 270.0, 90.0);
            GdipAddPathArc(self.path, right, bottom, d, d, 0.0, 90.0);
            GdipAddPathArc(self.path, left, bottom, d, d, 90.0, 90.0);
            GdipClosePathFigure(self.path);
        }
    }

    #[cfg(test)]
    pub fn save(&self, file: &std::path::Path) -> Result<()> {
        let png = windows::core::GUID::from_u128(0x557cf406_1a04_11d3_9a73_0000f81ef32e);
        let file = windows::core::HSTRING::from(file);
        // SAFETY: `image` is live and the other pointers outlive the call.
        check(unsafe { GdipSaveImageToFile(self.image.cast(), &file, &png, null_mut()) })
    }

    /// A pixel as alpha, red, green, blue.
    #[cfg(test)]
    pub fn pixel(&self, x: i32, y: i32) -> u32 {
        let mut argb = 0;
        // SAFETY: `image` is live; a place outside it is refused.
        check(unsafe { GdipBitmapGetPixel(self.image, x, y, &mut argb) }).unwrap();
        argb
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: each was made in `new` or `font` and is deleted once, users before what they use.
        unsafe {
            GdipDisposeImageAttributes(self.fading);
            GdipDeletePath(self.path);
            GdipDeleteBrush(self.brush.cast());
            GdipDeleteGraphics(self.graphics);
            GdipDisposeImage(self.image.cast());
            SelectObject(self.dc, self.replaced);
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.dib.into());
        }
    }
}

pub fn fade(argb: u32, opacity: f64) -> u32 {
    let alpha = f64::from(argb >> 24) * opacity.clamp(0.0, 1.0);
    (alpha as u32) << 24 | argb & 0xFF_FFFF
}
