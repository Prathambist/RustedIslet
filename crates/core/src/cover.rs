//! A cover's colour and shape. Pixels are alpha, red, green, blue, already multiplied by alpha.

/// For songs without a cover.
pub const NO_COVER: u32 = 0xFFBE_A5FF;
/// For covers without a colour, like black and white photos.
const NEUTRAL: u32 = 0xFFC8_C8D2;
const HUES: usize = 18;

/// The colour a cover is known by, made lighter to show on black. Pixels are grouped by hue and
/// the strongest group wins, as an average of everything would be muddy.
pub fn colour(pixels: &[u32], width: usize) -> u32 {
    colours(pixels, width).0
}

/// That colour, and a second of another hue; the first again if the cover has no other.
pub fn colours(pixels: &[u32], width: usize) -> (u32, u32) {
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
        return (lighter(NEUTRAL), lighter(NEUTRAL));
    }
    // Three groups or more away, so the two share no pixels, and enough of it to be more than a speck.
    let second = (0..HUES)
        .filter(|&k| k.abs_diff(best).min(HUES - k.abs_diff(best)) >= 3 && score(k) >= score(best) * 0.15)
        .fold(best, |second, k| if second == best || score(k) > score(second) { k } else { second });
    let average = |k: usize| {
        let sum = |part: usize| beside(k).iter().map(|&i| groups[i][part]).sum::<f64>();
        lighter((1..4).fold(0xFF, |argb, part| argb << 8 | (sum(part) / sum(0)) as u32))
    };
    (average(best), average(second))
}

fn lighter(argb: u32) -> u32 {
    channels(argb).iter().fold(0xFF, |made, c| made << 8 | (c + (255.0 - c) * 0.35) as u32)
}

/// The same hue as dark or light as asked, from 0 to 1, and neither dull nor glaring. Greys stay grey.
pub fn tone(argb: u32, lightness: f64) -> u32 {
    tone_between(argb, lightness, 0.4, 0.85)
}

/// The same, with how colourful it is at least and at most.
pub fn tone_between(argb: u32, lightness: f64, dullest: f64, brightest: f64) -> u32 {
    let rgb = channels(argb).map(|c| c / 255.0);
    let (hue, _, _) = hsv(rgb.map(|c| c * 255.0));
    let (most, least) = (rgb.iter().fold(0.0, |a: f64, &b| a.max(b)), rgb.iter().fold(1.0, |a: f64, &b| a.min(b)));
    let range = 1.0 - (most + least - 1.0).abs();
    let saturation = if range > 0.0 { (most - least) / range } else { 0.0 };
    let saturation = if saturation < 0.08 { saturation } else { saturation.clamp(dullest, brightest) };
    hsl(hue, saturation, lightness)
}

/// A colour to pass through from one to the other, as mixing two far-apart colours gives grey or mud.
pub fn halfway(a: u32, b: u32, lightness: f64) -> u32 {
    if a == b {
        return tone(a, lightness);
    }
    let (from, to) = (hsv(channels(a)).0, hsv(channels(b)).0);
    let turn = (to - from + 540.0) % 360.0 - 180.0; // the short way round
    let mut hue = (from + turn / 2.0).rem_euclid(360.0);
    // Between near opposites either way will do, so not the one through olive.
    if turn.abs() > 120.0 && ((hue - 75.0 + 540.0) % 360.0 - 180.0).abs() < 90.0 {
        hue = (hue + 180.0) % 360.0;
    }
    hsl(hue, 0.6, lightness)
}

/// For a song, artist or album without a picture: two colours worked out from its name, and its initials,
/// so it's never blank and always looks the same.
pub fn stand_in(name: &str, by: &str) -> (u32, u32, String) {
    let seed = format!("{name}|{by}").to_lowercase();
    let hash = seed.encode_utf16().fold(2_166_136_261_u32, |h, c| (h ^ u32::from(c)).wrapping_mul(16_777_619));
    let (hue, turn) = (f64::from(hash % 360), f64::from(30 + (hash >> 9) % 50));
    let words = name.split([' ', '-', '_', '/', '&', '+']).filter_map(|w| w.chars().find(|c| c.is_alphanumeric()));
    let initials: String = words.take(2).flat_map(char::to_uppercase).collect();
    let initials = if initials.is_empty() { "\u{266A}".into() } else { initials };
    (hsl(hue, 0.55, 0.52), hsl((hue + turn) % 360.0, 0.6, 0.3), initials)
}

fn hsl(hue: f64, saturation: f64, lightness: f64) -> u32 {
    let reach = saturation * lightness.min(1.0 - lightness);
    [0.0, 8.0, 4.0].iter().fold(0xFF, |made, n| {
        let k = (n + hue / 30.0) % 12.0;
        let c = lightness - reach * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
        made << 8 | (c * 255.0).round() as u32
    })
}

/// `share` of the way from one colour to another.
pub fn blend(a: u32, b: u32, share: f64) -> u32 {
    channels(a).iter().zip(channels(b)).fold(0xFF, |made, (a, b)| made << 8 | (a + (b - a) * share).round() as u32)
}

/// A square cover, `side` pixels wide, as a soft background: its middle fills `width` by `height`, blurred
/// by about that many pixels, and dark enough for white letters, most of all at the left.
pub fn backdrop(pixels: &[u32], side: usize, width: usize, height: usize, blur: usize) -> Vec<u32> {
    if side == 0 || width == 0 || height == 0 || pixels.len() / side < side {
        return vec![];
    }
    let scale = width.max(height) as f64 / side as f64;
    // Between which two of the cover's pixels it is, and how far along.
    let place = |i: usize, length: usize| {
        let at = ((i as f64 + 0.5 - length as f64 / 2.0) / scale + side as f64 / 2.0 - 0.5).clamp(0.0, side as f64 - 1.0);
        (at as usize, (at as usize + 1).min(side - 1), at.fract())
    };
    let mut image: Vec<[f64; 3]> = Vec::with_capacity(width * height);
    for y in 0..height {
        let (above, below, down) = place(y, height);
        for x in 0..width {
            let (left, right, across) = place(x, width);
            let row = |y: usize| blend(pixels[y * side + left], pixels[y * side + right], across);
            image.push(channels(blend(row(above), row(below), down)));
        }
    }
    // Three plain averages, both ways, look like a proper blur. The edges go on as they end.
    for _ in 0..3 {
        for (lines, length, line_step, step) in [(height, width, width, 1), (width, height, 1, width)] {
            let before = image.clone();
            for line in 0..lines {
                let at = |i: usize| before[line * line_step + i.min(length - 1) * step];
                let mut sum = at(0).map(|c| c * blur as f64);
                (0..=blur).for_each(|i| sum = add(sum, at(i), 1.0));
                for i in 0..length {
                    image[line * line_step + i * step] = sum.map(|c| c / (2 * blur + 1) as f64);
                    sum = add(add(sum, at(i + blur + 1), 1.0), at(i.saturating_sub(blur)), -1.0);
                }
            }
        }
    }
    let dark = |(i, [r, g, b]): (usize, [f64; 3])| {
        let light = 0.299 * r + 0.587 * g + 0.114 * b;
        let left = (0.75 + 0.25 * (i % width) as f64 / (width as f64 * 0.6)).min(1.0);
        [r, g, b].iter().fold(0xFF, |made, c| made << 8 | (c * left / (1.0 + light / 160.0)).round() as u32)
    };
    image.into_iter().enumerate().map(dark).collect()
}

/// The same brightness, but that many times as colourful, as blurring makes colours dull. Greys stay grey.
pub fn richer(argb: u32, times: f64) -> u32 {
    let [r, g, b] = channels(argb);
    let grey = 0.299 * r + 0.587 * g + 0.114 * b;
    [r, g, b].iter().fold(0xFF, |made, c| made << 8 | (grey + (c - grey) * times).round().clamp(0.0, 255.0) as u32)
}

fn add(a: [f64; 3], b: [f64; 3], times: f64) -> [f64; 3] {
    std::array::from_fn(|i| a[i] + b[i] * times)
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
    // A size rounded down to whole pixels can be a little less than two corners.
    let radius = radius.min(size as f64 / 2.0);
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
    fn a_stand_in_is_the_same_for_the_same_name_and_has_its_initials() {
        let one = stand_in("Let It Happen", "Tame Impala");
        assert_eq!(one, stand_in("let it happen", "Tame Impala"));
        assert_ne!(one.0, stand_in("Nights", "Frank Ocean").0);
        let initials = ["Let It Happen", "Nights", "505", "R U Mine?", "!!!", "(I Can't) Go"].map(|n| stand_in(n, "").2);
        assert_eq!(initials, ["LI", "N", "5", "RU", "\u{266A}", "IC"]);
    }

    #[test]
    fn the_strongest_colour_wins_without_muddying() {
        let [r, _, b] = channels(colour(&picture(|x| if x < 30 { 0xFFDC_1E28 } else { 0xFF1E_3CDC }), 50));
        assert!(r > 200.0 && b < 160.0, "{r} {b}");
    }

    #[test]
    fn tones_keep_their_hue_and_greys_stay_grey() {
        assert_eq!(tone(0xFFFF_0000, 0.5), 0xFFEC_1313);
        assert_eq!(tone(0xFF80_8080, 0.2), 0xFF33_3333);
        let [r, g, b] = channels(tone(0xFF40_80FF, 0.14));
        assert!(r < g && g < b && b < 70.0, "{r} {g} {b}");
        assert_eq!(blend(0xFF00_0000, 0xFFFF_8000, 0.5), 0xFF80_4000);
    }

    #[test]
    fn richer_colours_move_away_from_grey() {
        assert_eq!(richer(0xFF50_5050, 1.7), 0xFF50_5050);
        let [r, g, b] = channels(richer(0xFF60_4040, 1.7));
        assert!(r > 96.0 && g < 64.0 && g == b, "{r} {g} {b}");
        assert_eq!(richer(0xFFFF_0000, 9.0), 0xFFFF_0000);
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
    fn a_second_colour_has_to_be_another_hue_and_more_than_a_speck() {
        let (red, blue) = (0xFFDC_1E28, 0xFF1E_3CDC);
        let (first, second) = colours(&picture(|x| if x < 30 { red } else { blue }), 50);
        assert!(channels(first)[0] > channels(first)[2] && channels(second)[2] > channels(second)[0], "{first:X} {second:X}");
        assert_eq!(first, colour(&picture(|x| if x < 30 { red } else { blue }), 50));
        let speck = colours(&picture(|x| if x == 0 { blue } else { red }), 50);
        assert_eq!(speck.0, speck.1);
        for one in [red, 0xFF77_7777] {
            let (first, second) = colours(&picture(|_| one), 50);
            assert_eq!(first, second);
        }
    }

    #[test]
    fn halfway_is_never_grey_or_olive() {
        let middle = |a, b| hsv(channels(halfway(a, b, 0.2))).0;
        assert!((270.0..320.0).contains(&middle(0xFFFF_0000, 0xFF00_40FF))); // red and blue: through purple
        assert!((200.0..260.0).contains(&middle(0xFF00_C040, 0xFFE0_20A0))); // green and pink: through blue
        assert!((250.0..310.0).contains(&middle(0xFFEB_7A14, 0xFF0F_9E9A))); // orange and teal: not olive
        assert_eq!(halfway(0xFF80_8080, 0xFF80_8080, 0.2), 0xFF33_3333);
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

    #[test]
    fn corners_fit_a_picture_rounded_down_to_whole_pixels() {
        // The tiny pill's cover on Large at 125%, and on Small at 150%: 22.4 and 21.12 pixels.
        for (size, radius) in [(22, 11.2), (21, 10.56)] {
            let mut pixels = vec![u32::MAX; size * size];
            round_corners(&mut pixels, size, radius);
            assert!(pixels[0] == 0 && pixels[size / 2 * size + size / 2] == u32::MAX);
        }
    }

    #[test]
    fn backdrops_are_dark_faded_and_blurred() {
        let white = backdrop(&[0xFFFF_FFFF], 1, 5, 1, 0);
        assert!(white[0] < white[4] && white.iter().all(|p| channels(*p).iter().all(|c| *c <= 100.0)));
        let split = [0xFFFF_0000, 0xFF00_00FF, 0xFFFF_0000, 0xFF00_00FF];
        let mixed = backdrop(&split, 2, 20, 1, 1);
        assert!(channels(mixed[0])[0] > channels(mixed[0])[2]);
        assert!(channels(mixed[19])[2] > channels(mixed[19])[0]);
        assert!(channels(mixed[10])[0] > 0.0 && channels(mixed[10])[2] > 0.0);
        assert!(backdrop(&[], 2, 3, 3, 1).is_empty());
        assert!(backdrop(&[], 0, 3, 3, 1).is_empty());
        // Blurred by more than there is, one colour stays that colour.
        assert!(backdrop(&[0xFF40_4040; 4], 2, 3, 2, 50).iter().all(|p| (0x20..=0x40).contains(&(p & 0xFF))));
    }
}
