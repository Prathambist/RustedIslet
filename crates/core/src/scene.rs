//! The weather outside as a tiny moving pixel-art coast, from Islet's `WeatherScene.cs`. The sky
//! follows the real sunrise and sunset, the wind pushes the clouds, rain and waves, and the
//! lighthouse is lit when it's dark. The same weather and moment always give the same picture.

use crate::weather::Weather;
use std::f64::consts::PI;

const BAYER: [f64; 16] = [0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0];

/// How hard it rains and snows, from 0 to 1.
pub fn falling(code: u32) -> (f64, f64) {
    match code {
        51 | 56 => (0.15, 0.0),
        53 => (0.25, 0.0),
        55 | 57 => (0.35, 0.0),
        61 | 66 | 80 => (0.4, 0.0),
        63 | 81 => (0.65, 0.0),
        65 | 67 | 82 => (1.0, 0.0),
        71 | 77 => (0.0, 0.3),
        73 | 85 => (0.0, 0.6),
        75 | 86 => (0.0, 1.0),
        95 => (0.8, 0.0),
        96.. => (1.0, 0.0),
        _ => (0.0, 0.0),
    }
}

/// How light the sky is (0 night, 1 day), how much of sunrise's or sunset's colour it has, and how
/// far across it the sun is, or at night the moon.
pub(crate) fn sky(weather: &Weather, now: f64) -> (f64, f64, f64) {
    let (rise, set) = (weather.sunrise as f64, weather.sunset as f64);
    if set <= rise {
        return (f64::from(weather.is_day), 0.0, 0.5); // a polar day or night
    }
    let day = (set - rise) / 60.0;
    let night = (1440.0 - day).max(1.0);
    let (risen, left) = ((now - rise) / 60.0, (set - now) / 60.0);
    let above = risen.min(left);
    let across = match () {
        _ if above >= 0.0 => risen / day,
        _ if risen < 0.0 => 1.0 + risen / night,
        _ => -left / night,
    };
    (((above + 30.0) / 60.0).clamp(0.0, 1.0), (1.0 - above.abs() / 50.0).clamp(0.0, 1.0), across.clamp(0.0, 1.0))
}

pub(crate) struct Page<'a> {
    pub pixels: &'a mut [u32],
    pub w: i32,
    pub h: i32,
}

impl Page<'_> {
    pub fn dot(&mut self, x: i32, y: i32, colour: u32, alpha: f64) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h && alpha > 0.0 {
            let pixel = &mut self.pixels[(y * self.w + x) as usize];
            *pixel = if alpha >= 1.0 { colour } else { mix(*pixel, colour, alpha) };
        }
    }
}

/// Paints `pixels`, `w` in a row, as red, green and blue. `now` is in seconds since 1970, which also
/// moves the waves. The texts at both ends are `clear` wide, and it's kept calm behind them.
pub fn paint_scene(pixels: &mut [u32], w: usize, weather: &Weather, now: f64, clear: (f64, f64)) {
    if w == 0 || pixels.len() < w {
        return;
    }
    let (wide, high) = (w as i32, (pixels.len() / w) as i32);
    let mut page = Page { pixels, w: wide, h: high };
    let (width, height) = (f64::from(wide), f64::from(high));
    // The motions only need to go on, and large numbers would make them jump.
    let t = now.rem_euclid(86_400.0);
    let (light, glow, across) = sky(weather, now);
    let (rain, snow) = falling(weather.code);
    let (storm, fog, falls) = (weather.code >= 95, matches!(weather.code, 45 | 48), rain > 0.0 || snow > 0.0);
    let wind = (weather.wind / 40.0).clamp(0.0, 1.0);
    let least = match weather.code {
        _ if falls => 0.95,
        2 => 0.45,
        3 => 0.9,
        _ => 0.0,
    };
    let cover = (weather.cloud / 100.0).max(least).clamp(0.0, 1.0);
    let grey = match () {
        _ if storm => 1.0,
        _ if falls => 0.85,
        _ if fog => 0.8,
        _ if weather.code == 3 => 0.6,
        _ => 0.0,
    };
    // By day, dusk and night, then dulled by the cloud.
    let lit_by = |night, day, dusk, most: f64| mix(mix(night, day, light), dusk, glow * most * (1.0 - grey));
    let lit = |night, day, dusk| lit_by(night, day, dusk, 0.6);
    let dim = if storm { 0.6 } else { 1.0 };
    let dull = |night, day| mix(night, mix(0, day, dim), light);

    let top = mix(lit_by(0x0B1536, 0x2C7CC0, 0x3A3474, 0.85), dull(0x0C1019, 0x5D6B7E), grey);
    let low = mix(lit_by(0x33558F, 0xBFE4EE, 0xFFA868, 0.95), dull(0x232A3A, 0xA3B0BE), grey);
    let horizon = (height * 0.6).round() as i32;
    let far = f64::from(horizon.max(1));

    // A fine dither between close shades, like paint.
    for y in 0..high {
        for x in 0..wide {
            let f = (f64::from(y) / far).min(1.0);
            let shade = ((f * f * 0.45 + f * 0.55) * 14.0 + bayer(x, y)).floor() / 14.0;
            page.dot(x, y, mix(top, low, shade.min(1.0)), 1.0);
        }
    }

    // Stars.
    for i in 0..wide * high / 55 {
        let twinkle = 0.6 + 0.4 * (t * (0.6 + rand(i, 3) * 1.6) + f64::from(i)).sin();
        let shows = twinkle * (0.3 + 0.7 * rand(i, 4)) * (1.0 - light * 2.0).clamp(0.0, 1.0) * (1.0 - cover);
        page.dot((rand(i, 1) * width) as i32, (rand(i, 2) * height * 0.55) as i32, 0xE6ECFF, shows);
    }

    // The sun or moon crosses between the texts and sinks into the sea. The lighthouse stands near the
    // right, clear of any text there.
    let tower = (width - if clear.1 > 0.0 { clear.1 + 15.0 } else { 17.0 }) as i32;
    let cliff = tower - 15;
    let from = clear.0 + 9.0;
    let to = (from + 6.0).max(f64::from(cliff - 2));
    let cx = from + (to - from) * (0.2 + 0.6 * across);
    let cy = far + 4.0 - (PI * across).sin().max(0.0).powf(0.7) * (far - 6.0);
    let rises = weather.sunset > weather.sunrise;
    let sun = if rises { (weather.sunrise as f64..=weather.sunset as f64).contains(&now) } else { weather.is_day };
    let shining = (1.0 - grey * 1.8_f64).clamp(0.0, 1.0);
    let orb = if sun { mix(0xFFF3CC, 0xFFB46A, glow * 0.8) } else { 0xF8E8C4 };
    if shining > 0.0 {
        for y in 0..horizon {
            for x in cx as i32 - 18..=cx as i32 + 18 {
                let (dx, dy) = (f64::from(x) - cx, f64::from(y) - cy);
                let d = apart(dx, dy);
                let halo = (1.0 - d / 18.0).max(0.0);
                let (colour, most) = if sun { (orb, 0.6) } else { (0x9DB4E8, 0.4) };
                page.dot(x, y, colour, (halo * halo * 6.0 + bayer(x, y)).floor() / 6.0 * most * shining);
                // The moon has its seas. Both blend at the edge over one pixel.
                let near = |mx: f64, my: f64, size: f64| (dx - mx).powi(2) + (dy - my).powi(2) < size;
                let sea = !sun && (near(-2.0, -1.5, 2.6) || near(1.5, 2.0, 2.0) || near(2.0, -2.5, 0.9));
                page.dot(x, y, if sea { 0xDCC9A6 } else { orb }, (6.0 - d).clamp(0.0, 1.0) * shining);
            }
        }
    }

    // One strike of lightning every few seconds.
    let strike = t % 6.0;
    if storm && strike < 0.5 {
        page.pixels.iter_mut().for_each(|p| *p = mix(*p, 0xC9CEF5, 0.3 * (1.0 - strike / 0.5)));
        let bolt = (t / 6.0) as i32;
        let mut x = from + (to - from) * rand(bolt, 7);
        for y in 6..horizon {
            x += (rand(bolt * 97 + y / 3, 8) - 0.5) * 2.6;
            page.dot(x as i32, y, 0xFFFBE6, 1.0 - strike);
            page.dot(x as i32 - 1, y, 0xBDB8FF, 0.45 - strike * 0.6);
            page.dot(x as i32 + 1, y, 0xBDB8FF, 0.45 - strike * 0.6);
        }
    }

    // Clouds: puffs lit from above, the far ones smaller, slower and fainter.
    let bright = mix(lit(0x4C5A8C, 0xFFFFFF, 0xFFD3B0), dull(0x2E3548, 0xC3CCD6), grey);
    let shade = mix(lit(0x232C55, 0xA9C4E2, 0xB0688A), dull(0x171C29, 0x76828F), grey);
    let clouds = if fog { 0 } else { (cover * width / if cover > 0.8 { 7.0 } else { 11.0 }).round() as i32 };
    for i in 0..clouds {
        let near = f64::from(i + 1) / f64::from(clouds);
        let (scale, span) = (0.6 + 0.5 * near, width + 44.0);
        let x0 = ((rand(i, 13) + f64::from(i) * 0.618) * span + t * (0.8 + 9.0 * wind) * scale) % span - 22.0;
        let y0 = 3.0 + rand(i, 14) * height * 0.2;
        let radii: [f64; 5] =
            std::array::from_fn(|k| if k == 2 { 5.0 } else { 2.6 + 1.8 * rand(i * 5 + k as i32, 15) } * scale);
        for y in (y0 - 4.0 * scale) as i32..=(y0 + 5.5 * scale) as i32 {
            for x in x0 as i32 - 18..=(x0 + 18.0) as i32 {
                let (mut inside, mut up) = (0.0, 0.0);
                for (k, r) in radii.into_iter().enumerate() {
                    let dx = f64::from(x) - x0 - (k as f64 - 2.0) * 4.6 * scale;
                    let dy = f64::from(y) - y0 - (4.5 * scale - r * 0.75);
                    let depth = r - apart(dx, dy);
                    if depth > inside {
                        (inside, up) = (depth, (dy + dx * 0.25) / r);
                    }
                }
                // A flat base, and four clear tones.
                if inside > 0.0 {
                    let tone = ((up * 0.6 + 0.4).clamp(0.0, 1.0) * 3.0).round() / 3.0;
                    page.dot(x, y, mix(bright, shade, tone), (inside * 1.6).min(1.0) * (0.55 + 0.45 * near));
                }
            }
        }
    }

    // Gulls, on a fair day.
    if light > 0.6 && !falls && !fog {
        for i in 0..3 {
            let k = f64::from(i);
            let x = ((t * 1.6 + rand(i, 91) * 14.0 + k * 9.0) % (width + 40.0)) as i32 - 20;
            let y = (height * 0.2 + k * 2.0 + (t * 0.7 + k).sin() * 1.5) as i32;
            let flap = if (t * 5.0 + k * 2.0).sin() > 0.0 { -1 } else { 0 };
            page.dot(x, y, 0x24405C, 0.8);
            page.dot(x - 1, y + flap, 0x24405C, 0.7);
            page.dot(x + 1, y + flap, 0x24405C, 0.7);
        }
    }

    // Land far off, almost the colour of the air.
    let land = mix(lit(0x1C2F5E, 0x5E94B4, 0x8A5C7C), low, 0.35 + 0.35 * grey);
    for x in 0..wide {
        let peak = (noise(f64::from(x) / 13.0, 52) * 4.0 + noise(f64::from(x) / 4.0, 53)) as i32;
        (horizon - 1 - peak..horizon).for_each(|y| page.dot(x, y, land, 1.0));
    }

    // The sea.
    let sea_far = mix(lit(0x27467E, 0x5FB0C6, 0xC27A78), dull(0x1E2638, 0x74889A), grey);
    let sea_near = mix(lit(0x0D1C42, 0x1A6A90, 0x3E3868), dull(0x0E1420, 0x3C5062), grey);
    let crest = lit(0x5B7DB8, 0xD6F3F4, 0xFFC79E);
    for y in horizon..high {
        let near = f64::from(y - horizon + 1) / f64::from(high - horizon);
        let drift = t * (0.25 + 0.9 * wind) * if y % 2 == 0 { 1.0 } else { -0.6 } + 1000.0;
        for x in 0..wide {
            let mut colour = mix(sea_far, sea_near, (near * 6.0 + bayer(x, y)).floor() / 6.0);
            // Long flat wavelets, longer towards us, neighbouring rows sliding past each other.
            let wave = noise(f64::from(x) / (1.6 + 4.0 * near) + drift, 200 + y);
            if wave > 0.8 - 0.22 * wind {
                colour = mix(colour, crest, 0.22 + 0.3 * wind);
            } else if wave < 0.22 {
                colour = mix(colour, sea_near, 0.4);
            }
            page.dot(x, y, colour, 1.0);
            // The light's path on the water: flickering dashes, widening towards us.
            let off = (f64::from(x) - cx).abs() / (2.5 + 7.0 * near);
            if shining > 0.0 && off < 1.0 {
                let flicker = f64::from((t * 4.0 + rand(y, 92) * 9.0) as i32 % 5000) * 7.3;
                let glint = noise(f64::from(x) / (0.9 + 1.6 * near) + flicker, 300 + y) + 0.5 * (1.0 - off * off)
                    - if y % 2 == 0 { 0.0 } else { 0.16 };
                if glint > 0.68 {
                    page.dot(x, y, orb, shining * if glint > 0.95 { 0.95 } else { 0.55 });
                }
            }
        }
    }

    let size = height / 45.0;
    let units = |n: f64| (n * size) as i32;
    let tint = |colour, stone, much: f64| mix(colour, stone, grey * much);
    let coast = Coast {
        t,
        wind,
        snows: snow > 0.0,
        low,
        crest,
        cx,
        rock: [
            tint(lit(0x4C5F8E, 0xA99C96, 0xD08E78), 0x59626E, 0.6 * light),
            tint(lit(0x26345E, 0x6E6A74, 0x7C5468), 0x3E4854, 0.6 * light),
            tint(lit(0x121C3C, 0x3B4254, 0x40304E), 0x262E38, 0.6 * light),
        ],
        moss: if snow > 0.0 {
            lit(0x9AA8D6, 0xFFFFFF, 0xFFDCC8)
        } else {
            tint(lit(0x1D3B46, 0x6FA84C, 0x7A6E44), 0x33463F, 0.35)
        },
        leaf: tint(lit(0x0E2230, 0x2B6A4A, 0x36403E), 0x20302F, 0.35),
    };

    // Sea stacks: small ones far out, then the big ones, in the open water between the text and the cliff.
    let reach = f64::from(cliff) - clear.0;
    coast.stack(&mut page, clear.0 * 0.35, 1.6 * size, units(6.0), horizon + 1, 0.5, 101);
    coast.stack(&mut page, clear.0 * 0.62, 2.4 * size, units(8.0), horizon + 2, 0.4, 111);
    if reach > 70.0 {
        coast.stack(&mut page, clear.0 + reach * 0.30, 2.0 * size, units(8.0), horizon + 1, 0.42, 121);
        coast.stack(&mut page, clear.0 + reach * 0.80, 4.0 * size, units(13.0), horizon + 3, 0.15, 131);
        coast.stack(&mut page, clear.0 + reach * 0.92, 2.0 * size, units(7.0), horizon + 2, 0.35, 141);
    }
    coast.stack(&mut page, clear.0 + (reach * 0.2).min(9.0), 4.6 * size, units(17.0), horizon + 4, 0.0, 151);

    // The cliff, running off the right.
    let ridge = |x: i32| {
        let climb = (f64::from(x - cliff) / 11.0).clamp(0.0, 1.0);
        let rough = (noise(f64::from(x) / 3.0, 161) - 0.5) * if climb < 1.0 { 2.0 } else { 0.0 };
        let falls = 1.6 * (f64::from(x - tower - 14) / 14.0).max(0.0);
        (far + 5.0 * size - climb * (2.0 - climb) * 13.0 * size + rough + falls).round() as i32
    };
    for x in cliff.max(0)..wide {
        let foot = (far + 6.0 * size + noise(f64::from(x) / 5.0, 162) * 2.0) as i32;
        let head = ridge(x);
        for y in head..foot {
            let colour = if y <= head + i32::from(x > tower - 5) {
                coast.moss
            } else if y == head + 2 && rand(x, 163) < 0.5 {
                coast.leaf
            } else {
                coast.stone(x, y, (1.0 - f64::from(x - cliff) / 9.0).clamp(-0.6, 1.0), 164)
            };
            page.dot(x, y, colour, 1.0);
        }
        (0..4).for_each(|down| page.dot(x, foot + down, coast.rock[2], 0.4 - f64::from(down) * 0.1));
        coast.foam(&mut page, x, foot, 165);
    }

    // The lighthouse and its keeper's cottage.
    let lamp = (1.0 - light * 1.6).max(grey - 0.6).clamp(0.0, 1.0);
    let white = tint(lit(0x8E9CC4, 0xFFF8EC, 0xFFD0AC), 0x9AA2AC, 0.4 * light);
    let red = tint(lit(0x7A3148, 0xD8492F, 0xB8433C), 0x7A4440, 0.4 * light);
    let (stand, tall) = (ridge(tower), units(12.0).max(5));
    let lantern = stand - tall - 1;
    for up in 0..tall {
        for dx in -1..=if up < tall / 2 { 2 } else { 1 } {
            let stripe = if up / 3 % 2 == 0 { white } else { red };
            page.dot(tower + dx, stand - up, mix(stripe, 0x0A1230, if dx > 0 { 0.3 } else { 0.0 }), 1.0);
        }
    }
    (-2..=2).for_each(|dx| page.dot(tower + dx, lantern + 1, coast.rock[2], 1.0));
    for dx in -1..=1 {
        page.dot(tower + dx, lantern, mix(0x7FB4CC, 0xFFE9A0, lamp), 1.0);
        page.dot(tower + dx, lantern - 1, mix(0x7FB4CC, 0xFFE9A0, lamp), 1.0);
        page.dot(tower + dx, lantern - 2, red, 1.0);
    }
    page.dot(tower, lantern - 3, red, 1.0);
    let home = tower + 5;
    let floor = ridge(home).min(ridge(home + 6));
    for y in floor - 5..floor + 3 {
        for x in 0..7 {
            let wall = y >= floor - 2;
            let slope = floor - 2 - y;
            let part = if wall { x > 0 && x < 6 && y < ridge(home + x) } else { x >= slope - 1 && x <= 7 - slope };
            if part {
                let colour = match () {
                    _ if wall => mix(white, 0x0A1230, if x > 3 { 0.25 } else { 0.0 }),
                    _ if snow > 0.0 && y == floor - 5 => coast.moss,
                    _ => red,
                };
                page.dot(home + x, y, colour, 1.0);
            }
        }
    }
    [2, 4].into_iter().for_each(|x| page.dot(home + x, floor - 1, mix(0x3E5E78, 0xFFD873, lamp), 1.0));

    // Its beam sweeps round: long to one side, short as it points at us, then to the other.
    if lamp > 0.0 {
        let turn = (t * 0.7).cos();
        let length = turn.abs() * width * 0.4;
        for d in 2..length as i32 {
            let half = (f64::from(d) * 0.11) as i32;
            for y in -half..=half {
                let shows = lamp * 0.42 * (1.0 - f64::from(d) / length);
                page.dot(tower + if turn < 0.0 { -d } else { d }, lantern + y, 0xFFEFB8, shows);
            }
        }
        for y in -6..=6 {
            for x in -6..=6 {
                let near = (1.0 - apart(f64::from(x), f64::from(y)) / 6.0).max(0.0);
                page.dot(tower + x, lantern + y, 0xFFE7A0, lamp * (0.75 - 0.4 * turn.abs()) * near * near);
            }
        }
    }

    // The near shore: a line of surf, sand, then dark grass and pines framing the view.
    let bank = if snow > 0.0 {
        lit(0x5C6CA0, 0xE9F2FA, 0xE8BFB4)
    } else {
        tint(lit(0x0A1730, 0x23573F, 0x2E3044), 0x1C2B2C, 0.35)
    };
    let sand = lit(0x2E3E68, 0xCDB88E, 0xA8786C);
    let shore = |x: f64| {
        let bend = 2.0 * size * (x * 0.045 + 1.9).sin() - 2.0 * size * (1.0 - x / 16.0).max(0.0);
        (height - 3.5 * size + bend).round() as i32
    };
    for x in 0..wide {
        let edge = shore(f64::from(x));
        let surf = edge - 1 - (0.8 + 0.8 * (t * 0.9 + f64::from(x) * 0.09).sin()).round() as i32;
        for y in surf..edge {
            let (colour, shows) = if y == surf { (crest, 0.7) } else { (sand, 0.8) };
            page.dot(x, y, colour, shows);
        }
        for y in edge - i32::from(rand(x, 171) < 0.35)..high {
            page.dot(x, y, if y <= edge { mix(bank, coast.moss, 0.35) } else { bank }, 1.0);
        }
    }
    let pine = tint(lit(0x081328, 0x17442F, 0x24283C), 0x162424, 0.35);
    for (x, tall) in [(2.0, 13.0), (6.5, 9.0), (10.0, 6.0), (width - 3.0, 11.0), (width - 7.5, 7.0)] {
        coast.pine(&mut page, x, shore(x), units(tall), pine);
    }

    // Fog, in slow banks.
    if fog {
        let colour = mix(0x3E475C, 0xD5DCE2, light);
        for y in 0..high {
            for x in 0..wide {
                let (at, part) = (f64::from(x) / 20.0 + t * 0.12 + f64::from(y) * 0.03, f64::from(y % 9) / 9.0);
                let mist = noise(at, 61 + y / 9) * (1.0 - part) + noise(at, 62 + y / 9) * part;
                page.dot(x, y, colour, (0.2 + 0.7 * mist) * (f64::from(y) / (height * 0.35)).min(1.0));
            }
        }
    }

    // Rain, slanted by the wind: faint far off, brighter and quicker near.
    for i in 0..(rain * width * 0.9) as i32 {
        let near = rand(i, 34);
        let (lean, length) = (0.08 + wind * 0.7, 3.0 + 3.0 * near * (0.5 + rain / 2.0));
        let fall = rand(i, 31) + t * (45.0 + 40.0 * near) / (height + 8.0);
        let y = fall % 1.0 * (height + 8.0) - 2.0;
        let start = rand(i.wrapping_mul(131).wrapping_add((fall % 100_000.0) as i32), 33);
        let x = start * (width + height * lean) - height * lean + y * lean;
        let land = horizon + 2 + (near * f64::from(high - horizon - 2)) as i32;
        if y > f64::from(land) {
            // A quick splash where it lands.
            page.dot(x as i32 - 1, land - 1, 0xDCEBFF, 0.35 * near);
            page.dot(x as i32 + 1, land - 1, 0xDCEBFF, 0.35 * near);
            continue;
        }
        for k in 0..length.ceil() as i32 {
            let back = f64::from(k);
            page.dot((x - back * lean).floor() as i32, y as i32 - k, 0xCFE4FF, (0.2 + 0.45 * near) * (1.0 - back / length));
        }
    }

    // Snow, drifting: small and slow far off.
    for i in 0..(snow * width * 1.1).ceil() as i32 {
        let near = rand(i, 44);
        let fall = rand(i, 41) + t * (5.0 + 7.0 * near) / height;
        let y = fall % 1.0 * height;
        let start = rand(i.wrapping_mul(131).wrapping_add((fall % 100_000.0) as i32), 43);
        let x = start * (width + height * wind) - height * wind + y * wind + (t * 0.9 + f64::from(i)).sin() * 2.0;
        page.dot(x.floor() as i32, y as i32, 0xFFFFFF, 0.35 + 0.65 * near);
        if near > 0.8 {
            page.dot(x.floor() as i32 + 1, y as i32, 0xFFFFFF, 0.5);
        }
    }

    // A soft shade behind the texts, so they read over any sky.
    for x in 0..wide {
        let shade = |clear: f64, from: i32| if clear > 0.0 { ((clear + 30.0 - f64::from(from)) / 42.0).clamp(0.0, 1.0) } else { 0.0 };
        let under = shade(clear.0, x).max(shade(clear.1, wide - 1 - x));
        (0..high).for_each(|y| page.dot(x, y, 0x0A1428, 0.45 * under * under * (3.0 - 2.0 * under)));
    }
}

/// What the rocks and trees share.
struct Coast {
    t: f64,
    wind: f64,
    snows: bool,
    low: u32,
    crest: u32,
    /// Where the sun or moon is, across.
    cx: f64,
    /// Lit, in between and dark.
    rock: [u32; 3],
    moss: u32,
    leaf: u32,
}

impl Coast {
    /// Slate in clear facets. `side` is above 0 towards the light.
    fn stone(&self, x: i32, y: i32, side: f64, salt: i32) -> u32 {
        let (fx, fy) = (f64::from(x), f64::from(y));
        let tone = side * 0.55
            + (noise(fx / 2.4 + 0.12 * fy, salt) - 0.5) * 1.1
            + (noise(fy / 1.7 + noise(fx / 5.0, salt + 5) * 3.0, salt + 6) - 0.5) * 0.9
            + (rand(x * 7 + y / 2, salt) - 0.5) * 0.5;
        self.rock[if tone > 0.32 { 0 } else if tone > -0.25 { 1 } else { 2 }]
    }

    fn foam(&self, page: &mut Page, x: i32, y: i32, salt: i32) {
        if (f64::from(x) * 1.1 + self.t * 1.6 + f64::from(salt)).sin() > -0.2 {
            page.dot(x, y, self.crest, 0.75);
        }
    }

    fn pine(&self, page: &mut Page, x: f64, foot: i32, tall: i32, colour: u32) {
        let sway = (self.t * (1.1 + 2.0 * self.wind) + x).sin() * self.wind * 1.6;
        for y in 0..tall {
            let up = f64::from(y) / f64::from(tall);
            let layer = up * 3.5 % 1.0;
            let half = ((1.0 - up) * f64::from(tall) * 0.24 + (1.0 - layer) * 0.9 - 0.2) as i32;
            let middle = (x + sway * up * up).round() as i32;
            for dx in -half..=half {
                let colour = match () {
                    _ if self.snows && dx <= 0 && layer < 0.35 => self.moss,
                    _ if dx > 0 => mix(colour, 0x050B18, 0.35),
                    _ => colour,
                };
                page.dot(middle + dx, foot - y, colour, 1.0);
            }
        }
    }

    /// A rock in the sea, with its reflection. `haze` fades it into the air.
    #[allow(clippy::too_many_arguments)]
    fn stack(&self, page: &mut Page, x: f64, half: f64, tall: i32, foot: i32, haze: f64, salt: i32) {
        let light = if self.cx < x { -1.0 } else { 1.0 };
        let high = f64::from(tall);
        let slope = |at: f64| (noise(at / 1.9 + 20.0, salt) * high * 0.3) as i32;
        for dx in -(half as i32) - 1..=(half + 1.0) as i32 {
            let (at, across) = (x as i32 + dx, f64::from(dx));
            let worn = noise(across / 1.9 + 20.0, salt) * high * 0.3 + (across.abs() / (half + 1.0)).powi(3) * high * 0.35;
            let peak = tall - worn as i32;
            for up in 0..peak {
                // Sheer sides that lean in a little and spread at the foot.
                let width = half * (1.0 - 0.25 * f64::from(up) / high) + if up < 2 { 1.0 } else { 0.0 }
                    + noise(f64::from(up) / 2.0, salt + 1)
                    - 0.5;
                if across.abs() > width {
                    continue;
                }
                let grown = up >= peak - if haze > 0.3 { 1 } else { 2 };
                let stone = self.stone(at, foot - up, across / (half + 0.5) * light, salt + 2);
                page.dot(at, foot - up, mix(if grown { self.moss } else { stone }, self.low, haze), 1.0);
            }
            let deep = tall / 3;
            for down in (1..=deep).filter(|down| (down + (self.t * 1.5) as i32) % 3 != 0) {
                let sway = (self.t * 1.4 + f64::from(down) * 1.3).sin().round() as i32;
                page.dot(at + sway, foot + down, self.rock[2], 0.45 * (1.0 - f64::from(down) / f64::from(deep + 1)));
            }
            self.foam(page, at, foot + 1, salt);
        }
        if haze < 0.3 {
            for i in 0..(half - 1.0).ceil() as i32 {
                let across = f64::from(i) * 1.8 - half / 2.0;
                let tree = 4 + (rand(i, salt + 3) * 3.0) as i32;
                self.pine(page, x + across, foot - tall + 3 + slope(across), tree, self.leaf);
            }
        }
    }
}

pub(crate) fn bayer(x: i32, y: i32) -> f64 {
    BAYER[(y % 4 * 4 + (x & 3)) as usize & 15] / 16.0
}

/// How far apart two places are. `hypot` is several times slower, to be right for numbers far larger than these.
pub(crate) fn apart(dx: f64, dy: f64) -> f64 {
    (dx * dx + dy * dy).sqrt()
}

pub(crate) fn noise(x: f64, salt: i32) -> f64 {
    let i = x.floor();
    let f = x - i;
    let (a, b) = (rand(i as i32, salt), rand((i as i32).wrapping_add(1), salt));
    a + (b - a) * f * f * (3.0 - 2.0 * f)
}

pub(crate) fn mix(a: u32, b: u32, t: f64) -> u32 {
    let part = |shift: u32| {
        let (from, to) = (f64::from(a >> shift & 255), f64::from(b >> shift & 255));
        ((from + (to - from) * t) as u32) << shift
    };
    part(16) | part(8) | part(0)
}

/// The same number for the same drop, star or tree in every frame.
pub(crate) fn rand(i: i32, salt: i32) -> f64 {
    let n = (i as u32).wrapping_mul(374_761_393).wrapping_add((salt as u32).wrapping_mul(668_265_263));
    let n = (n ^ n >> 13).wrapping_mul(1_274_126_177);
    f64::from(n ^ n >> 16) / 4_294_967_296.0
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Weather =
        Weather { temperature: 20.0, code: 0, wind: 10.0, cloud: 0.0, is_day: true, sunrise: 21_600, sunset: 64_800 };

    fn brightness(weather: &Weather, now: f64) -> f64 {
        let mut pixels = vec![0; 210 * 42];
        paint_scene(&mut pixels, 210, weather, now, (40.0, 40.0));
        pixels.iter().map(|p| f64::from(p & 255)).sum::<f64>() / pixels.len() as f64
    }

    #[test]
    fn noon_is_brighter_than_dusk_and_dusk_than_night() {
        let [noon, dusk, night] = [43_200.0, 64_800.0, 3_600.0].map(|now| brightness(&DAY, now));
        assert!(noon > dusk + 10.0 && dusk > night + 10.0, "{noon} {dusk} {night}");
    }

    #[test]
    fn every_weather_and_size_can_be_painted_and_moves() {
        for code in [0, 1, 2, 3, 45, 55, 65, 75, 82, 86, 95, 99, 4000] {
            let weather = Weather { code, cloud: 60.0, wind: 90.0, ..DAY };
            assert_ne!(brightness(&weather, 43_200.0), brightness(&weather, 43_201.0), "{code}");
            for (w, h) in [(1, 1), (3, 2), (38, 38), (300, 60)] {
                paint_scene(&mut vec![0; w * h], w, &weather, 1.7e9, (400.0, 50.0));
            }
        }
        let polar = Weather { sunrise: 0, sunset: 0, ..DAY };
        assert!(brightness(&polar, 1.7e9) > brightness(&Weather { is_day: false, ..polar }, 1.7e9));
        paint_scene(&mut [], 0, &DAY, 0.0, (0.0, 0.0));
    }
}
