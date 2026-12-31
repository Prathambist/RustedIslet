//! Draws the player with the graphics card: Direct2D onto the window, or onto a picture for the tests.
//! Sizes are the screen's own pixels.

use crate::cover::Art;
use crate::motion::{BUTTONS, LEAD, Motion, Spot, accents};
use crate::rows;
use islet_core::clock::Clock;
use islet_core::cover::{NO_COVER, stand_in};
use islet_core::playback::TimeText;
use islet_core::show::{Places, Show};
use islet_core::{lyrics, stage::Style};
use std::f32::consts::PI;
use windows::Win32::Foundation::{DXGI_STATUS_OCCLUDED, HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{HSTRING, Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

const WHITE: u32 = 0xFFFF_FFFF;
/// Words still to be sung, beside those that are.
const UNSUNG: f64 = 0.66;
const PLAY: u16 = 0xE768;
const PAUSE: u16 = 0xE769;
/// Colour emoji, and letters free to stand between two pixels, so slow scrolling doesn't tremble.
const LETTERS: D2D1_DRAW_TEXT_OPTIONS =
    D2D1_DRAW_TEXT_OPTIONS(D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT.0 | D2D1_DRAW_TEXT_OPTIONS_NO_SNAP.0);

/// The window's side of it. Dropped with the painter.
struct Window {
    swap: IDXGISwapChain1,
    composition: IDCompositionDevice,
    group: IDCompositionEffectGroup,
    /// Keeps the window's picture in place.
    _target: IDCompositionTarget,
    opacity: f64,
}

struct Fonts {
    /// The title, the artist, the times, the clock in the corner, the large one and its date.
    title: IDWriteTextFormat,
    artist: IDWriteTextFormat,
    times: IDWriteTextFormat,
    paused: IDWriteTextFormat,
    clock: IDWriteTextFormat,
    large: IDWriteTextFormat,
    date: IDWriteTextFormat,
    icon: IDWriteTextFormat,
    large_icon: IDWriteTextFormat,
    initials: IDWriteTextFormat,
}

/// A song's still parts, drawn once: its cover with the names under it, and its backdrop.
struct Face {
    front: ID2D1Bitmap1,
    back: Option<ID2D1Bitmap1>,
}

pub struct Painter {
    dc: ID2D1DeviceContext,
    target: ID2D1Bitmap1,
    window: Option<Window>,
    write: IDWriteFactory,
    text: rows::Text,
    fonts: Fonts,
    brush: ID2D1SolidColorBrush,
    blur: ID2D1Effect,
    vignette: ID2D1RadialGradientBrush,
    /// Fades the lyrics at the screen's top and bottom.
    edges: ID2D1LinearGradientBrush,
    pub places: Places,
    size: (f64, f64),
    /// Where the island is, which it grows out of, and whether it's the player rather than the screensaver.
    origin: (f64, f64),
    pub player: bool,
    style: Style,
    face: Option<Face>,
    before: Option<Face>,
    colour: u32,
    lines: Vec<rows::Line>,
}

/// What changes from one picture to the next, apart from the movement.
pub struct Now<'a> {
    pub show: &'a Show,
    pub ticks: i64,
    pub clock: &'a Clock,
    /// Where the bar is held, as a share of the song.
    pub held: Option<f64>,
}

pub struct Setup {
    pub size: (u32, u32),
    /// Pixels to Windows' units.
    pub scale: f64,
    pub origin: (f64, f64),
    pub player: bool,
    pub style: Style,
}

fn rgba(argb: u32, opacity: f64) -> D2D1_COLOR_F {
    let part = |shift: u32| (argb >> shift & 0xFF) as f32 / 255.0;
    D2D1_COLOR_F { r: part(16), g: part(8), b: part(0), a: part(24) * opacity as f32 }
}

fn grey(level: f64) -> D2D1_COLOR_F {
    let v = level.clamp(0.0, 1.0) as f32;
    D2D1_COLOR_F { r: v, g: v, b: v, a: 1.0 }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> D2D_RECT_F {
    D2D_RECT_F { left: x as f32, top: y as f32, right: (x + w) as f32, bottom: (y + h) as f32 }
}

fn at(x: f64, y: f64) -> Vector2 {
    Vector2 { x: x as f32, y: y as f32 }
}

fn stop(position: f32, color: D2D1_COLOR_F) -> D2D1_GRADIENT_STOP {
    D2D1_GRADIENT_STOP { position, color }
}

fn smooth(x: f64) -> f64 {
    x * x * (3.0 - 2.0 * x)
}

const PIXELS: D2D1_PIXEL_FORMAT =
    D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };

fn kind(options: D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 { pixelFormat: PIXELS, dpiX: 96.0, dpiY: 96.0, bitmapOptions: options, ..Default::default() }
}

/// The graphics card, or the processor where there's none that will do.
fn device() -> Result<ID3D11Device> {
    let make = |driver| {
        let mut device = None;
        // SAFETY: only `device` is written, and it's live.
        unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_SINGLETHREADED,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )?;
        }
        device.ok_or_else(windows::core::Error::empty)
    };
    make(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| make(D3D_DRIVER_TYPE_WARP))
}

impl Window {
    fn new(window: HWND, device: &IDXGIDevice, (width, height): (u32, u32)) -> Result<Self> {
        let description = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            ..Default::default()
        };
        // SAFETY: `window` is this thread's own and outlives the painter. The rest are live objects.
        unsafe {
            let factory: IDXGIFactory2 = device.GetAdapter()?.GetParent()?;
            let swap = factory.CreateSwapChainForComposition(device, &description, None)?;
            let composition: IDCompositionDevice = DCompositionCreateDevice(device)?;
            let target = composition.CreateTargetForHwnd(window, true)?;
            let visual = composition.CreateVisual()?;
            // It fades with Windows' own compositor, so the desktop shows through without being copied.
            let group = composition.CreateEffectGroup()?;
            group.SetOpacity2(0.0)?;
            visual.SetEffect(&group)?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            composition.Commit()?;
            Ok(Self { swap, composition, group, _target: target, opacity: 0.0 })
        }
    }

    fn show(&mut self, opacity: f64) -> Result<()> {
        // SAFETY: plain calls on live objects. Waits for the screen, which paces the drawing.
        unsafe {
            if self.opacity != opacity {
                self.opacity = opacity;
                self.group.SetOpacity2(opacity as f32)?;
                self.composition.Commit()?;
            }
            let shown = self.swap.Present(1, DXGI_PRESENT(0));
            if shown == DXGI_STATUS_OCCLUDED {
                // Nobody sees it, so it didn't wait.
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            shown.ok()
        }
    }
}

impl Fonts {
    fn new(write: &IDWriteFactory, Places { unit, clock, .. }: Places) -> Result<Self> {
        let words = rows::family(write, [w!("Segoe UI Variable Display"), w!("Segoe UI")])?;
        let icons = rows::family(write, [w!("Segoe Fluent Icons"), w!("Segoe MDL2 Assets")])?;
        let (left, right, middle) =
            (DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_ALIGNMENT_CENTER);
        let make = |family, weight, size: f64, align| {
            // SAFETY: the names are constants, and every object is live.
            unsafe {
                let made = write.CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    (size * unit) as f32,
                    w!("en-us"),
                )?;
                made.SetTextAlignment(align)?;
                made.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                if align == middle {
                    made.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                }
                let dots = write.CreateEllipsisTrimmingSign(&made)?;
                made.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &dots)?;
                Ok::<_, windows::core::Error>(made)
            }
        };
        let (light, normal, bold) = (DWRITE_FONT_WEIGHT_LIGHT, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD);
        let title = make(words, bold, 32.0, left)?;
        // SAFETY: a live object of this function's own.
        unsafe { title.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)? };
        Ok(Self {
            title,
            artist: make(words, normal, 21.0, left)?,
            times: make(words, normal, 15.0, right)?,
            paused: make(words, bold, 14.0, middle)?,
            clock: make(words, light, 27.0, right)?,
            large: make(words, light, 150.0 * clock / unit, left)?,
            date: make(words, normal, 32.0 * clock / unit, left)?,
            icon: make(icons, normal, 20.0, middle)?,
            large_icon: make(icons, normal, 30.0, middle)?,
            initials: make(words, bold, 120.0, middle)?,
        })
    }
}

impl Painter {
    /// For a window of this thread, or for `picture` without one.
    pub fn new(window: Option<HWND>, setup: Setup) -> Result<Self> {
        let (w, h) = (f64::from(setup.size.0), f64::from(setup.size.1));
        let places = Places::new(w, h, setup.player);
        let u = places.unit;
        // SAFETY: every object is live and stays on this thread, and pointers are to locals that outlive the calls.
        unsafe {
            let dxgi: IDXGIDevice = device()?.cast()?;
            let window = window.map(|window| Window::new(window, &dxgi, setup.size)).transpose()?;
            let dc = D2D1CreateDevice(&dxgi, None)?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let target = match &window {
                Some(window) => {
                    let mut kind = kind(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW);
                    kind.pixelFormat.alphaMode = D2D1_ALPHA_MODE_IGNORE;
                    let surface: IDXGISurface = window.swap.GetBuffer(0)?;
                    dc.CreateBitmapFromDxgiSurface(&surface, Some(&kind))?
                }
                None => {
                    let size = D2D_SIZE_U { width: setup.size.0, height: setup.size.1 };
                    dc.CreateBitmap(size, None, 0, &kind(D2D1_BITMAP_OPTIONS_TARGET))?
                }
            };
            dc.SetTarget(&target);
            dc.SetDpi(96.0, 96.0);
            // ClearType's coloured edges show on moving and fading letters.
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let blur = dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;
            let dark = [stop(0.35, rgba(0, 0.0)), stop(1.0, D2D1_COLOR_F { a: 170.0 / 255.0, ..Default::default() })];
            let vignette = dc.CreateRadialGradientBrush(
                &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: at(w / 2.0, h / 2.0),
                    gradientOriginOffset: at(0.0, 0.0),
                    radiusX: (w * 0.85) as f32,
                    radiusY: (h * 0.85) as f32,
                },
                None,
                &gradient(&dc, &dark)?,
            )?;
            let seen = [stop(0.0, rgba(0, 0.0)), stop(0.06, rgba(WHITE, 1.0)), stop(0.92, rgba(WHITE, 1.0)), stop(1.0, rgba(0, 0.0))];
            let edges = dc.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: at(0.0, 0.0), endPoint: at(0.0, h) },
                None,
                &gradient(&dc, &seen)?,
            )?;
            let letters = (46.0 * u).clamp(26.0 * setup.scale, 64.0 * setup.scale);
            Ok(Self {
                brush: dc.CreateSolidColorBrush(&rgba(WHITE, 1.0), None)?,
                text: rows::Text::new(&write, letters as f32)?,
                fonts: Fonts::new(&write, places)?,
                dc,
                target,
                window,
                write,
                blur,
                vignette,
                edges,
                places,
                size: (w, h),
                origin: setup.origin,
                player: setup.player,
                style: setup.style,
                face: None,
                before: None,
                colour: NO_COVER,
                lines: vec![],
            })
        }
    }

    /// Lays the lyrics out, and gives each line's top and height.
    pub fn set_lines(&mut self, lines: &[lyrics::Line]) -> Result<Vec<(f64, f64)>> {
        self.lines.clear();
        let (mut top, mut rows) = (0.0, Vec::with_capacity(lines.len()));
        for line in lines {
            let made = self.text.line(&String::from_utf16_lossy(&line.text), self.places.lyrics.1 as f32)?;
            rows.push((top, f64::from(made.height)));
            top += f64::from(made.height) + 22.0 * self.places.unit;
            self.lines.push(made);
        }
        Ok(rows)
    }

    /// A new song or cover. The one before stays until `forget`.
    pub fn set_face(&mut self, show: &Show, art: Option<&Art>) -> Result<()> {
        self.colour = art.map_or(NO_COVER, |art| art.colour);
        let back = art.map(|art| self.bitmap(&art.blur, art.blur_width, art.blur_height)).transpose()?;
        let front = self.front(show, art)?;
        self.before = self.face.replace(Face { front, back });
        Ok(())
    }

    pub fn has_face(&self) -> bool {
        self.face.is_some()
    }

    /// Lets go of the song before, once it's gone.
    pub fn forget(&mut self) {
        if self.before.take().is_some() {
            // Direct2D keeps what it drew each title with, which adds up over a night of songs.
            // SAFETY: plain calls on a live object. What's still needed is made again.
            unsafe {
                if let Ok(device) = self.dc.GetDevice() {
                    device.ClearResources(0);
                }
            }
        }
    }

    fn bitmap(&self, pixels: &[u32], width: u32, height: u32) -> Result<ID2D1Bitmap1> {
        assert!(pixels.len() >= width as usize * height as usize);
        let size = D2D_SIZE_U { width, height };
        // SAFETY: there are that many pixels, which are copied.
        unsafe { self.dc.CreateBitmap(size, Some(pixels.as_ptr().cast()), width * 4, &kind(D2D1_BITMAP_OPTIONS_NONE)) }
    }

    /// Room round the cover for its glow.
    fn margin(&self) -> f64 {
        (100.0 * self.places.unit).ceil()
    }

    fn front(&self, show: &Show, art: Option<&Art>) -> Result<ID2D1Bitmap1> {
        let (p, m) = (self.places, self.margin());
        let (u, side) = (p.unit, p.side);
        let size = D2D_SIZE_U { width: (side + 2.0 * m).ceil() as u32, height: (side + 170.0 * u + 2.0 * m).ceil() as u32 };
        let corner = (22.0 * u) as f32;
        let square = D2D1_ROUNDED_RECT { rect: rect(m, m, side, side), radiusX: corner, radiusY: corner };
        let dc = &self.dc;
        // SAFETY: every object is live and this thread's. The target is put back even if drawing failed.
        unsafe {
            let made = dc.CreateBitmap(size, None, 0, &kind(D2D1_BITMAP_OPTIONS_TARGET))?;
            let glow = dc.CreateCommandList()?;
            dc.SetTarget(&glow);
            dc.BeginDraw();
            dc.SetTransform(&Matrix3x2::identity());
            dc.FillRoundedRectangle(&square, self.fill(rgba(accents(self.colour).0, 0.4)));
            let done = dc.EndDraw(None, None).and_then(|()| glow.Close());
            dc.SetTarget(&made);
            dc.BeginDraw();
            dc.Clear(None);
            let drawn = done.and_then(|()| {
                self.draw_blurred(&glow, 30.0 * u)?;
                dc.FillRoundedRectangle(&square, &self.cover(show, art, m)?);
                if art.is_none() {
                    let initials: Vec<u16> = stand_in(&show.title, &show.artist).2.encode_utf16().collect();
                    self.words(&initials, &self.fonts.initials, rect(m, m, side, side), rgba(WHITE, 0.9));
                }
                let title = self.write.CreateTextLayout(&utf16(&show.title), &self.fonts.title, side as f32, (32.0 * 2.9 * u) as f32)?;
                let mut tall = DWRITE_TEXT_METRICS::default();
                title.GetMetrics(&mut tall)?;
                let top = m + side + 28.0 * u;
                dc.DrawTextLayout(at(m, top), &title, self.fill(rgba(WHITE, 1.0)), LETTERS);
                let below = top + f64::from(tall.height) + 6.0 * u;
                self.words(&utf16(&show.artist), &self.fonts.artist, rect(m, below, side, 31.0 * u), rgba(WHITE, 0.66));
                Ok(())
            });
            let ended = dc.EndDraw(None, None);
            dc.SetTarget(&self.target);
            drawn.and(ended).map(|()| made)
        }
    }

    /// What fills the cover's square: the picture, or two colours from the song's name.
    fn cover(&self, show: &Show, art: Option<&Art>, m: f64) -> Result<ID2D1Brush> {
        let side = self.places.side;
        // SAFETY: every object is live, and pointers are to locals that outlive the calls.
        unsafe {
            let Some(art) = art else {
                let (from, to, _) = stand_in(&show.title, &show.artist);
                let ends = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: at(m, m), endPoint: at(m + side, m + side) };
                let colours = gradient(&self.dc, &[stop(0.0, rgba(from, 1.0)), stop(1.0, rgba(to, 1.0))])?;
                return self.dc.CreateLinearGradientBrush(&ends, None, &colours)?.cast();
            };
            let picture = self.bitmap(&art.pixels, art.side, art.side)?;
            let brush = self.dc.CreateBitmapBrush(&picture, None, None)?;
            brush.SetInterpolationMode1(D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC);
            let grown = (side / f64::from(art.side)) as f32;
            brush.SetTransform(&(Matrix3x2::scale(grown, grown) * Matrix3x2::translation(m as f32, m as f32)));
            brush.cast()
        }
    }

    /// The one brush in this colour, until it's asked for the next.
    fn fill(&self, colour: D2D1_COLOR_F) -> &ID2D1SolidColorBrush {
        // SAFETY: a live object of this thread, and a live colour.
        unsafe { self.brush.SetColor(&colour) };
        &self.brush
    }

    fn words(&self, text: &[u16], font: &IDWriteTextFormat, place: D2D_RECT_F, colour: D2D1_COLOR_F) {
        // SAFETY: called between BeginDraw and EndDraw, with live objects.
        unsafe { self.dc.DrawText(text, font, &place, self.fill(colour), D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL) };
    }

    /// Draws a list blurred this much, between BeginDraw and EndDraw.
    fn draw_blurred(&self, list: &ID2D1CommandList, deviation: f64) -> Result<()> {
        // SAFETY: live objects, and the property is a float as said.
        unsafe {
            self.blur.SetInput(0, list, true);
            let deviation = (deviation as f32).to_ne_bytes();
            self.blur.SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &deviation)?;
            let out = self.blur.GetOutput()?;
            self.dc.DrawImage(&out, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
        }
        Ok(())
    }

    /// Draws the next picture and shows it.
    pub fn paint(&mut self, motion: &Motion, now: &Now) -> Result<()> {
        let (opacity, grown) = motion.opening();
        let centre = Vector2 { x: self.origin.0 as f32, y: self.origin.1 as f32 };
        let stage = Matrix3x2::scale_around(grown as f32, grown as f32, centre);
        // SAFETY: every object is live and this thread's, and everything is drawn between BeginDraw and EndDraw.
        let drawn = unsafe {
            self.dc.BeginDraw();
            // These have a target of their own, so they come before the picture itself.
            let lines = self.prepare_lines(motion, now);
            self.dc.SetTarget(&self.target);
            self.dc.SetTransform(&stage);
            self.dc.Clear(Some(&D2D1_COLOR_F { a: 1.0, ..Default::default() }));
            let drawn = lines.and_then(|lines| {
                self.backdrop(motion, &stage);
                self.dc.SetTransform(&stage);
                self.column(motion, now);
                self.lyrics(&lines, &stage)?;
                self.dc.SetTransform(&stage);
                self.controls(motion, now, &stage);
                Ok(())
            });
            let ended = self.dc.EndDraw(None, None);
            drawn.and(ended)
        };
        drawn?;
        self.window.as_mut().map_or(Ok(()), |window| window.show(opacity))
    }

    unsafe fn backdrop(&self, motion: &Motion, stage: &Matrix3x2) {
        let (w, h) = self.size;
        let all = rect(0.0, 0.0, w, h);
        let (scale, x, y) = motion.drift();
        let drift = Matrix3x2::scale_around(scale as f32, scale as f32, at(w / 2.0, h / 2.0))
            * Matrix3x2::translation((x * w) as f32, (y * h) as f32);
        let draw = |face: &Option<Face>, opacity: f64| {
            if let Some(back) = face.as_ref().and_then(|face| face.back.as_ref()).filter(|_| opacity > 0.0) {
                // SAFETY: the caller draws, with live objects.
                unsafe { self.dc.DrawBitmap(back, Some(&all), opacity as f32, D2D1_INTERPOLATION_MODE_LINEAR, None, None) };
            }
        };
        // SAFETY: as above.
        unsafe {
            self.dc.SetTransform(&(drift * *stage));
            draw(&self.face, 1.0);
            draw(&self.before, motion.before().0);
            self.dc.SetTransform(stage);
            // Darker, tinted with the cover's own colour, and darkest in the corners.
            self.dc.FillRectangle(&all, self.fill(D2D1_COLOR_F { a: 170.0 / 255.0, ..Default::default() }));
            self.dc.FillRectangle(&all, self.fill(rgba(motion.tint(), 0.34)));
            self.dc.FillRectangle(&all, &self.vignette);
        }
    }

    /// The cover, the names, the bar and its times.
    unsafe fn column(&self, motion: &Motion, now: &Now) {
        let (p, u, m) = (self.places, self.places.unit, self.margin());
        let before = motion.before().1;
        for (face, opacity) in [(&self.before, before), (&self.face, 1.0 - before)] {
            let Some(face) = face.as_ref().filter(|_| opacity > 0.0) else { continue };
            // SAFETY: the caller draws, with live objects.
            unsafe {
                let size = face.front.GetSize();
                let place = rect(p.left - m, p.top - m, size.width.into(), size.height.into());
                self.dc.DrawBitmap(&face.front, Some(&place), opacity as f32, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
            }
        }
        let time = now.show.timeline;
        let duration = time.duration.max(0);
        if duration > 0 {
            let position = now.held.map_or(time.at(now.ticks), |share| (share * duration as f64) as i64);
            let share = position as f64 / duration as f64;
            let bar = |width: f64| D2D1_ROUNDED_RECT {
                rect: rect(p.left, p.bar, width, 5.0 * u),
                radiusX: (2.5 * u) as f32,
                radiusY: (2.5 * u) as f32,
            };
            // SAFETY: as above.
            unsafe {
                self.dc.FillRoundedRectangle(&bar(p.side), self.fill(rgba(WHITE, 56.0 / 255.0)));
                self.dc.FillRoundedRectangle(&bar(p.side * share), self.fill(rgba(accents(self.colour).1, 1.0)));
            }
            let below = |width: f64| rect(p.left, p.bar + 14.0 * u, width, 22.0 * u);
            let passed = TimeText::new(position, false);
            self.time(passed.as_slice(), below(p.side), false);
            self.time(TimeText::new(duration - position, true).as_slice(), below(p.side), true);
        }
        if !time.playing && !self.player {
            self.words(&utf16("PAUSED"), &self.fonts.paused, rect(p.left, p.bar + 12.0 * u, p.side, 24.0 * u), rgba(WHITE, 0.55));
        }
    }

    fn time(&self, text: &[u16], place: D2D_RECT_F, right: bool) {
        let align = if right { DWRITE_TEXT_ALIGNMENT_TRAILING } else { DWRITE_TEXT_ALIGNMENT_LEADING };
        // SAFETY: a live object of this thread. It's a constant it knows.
        let _ = unsafe { self.fonts.times.SetTextAlignment(align) };
        self.words(text, &self.fonts.times, place, rgba(WHITE, 0.6));
    }

    unsafe fn controls(&self, motion: &Motion, now: &Now, stage: &Matrix3x2) {
        let (p, u, (w, h)) = (self.places, self.places.unit, self.size);
        if self.lines.is_empty() {
            let u = p.clock;
            self.words(&now.clock.time, &self.fonts.large, rect(p.lyrics.0, h / 2.0 - 130.0 * u, p.lyrics.1, 220.0 * u), rgba(WHITE, 1.0));
            self.words(&now.clock.long, &self.fonts.date, rect(p.lyrics.0 + 6.0 * u, h / 2.0 + 62.0 * u, p.lyrics.1, 46.0 * u), rgba(WHITE, 0.65));
        } else {
            let right = w - (if self.player { 120.0 } else { 56.0 }) * u;
            self.words(&now.clock.time, &self.fonts.clock, rect(right - 220.0 * u, 38.0 * u, 220.0 * u, 40.0 * u), rgba(WHITE, 0.8));
        }
        let seen = motion.controls();
        if !self.player || seen == 0.0 {
            return;
        }
        for (spot, (light, pressed)) in BUTTONS.into_iter().zip(motion.lights) {
            let ((x, y), across) = self.button(spot);
            let glyph = match spot {
                Spot::Previous => 0xE892,
                Spot::Next => 0xE893,
                Spot::Exit => 0xE73F,
                _ if now.show.timeline.playing => PAUSE,
                _ => PLAY,
            };
            let font = if spot == Spot::PlayPause { &self.fonts.large_icon } else { &self.fonts.icon };
            let radius = (across / 2.0) as f32;
            // SAFETY: the caller draws, with live objects.
            unsafe {
                self.dc.SetTransform(&(Matrix3x2::scale_around(pressed as f32, pressed as f32, at(x, y)) * *stage));
                let round = D2D1_ELLIPSE { point: at(x, y), radiusX: radius, radiusY: radius };
                self.dc.FillEllipse(&round, self.fill(rgba(WHITE, light * seen * 34.0 / 255.0)));
            }
            self.words(&[glyph], font, rect(x - across / 2.0, y - across / 2.0, across, across), rgba(WHITE, seen));
        }
    }

    /// A button's middle, and how large it is.
    fn button(&self, spot: Spot) -> ((f64, f64), f64) {
        let (u, (x, y)) = (self.places.unit, self.places.buttons);
        match spot {
            Spot::Previous => ((x - 78.0 * u, y), 48.0 * u),
            Spot::Next => ((x + 78.0 * u, y), 48.0 * u),
            Spot::Exit => ((self.size.0 - 78.0 * u, 56.0 * u), 44.0 * u),
            _ => ((x, y), 64.0 * u),
        }
    }

    /// What's under the mouse there.
    pub fn spot(&self, x: f64, y: f64, motion: &Motion) -> Option<Spot> {
        let p = self.places;
        let on = |spot| {
            let ((mx, my), across) = self.button(spot);
            (x - mx).hypot(y - my) <= across / 2.0
        };
        if let Some(button) = BUTTONS.into_iter().find(|&spot| on(spot)) {
            return Some(button);
        }
        if (0.0..=p.side).contains(&(x - p.left)) && (y - p.bar - 2.0 * p.unit).abs() <= 13.0 * p.unit {
            return Some(Spot::Bar);
        }
        let inside = (0.0..=p.lyrics.1).contains(&(x - p.lyrics.0));
        let down = y - motion.scroll;
        let line = motion.rows.iter().position(|(top, height)| (*top..=top + height).contains(&down));
        line.filter(|_| inside).map(Spot::Line)
    }

    pub fn screen(&self) -> (u32, u32) {
        (self.size.0 as u32, self.size.1 as u32)
    }

    /// Whether the line being sung is still lighting up, word by word.
    pub fn sweeps(&self, motion: &Motion, show: &Show, ticks: i64) -> bool {
        self.style == Style::Stage
            && !motion.calm
            && show.timeline.playing
            && line_now(show, ticks).is_some_and(|line| (0.0..1.0).contains(&share(show, line, ticks)))
    }

    /// The mouse's place on the bar, as a share of the song.
    pub fn along(&self, x: f64) -> f64 {
        ((x - self.places.left) / self.places.side).clamp(0.0, 1.0)
    }

    /// Lines that are blurred, and the glow behind the one being sung, as lists to blur.
    fn prepare_lines(&self, motion: &Motion, now: &Now) -> Result<Vec<Seen>> {
        let sung = line_now(now.show, now.ticks);
        let mut seen = vec![];
        for (i, (&(top, height), &level)) in motion.rows.iter().zip(&motion.glow).enumerate() {
            let y = top + motion.scroll;
            if y + height < 0.0 || y > self.size.1 || i >= self.lines.len() {
                continue;
            }
            let blur = self.places.blur(y + height / 2.0);
            let sweeps = self.style == Style::Stage && !motion.calm;
            let share = match sung {
                Some(s) if sweeps && s == i => Some(share(now.show, i, now.ticks)),
                Some(s) if sweeps && s > i => Some(1.0),
                _ => None,
            };
            let shine = if share.is_some() { ((level - 0.74) / 0.26).clamp(0.0, 1.0) } else { 0.0 };
            let list = (blur >= 0.5).then(|| self.list(|| self.line(i, y, level, share, sung == Some(i)))).transpose()?;
            let glow = (shine > 0.01)
                .then(|| self.list(|| self.sweep(i, y, share.unwrap_or(0.0), rgba(accents(self.colour).1, shine), None)))
                .transpose()?;
            seen.push(Seen { i, y, level, share, now: sung == Some(i), blur, list, glow });
        }
        Ok(seen)
    }

    fn list(&self, draw: impl FnOnce() -> Result<()>) -> Result<ID2D1CommandList> {
        // SAFETY: called between BeginDraw and EndDraw, before anything is clipped, and `paint` sets the target after.
        unsafe {
            let list = self.dc.CreateCommandList()?;
            self.dc.SetTarget(&list);
            self.dc.SetTransform(&Matrix3x2::identity());
            draw()?;
            self.dc.SetTarget(None);
            list.Close()?;
            Ok(list)
        }
    }

    unsafe fn lyrics(&self, lines: &[Seen], stage: &Matrix3x2) -> Result<()> {
        if lines.is_empty() {
            return Ok(());
        }
        let u = self.places.unit;
        let (w, h) = self.size;
        // SAFETY: the caller draws, with live objects. The brush is only lent to the layer, so the copy isn't dropped.
        unsafe {
            let layer = D2D1_LAYER_PARAMETERS1 {
                contentBounds: rect(self.places.lyrics.0 - 80.0 * u, 0.0, w - self.places.lyrics.0 + 80.0 * u, h),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_ALIASED,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::transmute_copy(&self.edges),
                ..Default::default()
            };
            self.dc.PushLayer(&layer, None);
            let mut drawn = Ok(());
            for line in lines {
                self.dc.SetTransform(stage);
                if let Some(glow) = &line.glow {
                    // A tight one that makes the letters shine, and a wide soft one round them.
                    drawn = drawn.and(self.draw_blurred(glow, 22.0 * u / 3.0)).and(self.draw_blurred(glow, 5.0 * u / 3.0));
                }
                drawn = drawn.and(match &line.list {
                    Some(list) => self.draw_blurred(list, line.blur / 3.0),
                    None => self.line_on(line, stage),
                });
            }
            self.dc.PopLayer();
            drawn
        }
    }

    fn line_on(&self, line: &Seen, stage: &Matrix3x2) -> Result<()> {
        match line.share {
            Some(share) if line.now => self.sweep(line.i, line.y, share, grey(line.level), Some((grey(line.level * UNSUNG), stage))),
            _ => self.line(line.i, line.y, line.level, line.share, line.now),
        }
    }

    /// A line in one shade. One that's sung stays up where its words rose to.
    fn line(&self, i: usize, y: f64, level: f64, share: Option<f64>, now: bool) -> Result<()> {
        if let Some(share) = share.filter(|_| now) {
            return self.sweep(i, y, share, grey(level), Some((grey(level * UNSUNG), &Matrix3x2::identity())));
        }
        let up = if share.is_some() { 5.0 * self.places.unit } else { 0.0 };
        // SAFETY: called between BeginDraw and EndDraw, with live objects.
        unsafe { self.dc.DrawTextLayout(at(self.places.lyrics.0, y - up), &self.lines[i].layout, self.fill(grey(level)), LETTERS) };
        Ok(())
    }

    /// The line being sung, lit word by word. Each rises as it's sung, and swells a little on the way.
    /// Without a shade for what's still to come, only what's sung is drawn, for the glow.
    fn sweep(&self, i: usize, y: f64, share: f64, lit: D2D1_COLOR_F, rest: Option<(D2D1_COLOR_F, &Matrix3x2)>) -> Result<()> {
        let (line, x, u) = (&self.lines[i], self.places.lyrics.0, self.places.unit);
        let stage = rest.map_or(Matrix3x2::identity(), |(_, stage)| *stage);
        let dark = rest.map_or(D2D1_COLOR_F { a: 0.0, ..lit }, |(colour, _)| colour);
        for piece in &line.pieces {
            let sung = ((share - piece.from) / (piece.to - piece.from).max(1e-6)).clamp(0.0, 1.0) as f32;
            if sung == 0.0 && rest.is_none() {
                continue;
            }
            let (left, top) = (x as f32 + piece.left, y as f32 + piece.top);
            let grown = 1.0 + 0.07 * (PI * sung).sin();
            let foot = Vector2 { x: left + piece.width / 2.0, y: top + piece.height };
            let up = -5.0 * u as f32 * smooth(sung.into()) as f32;
            // A little beyond the word, as some letters lean out of their box, but not to the next one.
            let spare = piece.height * 0.08;
            let clip = D2D_RECT_F { left: left - spare, top, right: left + piece.width + spare, bottom: top + piece.height };
            // SAFETY: called between BeginDraw and EndDraw, with live objects, and the clip is taken off again.
            unsafe {
                let brush: ID2D1Brush = if sung == 0.0 || sung == 1.0 {
                    self.fill(if sung == 0.0 { dark } else { lit }).cast()?
                } else {
                    let soft = piece.height * 0.4;
                    let edge = (piece.width + soft) * sung;
                    let (from, to) = if piece.right_to_left {
                        (left + piece.width + soft - edge, left + piece.width - edge)
                    } else {
                        (left - soft + edge, left + edge)
                    };
                    let ends = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { x: from, y: 0.0 }, endPoint: Vector2 { x: to, y: 0.0 } };
                    self.dc.CreateLinearGradientBrush(&ends, None, &gradient(&self.dc, &[stop(0.0, lit), stop(1.0, dark)])?)?.cast()?
                };
                self.dc.SetTransform(&(Matrix3x2::scale_around(grown, grown, foot) * Matrix3x2::translation(0.0, up) * stage));
                self.dc.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                self.dc.DrawTextLayout(at(x, y), &line.layout, &brush, LETTERS);
                self.dc.PopAxisAlignedClip();
            }
        }
        Ok(())
    }

    /// The picture as it is, for the tests.
    #[cfg(test)]
    pub fn pixels(&self) -> Result<Vec<u32>> {
        let (width, height) = (self.size.0 as u32, self.size.1 as u32);
        // SAFETY: the copy is as large as the target, and what's read stays within its rows.
        unsafe {
            let copy = self.dc.CreateBitmap(
                D2D_SIZE_U { width, height },
                None,
                0,
                &kind(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW),
            )?;
            copy.CopyFromBitmap(None, &self.target, None)?;
            let map = copy.Map(D2D1_MAP_OPTIONS_READ)?;
            let row = |y: u32| std::slice::from_raw_parts(map.bits.add((y * map.pitch) as usize).cast::<u32>(), width as usize);
            let all = (0..height).flat_map(|y| row(y).iter().copied()).collect();
            copy.Unmap()?;
            Ok(all)
        }
    }
}

/// A line on the screen.
struct Seen {
    i: usize,
    y: f64,
    level: f64,
    /// How much of it is sung, where that's shown.
    share: Option<f64>,
    now: bool,
    blur: f64,
    list: Option<ID2D1CommandList>,
    glow: Option<ID2D1CommandList>,
}

fn line_now(show: &Show, ticks: i64) -> Option<usize> {
    lyrics::line_at(&show.lines, show.timeline.at(ticks) + LEAD)
}

/// How much of a line is sung.
fn share(show: &Show, line: usize, ticks: i64) -> f64 {
    let (time, this) = (show.timeline.at(ticks), &show.lines[line]);
    // Words with times of their own are lit as they're sung, a whole line a little early.
    let time = if this.words.is_empty() { time + LEAD } else { time };
    lyrics::sung(this, show.lines.get(line + 1).map(|l| l.at), time) / this.text.len().max(1) as f64
}

fn gradient(dc: &ID2D1DeviceContext, stops: &[D2D1_GRADIENT_STOP]) -> Result<ID2D1GradientStopCollection> {
    let target: &ID2D1RenderTarget = dc;
    // SAFETY: the stops are live for the call, which copies them.
    unsafe { target.CreateGradientStopCollection(stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) }
}

fn utf16(text: &str) -> Vec<u16> {
    HSTRING::from(text).to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cover;
    use islet_core::clock;
    use islet_core::lyrics::{Line, Word};
    use islet_core::playback::{SECOND, Timeline};

    fn save(name: &str, pixels: &[u32], (width, height): (u32, u32)) {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let file = cover::tests::bmp(width as i32, height as i32, |x, y| pixels[(y * width as i32 + x) as usize]);
        std::fs::write(folder.join(name), file).unwrap();
    }

    fn song(lines: Vec<Line>, playing: bool) -> Show {
        let timeline = Timeline { playing, position: 63 * SECOND, duration: 204 * SECOND, updated: 0, rate: 1.0 };
        Show { title: "Midnight on the Long Way Home".into(), artist: "The Paper Lanterns & Friends".into(), timeline, lines }
    }

    fn lines(of: &[&str]) -> Vec<Line> {
        let line = |(i, text): (usize, &&str)| Line { at: (i as i64 * 6 + 40) * SECOND, text: text.encode_utf16().collect(), words: vec![] };
        of.iter().enumerate().map(line).collect()
    }

    /// The player as it looks after everything has come to rest, saved to look at.
    fn picture(name: &str, size: (u32, u32), show: &Show, with_cover: bool, player: bool, style: Style) -> Vec<u32> {
        let setup = Setup { size, scale: 1.0, origin: (f64::from(size.0) / 2.0, 20.0), player, style };
        let mut painter = Painter::new(None, setup).unwrap();
        let file = cover::tests::bmp(600, 600, |x, y| {
            let sun = (x - 300).pow(2) + (y - 260).pow(2) < 130_i32.pow(2);
            if sun { 0xFF_C860 } else { (40 + y as u32 / 4) << 16 | (30 + x as u32 / 12) << 8 | (120 + y as u32 / 6) }
        });
        let art = with_cover.then(|| cover::open(&file, painter.places.side as u32, size).unwrap());
        painter.set_face(show, art.as_ref()).unwrap();
        let mut motion = Motion::new(false);
        motion.new_cover(art.as_ref().map_or(NO_COVER, |a| a.colour), true);
        motion.new_lines(painter.set_lines(&show.lines).unwrap(), painter.places.focus, 0);
        motion.on = player.then_some(Spot::PlayPause);
        for _ in 0..400 {
            motion.step(1.0 / 60.0, show, 0, painter.places.focus);
        }
        let mut clock = Clock::default();
        clock.update(clock::Now { month: 9, day: 30, weekday: 3, hour: 22, minute: 42, hours24: false });
        painter.paint(&motion, &Now { show, ticks: 0, clock: &clock, held: None }).unwrap();
        let pixels = painter.pixels().unwrap();
        save(name, &pixels, size);
        pixels
    }

    #[test]
    fn pictures_of_the_player_and_the_screensaver() {
        cover::tests::com();
        let words = [
            "I left the porch light burning low",
            "for every road I used to know",
            "and the river sang our names again",
            "slow under the bridge, where we said we would wait until morning",
            "midnight on the long way home",
            "\u{266A}",
            "you were humming through the static",
            "\u{5922}\u{306A}\u{3089}\u{3070}\u{3069}\u{308C}\u{307B}\u{3069}",
            "and I was never gone",
        ];
        let mut song = song(lines(&words), true);
        // The line being sung has words of its own, and is half way.
        let sung = &mut song.lines[3];
        let mut start = 0;
        for word in words[3].split_inclusive(' ') {
            let i = sung.words.len() as i64;
            let (end, begins) = (start + word.len(), sung.at + i * SECOND / 2 + SECOND / 4);
            sung.words.push(Word { start, end, begins, ends: begins + SECOND / 2 });
            start = end;
        }
        song.timeline.position = sung.at + 3 * SECOND;
        let player = picture("Player.bmp", (1920, 1080), &song, true, true, Style::Stage);
        // Lit, dark, and coloured by the cover.
        let bright = player.iter().filter(|&&p| p & 0xFF > 0xF0 && p >> 16 & 0xFF > 0xF0).count();
        assert!(bright > 2_000, "{bright}");
        let small = picture("PlayerMedium1366.bmp", (1366, 768), &song, true, true, Style::Line);
        assert!(small.iter().all(|p| p >> 24 == 0xFF), "nothing of the desktop shows through");
        song.timeline.playing = false;
        picture("ScreensaverPaused.bmp", (2560, 1440), &song, false, false, Style::Stage);
        song.lines.clear();
        picture("ScreensaverClock.bmp", (1920, 1080), &song, true, false, Style::Stage);
        picture("PlayerTall.bmp", (1080, 1920), &song, true, true, Style::Stage);
    }
}
