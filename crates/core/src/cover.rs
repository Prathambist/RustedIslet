//! A cover's colour and shape. Pixels are alpha, red, green, blue, already multiplied by alpha.

/// For songs without a cover.
pub const NO_COVER: u32 = 0xFFBE_A5FF;
/// For covers without a colour, like black and white photos.
const NEUTRAL: u32 = 0xFFC8_C8D2;
const HUES: usize = 18;

/// The colour a cover is known by, made lighter to show on black. Pixels are grouped by hue and
/// the strongest group wins, as an average of everything would be muddy.
pub fn colour(pixels: &[u32], width: usize) -> u32 {
    let height = pixels.len() / width.max(1);
    let mut groups = [[0.0_f64; 4]; HUES]; // weight, then red, green and blue by weight
    for y in (0..height).step_by((height / 48).max(1)) {
        for x in (0..width).step_by((width / 48).max(1)) {
            let rgb = channels(pixels[y * width + x]);
            let (hue, saturation, value) = hsv(rgb);
            if value < 0.14 || saturation < 0.12 {
                continue; // near black or grey, which says nothing
            }
            let weight = saturation * saturation * value;
            let group = &mut groups[(hue / 360.0 * HUES as f64) as usize % HUES];
            group[0] += weight;
            for (sum, channel) in group[1..].iter_mut().zip(rgb) {
                *sum += channel * weight;
            }
        }
    }
    // A hue on a group's edge is split between two, so each counts its neighbours too.
    let beside = |k: usize| [(k + HUES - 1) % HUES, k, (k + 1) % HUES];
    let score = |k: usize| beside(k).iter().map(|&i| groups[i][0]).sum::<f64>() + groups[k][0];
    let best = (0..HUES).fold(0, |best, k| if score(k) > score(best) { k } else { best });
    if score(best) <= 0.0 {
        return lighter(NEUTRAL);
    }
    let sum = |part: usize| beside(best).iter().map(|&i| groups[i][part]).sum::<f64>();
    lighter((1..4).fold(0xFF, |argb, part| argb << 8 | (sum(part) / sum(0)) as u32))
}

fn lighter(argb: u32) -> u32 {
    channels(argb).iter().fold(0xFF, |made, c| made << 8 | (c + (255.0 - c) * 0.35) as u32)
}

fn channels(argb: u32) -> [f64; 3] {
    [16, 8, 0].map(|shift| f64::from(argb >> shift & 0xFF))
}

fn hsv([r, g, b]: [f64; 3]) -> (f64, f64, f64) {
    let max = r.max(g).max(b);
    let delta = max - r.min(g).min(b);
    if delta <= 0.0 {
        return (0.0, 0.0, max / 255.0);
    }
    let hue = if max == r {
        (g - b) / delta
    } else if max == g {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    };
    ((hue * 60.0).rem_euclid(360.0), delta / max, max / 255.0)
}

/// Rounds the corners of a square picture, with smooth edges.
pub fn round_corners(pixels: &mut [u32], size: usize, radius: f64) {
    let far = size as f64 - radius;
    for (i, pixel) in pixels.iter_mut().enumerate() {
        let (x, y) = ((i % size) as f64 + 0.5, (i / size) as f64 + 0.5);
        let from_corner = (x - x.clamp(radius, far)).hypot(y - y.clamp(radius, far));
        let cover = (radius - from_corner + 0.5).clamp(0.0, 1.0);
        if cover < 1.0 {
            let part = |shift: u32| ((f64::from(*pixel >> shift & 0xFF) * cover) as u32) << shift;
            *pixel = part(24) | part(16) | part(8) | part(0);
        }
    }
}

/// Without a cover, browsers send their own logo: small, or see-through at its corners. `pixels`
/// are the picture shrunk to a square of `size`.
pub fn looks_like_icon(width: u32, height: u32, pixels: &[u32], size: usize) -> bool {
    // One pixel in, as Spotify's covers are half see-through along their very edge.
    let (near, far) = (1, size.saturating_sub(2));
    let clear = |(x, y): (usize, usize)| pixels.get(y * size + x).is_none_or(|p| p >> 24 < 250);
    width < 64 || height < 64 || [(near, near), (far, near), (near, far), (far, far)].into_iter().any(clear)
}

pub fn is_square(width: u32, height: u32) -> bool {
    height > 0 && (f64::from(width) / f64::from(height) - 1.0).abs() < 0.1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(colour_at: impl Fn(usize) -> u32) -> Vec<u32> {
        (0..500).map(|i| colour_at(i % 50)).collect()
    }

    #[test]
    fn the_strongest_colour_wins_without_muddying() {
        let [r, _, b] = channels(colour(&picture(|x| if x < 30 { 0xFFDC_1E28 } else { 0xFF1E_3CDC }), 50));
        assert!(r > 200.0 && b < 160.0, "{r} {b}");
    }

    #[test]
    fn vivid_beats_a_larger_dull_area() {
        let [r, g, _] = channels(colour(&picture(|x| if x < 35 { 0xFF5A_4B3C } else { 0xFF28_DC5A }), 50));
        assert!(g > 200.0 && r < 160.0, "{r} {g}");
    }

    #[test]
    fn black_and_white_stays_neutral() {
        let [r, _, b] = channels(colour(&picture(|x| if x % 2 == 0 { 0xFF00_0000 } else { 0xFFFF_FFFF }), 50));
        assert!((r - b).abs() < 20.0);
        colour(&[], 0); // nothing to read, but no crash
    }

    #[test]
    fn corners_become_clear_and_the_middle_stays() {
        let mut pixels = vec![0xFFFF_FFFF; 24 * 24];
        round_corners(&mut pixels, 24, 7.0);
        assert_eq!((pixels[0], pixels[24 * 24 - 1]), (0, 0));
        assert_eq!((pixels[12], pixels[12 * 24], pixels[12 * 24 + 12]), (0xFFFF_FFFF, 0xFFFF_FFFF, 0xFFFF_FFFF));
    }

    #[test]
    fn knows_a_logo_and_a_square() {
        let solid = vec![0xFF00_0000; 20 * 20];
        assert!(looks_like_icon(48, 48, &solid, 20));
        assert!(!looks_like_icon(300, 300, &solid, 20));
        let edge = |i: usize| !(20..380).contains(&i) || i % 20 == 0 || i % 20 == 19;
        let soft_edge: Vec<_> = (0..400).map(|i| if edge(i) { 0x8000_0000 } else { 0xFF00_0000 }).collect();
        assert!(!looks_like_icon(300, 300, &soft_edge, 20));
        let mut round = solid;
        round_corners(&mut round, 20, 10.0);
        assert!(looks_like_icon(256, 256, &round, 20));
        assert!(is_square(300, 300) && is_square(640, 600) && !is_square(1280, 720) && !is_square(5, 0));
    }
}
