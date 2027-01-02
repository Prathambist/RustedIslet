//! The year in music, full screen: a card whose slides come one after another, with previews of the
//! year's songs and a picture of the summary to keep.
//!
//! `Story` is where the viewer is, without any Windows calls. `Screen` draws it, and `App` is the window.

mod pieces;
mod scenes;
mod sound;

use crate::paint::{self, LETTERS, Window, at, rect, rgba};
use crate::{ROUNDS, animates, cover, rows};
use islet_core::date::Date;
use islet_core::history::{History, cover_file};
use islet_core::listening::{Known, Ranked, What};
use islet_core::lyrics;
use islet_core::year::{Slide, Year, bar, genres, open_on, without_genre};
use islet_shared::clipboard;
use islet_shared::local_now;
use islet_shared::web::Web;
use scenes::{FOOT, HIGH, Moment, Scenes, WIDE};
use sound::Sound;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{FOLDERID_Pictures, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface, PCWSTR, Result, w};
use windows_numerics::Matrix3x2;

const CLASS: PCWSTR = w!("RustedIsletYear");
/// Seconds one slide takes to give way to the next, and how far the new one comes, in units.
const CHANGE: f64 = 0.35;
const SLIDE_IN: f64 = 70.0;
/// Held this long, it's a pause and not a click.
const HOLD: f64 = 0.25;
/// A slide's own movement is over by then, and only the bar still moves.
// shortcut: a guess, as the scenes don't say when they rest. Have them say so if one moves for longer.
const SETTLE: f64 = 4.0;
const NOTE: f64 = 3.0;
const FADE_IN: f64 = 0.35;
/// As long as a preview takes to fade out.
const FADE_OUT: f64 = 0.4;
const MUTE: u16 = 0xE74F;
const LOUD: u16 = 0xE767;
/// The poster to share.
const POSTER: (u32, u32) = (1080, 1920);
const TOO_LITTLE: &str = "There isn't enough music from this year to tell of yet.";
const WHITE: u32 = 0xFFFF_FFFF;

/// Where the viewer is.
struct Story {
    slides: Vec<Slide>,
    now: usize,
    /// Seconds this slide has been on, not counting pauses.
    t: f64,
    /// The slide being left, how long it had been on, and 1 going on or -1 going back.
    from: Option<(Slide, f64, f64)>,
    /// Seconds since the slide changed, paused or not.
    age: f64,
    /// How long the card has been held down.
    held: Option<f64>,
    /// Another window is in front.
    away: bool,
}

impl Story {
    fn new(slides: Vec<Slide>) -> Self {
        Self { slides, now: 0, t: 0.0, from: None, age: CHANGE, held: None, away: false }
    }

    fn slide(&self) -> Slide {
        self.slides[self.now]
    }

    fn go(&mut self, to: usize) {
        if to == self.now || to >= self.slides.len() {
            return;
        }
        let (old, new) = (self.slide(), self.slides[to]);
        // A countdown animates itself from one place to the next.
        let cut = matches!((old, new), (Slide::Place(a, _), Slide::Place(b, _)) if a == b);
        self.from = (!cut).then_some((old, self.t, if to > self.now { 1.0 } else { -1.0 }));
        (self.now, self.t, self.age) = (to, 0.0, 0.0);
    }

    fn next(&mut self) {
        self.go(self.now + 1);
    }

    fn back(&mut self) {
        self.go(self.now.saturating_sub(1));
    }

    fn paused(&self) -> bool {
        self.away || self.held.is_some_and(|h| h > HOLD)
    }

    fn tick(&mut self, dt: f64) {
        self.age += dt;
        if let Some(held) = &mut self.held {
            *held += dt;
        }
        if !self.paused() {
            self.t += dt;
            if self.t >= self.slide().seconds() {
                self.next();
            }
        }
    }

    /// Lets go. Whether that was a click, not the end of a pause.
    fn release(&mut self) -> bool {
        self.held.take().is_some_and(|h| h <= HOLD)
    }

    /// The list worked out again, as a genre became known. Not once the viewer is past where it goes.
    fn set_slides(&mut self, slides: Vec<Slide>) {
        let here = slides.iter().position(|s| *s == self.slide());
        let genre = slides.iter().position(|s| *s == Slide::Genre);
        if let Some(here) = here.filter(|&here| genre.is_none_or(|g| here <= g)) {
            (self.slides, self.now) = (slides, here);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Button {
    Start,
    Save,
    Again,
    Mute,
    Close,
}

/// A button's left, top, width and height on the card, in units.
type Place = (f64, f64, f64, f64);

/// What can be pressed. `message` is the card that only says there's too little.
fn buttons(slide: Slide, message: bool, sound: bool) -> Vec<(Button, Place)> {
    if message {
        return vec![(Button::Close, (110.0, 470.0, 200.0, 52.0))];
    }
    let foot = HIGH - FOOT + 22.0;
    let mut all = match slide {
        Slide::Cover => vec![(Button::Start, (80.0, HIGH - 90.0, 260.0, 58.0))],
        Slide::Summary => vec![(Button::Save, (22.0, foot, 182.0, 48.0)), (Button::Again, (216.0, foot, 182.0, 48.0))],
        _ => vec![],
    };
    if sound {
        all.push((Button::Mute, (372.0, 24.0, 32.0, 32.0)));
    }
    all
}

fn inside((x, y, w, h): Place, (px, py): (f64, f64)) -> bool {
    (x..x + w).contains(&px) && (y..y + h).contains(&py)
}

/// What's drawn over the scenes.
#[derive(Default)]
struct Chrome {
    hover: Option<Button>,
    down: Option<Button>,
    focus: Option<Button>,
    /// Whether it's muted, if there's sound at all.
    muted: Option<bool>,
    note: Option<&'static str>,
    calm: bool,
}

struct Fonts {
    pill: IDWriteTextFormat,
    note: IDWriteTextFormat,
    message: IDWriteTextFormat,
    icon: IDWriteTextFormat,
    /// In pixels, under the card.
    hint: IDWriteTextFormat,
}

struct Screen {
    dc: ID2D1DeviceContext,
    target: ID2D1Bitmap1,
    window: Option<Window>,
    write: IDWriteFactory,
    brush: ID2D1SolidColorBrush,
    /// The card's shape, in units.
    round: ID2D1RoundedRectangleGeometry,
    fonts: Fonts,
    backdrop: Option<ID2D1Bitmap1>,
    size: (u32, u32),
    /// Pixels to a unit, and where the card is.
    unit: f64,
    left: f64,
    top: f64,
}

impl Screen {
    /// For a window of this thread, or for a picture without one. `scale` is Windows' own.
    fn new(window: Option<HWND>, size: (u32, u32), scale: f64) -> Result<Self> {
        let (w, h) = (f64::from(size.0), f64::from(size.1));
        let high = (h * 0.88).min(860.0 * scale);
        let unit = high / HIGH;
        let (left, top) = (((w - WIDE * unit) / 2.0).round(), ((h - high) / 2.0).round());
        // SAFETY: every object is live and stays on this thread, and pointers are to locals that outlive the calls.
        unsafe {
            let dxgi: IDXGIDevice = paint::device()?.cast()?;
            let window = window.map(|window| Window::new(window, &dxgi, size)).transpose()?;
            let dc = D2D1CreateDevice(&dxgi, None)?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let target = match &window {
                Some(window) => {
                    let mut kind = paint::kind(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW);
                    kind.pixelFormat.alphaMode = D2D1_ALPHA_MODE_IGNORE;
                    dc.CreateBitmapFromDxgiSurface(&window.surface()?, Some(&kind))?
                }
                None => {
                    let size = D2D_SIZE_U { width: size.0, height: size.1 };
                    dc.CreateBitmap(size, None, 0, &paint::kind(D2D1_BITMAP_OPTIONS_TARGET))?
                }
            };
            dc.SetTarget(&target);
            dc.SetDpi(96.0, 96.0);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let words = rows::family(&write, [w!("Segoe UI Variable Display"), w!("Segoe UI")])?;
            let icons = rows::family(&write, [w!("Segoe Fluent Icons"), w!("Segoe MDL2 Assets")])?;
            let font = |family, weight, size: f64| {
                let made = write.CreateTextFormat(family, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size as f32, w!("en-gb"))?;
                made.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                made.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                Ok::<_, windows::core::Error>(made)
            };
            let (normal, bold) = (DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD);
            let fonts = Fonts {
                pill: font(rows::family(&write, [w!("Bahnschrift"), w!("Segoe UI")])?, bold, 20.0)?,
                note: font(words, bold, 15.0)?,
                message: font(words, bold, 27.0)?,
                icon: font(icons, normal, 17.0)?,
                hint: font(words, normal, 13.0 * scale)?,
            };
            let shape = D2D1_ROUNDED_RECT { rect: rect(0.0, 0.0, WIDE, HIGH), radiusX: 28.0, radiusY: 28.0 };
            let round = dc.GetFactory()?.CreateRoundedRectangleGeometry(&shape)?;
            let brush = dc.CreateSolidColorBrush(&rgba(WHITE, 1.0), None)?;
            Ok(Self { dc, target, window, write, brush, round, fonts, backdrop: None, size, unit, left, top })
        }
    }

    /// The top artist's picture, blurred, to lie behind the card.
    fn set_backdrop(&mut self, picture: &[u8]) -> Result<()> {
        let art = cover::open(picture, 256, self.size)?;
        let size = D2D_SIZE_U { width: art.blur_width, height: art.blur_height };
        // SAFETY: there are that many pixels, which are copied.
        self.backdrop = Some(unsafe {
            self.dc.CreateBitmap(size, Some(art.blur.as_ptr().cast()), art.blur_width * 4, &paint::kind(D2D1_BITMAP_OPTIONS_NONE))?
        });
        Ok(())
    }

    /// A place on the screen, as one on the card.
    fn on_card(&self, x: f64, y: f64) -> (f64, f64) {
        ((x - self.left) / self.unit, (y - self.top) / self.unit)
    }

    fn fill(&self, argb: u32, opacity: f64) -> &ID2D1SolidColorBrush {
        // SAFETY: a live object of this thread, and a live colour.
        unsafe { self.brush.SetColor(&rgba(argb, opacity)) };
        &self.brush
    }

    fn words(&self, text: &str, font: &IDWriteTextFormat, (x, y, w, h): Place, argb: u32, opacity: f64) {
        let text = paint::utf16(text);
        // SAFETY: called between BeginDraw and EndDraw, with live objects.
        unsafe { self.dc.DrawText(&text, font, &rect(x, y, w, h), self.fill(argb, opacity), LETTERS, DWRITE_MEASURING_MODE_NATURAL) };
    }

    fn rounded(&self, (x, y, w, h): Place, radius: f64, argb: u32, opacity: f64) {
        let shape = D2D1_ROUNDED_RECT { rect: rect(x, y, w, h), radiusX: radius as f32, radiusY: radius as f32 };
        // SAFETY: called between BeginDraw and EndDraw, with live objects.
        unsafe { self.dc.FillRoundedRectangle(&shape, self.fill(argb, opacity)) };
    }

    /// Moves to the card, shifted this many units sideways.
    fn card_transform(&self, shift: f64) {
        let grown = self.unit as f32;
        let to = Matrix3x2::scale(grown, grown) * Matrix3x2::translation((self.left + shift * self.unit) as f32, self.top as f32);
        // SAFETY: a live object of this thread.
        unsafe { self.dc.SetTransform(&to) };
    }

    /// Draws it all, and leaves the window to show it.
    fn draw(&self, story: &Story, scenes: Option<&Scenes>, chrome: &Chrome) -> Result<()> {
        let (w, h) = (f64::from(self.size.0), f64::from(self.size.1));
        // SAFETY: every object is live and this thread's, and all is drawn between BeginDraw and EndDraw.
        unsafe {
            self.dc.BeginDraw();
            self.dc.SetTarget(&self.target);
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.Clear(Some(&rgba(0xFF0B_0B0D, 1.0)));
            if let Some(backdrop) = &self.backdrop {
                self.dc.DrawBitmap(backdrop, Some(&rect(0.0, 0.0, w, h)), 1.0, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                self.dc.FillRectangle(&rect(0.0, 0.0, w, h), self.fill(0xFF00_0000, 0.78));
            }
            self.hint(story, scenes.is_none(), chrome.muted.is_some());
            self.card_transform(0.0);
            self.push_layer(Some(&self.round), 1.0);
            let drawn = self.card(story, scenes, chrome);
            self.dc.PopLayer();
            let ended = self.dc.EndDraw(None, None);
            drawn.and(ended)
        }
    }

    /// A layer over what's drawn next, until it's popped: this see-through, and this shape.
    fn push_layer(&self, shape: Option<&ID2D1RoundedRectangleGeometry>, opacity: f64) {
        let layer = D2D1_LAYER_PARAMETERS1 {
            contentBounds: D2D_RECT_F { left: f32::MIN, top: f32::MIN, right: f32::MAX, bottom: f32::MAX },
            // SAFETY: only lent to the layer for the call below, so this copy is never dropped.
            geometricMask: shape.map_or_else(Default::default, |shape| unsafe { std::mem::transmute_copy(shape) }),
            maskTransform: Matrix3x2::identity(),
            opacity: opacity as f32,
            ..Default::default()
        };
        // SAFETY: called between BeginDraw and EndDraw; the shape is live.
        unsafe { self.dc.PushLayer(&layer, None) };
    }

    fn hint(&self, story: &Story, message: bool, sound: bool) {
        let mute = if sound { "M to mute · " } else { "" };
        let text = if message {
            "Esc to close".into()
        } else if story.slide() == Slide::Cover {
            "Enter to start · Esc to close".into()
        } else {
            format!("Click or → for next · ← to go back · hold to pause · {mute}Esc to close")
        };
        let under = self.top + HIGH * self.unit;
        let place = (0.0, under, f64::from(self.size.0), f64::from(self.size.1) - under);
        self.words(&text, &self.fonts.hint, place, WHITE, 0.6);
    }

    /// One slide, on its own paper.
    fn scene(&self, scenes: &Scenes, now: Moment, shift: f64) -> Result<()> {
        self.card_transform(shift);
        // SAFETY: called between BeginDraw and EndDraw.
        unsafe { self.dc.FillRectangle(&rect(0.0, 0.0, WIDE, HIGH), self.fill(scenes.colours(now.slide).1, 1.0)) };
        let drawn = scenes.draw(&self.dc, now);
        self.card_transform(0.0);
        drawn
    }

    fn card(&self, story: &Story, scenes: Option<&Scenes>, chrome: &Chrome) -> Result<()> {
        let (ink, paper) = scenes.map_or((WHITE, 0xFF18_181B), |s| s.colours(story.slide()));
        match scenes {
            None => {
                // SAFETY: called between BeginDraw and EndDraw.
                unsafe { self.dc.FillRectangle(&rect(0.0, 0.0, WIDE, HIGH), self.fill(paper, 1.0)) };
                self.words(TOO_LITTLE, &self.fonts.message, (30.0, 240.0, WIDE - 60.0, 200.0), ink, 1.0);
            }
            Some(scenes) => {
                let moment = |slide, t| Moment { slide, t, calm: chrome.calm, poster: false };
                let now = moment(story.slide(), story.t);
                match story.from.filter(|_| !chrome.calm && story.age < CHANGE) {
                    Some((old, t, way)) => {
                        let eased = 1.0 - (1.0 - (story.age / CHANGE).clamp(0.0, 1.0)).powi(3);
                        self.scene(scenes, moment(old, t), 0.0)?;
                        self.push_layer(None, eased);
                        let drawn = self.scene(scenes, now, way * SLIDE_IN * (1.0 - eased));
                        // SAFETY: takes off the layer just pushed.
                        unsafe { self.dc.PopLayer() };
                        drawn?;
                    }
                    None => self.scene(scenes, now, 0.0)?,
                }
                self.bar(story, ink);
            }
        }
        for (button, place) in buttons(story.slide(), scenes.is_none(), chrome.muted.is_some()) {
            self.button(button, place, ink, paper, chrome)?;
        }
        if let Some(note) = chrome.note {
            let place = (60.0, HIGH - FOOT - 36.0, 300.0, 40.0);
            self.rounded(place, 20.0, 0xFF00_0000, 0.85);
            self.words(note, &self.fonts.note, place, WHITE, 1.0);
        }
        Ok(())
    }

    fn bar(&self, story: &Story, ink: u32) {
        if story.slide() == Slide::Cover {
            return;
        }
        let parts = bar(&story.slides, story.now, story.t);
        let gap = 4.0;
        let wide = (WIDE - 24.0 - gap * (parts.len() as f64 - 1.0)) / parts.len() as f64;
        for (i, full) in parts.into_iter().enumerate() {
            let x = 12.0 + i as f64 * (wide + gap);
            self.rounded((x, 12.0, wide, 3.0), 1.5, ink, 0.3);
            if full > 0.0 {
                self.rounded((x, 12.0, wide * full, 3.0), 1.5, ink, 1.0);
            }
        }
    }

    fn button(&self, button: Button, place: Place, ink: u32, paper: u32, chrome: &Chrome) -> Result<()> {
        let (x, y, w, h) = place;
        let down = chrome.down == Some(button) && chrome.hover == Some(button);
        let hover = chrome.hover == Some(button);
        if down {
            // SAFETY: a live object of this thread.
            unsafe {
                let mut was = Matrix3x2::identity();
                self.dc.GetTransform(&mut was);
                self.dc.SetTransform(&(Matrix3x2::scale_around(0.97, 0.97, at(x + w / 2.0, y + h / 2.0)) * was));
            }
        }
        // The one that does what's expected is solid, the others only tinted.
        let solid = matches!(button, Button::Start | Button::Save | Button::Close);
        let radius = h / 2.0;
        if solid {
            self.rounded(place, radius, ink, if hover { 0.85 } else { 1.0 });
        } else {
            // On the scene's own paper first, so the words can be read over anything it draws.
            self.rounded(place, radius, paper, 0.8);
            self.rounded(place, radius, ink, if hover { 0.28 } else { 0.14 });
        }
        let colour = if solid { paper } else { ink };
        match button {
            Button::Mute => {
                let glyph = if chrome.muted == Some(true) { MUTE } else { LOUD };
                self.words(&String::from_utf16_lossy(&[glyph]), &self.fonts.icon, place, colour, 1.0);
            }
            _ => {
                let text = match button {
                    Button::Start => "Let's go",
                    Button::Save => "Save picture",
                    Button::Again => "Watch again",
                    _ => "Close",
                };
                self.words(text, &self.fonts.pill, place, colour, 1.0);
            }
        }
        if chrome.focus == Some(button) {
            let ring = D2D1_ROUNDED_RECT { rect: rect(x - 5.0, y - 5.0, w + 10.0, h + 10.0), radiusX: (radius + 5.0) as f32, radiusY: (radius + 5.0) as f32 };
            // SAFETY: called between BeginDraw and EndDraw, with live objects.
            unsafe { self.dc.DrawRoundedRectangle(&ring, self.fill(ink, 1.0), 2.5, None) };
        }
        self.card_transform(0.0);
        Ok(())
    }

    /// The summary as a picture to share: `POSTER` large, the card filling its width.
    fn poster(&self, scenes: &Scenes) -> Result<Vec<u32>> {
        let (width, height) = POSTER;
        let grown = f64::from(width) / WIDE;
        let paper = scenes.colours(Slide::Summary).1;
        // SAFETY: every object is live and this thread's. The target is put back even if drawing failed.
        unsafe {
            let size = D2D_SIZE_U { width, height };
            let picture = self.dc.CreateBitmap(size, None, 0, &paint::kind(D2D1_BITMAP_OPTIONS_TARGET))?;
            self.dc.SetTarget(&picture);
            self.dc.BeginDraw();
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.Clear(Some(&rgba(paper, 1.0)));
            let top = (f64::from(height) - HIGH * grown) / 2.0;
            self.dc.SetTransform(&(Matrix3x2::scale(grown as f32, grown as f32) * Matrix3x2::translation(0.0, top as f32)));
            self.dc.PushAxisAlignedClip(&rect(0.0, 0.0, WIDE, HIGH), D2D1_ANTIALIAS_MODE_ALIASED);
            let drawn = scenes.draw(&self.dc, Moment { slide: Slide::Summary, t: 60.0, calm: true, poster: true });
            self.dc.PopAxisAlignedClip();
            let ended = self.dc.EndDraw(None, None);
            self.dc.SetTarget(&self.target);
            drawn.and(ended)?;
            paint::pixels(&self.dc, &picture, POSTER)
        }
    }
}

/// Opaque, its top row first.
fn save_png(file: &Path, pixels: &[u32], (width, height): (u32, u32)) -> Result<()> {
    assert_eq!(pixels.len(), width as usize * height as usize);
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| (p | 0xFF00_0000).to_le_bytes()).collect();
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // SAFETY: COM is ready on this thread, and every pointer is to a live local. The rows are as long as said.
    unsafe {
        let pictures: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = pictures.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(file), GENERIC_WRITE.0)?;
        let encoder = pictures.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        frame.Initialize(None)?;
        frame.SetSize(width, height)?;
        let mut format = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut format)?;
        frame.WritePixels(height, width * 4, &bytes)?;
        frame.Commit()?;
        encoder.Commit()
    }
}

/// The same as the clipboard wants it: what it is, and then its dots from the bottom up.
fn dib(pixels: &[u32], (width, height): (u32, u32)) -> Vec<u8> {
    // A BITMAPINFOHEADER: its size, width, height, 1 plane of 32 bits, not packed, and the dots' length.
    let header = [40, width, height, 1 | 32 << 16, 0, width * height * 4, 0, 0, 0, 0];
    let rows = pixels.chunks_exact(width as usize).rev().flatten();
    header.iter().chain(rows).flat_map(|v| v.to_le_bytes()).collect()
}

fn pictures() -> Option<PathBuf> {
    // SAFETY: Windows' text is copied, then given back.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Pictures, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let copy = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        copy.map(PathBuf::from)
    }
}

/// Asks the catalogue for those artists' genres, keeps what it says, and passes it on. It stops once
/// nobody's listening.
fn look_up_genres(names: Vec<String>) -> Receiver<(String, String)> {
    let (send, found) = channel();
    std::thread::spawn(move || {
        let Ok(web) = Web::open(w!("desktop-lyrics/0.1")) else { return };
        for name in names {
            // Anything but an answer, such as being told to slow down, is left for another time.
            let answer = web.text("itunes.apple.com", &lyrics::itunes_artist(&name)).ok().filter(|a| a.0 == 200);
            let Some(genre) = answer.and_then(|a| lyrics::read_itunes_artist(&name, &a.1)) else { continue };
            let _ = History::open().and_then(|history| {
                history.change(|known| _ = known.list("ArtistGenres").insert(name.clone(), genre.clone().into()))
            });
            if send.send((name, genre)).is_err() {
                return;
            }
            // Asked any faster, the catalogue soon stops answering, also for the songs.
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    found
}

/// Whether enough of the time is by artists whose genre is known to say which was heard most.
fn enough_genres(year: &Year, times: &[(String, f64)]) -> bool {
    times.iter().map(|g| g.1).sum::<f64>() >= 0.3 * year.all.seconds
}

enum News {
    Close,
    Front(bool),
}

thread_local! {
    /// Windows calls the window whenever it likes, so what it's told waits here for the loop.
    static NEWS: RefCell<Vec<News>> = const { RefCell::new(vec![]) };
    /// Whether the mouse is over a button, and whether another window is in front.
    static HAND: Cell<bool> = const { Cell::new(false) };
    static AWAY: Cell<bool> = const { Cell::new(false) };
}

struct App {
    window: HWND,
    screen: Screen,
    /// `None` if there's too little to tell.
    scenes: Option<Scenes>,
    story: Story,
    sound: Option<Sound>,
    chrome: Chrome,
    known: Known,
    genres: Option<Receiver<(String, String)>>,
    /// Seconds the note has left.
    note: f64,
    opacity: f64,
    closing: bool,
    /// Something changed that needs drawing.
    changed: bool,
    /// The window z-order was last put behind.
    behind: HWND,
}

pub fn run(island: HWND, stand_in: Option<Date>) -> Result<()> {
    let Some(year) = open_on(stand_in.unwrap_or_else(|| local_now().date)) else { return Ok(()) };
    // SAFETY: only looks for a window by a constant name, and brings it forward.
    unsafe {
        if let Ok(open) = FindWindowW(CLASS, None) {
            if IsIconic(open).as_bool() {
                let _ = ShowWindow(open, SW_RESTORE);
            }
            let _ = SetForegroundWindow(open);
            return Ok(());
        }
    }
    // SAFETY: only reads the first screen's size.
    let size = unsafe { (GetSystemMetrics(SM_CXSCREEN).max(1), GetSystemMetrics(SM_CYSCREEN).max(1)) };
    let window = open_window(size)?;
    let mut app = App::new(window, (size.0 as u32, size.1 as u32), island, year)?;
    let shown = app.run();
    // The sound stops and the island is told before the window goes.
    app.sound = None;
    // SAFETY: this thread's own window. The painter is still there, and goes after it.
    unsafe { DestroyWindow(window)? };
    shown
}

fn open_window((width, height): (i32, i32)) -> Result<HWND> {
    // SAFETY: the class and its name are constants, and `window_procedure` lives as long as the program.
    unsafe {
        let program = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW { lpfnWndProc: Some(window_procedure), hInstance: program, lpszClassName: CLASS, ..Default::default() };
        RegisterClassW(&class);
        // In Alt+Tab, unlike the player, as it's a thing to come back to.
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_APPWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            CLASS,
            w!("Rusted Islet year in music"),
            WS_POPUP,
            0,
            0,
            width,
            height,
            None,
            None,
            Some(program),
            None,
        )
    }
}

impl App {
    fn new(window: HWND, size: (u32, u32), island: HWND, year: i32) -> Result<Self> {
        let settings = islet_core::files::settings();
        // SAFETY: `window` is live and this thread's.
        let scale = f64::from(unsafe { GetDpiForWindow(window) }) / 96.0;
        let mut screen = Screen::new(Some(window), size, scale)?;
        // Dropped at once, as it holds a lock.
        let kept = History::open().and_then(|history| history.read()).ok();
        let mut story = Story::new(vec![Slide::Cover]);
        let (mut scenes, mut sound, mut coming, mut known) = (None, None, None, Known::default());
        if let Some((told, kept)) = kept.and_then(|kept| Some((Year::new(&kept, year)?, kept))) {
            let picture = |item: &Ranked| std::fs::read(cover_file(item.cover.as_deref()?)?).ok();
            if let Some(art) = told.top(What::Artist).first().and_then(picture) {
                // One that can't be read leaves it plain.
                let _ = screen.set_backdrop(&art);
            }
            let mut made = Scenes::new(&screen.dc, &screen.write, told, screen.unit, picture)?;
            known = kept.known;
            let times = genres(&made.year().all, &known);
            story = Story::new(made.year().slides(enough_genres(made.year(), &times)));
            made.set_genres(times);
            if settings.online {
                sound = Some(Sound::new(made.year(), &story.slides, island));
                coming = Some(look_up_genres(without_genre(&made.year().all, &known, 20)));
            }
            scenes = Some(made);
        }
        let calm = !animates();
        Ok(Self {
            window,
            screen,
            chrome: Chrome { muted: sound.as_ref().map(|_| false), calm, ..Default::default() },
            scenes,
            story,
            sound,
            known,
            genres: coming,
            note: 0.0,
            opacity: if calm { 1.0 } else { 0.0 },
            closing: false,
            changed: true,
            behind: HWND::default(),
        })
    }

    /// Until it's closed.
    fn run(&mut self) -> Result<()> {
        let mut last = Instant::now();
        let mut drawn = Instant::now();
        let mut fading = false;
        self.screen.draw(&self.story, self.scenes.as_ref(), &self.chrome)?;
        if let Some(window) = &mut self.screen.window {
            window.show(self.opacity)?;
        }
        // SAFETY: this thread's own window. Whoever started this let it come to the front.
        unsafe {
            let _ = ShowWindow(self.window, SW_SHOW);
            let _ = SetForegroundWindow(self.window);
        }
        loop {
            ROUNDS.fetch_add(1, Ordering::Relaxed);
            self.wait(drawn.elapsed(), fading);
            self.messages();
            self.news();
            let dt = last.elapsed().as_secs_f64().min(0.25);
            last = Instant::now();
            if !self.closing {
                let before = self.story.now;
                self.story.tick(dt);
                if self.story.now != before {
                    self.moved();
                }
            }
            self.learn();
            let slide = (!self.closing).then(|| self.story.slide());
            fading = self.sound.as_mut().is_some_and(|s| s.tick(dt, slide, self.story.paused()));
            if self.note > 0.0 {
                self.note -= dt;
                if self.note <= 0.0 {
                    self.chrome.note = None;
                    self.changed = true;
                }
            }
            let to = if self.closing { 0.0 } else { 1.0 };
            if self.opacity != to {
                let step = if self.chrome.calm { 1.0 } else { dt / if self.closing { FADE_OUT } else { FADE_IN } };
                self.opacity = if self.closing { (self.opacity - step).max(0.0) } else { (self.opacity + step).min(1.0) };
                self.changed = true;
            }
            if self.closing && self.opacity == 0.0 {
                return Ok(());
            }
            self.keep_behind();
            if self.changed || self.period().is_some_and(|period| drawn.elapsed() >= period) {
                self.changed = false;
                drawn = Instant::now();
                self.screen.draw(&self.story, self.scenes.as_ref(), &self.chrome)?;
                if let Some(window) = &mut self.screen.window {
                    window.show(self.opacity)?;
                }
            }
        }
    }

    /// How often it needs drawing with nothing new happening: zero is as fast as the screen, none not at all.
    fn period(&self) -> Option<Duration> {
        let ms = Duration::from_millis;
        let (story, calm) = (&self.story, self.chrome.calm);
        // A little past the end, so the last picture of a movement is drawn.
        if !calm && story.age < CHANGE + 0.1 || self.closing || self.opacity < 1.0 {
            Some(Duration::ZERO)
        } else if self.scenes.is_none() || story.paused() {
            None
        } else if !calm && story.slide() == Slide::Cover {
            Some(ms(33))
        } else if !calm && story.t < SETTLE {
            Some(Duration::ZERO)
        } else {
            story.slide().seconds().is_finite().then_some(ms(100))
        }
    }

    /// Until something happens or the next thing is due.
    fn wait(&self, since_drawn: Duration, fading: bool) {
        let mut wait = self.period().map_or(Duration::MAX, |p| p.saturating_sub(since_drawn));
        if fading || self.story.held.is_some() || self.note > 0.0 {
            wait = wait.min(Duration::from_millis(30));
        }
        if self.changed {
            wait = Duration::ZERO;
        }
        // Never longer, for the sounds and genres that come in, and so `end_if_stuck` sees it go round.
        let wait = wait.min(Duration::from_millis(250)).as_millis() as u32;
        if wait > 0 {
            // SAFETY: waits for this thread's messages, with nothing else to watch.
            unsafe { MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        }
    }

    fn moved(&mut self) {
        self.chrome.focus = None;
        self.chrome.note = None;
        self.note = 0.0;
        self.changed = true;
    }

    /// Takes in the genres that have been found.
    fn learn(&mut self) {
        let (Some(coming), Some(scenes)) = (&self.genres, &mut self.scenes) else { return };
        let mut any = false;
        for (name, genre) in coming.try_iter() {
            self.known.list("ArtistGenres").insert(name, genre.into());
            any = true;
        }
        if any {
            let times = genres(&scenes.year().all, &self.known);
            let enough = enough_genres(scenes.year(), &times);
            scenes.set_genres(times);
            self.story.set_slides(scenes.year().slides(enough));
            self.changed = true;
        }
    }

    /// While another window is in front it must be possible to see that window.
    fn keep_behind(&mut self) {
        if !self.story.away {
            return;
        }
        // SAFETY: only asks which window is in front, and moves this thread's own behind it.
        unsafe {
            let front = GetForegroundWindow();
            if front != self.behind && front != self.window && !front.is_invalid() {
                self.behind = front;
                let _ = SetWindowPos(self.window, Some(front), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
    }

    fn messages(&mut self) {
        let mut message = MSG::default();
        // SAFETY: `message` is live, and only this thread's messages are taken.
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            if message.message == WM_QUIT {
                self.closing = true;
            }
            if !self.closing {
                self.input(&message);
            }
            // SAFETY: a message Windows just gave.
            unsafe { DispatchMessageW(&message) };
        }
    }

    fn news(&mut self) {
        for news in NEWS.take() {
            match news {
                News::Close => self.closing = true,
                News::Front(front) => {
                    self.story.away = !front;
                    self.story.held = None;
                    self.chrome.down = None;
                    self.behind = HWND::default();
                    if front {
                        // SAFETY: this thread's own window.
                        let _ = unsafe { SetWindowPos(self.window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
                    }
                    self.changed = true;
                }
            }
        }
    }

    fn buttons(&self) -> Vec<(Button, Place)> {
        buttons(self.story.slide(), self.scenes.is_none(), self.sound.is_some())
    }

    fn over(&self, x: f64, y: f64) -> Option<Button> {
        let there = self.screen.on_card(x, y);
        self.buttons().into_iter().find(|b| inside(b.1, there)).map(|b| b.0)
    }

    fn input(&mut self, message: &MSG) {
        let (x, y) = (f64::from(message.lParam.0 as i16), f64::from((message.lParam.0 >> 16) as i16));
        let before = self.story.now;
        match message.message {
            WM_MOUSEMOVE => {
                let over = self.over(x, y);
                HAND.set(over.is_some());
                if over != self.chrome.hover {
                    self.chrome.hover = over;
                    self.changed = true;
                }
            }
            WM_LBUTTONDOWN => {
                self.chrome.hover = self.over(x, y);
                self.chrome.down = self.chrome.hover;
                if self.chrome.down.is_none() {
                    self.story.held = Some(0.0);
                }
                // SAFETY: this thread's own window. The mouse stays with it until the button is let go.
                unsafe { SetCapture(self.window) };
                self.changed = true;
            }
            WM_LBUTTONUP => {
                // SAFETY: gives back what was taken above, if it was.
                let _ = unsafe { ReleaseCapture() };
                if let Some(down) = self.chrome.down.take() {
                    if self.over(x, y) == Some(down) {
                        self.press(down);
                    }
                } else if self.story.release() {
                    self.click(self.screen.on_card(x, y));
                }
                self.changed = true;
            }
            // A touchpad sends many, so one change at a time.
            WM_MOUSEWHEEL if self.story.age > CHANGE => self.story.next(),
            // Held down, a key does its thing once.
            WM_KEYDOWN if message.lParam.0 & 1 << 30 == 0 => self.key(VIRTUAL_KEY(message.wParam.0 as u16)),
            _ => {}
        }
        if self.story.now != before {
            self.moved();
        }
    }

    fn click(&mut self, (x, y): (f64, f64)) {
        if !inside((0.0, 0.0, WIDE, HIGH), (x, y)) {
            self.closing = true;
        } else if self.scenes.is_some() && self.story.slide() != Slide::Cover {
            if x < WIDE / 3.0 { self.story.back() } else { self.story.next() }
        }
    }

    fn key(&mut self, key: VIRTUAL_KEY) {
        match key {
            VK_ESCAPE => self.closing = true,
            VK_RIGHT => self.story.next(),
            VK_LEFT => self.story.back(),
            VK_RETURN | VK_SPACE => match self.chrome.focus {
                Some(button) => self.press(button),
                None if self.scenes.is_none() => self.closing = true,
                None => self.story.next(),
            },
            VK_TAB => {
                // SAFETY: only asks whether Shift is down.
                let back = unsafe { GetKeyState(VK_SHIFT.0.into()) } < 0;
                self.chrome.focus = tabbed(&self.buttons(), self.chrome.focus, back);
                self.changed = true;
            }
            VK_M => self.press(Button::Mute),
            _ => {}
        }
    }

    fn press(&mut self, button: Button) {
        match button {
            Button::Start => self.story.next(),
            Button::Again => self.story.go(1),
            Button::Close => self.closing = true,
            Button::Mute => {
                if let Some(sound) = &mut self.sound {
                    sound.muted = !sound.muted;
                    self.chrome.muted = Some(sound.muted);
                }
            }
            Button::Save => {
                self.chrome.note = Some(self.save());
                self.note = NOTE;
            }
        }
        self.changed = true;
    }

    /// The summary, into Pictures and onto the clipboard. Returns what to say about it.
    fn save(&self) -> &'static str {
        const FAILED: &str = "Couldn't save the picture";
        let Some(scenes) = &self.scenes else { return FAILED };
        let name = format!("Rusted Islet {} in music.png", scenes.year().year);
        let Some(file) = pictures().map(|p| p.join("Rusted Islet").join(name)) else { return FAILED };
        let Ok(pixels) = self.screen.poster(scenes) else { return FAILED };
        if save_png(&file, &pixels, POSTER).is_err() {
            return FAILED;
        }
        match clipboard::copy(self.window, clipboard::PICTURE, &dib(&pixels, POSTER)) {
            Ok(()) => "Saved in Pictures and copied",
            Err(_) => "Saved in Pictures",
        }
    }
}

/// Where Tab goes next, round and round.
fn tabbed(all: &[(Button, Place)], from: Option<Button>, back: bool) -> Option<Button> {
    let count = all.len();
    let next = match from.and_then(|f| all.iter().position(|b| b.0 == f)) {
        Some(i) => (i + if back { count - 1 } else { 1 }) % count,
        None if back => count.checked_sub(1)?,
        None => 0,
    };
    all.get(next).map(|b| b.0)
}

extern "system" fn window_procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let push = |news| NEWS.with_borrow_mut(|all| all.push(news));
    match message {
        // Alt+F4. A screen that changed size would need everything laid out again.
        WM_CLOSE | WM_DISPLAYCHANGE => {
            push(News::Close);
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            let front = wparam.0 & 0xFFFF != WA_INACTIVE as usize;
            AWAY.set(!front);
            push(News::Front(front));
        }
        // The click that brings it back does nothing else.
        WM_MOUSEACTIVATE if AWAY.get() => return LRESULT(MA_ACTIVATEANDEAT as isize),
        WM_SETCURSOR => {
            // SAFETY: one of Windows' own pointers.
            unsafe { SetCursor(LoadCursorW(None, if HAND.get() { IDC_HAND } else { IDC_ARROW }).ok()) };
            return LRESULT(1);
        }
        _ => {}
    }
    // SAFETY: what Windows gave, passed on.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cover::tests::{bmp, com};
    use crate::paint::tests::save;
    use islet_core::history::Kept;
    use islet_core::listening::{Day, key};

    fn story() -> Story {
        let song = |place| Slide::Place(What::Song, place);
        Story::new(vec![Slide::Cover, Slide::Minutes, Slide::Days, song(2), song(1), Slide::Summary])
    }

    #[test]
    fn next_and_back_stop_at_the_ends() {
        let mut story = story();
        story.back();
        assert_eq!((story.now, story.age), (0, CHANGE));
        for _ in 0..20 {
            story.next();
        }
        assert_eq!(story.slide(), Slide::Summary);
        story.tick(1000.0);
        assert_eq!(story.slide(), Slide::Summary);
        // Back goes to the one before, however long this one has been on.
        story.back();
        assert_eq!((story.slide(), story.t), (Slide::Place(What::Song, 1), 0.0));
    }

    #[test]
    fn a_slide_goes_on_by_itself_and_the_cover_waits() {
        let mut story = story();
        story.tick(100.0);
        assert_eq!(story.slide(), Slide::Cover);
        story.next();
        story.tick(6.9);
        assert_eq!(story.slide(), Slide::Minutes);
        story.tick(0.2);
        assert_eq!((story.slide(), story.t), (Slide::Days, 0.0));
        story.away = true;
        story.tick(100.0);
        assert_eq!((story.slide(), story.t), (Slide::Days, 0.0));
    }

    #[test]
    fn holding_pauses_and_is_not_a_click() {
        let mut story = story();
        story.next();
        story.held = Some(0.0);
        story.tick(0.1);
        assert!(!story.paused() && story.release());
        story.held = Some(0.0);
        story.tick(0.3);
        let t = story.t;
        story.tick(100.0);
        assert!(story.paused());
        assert_eq!((story.now, story.t), (1, t));
        assert!(!story.release() && !story.paused());
        assert!(!story.release());
    }

    #[test]
    fn slides_cross_fade_except_within_a_countdown() {
        let mut story = story();
        story.next();
        assert_eq!(story.from, Some((Slide::Cover, 0.0, 1.0)));
        story.go(3);
        story.next();
        assert_eq!(story.from, None);
        story.back();
        assert_eq!(story.from, None);
        story.back();
        assert_eq!(story.from.map(|f| f.2), Some(-1.0));
    }

    #[test]
    fn a_genre_comes_in_only_if_the_viewer_isnt_past_it() {
        let with = |story: &Story| {
            let mut all = story.slides.clone();
            all.insert(3, Slide::Genre);
            all
        };
        for (at, added) in [(0, true), (2, true), (3, false), (5, false)] {
            let mut story = story();
            story.go(at);
            let here = story.slide();
            story.set_slides(with(&story));
            assert_eq!((story.slide(), story.slides.contains(&Slide::Genre)), (here, added), "{at}");
        }
    }

    #[test]
    fn tab_goes_round_the_buttons() {
        let all = buttons(Slide::Summary, false, true);
        assert_eq!(tabbed(&all, None, false), Some(Button::Save));
        assert_eq!(tabbed(&all, Some(Button::Save), false), Some(Button::Again));
        assert_eq!(tabbed(&all, Some(Button::Mute), false), Some(Button::Save));
        assert_eq!(tabbed(&all, None, true), Some(Button::Mute));
        assert_eq!(tabbed(&buttons(Slide::Minutes, false, false), None, true), None);
        // The summary's buttons stay in the room left for them.
        assert!(all.iter().filter(|b| b.0 != Button::Mute).all(|(_, (_, y, _, h))| *y >= HIGH - FOOT && y + h <= HIGH));
    }

    #[test]
    fn the_clipboards_picture_is_bottom_up() {
        let made = dib(&[1, 2, 3, 4, 5, 6], (2, 3));
        let words: Vec<u32> = made.as_chunks().0.iter().map(|&b| u32::from_le_bytes(b)).collect();
        assert_eq!(words, [40, 2, 3, 0x0020_0001, 0, 24, 0, 0, 0, 0, 5, 6, 3, 4, 1, 2]);
    }

    /// A year with enough in it, and one song and artist.
    fn year() -> Year {
        let song = key("A song", "An artist");
        let mut kept = Kept::default();
        for day in 1..=20 {
            let mut of = Day { seconds: 3600.0, ..Default::default() };
            of.artists.insert("An artist".into(), 3600.0);
            of.songs.insert(song.clone(), 3600.0);
            of.plays.insert(song.clone(), 10);
            kept.days.insert(Date::new(2026, 3, day).unwrap(), of);
        }
        Year::new(&kept, 2026).unwrap()
    }

    fn scenes(screen: &Screen) -> Scenes {
        Scenes::new(&screen.dc, &screen.write, year(), screen.unit, |_| None).unwrap()
    }

    #[test]
    fn the_poster_is_large_and_has_no_gaps_and_saves_as_a_png() {
        com();
        let screen = Screen::new(None, (1366, 768), 1.0).unwrap();
        let scenes = scenes(&screen);
        let pixels = screen.poster(&scenes).unwrap();
        assert_eq!(pixels.len(), 1080 * 1920);
        assert!(pixels.iter().all(|p| p >> 24 == 0xFF));
        let folder = std::env::temp_dir().join(format!("rustedislet-year-test-{}", std::process::id()));
        let file = folder.join("inner").join("Rusted Islet 2026 in music.png");
        save_png(&file, &[0x0012_3456; 16], (4, 4)).unwrap();
        let bytes = std::fs::read(&file).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(bytes.starts_with(b"\x89PNG"));
        let read = cover::open(&bytes, 4, (4, 4)).unwrap();
        assert!(read.pixels.iter().all(|&p| p == 0xFF12_3456));
    }

    /// The chrome over each kind of card, saved to look at.
    #[test]
    fn pictures_of_the_years_window() {
        com();
        for size in [(1920, 1080), (1366, 768)] {
            let mut screen = Screen::new(None, size, 1.0).unwrap();
            let art = bmp(300, 300, |x, y| (40 + y as u32 / 3) << 16 | (30 + x as u32 / 8) << 8 | 160);
            screen.set_backdrop(&art).unwrap();
            let scenes = scenes(&screen);
            let slides = scenes.year().slides(false);
            let mut story = Story::new(slides);
            let chrome = Chrome { muted: Some(false), ..Default::default() };
            let shot = |name: &str, story: &Story, scenes: Option<&Scenes>, chrome: &Chrome| {
                screen.draw(story, scenes, chrome).unwrap();
                let pixels = paint::pixels(&screen.dc, &screen.target, size).unwrap();
                save(&format!("YearWindow{name}{}.bmp", size.1), &pixels, size);
                pixels
            };
            let cover = shot("Cover", &story, Some(&scenes), &chrome);
            // The pill is solid ink, and what's outside the card's corner is the backdrop.
            let pixel = |x: f64, y: f64| {
                let (x, y) = (screen.left + x * screen.unit, screen.top + y * screen.unit);
                cover[y as usize * size.0 as usize + x as usize]
            };
            assert_eq!(pixel(100.0, HIGH - 72.0), WHITE);
            assert_ne!(pixel(1.0, 1.0), pixel(30.0, 30.0));
            story.go(3);
            story.t = 3.5;
            story.age = 1.0;
            shot("Slide", &story, Some(&scenes), &chrome);
            story.go(story.slides.len() - 1);
            story.age = 1.0;
            let summary = Chrome { focus: Some(Button::Again), muted: Some(true), note: Some("Saved in Pictures and copied"), ..Default::default() };
            shot("Summary", &story, Some(&scenes), &summary);
            shot("Message", &Story::new(vec![Slide::Cover]), None, &Chrome::default());
        }
    }

    /// Every slide of the history in `RUSTEDISLET_DATA`, saved to look at. Give it a copy, not the real one:
    /// `cargo test -p player -- --ignored pictures_of_a_real_year`
    #[test]
    #[ignore]
    fn pictures_of_a_real_year() {
        com();
        let size = (1366, 768);
        let screen = Screen::new(None, size, 1.0).unwrap();
        let kept = History::open().unwrap().read().unwrap();
        let last = *kept.days.keys().last().unwrap();
        let of = (0..3).map(|back| last.ymd().0 - back).find_map(|year| Year::new(&kept, year)).unwrap();
        let picture = |item: &Ranked| std::fs::read(cover_file(item.cover.as_deref()?)?).ok();
        let times = genres(&of.all, &kept.known);
        let slides = of.slides(enough_genres(&of, &times));
        let mut scenes = Scenes::new(&screen.dc, &screen.write, of, screen.unit, picture).unwrap();
        scenes.set_genres(times);
        let mut story = Story::new(slides);
        for i in 0..story.slides.len() {
            (story.now, story.t, story.age) = (i, 6.5, 1.0);
            screen.draw(&story, Some(&scenes), &Chrome { muted: Some(false), ..Default::default() }).unwrap();
            save(&format!("YearReal{i:02}.bmp"), &paint::pixels(&screen.dc, &screen.target, size).unwrap(), size);
        }
        save("YearRealPoster.bmp", &screen.poster(&scenes).unwrap(), POSTER);
    }
}
