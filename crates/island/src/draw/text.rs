//! Letters, laid out and drawn by DirectWrite on the processor. GDI+ spaces small text unevenly.
//! Without Direct2D it only says how much of each pixel a letter covers; the rest is done here.

use islet_core::text::paint;
use std::ffi::c_void;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{BOOL, IUnknown, IUnknownImpl, PCWSTR, Ref, Result, implement, w};

/// A family and how heavy it is.
pub type Face = (PCWSTR, i32);
pub const LIGHT: Face = (w!("Segoe UI"), 300);
pub const REGULAR: Face = (w!("Segoe UI"), 400);
pub const SEMIBOLD: Face = (w!("Segoe UI"), 600);
/// Comes with Windows 11.
pub const ICONS: Face = (w!("Segoe Fluent Icons"), 400);

/// A face from above and a size.
pub type Font = (Face, f32);

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Centre,
    Right,
    /// On as many lines as it needs, from the top.
    Wrapped,
}

/// Where text goes and how: from units there to pixels in `pixels`.
pub struct Page<'a> {
    pub pixels: &'a mut [u32],
    pub width: usize,
    /// The columns that letters may touch.
    pub sides: (i32, i32),
    /// Where the units start, in pixels, and how big one is.
    pub origin: (f64, f64),
    pub scale: f64,
    /// Whether it stays where it is: then letters sit on whole rows, which is sharper.
    pub still: bool,
}

/// How text is lit, beside its colour.
#[derive(Clone, Copy, Default)]
pub struct Light {
    /// Rows of pixels where it starts to show, shows fully, starts to fade and is gone.
    pub edges: Option<[f32; 4]>,
    /// How many letters are sung. The others are dimmer.
    pub sung: Option<f64>,
}

/// Where the singing is, in pixels: the top and bottom of its line, and the place on it.
struct Sweep {
    top: f32,
    bottom: f32,
    x: f32,
    /// Half as wide as the change from sung to not.
    soft: f32,
    right_to_left: bool,
}

/// How much shows of what isn't sung yet.
const AHEAD: f32 = 150.0 / 255.0;

impl Sweep {
    /// How much a letter shows at `x`, on the line with that baseline.
    fn at(&self, x: i32, baseline: f32) -> f32 {
        let behind = match () {
            _ if baseline < self.top => 1.0,
            _ if baseline > self.bottom => 0.0,
            _ => {
                let past = if self.right_to_left { x as f32 - self.x } else { self.x - x as f32 };
                (past / self.soft / 2.0 + 0.5).clamp(0.0, 1.0)
            }
        };
        AHEAD + (1.0 - AHEAD) * behind
    }
}

pub struct Writer {
    factory: IDWriteFactory2,
    pen: IDWriteTextRenderer,
    formats: Vec<((Font, Align), IDWriteTextFormat)>,
    /// Kept, so drawing allocates less.
    coverage: Vec<u8>,
    /// Thin white letters on black look thinner than they are, so their soft edges are strengthened.
    fuller: [u8; 256],
}

impl Writer {
    pub fn new() -> Result<Self> {
        // SAFETY: takes a constant and gives a new object.
        let factory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)? };
        let fuller = std::array::from_fn(|i| ((i as f64 / 255.0).powf(1.0 / 1.4) * 255.0).round() as u8);
        Ok(Self { factory, pen: Pen.into(), formats: vec![], coverage: vec![], fuller })
    }

    /// How wide text is, on one line.
    pub fn width(&mut self, text: &[u16], font: Font) -> Result<f32> {
        // The one format that cuts nothing short, and there's room for any line.
        let format = self.format(font, Align::Wrapped)?;
        let mut size = DWRITE_TEXT_METRICS::default();
        // SAFETY: `size` is live.
        unsafe { self.factory.CreateTextLayout(text, &format, f32::MAX, f32::MAX)?.GetMetrics(&mut size)? };
        Ok(size.width)
    }

    /// How high text is, on as many lines as it needs.
    pub fn height(&mut self, text: &[u16], font: Font, width: f32) -> Result<f32> {
        let format = self.format(font, Align::Wrapped)?;
        let mut size = DWRITE_TEXT_METRICS::default();
        // SAFETY: `size` is live.
        unsafe { self.factory.CreateTextLayout(text, &format, width, f32::MAX)?.GetMetrics(&mut size)? };
        Ok(size.height)
    }

    /// One line, cut short if too long, in the middle of the area's height, unless it's wrapped.
    #[allow(clippy::too_many_arguments)]
    pub fn write(
        &mut self,
        page: Page,
        text: &[u16],
        font: Font,
        (x, y, w, h): (f32, f32, f32, f32),
        align: Align,
        argb: u32,
        light: Light,
    ) -> Result<()> {
        let format = self.format(font, align)?;
        // SAFETY: `job` and everything in it outlive `Draw`, the only call that uses them.
        unsafe {
            let layout = self.factory.CreateTextLayout(text, &format, w, h)?;
            let sweep = match light.sung {
                Some(sung) if sung < text.len() as f64 => Some(sweep(&layout, &page, (x, y), sung, font.1)?),
                _ => None,
            };
            let edges = light.edges;
            let mut job = Job { page, argb, edges, sweep, factory: &self.factory, coverage: &mut self.coverage, fuller: &self.fuller };
            layout.Draw(Some((&raw mut job).cast()), &self.pen, x, y)
        }
    }

    fn format(&mut self, font: Font, align: Align) -> Result<IDWriteTextFormat> {
        if let Some((_, format)) = self.formats.iter().find(|f| f.0 == (font, align)) {
            return Ok(format.clone());
        }
        let ((family, weight), size) = font;
        // SAFETY: the names are constants, and the options outlive the call that copies them.
        let format = unsafe {
            let format = self.factory.CreateTextFormat(
                family,
                None,
                DWRITE_FONT_WEIGHT(weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            )?;
            format.SetTextAlignment(match align {
                Align::Left | Align::Wrapped => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Centre => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            if align == Align::Wrapped {
                self.formats.push(((font, align), format.clone()));
                return Ok(format);
            }
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let dots = self.factory.CreateEllipsisTrimmingSign(&format)?;
            let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
            format.SetTrimming(&trimming, &dots)?;
            format
        };
        self.formats.push(((font, align), format.clone()));
        Ok(format)
    }
}

/// Finds the place of a letter, and how far into it the singing is.
///
/// # Safety
/// `layout` is live.
unsafe fn sweep(layout: &IDWriteTextLayout, page: &Page, (x, y): (f32, f32), sung: f64, size: f32) -> Result<Sweep> {
    let (mut from, mut to, mut top) = (0.0, 0.0, 0.0);
    let mut letter = DWRITE_HIT_TEST_METRICS::default();
    // SAFETY: every place to write to is live.
    unsafe {
        layout.HitTestTextPosition(sung as u32, true, &mut to, &mut top, &mut letter)?;
        layout.HitTestTextPosition(sung as u32, false, &mut from, &mut top, &mut letter)?;
    }
    // Several letters can share one shape, as in Devanagari, so it's a part of all of those.
    let part = (sung - f64::from(letter.textPosition)) / f64::from(letter.length.max(1));
    let pixels = |at: f32, start: f64| (f64::from(at) * page.scale + start) as f32;
    Ok(Sweep {
        top: pixels(y + letter.top, page.origin.1),
        bottom: pixels(y + letter.top + letter.height, page.origin.1),
        x: pixels(x + from + (to - from) * part as f32, page.origin.0),
        soft: size * page.scale as f32,
        right_to_left: letter.bidiLevel % 2 == 1,
    })
}

/// What the pen needs while one text is drawn.
struct Job<'a> {
    page: Page<'a>,
    argb: u32,
    edges: Option<[f32; 4]>,
    sweep: Option<Sweep>,
    factory: &'a IDWriteFactory2,
    coverage: &'a mut Vec<u8>,
    fuller: &'a [u8; 256],
}

impl Job<'_> {
    /// Emoji are several shapes on top of each other, each in its own colour.
    ///
    /// shortcut: each fades on its own, so while an emoji fades its lower shapes show through; draw
    /// it aside first if that's ever seen.
    fn run(&mut self, x: f32, y: f32, run: *const DWRITE_GLYPH_RUN) -> Result<()> {
        // SAFETY: DirectWrite keeps `run` live during the call, and each shape until the next.
        unsafe {
            let shapes = self.factory.TranslateColorGlyphRun(x, y, run, None, DWRITE_MEASURING_MODE_NATURAL, None, 0);
            // Nearly always an error, which says the font has no colours.
            let Ok(shapes) = shapes else { return self.letters(x, y, run, self.argb, true) };
            while shapes.MoveNext()?.as_bool() {
                let shape = &*shapes.GetCurrentRun()?;
                const TEXTS_OWN: u16 = 0xFFFF;
                let argb = if shape.paletteIndex == TEXTS_OWN {
                    self.argb
                } else {
                    let c = shape.runColor;
                    let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u32;
                    let alpha = (self.argb >> 24) as f32 / 255.0 * c.a;
                    byte(alpha) << 24 | byte(c.r) << 16 | byte(c.g) << 8 | byte(c.b)
                };
                self.letters(shape.baselineOriginX, shape.baselineOriginY, &shape.glyphRun, argb, false)?;
            }
        }
        Ok(())
    }

    fn letters(&mut self, x: f32, y: f32, run: *const DWRITE_GLYPH_RUN, argb: u32, fuller: bool) -> Result<()> {
        let Page { pixels, width, sides, origin, scale, still } = &mut self.page;
        let to_pixels = |at: f32, start: f64| f64::from(at) * *scale + start;
        let (x, y) = (to_pixels(x, origin.0), to_pixels(y, origin.1));
        let y = if *still { y.round() } else { y };
        let baseline = y as f32;
        let zoom = DWRITE_MATRIX { m11: *scale as f32, m22: *scale as f32, dx: x as f32, dy: y as f32, ..Default::default() };
        // SAFETY: DirectWrite keeps `run` live during the call, and the buffer is as big as its area.
        let area = unsafe {
            let letters = self.factory.CreateGlyphRunAnalysis(
                run,
                Some(&zoom),
                DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                DWRITE_MEASURING_MODE_NATURAL,
                // Fitting letters to the pixels would make them jump about while the card opens.
                DWRITE_GRID_FIT_MODE_DISABLED,
                DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
                0.0,
                0.0,
            )?;
            let area: RECT = letters.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1)?;
            let size = (area.right - area.left).max(0) as usize * (area.bottom - area.top).max(0) as usize;
            if size == 0 {
                return Ok(()); // spaces
            }
            self.coverage.resize(size, 0);
            letters.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &area, self.coverage)?;
            area
        };
        for (row, y) in self.coverage.chunks_exact((area.right - area.left) as usize).zip(area.top..) {
            let shows = self.edges.map_or(1.0, |[start, full, fading, gone]| {
                let y = y as f32 + 0.5;
                ((y - start) / (full - start)).min((gone - y) / (gone - fading)).clamp(0.0, 1.0)
            });
            if shows == 0.0 {
                continue;
            }
            for (&coverage, x) in row.iter().zip(area.left..) {
                let inside = coverage > 0 && y >= 0 && (sides.0..sides.1).contains(&x);
                if let Some(pixel) = pixels.get_mut(y.max(0) as usize * *width + x.max(0) as usize).filter(|_| inside) {
                    let coverage = if fuller { self.fuller[usize::from(coverage)] } else { coverage };
                    let shows = shows * self.sweep.as_ref().map_or(1.0, |s| s.at(x, baseline));
                    paint(pixel, argb, (f32::from(coverage) * shows) as u8);
                }
            }
        }
        Ok(())
    }
}

/// DirectWrite calls this back with each stretch of letters in one font.
#[implement(IDWriteTextRenderer)]
struct Pen;

impl IDWritePixelSnapping_Impl for Pen_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> {
        Ok(true.into()) // done in `letters`
    }

    fn GetCurrentTransform(&self, _: *const c_void, transform: *mut DWRITE_MATRIX) -> Result<()> {
        // SAFETY: DirectWrite gives a place to write to.
        unsafe { *transform = DWRITE_MATRIX { m11: 1.0, m22: 1.0, ..Default::default() } };
        Ok(())
    }

    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for Pen_Impl {
    fn DrawGlyphRun(
        &self,
        job: *const c_void,
        x: f32,
        y: f32,
        _: DWRITE_MEASURING_MODE,
        run: *const DWRITE_GLYPH_RUN,
        _: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        // SAFETY: it's the job given to `Draw` in `write`, which nothing else touches meanwhile.
        unsafe { &mut *job.cast_mut().cast::<Job>() }.run(x, y, run)
    }

    fn DrawUnderline(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_UNDERLINE, _: Ref<IUnknown>) -> Result<()> {
        Ok(())
    }

    fn DrawStrikethrough(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: *const DWRITE_STRIKETHROUGH,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Ok(())
    }

    /// The three dots, which draw themselves with this same pen.
    fn DrawInlineObject(
        &self,
        job: *const c_void,
        x: f32,
        y: f32,
        dots: Ref<IDWriteInlineObject>,
        sideways: BOOL,
        right_to_left: BOOL,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        let pen: IDWriteTextRenderer = self.to_interface();
        // SAFETY: passes on what DirectWrite gave.
        unsafe { dots.ok()?.Draw(Some(job), &pen, x, y, sideways.as_bool(), right_to_left.as_bool(), None) }
    }
}
