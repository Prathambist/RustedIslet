//! A song's cover made ready to draw: the square in the middle, and Islet's blurred backdrop.
//! The picture comes from another program or the internet, so nothing in it is trusted.

use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{Interface, Result};

/// No cover is anywhere near these, and a picture claiming more could ask for gigabytes.
const LARGEST: u32 = 8192;
const LARGEST_FILE: usize = 64 << 20;
/// Islet's backdrop: this wide, drawn this much larger on every side, and blurred this far.
const BACKDROP: u32 = 240;
const OVERSCAN: f64 = 0.2;
/// Three boxes of this radius look like Islet's blur of radius 32.
const BOX: usize = 10;

/// Pixels are alpha, red, green, blue, already multiplied by alpha.
pub struct Art {
    /// The cover's width and height.
    pub side: u32,
    pub pixels: Vec<u32>,
    pub blur_width: u32,
    pub blur_height: u32,
    pub blur: Vec<u32>,
    pub colour: u32,
}

/// `side` is how large the cover is shown, and `screen` the screen's size. COM has to be ready.
pub fn open(bytes: &[u8], side: u32, screen: (u32, u32)) -> Result<Art> {
    if bytes.is_empty() || bytes.len() > LARGEST_FILE {
        return Err(E_INVALIDARG.into());
    }
    // SAFETY: COM is ready on this thread. The stream reads `bytes` without copying them, and it and
    // everything made from it is dropped before this returns, while `bytes` is still borrowed.
    let (pictures, side, pixels) = unsafe {
        let pictures: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = pictures.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder = pictures.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height)?;
        if width == 0 || height == 0 || width.max(height) > LARGEST {
            return Err(E_INVALIDARG.into());
        }
        let short = width.min(height);
        let middle = WICRect {
            X: ((width - short) / 2) as i32,
            Y: ((height - short) / 2) as i32,
            Width: short as i32,
            Height: short as i32,
        };
        let cut = pictures.CreateBitmapClipper()?;
        cut.Initialize(&frame, &middle)?;
        let colours = pictures.CreateFormatConverter()?;
        colours.Initialize(
            &cut,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let side = side.clamp(1, 4096).min(short);
        let pixels = scaled(&pictures, &colours.cast()?, side)?;
        (pictures, side, pixels)
    };

    let blur_height = (u64::from(BACKDROP) * u64::from(screen.1) / u64::from(screen.0.max(1))).clamp(1, 960) as u32;
    // The square cover fills the overscanned picture, and only its middle is kept.
    let filled = (f64::from(BACKDROP.max(blur_height)) * (1.0 + 2.0 * OVERSCAN)).ceil() as u32;
    let raw: Vec<u8> = pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
    // SAFETY: COM is ready, and the bitmap takes a copy of `raw`, which holds `side` rows of `side` pixels.
    let mut large = unsafe {
        let bitmap = pictures.CreateBitmapFromMemory(side, side, &GUID_WICPixelFormat32bppPBGRA, side * 4, &raw)?;
        scaled(&pictures, &bitmap.cast()?, filled)?
    };
    blur(&mut large, filled as usize);
    let (x, y) = ((filled - BACKDROP) / 2, (filled - blur_height) / 2);
    let blur = large
        .chunks_exact(filled as usize)
        .skip(y as usize)
        .take(blur_height as usize)
        .flat_map(|row| &row[x as usize..(x + BACKDROP) as usize])
        .copied()
        .collect();

    let colour = islet_core::cover::colour(&pixels, side as usize);
    Ok(Art { side, pixels, blur_width: BACKDROP, blur_height, blur, colour })
}

/// A square picture at another size.
///
/// # Safety
/// COM has to be ready, and `source` has to give premultiplied BGRA.
unsafe fn scaled(pictures: &IWICImagingFactory, source: &IWICBitmapSource, side: u32) -> Result<Vec<u32>> {
    let mut bytes = vec![0; side as usize * side as usize * 4];
    // SAFETY: the caller's promise; `bytes` holds `side` rows of `side` pixels.
    unsafe {
        let shrunk = pictures.CreateBitmapScaler()?;
        shrunk.Initialize(source, side, side, WICBitmapInterpolationModeHighQualityCubic)?;
        shrunk.CopyPixels(std::ptr::null(), side * 4, &mut bytes)?;
    }
    Ok(bytes.as_chunks().0.iter().map(|&b| u32::from_le_bytes(b)).collect())
}

/// Blurs a square picture and makes it opaque, as if on black. The edge pixels carry on past the
/// edges, so they don't darken.
fn blur(pixels: &mut [u32], side: usize) {
    let mut line = vec![0; side];
    for _ in 0..3 {
        // Rows, then columns: where each line starts, and the step along it.
        for (next, step) in [(side, 1), (1, side)] {
            for start in 0..side {
                for (i, p) in line.iter_mut().enumerate() {
                    *p = pixels[start * next + i * step];
                }
                let at = |i: usize| line[i.saturating_sub(BOX).min(side - 1)];
                let parts = |p: u32| [p >> 16 & 0xFF, p >> 8 & 0xFF, p & 0xFF];
                let (count, mut sum) = (2 * BOX as u32 + 1, [0; 3]);
                for i in 0..2 * BOX + 1 {
                    sum = std::array::from_fn(|c| sum[c] + parts(at(i))[c]);
                }
                for i in 0..side {
                    pixels[start * next + i * step] =
                        sum.iter().fold(0xFF, |made, s| (made << 8) | ((s + count / 2) / count));
                    let (gone, come) = (parts(at(i)), parts(at(i + 2 * BOX + 1)));
                    sum = std::array::from_fn(|c| sum[c] + come[c] - gone[c]);
                }
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    pub fn com() {
        // SAFETY: nothing is passed in, and a thread may ask more than once.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    }

    /// A 24-bit BMP, its top row first.
    pub fn bmp(width: i32, height: i32, colour_at: impl Fn(i32, i32) -> u32) -> Vec<u8> {
        let row = (width as usize * 3).next_multiple_of(4);
        let mut file = b"BM".to_vec();
        for part in [54 + row as i32 * height, 0, 54, 40, width, -height, 1 | 24 << 16, 0, 0, 0, 0, 0, 0] {
            file.extend(part.to_le_bytes());
        }
        for y in 0..height {
            let start = file.len();
            for x in 0..width {
                file.extend(&colour_at(x, y).to_le_bytes()[..3]);
            }
            file.resize(start + row, 0);
        }
        file
    }

    #[test]
    fn wide_and_tall_covers_are_cut_from_the_middle() {
        com();
        const RED: u32 = 0xFFC8_2030;
        for (w, h) in [(300, 100), (100, 300)] {
            // Red in the middle square, green either side of it.
            let inside = |x: i32, y: i32| (x - (w - 100) / 2, y - (h - 100) / 2);
            let file = bmp(w, h, |x, y| {
                let (x, y) = inside(x, y);
                if (0..100).contains(&x) && (0..100).contains(&y) { RED } else { 0xFF00_FF00 }
            });
            let art = open(&file, 50, (1920, 1080)).unwrap();
            assert_eq!((art.side, art.pixels.len()), (50, 2500));
            assert!(art.pixels.iter().all(|&p| p == RED), "{w} {h}");
        }
    }

    #[test]
    fn a_small_cover_is_not_enlarged() {
        com();
        let art = open(&bmp(40, 40, |_, _| 0xFF10_2030), 432, (1920, 1080)).unwrap();
        assert_eq!((art.side, art.pixels.len()), (40, 1600));
    }

    #[test]
    fn a_blur_of_one_colour_is_that_colour_to_the_edges() {
        com();
        for (screen, height) in [((1920, 1080), 135), ((1080, 1920), 426), ((0, 0), 1)] {
            let art = open(&bmp(64, 64, |_, _| 0xFF64_3CC8), 64, screen).unwrap();
            assert_eq!((art.blur_width, art.blur_height, art.blur.len()), (240, height, 240 * height as usize));
            assert!(art.blur.iter().all(|&p| p == 0xFF64_3CC8), "{screen:?}");
        }
    }

    #[test]
    fn the_blur_mixes_neighbours_and_keeps_to_its_channels() {
        let mut pixels: Vec<u32> = (0..100 * 100).map(|i| if i % 100 < 50 { 0xFFFF_0000 } else { 0x0000_00FF }).collect();
        blur(&mut pixels, 100);
        let (left, middle, right) = (pixels[0], pixels[50], pixels[99]);
        assert_eq!((left, right), (0xFFFF_0000, 0xFF00_00FF));
        assert!(middle >> 16 & 0xFF > 60 && middle & 0xFF > 60 && middle >> 8 & 0xFF == 0, "{middle:08X}");
    }

    #[test]
    fn rubbish_is_refused() {
        com();
        assert!(open(&[], 100, (1920, 1080)).is_err());
        assert!(open(b"not a picture at all", 100, (1920, 1080)).is_err());
        assert!(open(&bmp(64, 64, |_, _| 0)[..40], 100, (1920, 1080)).is_err());
        // A header claiming a picture far too large.
        let mut huge = bmp(4, 4, |_, _| 0);
        huge[18..22].copy_from_slice(&100_000_i32.to_le_bytes());
        assert!(open(&huge, 100, (1920, 1080)).is_err());
    }

    /// `cargo test -p player -- --ignored --nocapture` says how long a large cover takes.
    #[test]
    #[ignore]
    fn how_long_a_large_cover_takes() {
        com();
        let file = bmp(3000, 3000, |x, y| (((x * 7) ^ (y * 3)) as u32 & 0xFF) * 0x0001_0203);
        let started = std::time::Instant::now();
        open(&file, 432, (1920, 1080)).unwrap();
        println!("BMP: {:?}", started.elapsed());
    }
}
