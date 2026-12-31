//! Two more pictures for behind the clock, as pixel art: a cat asleep by the fire while a kitten plays, and two dogs
//! in a meadow. The weather outside is in both. The same weather and moment always give the same picture.

use crate::scene::{Page, bayer, falling, mix, noise, rand, sky};
use crate::weather::Weather;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pet {
    Cat,
    Dog,
}

/// Each letter is a colour in `coat`, and a dot is nothing.
const CAT: [&str; 10] = [
    "............o....o..",
    "............oo..oo..",
    "....ooooo...opoopo..",
    "..oodoodooo.oooooo..",
    ".ooodoodoodoooooooo.",
    ".oodoodoodooeoeoeoe.",
    "ooodoodooodooeonoeo.",
    "oooooooooooooowwwo..",
    "oodddoooooooowwoww..",
    ".oooooddooooocccc...",
];
const RUNS: [[&str; 10]; 4] = [
    [
        "............bb....",
        "...........bggg...",
        "g..........bgkgg..",
        ".g.........bggggn.",
        "..gggggggggggwww..",
        "..ggggggggggrr....",
        "..gggggggggww.....",
        ".gggwwwwwwggg.....",
        "gg..g......ggg....",
        "g..g.........gg...",
    ],
    [
        "............bb....",
        "...........bggg...",
        ".g.........bgkgg..",
        ".g.........bggggn.",
        "..gggggggggggwww..",
        "..ggggggggggrr....",
        "..gggggggggww.....",
        "..ggwwwwwwggg.....",
        "..gg.......gg.....",
        "...gg.....g.g.....",
    ],
    [
        "............bb....",
        "gg.........bggg...",
        ".g.........bgkgg..",
        "..g........bggggn.",
        "..gggggggggggwww..",
        "..ggggggggggrr....",
        "..gggggggggww.....",
        "...ggwwwwwgg......",
        "....ggg.gggg......",
        ".....gg.gg........",
    ],
    [
        "............bb....",
        "...........bggg...",
        "gg.........bgkgg..",
        "..g........bggggn.",
        "..gggggggggggwww..",
        "..ggggggggggrr....",
        "..gggggggggww.....",
        "..gggwwwwwggg.....",
        "..gg.g.....ggg....",
        ".gg...g......g....",
    ],
];
const SITS: [&str; 12] = [
    "......bb....",
    ".....bggg...",
    ".....bgkgg..",
    ".....bggggn.",
    ".....ggwww..",
    ".....grrt...",
    "....ggggw...",
    "...gggwww...",
    "..ggggwww...",
    "..gggggwg...",
    "..gggg.gg...",
    "..ggggggwg..",
];
const LIES: [&str; 6] = [
    "...........bgg....",
    "....gggggg.bgggg..",
    "..ggggggggggbkkggn",
    ".ggggggggggggbwww.",
    "ggggggwwwggggggwww",
    ".gg.ggggg..wwww...",
];
/// Sitting, and with a paw out.
const KITTEN: [[&str; 8]; 2] = [
    [
        "....a..a..",
        "....aaaa..",
        "....akak..",
        "....aapa..",
        "..aaaww...",
        ".ahaaww...",
        ".aahaaw...",
        "..aaaaa...",
    ],
    [
        "....a..a..",
        "....aaaa..",
        "....akak..",
        "....aapa..",
        "..aaawwaa.",
        ".ahaaww..w",
        ".aahaaw...",
        "..aaaa....",
    ],
];
const PUPPY_RUNS: [[&str; 7]; 2] = [
    [
        "......hh...",
        "s.....hsss.",
        ".s....hsksn",
        "..sssssssw.",
        "..ssssssw..",
        ".sswwwsss..",
        "s..s....ss.",
    ],
    [
        "......hh...",
        ".s....hsss.",
        ".s....hsksn",
        "..sssssssw.",
        "..ssssssw..",
        "..sswwss...",
        "...ss.ss...",
    ],
];
const PUPPY_SITS: [&str; 8] = [
    "...hh...",
    "...hsss.",
    "...hsksn",
    "...sssw.",
    "..sssw..",
    ".ssssw..",
    ".sssws..",
    "sssss.s.",
];
const PUPPY_LIES: [&str; 4] = [
    "......hss..",
    ".ssss.hkksn",
    "ssssssssww.",
    ".sswwsssww.",
];
const SHEEP: [&str; 5] = [
    ".wwww..",
    "wwwwwkk",
    "wwwwwk.",
    ".wwww..",
    ".k..k..",
];

fn coat(letter: u8) -> u32 {
    match letter {
        b'o' => 0xE8924A,
        b'd' => 0xB8602C,
        b'c' => 0xFFE3BE,
        b'p' => 0xF2A79A,
        b'w' => 0xFFF1DC,
        b'g' => 0xE3AE62,
        b'b' => 0x9A5F30,
        b'a' => 0xA4AAC0,
        b'h' => 0x6A7088,
        b's' => 0xD4D9E8,
        b'r' => 0xD8433A,
        b't' => 0xF07C86,
        b'n' => 0x4A2A2A,
        b'e' => 0x6E3820,
        _ => 0x33201E,
    }
}

/// Paints `pixels`, `w` in a row, as red, green and blue. `now` is in seconds since 1970. The texts at both ends
/// are `clear` wide, and what there is to see is between them.
pub fn paint_pet(pixels: &mut [u32], w: usize, pet: Pet, weather: &Weather, now: f64, clear: (f64, f64)) {
    if w == 0 || pixels.len() < w {
        return;
    }
    let (wide, high) = (w as i32, (pixels.len() / w) as i32);
    let mut page = Page { pixels, w: wide, h: high };
    let middle = (clear.0 + f64::from(wide) - clear.1) / 2.0;
    // The motions only need to go on, and large numbers would make them jump.
    let t = now.rem_euclid(86_400.0);
    match pet {
        Pet::Cat => by_the_fire(&mut page, middle as i32, weather, now, t),
        Pet::Dog => meadow(&mut page, middle as i32, weather, now, t),
    }
    // A soft shade behind the texts.
    for x in 0..wide {
        let shade = |clear: f64, from: i32| if clear > 0.0 { ((clear + 14.0 - f64::from(from)) / 26.0).clamp(0.0, 1.0) } else { 0.0 };
        let under = shade(clear.0, x).max(shade(clear.1, wide - 1 - x));
        (0..high).for_each(|y| page.dot(x, y, 0x0A0C1C, 0.42 * under * under * (3.0 - 2.0 * under)));
    }
}

fn by_the_fire(page: &mut Page, middle: i32, weather: &Weather, now: f64, t: f64) {
    let (wide, high) = (page.w, page.h);
    let floor = high - 5;
    let (hearth, cat) = (middle + 1, middle - 22);
    // It never quite stands still.
    let flicker = 0.85 + 0.15 * noise(t * 5.0, 401) + 0.08 * (t * 1.7).sin();

    for y in 0..high {
        for x in 0..wide {
            let colour = match y - floor {
                -1 => 0x5A3A34,
                ..0 => mix(0x33243A, 0x3B2A40, f64::from(x.rem_euclid(6) < 3)),
                // Boards, with their ends here and there.
                down => {
                    let end = (x + down / 2 * 11).rem_euclid(23) == 0;
                    if down % 2 == 1 || end { 0x3E2622 } else { 0x55342A }
                }
            };
            // The fire's light, in a few clear steps.
            let (dx, dy) = (f64::from(x - hearth - 9) / 34.0, f64::from(y - floor + 1) / 17.0);
            let near = (1.0 - dx.hypot(dy)).max(0.0) * flicker;
            let step = (near * 7.0 + bayer(x, y)).floor() / 7.0;
            page.dot(x, y, mix(colour, 0xFF9A4C, step * 0.5), 1.0);
        }
    }

    furniture(page, floor, t);
    window(page, (middle - 33, floor - 14), weather, now, t);
    fire(page, hearth, floor, t);

    // A round rug, and the cat on it.
    for x in cat - 3..cat + 23 {
        let end = (x - cat + 3).min(cat + 22 - x);
        for y in floor + 1..floor + 4 {
            if end >= (y - floor - 2).abs() * 2 {
                let edge = end < 2 + (y - floor - 2).abs() * 2 || x % 4 == 0;
                page.dot(x, y, if edge { 0xE0B070 } else { 0xA8403C }, 1.0);
            }
        }
    }
    let breath = 0.5 - 0.5 * (t * 1.5).cos();
    let top = floor + 2 - CAT.len() as i32;
    let warm = |colour, x: i32| mix(colour, 0x3A2438, 0.28 - 0.014 * f64::from(x).min(20.0) * flicker);
    // Its back rises and sinks as it breathes.
    for (x, letter) in CAT[2].bytes().enumerate().take(11).filter(|l| l.1 != b'.') {
        page.dot(cat + x as i32, top + 1, warm(coat(letter), x as i32), breath);
    }
    sprite(page, &CAT, (cat, top), false, warm);
    // Now and then an ear twitches, and the tip of its tail.
    if t % 7.0 < 0.18 || (0.36..0.5).contains(&(t % 7.0)) {
        page.dot(cat + 17, top, 0x3B2A40, 1.0);
        page.dot(cat + 18, top + 1, coat(b'o'), 1.0);
    }
    if (t * 0.9).sin() > 0.55 {
        page.dot(cat - 1, top + 8, warm(coat(b'd'), 0), 1.0);
        page.dot(cat - 1, top + 7, warm(coat(b'd'), 0), 1.0);
    }
    sleeps(page, (cat + 12, top - 1), t);

    // The kitten knocks its wool away, and it rolls back.
    let turn = t % 3.2 / 3.2;
    let rolled = if turn < 0.35 { 1.0 - (1.0 - turn / 0.35).powi(2) } else { 0.5 + 0.5 * ((turn - 0.35) / 0.65 * std::f64::consts::PI).cos() };
    let kitten = hearth + 21;
    let hits = !(0.08..0.94).contains(&turn);
    sprite(page, &KITTEN[usize::from(hits)], (kitten, floor - 5), false, |c, _| mix(c, 0x3A2438, 0.12));
    let tail = ((t * 2.3).sin() * 1.4).round() as i32;
    for (x, y) in [(0, 2), (-1, 1), (-1 + tail.min(0), 0), (tail.min(0) - 1, -1)] {
        page.dot(kitten + x, floor + y, coat(b'h'), 1.0);
    }
    let wool = (f64::from(kitten) + 9.0 + rolled * 9.0) as i32;
    for x in kitten + 8..wool {
        page.dot(x, floor + 2, 0xB84878, if x % 5 == 0 { 0.4 } else { 0.9 });
    }
    for y in 0..4 {
        for x in (0..4).filter(|x| (x % 3 != 0) || (y % 3 != 0)) {
            let line = (x + y + (rolled * 9.0) as i32) % 3 == 0;
            page.dot(wool + x, floor - 1 + y, if line { 0xB84878 } else { 0xF07CA8 }, 1.0);
        }
    }
}

/// What fills the room to its sides: books, an armchair, pictures and a string of lights.
fn furniture(page: &mut Page, floor: i32, t: f64) {
    // Books, in three rows and more where the wall is higher.
    const BOOKS: [u32; 7] = [0xB8504A, 0x4E8A8C, 0xD8A650, 0x6A5A9C, 0x7CA060, 0xC87848, 0xD8CDB4];
    for y in 4..floor + 1 {
        for x in 0..23 {
            let (row, up) = ((floor - y) / 6, (floor - y) % 6);
            let book = rand(x / 2 + row * 17, 461);
            let tall = 3 + (book * 2.9) as i32;
            let colour = match () {
                _ if x == 22 || up == 0 || y == 4 => 0x7A4E38,
                _ if up <= tall && book > 0.12 => mix(BOOKS[(book * 97.0) as usize % 7], 0x2A1C30, if x % 2 == 0 { 0.25 } else { 0.42 }),
                _ => 0x2C1C28,
            };
            page.dot(x, y, colour, 1.0);
        }
    }
    // The armchair, and a plant behind it.
    let chair = page.w - 19;
    for (x, y) in (0..11).flat_map(|y| (0..11).map(move |x| (x, y))) {
        let leaf = (x + y) % 3 != 0 && (f64::from(x) - 5.0).hypot(f64::from(y) - 5.0) < 5.4;
        let lean = ((t * 0.8 + f64::from(y)).sin() * 0.6).round() as i32;
        page.dot(chair + 11 + x + lean, floor - 15 + y, if x > 5 { 0x3C7450 } else { 0x5C9C5C }, f64::from(leaf));
    }
    for y in -10..3 {
        for x in 0..17 {
            let (arm, back) = (!(4..13).contains(&x) && y > -5, (3..14).contains(&x) && y < 0);
            let round = (y == -10 && !(5..12).contains(&x)) || (y == -4 && (x == 0 || x == 16));
            if (arm || back || y >= -1) && !round && (y < 2 || x == 1 || x == 15) {
                let cushion = (6..11).contains(&x) && (-6..-1).contains(&y);
                let colour = match () {
                    _ if y == 2 => 0x4A2C24,
                    _ if arm => if y == -4 { 0xD88470 } else { 0xB45C54 },
                    _ if cushion => if (x + y) % 3 == 0 { 0xE0B050 } else { 0xF4D078 },
                    _ if y >= -2 => 0xCC7464,
                    _ => if y == -10 { 0xB45C54 } else { 0x8C4048 },
                };
                page.dot(chair + x, floor + y, mix(colour, 0x2A1C30, 0.12), 1.0);
            }
        }
    }
    // Where the wall is high, there are pictures on it.
    if floor > 32 {
        for (x, wide, sky, land) in [(30, 13_i32, 0x7CB4D0, 0x5C9A54), (47, 9, 0xF0A070, 0x7A5A8C), (60, 13, 0x4A5C94, 0xD8DCE8)] {
            for y in 0..9 {
                for dx in 0..wide {
                    let frame = y == 0 || y == 8 || dx == 0 || dx == wide - 1;
                    let hill = y > 5 - (dx % 7 - 3).abs().min(2);
                    page.dot(x + dx, floor - 33 + y, if frame { 0xB88850 } else if hill { land } else { sky }, 0.85);
                }
            }
        }
    }
    // The lights hang in bows, and each glows in its own time.
    for x in 0..page.w {
        let y = 1 + (f64::from(x % 24) / 24.0 * std::f64::consts::PI).sin().mul_add(2.0, 0.3) as i32;
        page.dot(x, y, 0x241A2C, 0.9);
        if x % 6 == 3 {
            let shows = 0.65 + 0.35 * (t * 1.4 + f64::from(x) * 1.9).sin();
            let colour = [0xFFD060, 0xFF7A6A, 0x7CE0B0, 0x7CB8FF][(x / 6 % 4) as usize];
            page.dot(x, y + 1, colour, shows);
            for (dx, dy) in [(-1, 1), (1, 1), (0, 2)] {
                page.dot(x + dx, y + dy, colour, shows * 0.3);
            }
        }
    }
}

/// What the weather is like, seen from inside.
fn window(page: &mut Page, (left, top): (i32, i32), weather: &Weather, now: f64, t: f64) {
    let (light, glow, _) = sky(weather, now);
    let (rain, snow) = falling(weather.code);
    let grey = if rain + snow > 0.0 || matches!(weather.code, 3 | 45 | 48) { 0.7 } else { 0.0 };
    for y in 0..10 {
        for x in 0..12 {
            let frame = x == 0 || x == 11 || y == 0 || y == 9 || x == 6;
            let up = mix(mix(0x101C48, 0x4FA4E0, light), 0xF08A6A, glow * 0.7);
            let low = mix(mix(0x2C4684, 0xBFE6F6, light), 0xFFC98A, glow * 0.8);
            let air = mix(mix(up, low, f64::from(y) / 9.0), mix(0x252C3C, 0x98A6B4, light), grey);
            page.dot(left + x, top + y, if frame { 0x8A5A40 } else { air }, 1.0);
            let star = !frame && grey == 0.0 && rand(x * 13 + y, 411) > 0.9;
            page.dot(left + x, top + y, 0xF4F2D8, if star { (1.0 - light * 2.0).max(0.0) * (0.6 + 0.4 * (t + f64::from(x)).sin()) } else { 0.0 });
        }
    }
    (-1..13).for_each(|x| page.dot(left + x, top + 10, if snow > 0.0 { 0xE4ECF8 } else { 0xA06C4C }, 1.0));
    for i in 0..((rain + snow) * 7.0).ceil() as i32 {
        let speed = if snow > 0.0 { 0.35 } else { 2.2 };
        let fall = rand(i, 412) + t * speed;
        let x = 1 + (rand(i.wrapping_mul(31).wrapping_add(fall as i32), 413) * 10.0) as i32;
        let y = 1 + (fall % 1.0 * 8.0) as i32;
        if x != 6 {
            page.dot(left + x, top + y, if snow > 0.0 { 0xFFFFFF } else { 0xB8D4F4 }, 0.85);
        }
    }
    // Curtains.
    for y in -1..11 {
        for x in [-2, -1, 12, 13] {
            page.dot(left + x, top + y, if x == -1 || x == 12 { 0x8C3A48 } else { 0x6C2C3E }, 1.0);
        }
    }
}

fn fire(page: &mut Page, left: i32, floor: i32, t: f64) {
    let top = floor - 14;
    for y in top..floor + 1 {
        for x in 0..19 {
            let joint = (y - top) % 3 == 2 || (x + (y - top) / 3 % 2 * 3) % 6 == 0;
            let brick = mix(0xA4513F, 0x8A3F36, rand(x / 6 + (y - top) / 3 * 7, 421));
            page.dot(left + x, y, if joint { 0x5C3230 } else { brick }, 1.0);
        }
    }
    // The shelf above, with a candle, a plant and a picture on it.
    for x in -2..21 {
        page.dot(left + x, top - 1, 0xB07A50, 1.0);
        page.dot(left + x, top, 0x7C5038, 1.0);
    }
    for (x, up, colour) in [
        (1, 2, 0xF4EAD0), (1, 3, 0xF4EAD0), (1, 4, 0xFFC850),
        (16, 2, 0xC8683C), (17, 2, 0xC8683C), (16, 3, 0x5C9A54), (17, 3, 0x78B45C), (15, 4, 0x78B45C), (17, 4, 0x5C9A54),
        (8, 2, 0xD8B060), (9, 2, 0xD8B060), (10, 2, 0xD8B060), (8, 3, 0xD8B060), (9, 3, 0x7CB4D0), (10, 3, 0xD8B060),
        (8, 4, 0xD8B060), (9, 4, 0xD8B060), (10, 4, 0xD8B060),
    ] {
        page.dot(left + x, top - up, colour, 1.0);
    }
    // The opening, round at the top, with the flames and two logs.
    for x in 0..13 {
        let arch = [2, 1, 0][x.min(12 - x).min(2) as usize];
        for y in arch..10 {
            let up = f64::from(9 - y);
            let side = 1.0 - (f64::from(x) - 6.0).abs() / 7.0;
            let lick = rising(f64::from(x) / 2.1, f64::from(y) / 2.6 + t * 4.2, 431) * 0.7 + rising(f64::from(x) / 1.1, f64::from(y) / 1.5 + t * 6.5, 631) * 0.3;
            let heat = lick * 1.15 + side * 0.75 - up * 0.105 - 0.42;
            let colour = match heat {
                h if h > 0.62 => 0xFFF3B0,
                h if h > 0.44 => 0xFFCB4E,
                h if h > 0.26 => 0xFF8A2C,
                h if h > 0.12 => 0xD84A22,
                _ => mix(0x1C1014, 0x5A2418, (heat + 0.3).clamp(0.0, 0.4) * 2.0),
            };
            page.dot(left + 3 + x, floor - 9 + y, colour, 1.0);
        }
    }
    for x in 2..11 {
        page.dot(left + 3 + x, floor, 0x6A3E28, 1.0);
        page.dot(left + 3 + x, floor - 1, if (3..10).contains(&x) { mix(0x8A5030, 0xFF7A30, noise(f64::from(x) + t, 441) * 0.7) } else { 0x4A2A20 }, 1.0);
    }
    // Sparks.
    for i in 0..4 {
        let way = (rand(i, 451) + t * (0.35 + 0.2 * rand(i, 452))) % 1.0;
        let x = 9.0 + (rand(i, 453) - 0.5) * 7.0 + (t * 2.0 + f64::from(i)).sin();
        page.dot(left + x as i32, floor - 2 - (way * 7.0) as i32, 0xFFD070, 1.0 - way);
    }
}

fn meadow(page: &mut Page, middle: i32, weather: &Weather, now: f64, t: f64) {
    let (wide, high) = (page.w, page.h);
    let (light, glow, across) = sky(weather, now);
    let (rain, snow) = falling(weather.code);
    let wet = rain + snow > 0.0;
    let grey = if wet { 0.8 } else if matches!(weather.code, 3 | 45 | 48) { 0.55 } else { 0.0 };
    let wind = (weather.wind / 40.0).clamp(0.0, 1.0);
    let lit = |night, day| mix(mix(night, day, light), 0xE07850, glow * 0.22);
    let ground = high - 5;

    let up = mix(mix(mix(0x0E1740, 0x3F9BE0, light), 0x6A4A94, glow * 0.7), mix(0x1A2030, 0x8496A8, light), grey);
    let low = mix(mix(mix(0x34508C, 0xC8ECF8, light), 0xFFB070, glow * 0.9), mix(0x303A4C, 0xBCC8D2, light), grey);
    for y in 0..high {
        for x in 0..wide {
            let shade = (f64::from(y) / f64::from(ground.max(1)) * 9.0 + bayer(x, y)).floor() / 9.0;
            page.dot(x, y, mix(up, low, shade.min(1.0)), 1.0);
        }
    }
    for i in 0..wide / 4 {
        let shows = (1.0 - light * 2.0).max(0.0) * (1.0 - grey) * (0.6 + 0.4 * (t * 1.3 + f64::from(i) * 2.0).sin());
        page.dot((rand(i, 501) * f64::from(wide)) as i32, (rand(i, 502) * f64::from(ground) * 0.6) as i32, 0xF2F0DC, shows);
    }
    // The sun or moon, left of the tree.
    let day = if weather.sunset > weather.sunrise { (weather.sunrise as f64..=weather.sunset as f64).contains(&now) } else { weather.is_day };
    let orb = (f64::from(middle) - 20.0 + 24.0 * across, 5.0 + 3.0 * glow);
    for y in 0..12 {
        for x in orb.0 as i32 - 7..orb.0 as i32 + 8 {
            let d = (f64::from(x) - orb.0).hypot(f64::from(y) - orb.1);
            let colour = if day { 0xFFE680 } else { 0xF4ECCC };
            page.dot(x, y, colour, ((3.4 - d).clamp(0.0, 1.0) + (1.0 - d / 7.0).max(0.0) * 0.3).min(1.0) * (1.0 - grey));
        }
    }
    for i in 0..4 {
        let span = f64::from(wide) + 24.0;
        let x0 = (f64::from(i) * span / 4.0 + rand(i, 511) * 12.0 + t * (0.5 + 4.0 * wind)) % span - 12.0;
        let y0 = 2 + (rand(i, 512) * f64::from(ground) * 0.25) as i32;
        for (row, (from, to)) in [(3, 7), (1, 10), (0, 12)].into_iter().enumerate() {
            let cloud = lit(if row == 2 { 0x28335C } else { 0x465486 }, if row == 2 { 0xD4E6F2 } else { 0xFFFFFF });
            (from..to).for_each(|x| page.dot(x0 as i32 + x, y0 + row as i32, mix(cloud, 0x8C98A6, grey * 0.5 * light), 0.9));
        }
    }

    // Two rows of hills, then the grass.
    let (snows, night_falls) = (snow > 0.0, (1.0 - light * 1.6).max(0.0));
    for x in 0..wide {
        for (tall, long, salt, night, by_day) in [(5.0, 15.0, 521, 0x24406A, 0x8CC4A0), (3.5, 9.0, 522, 0x1C3A50, 0x64AC70)] {
            let peak = 2 + (noise(f64::from(x) / long, salt) * tall) as i32;
            let colour = if snows { lit(0x5A6C9C, 0xDCE8F2) } else { lit(night, by_day) };
            (ground - peak..ground).for_each(|y| page.dot(x, y, colour, 1.0));
        }
        for y in ground..high {
            let patch = noise(f64::from(x) / 4.0, 530 + y) > 0.55;
            let colour = match (snows, patch) {
                (true, true) => lit(0x7484B4, 0xF6FAFF),
                (true, false) => lit(0x687AAC, 0xE2ECF6),
                (false, true) => lit(0x1E4C44, 0x66B84C),
                (false, false) => lit(0x18403C, 0x54A644),
            };
            page.dot(x, y, colour, 1.0);
        }
    }

    farm(page, ground, t, &lit, snows, night_falls);
    // The tree sways a little.
    let trunk = middle + 19;
    let sway = |up: i32| ((t * (0.9 + wind)).sin() * (0.4 + 1.6 * wind) * f64::from(up) / 14.0).round() as i32;
    for up in 0..9 {
        for x in -1 - i32::from(up == 0)..2 + i32::from(up == 0) {
            page.dot(trunk + x + sway(up), ground + 1 - up, lit(if x > 0 { 0x241C30 } else { 0x3A2C3C }, if x > 0 { 0x6E4630 } else { 0x94623E }), 1.0);
        }
    }
    for (x, up, r) in [(-7, 9, 4.2), (7, 9, 4.2), (0, 9, 5.0), (-4, 13, 4.4), (4, 13, 4.2), (0, 16, 3.6)] {
        for dy in -5..=5 {
            for dx in -5..=5 {
                if f64::from(dx).hypot(f64::from(dy)) < r {
                    let (px, py) = (trunk + x + dx, ground + 1 - up + dy);
                    let tone = f64::from(dx + dy * 2) / 11.0 + rand(px * 31 + py, 541) * 0.5 - 0.2;
                    let leaf = match tone {
                        k if k < -0.35 => if snows { lit(0x8E9CC8, 0xFFFFFF) } else { lit(0x2E6A50, 0x9AD85C) },
                        k if k < 0.25 => lit(0x1F5044, 0x5CB044),
                        _ => lit(0x163C3A, 0x3C8A3E),
                    };
                    page.dot(px + sway(up), py, leaf, 1.0);
                }
            }
        }
    }

    // It fetches its ball. At night, and when it's wet, it's asleep under the tree instead.
    let night = |colour, _| mix(colour, 0x1A2450, (1.0 - light) * 0.42);
    if light < 0.3 || wet {
        let at = (trunk - 13, high - 1 - LIES.len() as i32);
        sprite(page, &LIES, at, false, night);
        let breath = 0.5 - 0.5 * (t * 1.6).cos();
        (at.0 + 4..at.0 + 10).for_each(|x| page.dot(x, at.1, night(coat(b'g'), 0), breath));
        sleeps(page, (at.0 + 14, at.1 - 2), t);
        // Its friend sleeps close by.
        let friend = (at.0 - 13, high - 1 - PUPPY_LIES.len() as i32);
        sprite(page, &PUPPY_LIES, friend, false, night);
        (friend.0 + 1..friend.0 + 5).for_each(|x| page.dot(x, friend.1, night(coat(b's'), 0), 1.0 - breath));
    } else {
        fetch(page, (middle - 30, middle + 8), t);
    }

    // Blades in front of its feet, flowers, and a butterfly by day or fireflies at night.
    for x in 0..wide {
        let tall = (rand(x, 551) * 2.6) as i32;
        let lean = ((t * (1.2 + wind) + f64::from(x) * 0.35).sin() * (0.5 + wind)).round() as i32;
        let blade = if snows { lit(0x7E8EBC, 0xFFFFFF) } else { lit(0x286048, 0x7CCB54) };
        (0..tall).for_each(|up| page.dot(x + if up > 0 { lean } else { 0 }, high - 1 - up, blade, 1.0));
        if tall == 2 && !snows && rand(x, 552) < 0.6 {
            page.dot(x + lean, high - 3, lit(0x6A6A9A, [0xFF6E7E, 0xFFE45C, 0xFFFFFF][(rand(x, 553) * 3.0) as usize]), 1.0);
        }
    }
    if light >= 0.3 && !wet {
        let (x, y) = (f64::from(middle) - 6.0 + 17.0 * (t * 0.31).sin(), f64::from(ground) - 7.0 + 3.0 * (t * 0.83).sin());
        let open = (t * 11.0).sin() > 0.0;
        page.dot(x as i32, y as i32, 0x3A2A3A, 1.0);
        for side in [-1, 1] {
            page.dot(x as i32 + side, y as i32 - i32::from(open), 0xFF9AD0, 1.0);
        }
    } else if !wet {
        for i in 0..7 {
            let k = f64::from(i);
            let x = f64::from(middle) + (rand(i, 561) - 0.5) * 60.0 + (t * 0.5 + k * 2.0).sin() * 4.0;
            let y = f64::from(ground) - 1.0 - rand(i, 562) * 6.0 + (t * 0.7 + k).sin() * 2.0;
            page.dot(x as i32, y as i32, 0xE8FF8A, (t * 1.6 + k * 1.7).sin().max(0.0));
        }
    }

    // Rain and snow.
    for i in 0..((rain * 0.45 + snow * 0.5) * f64::from(wide)) as i32 {
        let near = rand(i, 571);
        let fall = rand(i, 572) + t * if snows { 0.16 + 0.16 * near } else { 1.3 + 0.8 * near };
        let y = fall % 1.0 * f64::from(high);
        let start = rand(i.wrapping_mul(131).wrapping_add(fall as i32), 573) * f64::from(wide);
        let x = start + y * wind * 0.6 + if snows { (t + f64::from(i)).sin() * 1.5 } else { 0.0 };
        page.dot(x as i32, y as i32, if snows { 0xFFFFFF } else { 0xCFE4FF }, 0.4 + 0.5 * near);
        if !snows {
            page.dot(x as i32, y as i32 - 1, 0xCFE4FF, 0.2 + 0.2 * near);
        }
    }
}

/// What fills the meadow to its sides: a farmhouse, a fence, sheep, a small tree and birds.
fn farm(page: &mut Page, ground: i32, t: f64, lit: &impl Fn(u32, u32) -> u32, snows: bool, dark: f64) {
    let wide = page.w;
    // The fence goes all along, behind everything.
    for x in 0..wide {
        for up in 0..4 {
            if up == 2 || x % 7 == 3 {
                page.dot(x, ground - up, lit(0x4A4A70, if up == 3 && snows { 0xFFFFFF } else { 0xD8B488 }), 0.9);
            }
        }
    }
    // The house, with smoke from its chimney and light in its windows in the dark.
    let roof = if snows { lit(0x8E9CC8, 0xFFFFFF) } else { lit(0x5A2C48, 0xD8544A) };
    for i in 0..6 {
        let way = (t * 0.16 + f64::from(i) / 6.0) % 1.0;
        let x = 17.0 + (way * 5.0 + f64::from(i)).sin() * way * 2.0 + way * 3.0;
        for dx in 0..2 {
            page.dot(x as i32 + dx, ground - 13 - (way * 7.0) as i32, lit(0x8088A8, 0xFFFFFF), 0.7 * (1.0 - way));
        }
    }
    for y in 0..13 {
        for x in 0..18 {
            let slope = 6 - y;
            let colour = match () {
                _ if y < 6 && (15..17).contains(&x) => lit(0x4A3450, 0x9A5C4C),
                _ if y < 7 && x >= slope && x < 18 - slope => mix(roof, 0x201830, if y % 2 == 0 { 0.0 } else { 0.1 }),
                _ if y < 7 || !(1..17).contains(&x) => continue,
                _ if (7..10).contains(&x) && y > 8 => lit(0x3A2838, 0x8A5638),
                _ if (y == 9 || y == 10) && [3, 4, 12, 13].contains(&x) => mix(lit(0x2C3860, 0x7CB4D0), 0xFFD870, dark),
                _ => lit(0x5A5A80, 0xF6E8CC),
            };
            page.dot(2 + x, ground - 12 + y, colour, 1.0);
        }
    }
    // A small tree and a bush close the view at both sides.
    for (x, up, r) in [(wide - 5, 9, 4.6), (wide - 9, 7, 3.4), (wide - 2, 6, 3.6), (25, 2, 2.9), (28, 1, 2.3)] {
        if r > 4.0 {
            (0..7).for_each(|up| page.dot(x, ground + 1 - up, lit(0x3A2C3C, 0x7E5238), 1.0));
        }
        for dy in -5..=5 {
            for dx in -5..=5 {
                if f64::from(dx).hypot(f64::from(dy)) < r {
                    let tone = dx + dy * 2 + (rand((x + dx) * 31 + dy, 581) * 4.0) as i32;
                    let leaf = if tone < -3 { if snows { lit(0x8E9CC8, 0xFFFFFF) } else { lit(0x2A5C54, 0xF0A85C) } } else { lit(0x20484C, 0xD87C40) };
                    page.dot(x + dx, ground + 1 - up + dy, leaf, 1.0);
                }
            }
        }
    }
    // Sheep that graze, one step at a time.
    for i in 0..3 {
        let step = (t * 0.23 + f64::from(i) * 1.7).sin();
        let x = wide - 28 + i * 9 + (step * 2.0).round() as i32;
        sprite(page, &SHEEP, (x, ground - 4 - i % 2), step > 0.0, |c, _| lit(mix(c, 0x3A4474, 0.55), c));
    }
    // Birds in a loose row.
    for i in 0..3 {
        let k = f64::from(i);
        let x = (t * 3.0 + k * 6.0) % f64::from(wide + 50) - 15.0;
        let y = 3 + i % 2 * 2 + (t * 0.6 + k).sin().round() as i32;
        let flap = i32::from((t * 7.0 + k * 1.5).sin() > 0.0);
        for (dx, dy) in [(0, 0), (-1, -flap), (1, -flap)] {
            page.dot(x as i32 + dx, y + dy, 0x2A3A58, 0.8 * (1.0 - dark));
        }
    }
}

/// The ball bounces off, the dog runs after it with its friend, they sit there for a while, and then it goes back.
fn fetch(page: &mut Page, (left, right): (i32, i32), t: f64) {
    const TURN: f64 = 7.0;
    let (turn, part) = ((t / TURN) as i64, t % TURN);
    let back = turn % 2 == 1;
    let way = |s: f64| {
        let s = s.clamp(0.0, 1.0);
        let eased = s * s * (3.0 - 2.0 * s);
        let along = if back { 1.0 - eased } else { eased };
        f64::from(left) + f64::from(right - left) * along
    };
    let foot = page.h - 1;
    // The ball sets off first and lands just past where the dog will sit.
    let flies = (part / 1.7).clamp(0.0, 1.0);
    let bounce = (flies * 3.0 * std::f64::consts::PI).sin().abs() * (1.0 - flies) * 11.0;
    let (ball_x, ball_y) = (way(flies) as i32 + if back { -3 } else { 15 }, foot - 2 - bounce as i32);
    for (x, y, colour) in [(0, 0, 0xFF6A5A), (1, 0, 0xE04038), (0, 1, 0xE04038), (1, 1, 0xB82C30)] {
        page.dot(ball_x + x, ball_y + y, colour, 1.0);
    }
    const SETS_OFF: f64 = 0.7;
    const RUNS_FOR: f64 = 2.4;
    let run = (part - SETS_OFF) / RUNS_FOR;
    let x = way(run) as i32;
    // The friend is smaller and a little behind, but tries harder.
    let late = (part - SETS_OFF - 0.45) / RUNS_FOR;
    let friend = way(late) as i32 + if back { 13 } else { -9 };
    if (0.0..1.0).contains(&late) {
        let frame = (part * 13.0) as usize % 2;
        sprite(page, &PUPPY_RUNS[frame], (friend, foot - 7 - frame as i32), back, |c, _| c);
    } else {
        // It hops with joy when the ball lies still.
        let hop = if part > 4.2 { ((part * 7.0).sin().max(0.0) * 2.0).round() as i32 } else { 0 };
        sprite(page, &PUPPY_SITS, (friend, foot - 8 - hop), back, |c, _| c);
    }
    if (0.0..1.0).contains(&run) {
        let frame = (part * 11.0) as usize % 4;
        let hop = i32::from(frame % 2 == 0);
        return sprite(page, &RUNS[frame], (x - 2, foot - 10 - hop), back, |c, _| c);
    }
    // Before it sets off it looks the way the ball goes, and after, still that way.
    let at = (x, foot - SITS.len() as i32);
    sprite(page, &SITS, at, back, |c, _| c);
    let wag = ((t * 14.0).sin() * 1.5).round() as i32;
    let tail = if back { at.0 + 10 } else { at.0 + 1 };
    let out = if back { 1 } else { -1 };
    page.dot(tail, at.1 + 10, coat(b'g'), 1.0);
    page.dot(tail + out, at.1 + 9, coat(b'g'), 1.0);
    page.dot(tail + out + wag, at.1 + 8, coat(b'w'), 1.0);
}

/// Draws it with its first row at the top, as it is or looking the other way. `lit` gets a colour and how far across it is.
fn sprite(page: &mut Page, rows: &[&str], (left, top): (i32, i32), turned: bool, lit: impl Fn(u32, i32) -> u32) {
    for (y, row) in rows.iter().enumerate() {
        for (x, letter) in row.bytes().enumerate().filter(|l| l.1 != b'.') {
            let x = if turned { row.len() - 1 - x } else { x } as i32;
            page.dot(left + x, top + y as i32, lit(coat(letter), x), 1.0);
        }
    }
}

/// Little letters that float up from someone asleep.
fn sleeps(page: &mut Page, (x, y): (i32, i32), t: f64) {
    for i in 0..2 {
        let way = (t / 4.0 + f64::from(i) * 0.5) % 1.0;
        let shows = (way * 5.0).min(1.0) * (1.0 - way);
        let (x, y) = (x + (way * 5.0 + (way * 6.0).sin()) as i32, y - (way * 7.0) as i32);
        for (dx, dy) in [(0, -3), (1, -3), (2, -3), (3, -3), (2, -2), (1, -1), (0, 0), (1, 0), (2, 0), (3, 0)] {
            page.dot(x + dx, y + dy, 0xF4F0FF, shows);
        }
    }
}

/// `noise` in two directions.
fn rising(x: f64, y: f64, salt: i32) -> f64 {
    let row = (y.floor() as i64 % 199) as i32;
    let part = y - y.floor();
    let smooth = part * part * (3.0 - 2.0 * part);
    let at = |row: i32| noise(x + 40.0, salt + row % 199);
    at(row) + (at(row + 1) - at(row)) * smooth
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Weather =
        Weather { temperature: 20.0, code: 0, wind: 10.0, cloud: 0.0, is_day: true, sunrise: 21_600, sunset: 64_800 };

    #[test]
    fn both_move_in_every_weather_and_size() {
        for pet in [Pet::Cat, Pet::Dog] {
            for code in [0, 3, 45, 55, 65, 75, 95, 4000] {
                let weather = Weather { code, wind: 90.0, ..DAY };
                for hour in [2.0, 6.0, 12.0] {
                    let paint = |now| {
                        let mut pixels = vec![0; 122 * 22];
                        paint_pet(&mut pixels, 122, pet, &weather, now, (28.0, 24.0));
                        pixels
                    };
                    let now = 1.7e9 + hour * 3600.0;
                    assert_ne!(paint(now), paint(now + 0.4), "{pet:?} {code} {hour}");
                }
                for (w, h) in [(1, 1), (3, 2), (38, 38), (300, 60)] {
                    paint_pet(&mut vec![0; w * h], w, pet, &weather, 1.7e9, (400.0, 50.0));
                }
            }
            paint_pet(&mut [], 0, pet, &DAY, 0.0, (0.0, 0.0));
        }
    }

    #[test]
    fn every_row_of_a_sprite_is_as_long_as_the_others() {
        for rows in RUNS.iter().map(|r| &r[..]).chain([&CAT[..], &SITS[..], &LIES[..], &KITTEN[0][..], &KITTEN[1][..], &PUPPY_RUNS[0][..], &PUPPY_RUNS[1][..], &PUPPY_SITS[..], &PUPPY_LIES[..], &SHEEP[..]]) {
            assert!(rows.iter().all(|r| r.len() == rows[0].len()), "{rows:?}");
        }
    }

    /// Saves frames to look at, as `target/pictures/Pets.ppm`.
    #[test]
    #[ignore]
    fn pets_sheet() {
        let (w, h, across) = (122, 22, 3);
        let mut looks = vec![];
        for (pet, moments) in [(Pet::Cat, [0.0, 0.4, 7.1]), (Pet::Dog, [0.3, 1.8, 5.0])] {
            for (code, hour) in [(0, 13.0), (0, 18.0), (0, 23.0), (65, 13.0), (75, 13.0), (75, 23.0)] {
                looks.extend(moments.map(|m| (pet, code, hour * 3600.0 + 8.0 - (hour * 3600.0) % 14.0 % 14.0 + 6.0 + m)));
            }
        }
        let (wide, high) = (across * (w + 2), looks.len() / across * (h + 2));
        let mut sheet = vec![0u32; wide * high];
        for (i, &(pet, code, now)) in looks.iter().enumerate() {
            let mut pixels = vec![0; w * h];
            paint_pet(&mut pixels, w, pet, &Weather { code, ..DAY }, now, (28.0, 24.0));
            let at = i / across * (h + 2) * wide + i % across * (w + 2);
            pixels.chunks(w).enumerate().for_each(|(y, row)| sheet[at + y * wide..][..w].copy_from_slice(row));
        }
        let mut file = format!("P6 {wide} {high} 255\n").into_bytes();
        file.extend(sheet.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/pictures/Pets.ppm"), file).unwrap();
    }
}
