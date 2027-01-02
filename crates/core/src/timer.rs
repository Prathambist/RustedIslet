//! A countdown, and the lights and sound of its end. From Islet's `CountdownTimer.cs`. It counts to
//! a time of day, so a late tick or the PC sleeping can't make it drift.

use crate::playback::SECOND;
use serde_json::{Value, json};

pub const LONGEST: i64 = 24 * 60 * 60 * SECOND;
/// How long it rings.
const RINGS: i64 = 30 * SECOND;
/// One that ended this recently while the island was closed still rings at the next start.
pub(crate) const MISSED: i64 = 60 * 60 * SECOND;

/// Times are in Windows' ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Timer {
    Idle,
    Running { ends: i64, total: i64 },
    Paused { left: i64, total: i64 },
    Ringing { since: i64 },
}

impl Timer {
    pub fn start(length: i64, now: i64) -> Self {
        let total = length.clamp(SECOND, LONGEST);
        Self::Running { ends: now + total, total }
    }

    pub fn left(self, now: i64) -> i64 {
        match self {
            Self::Running { ends, .. } => (ends - now).max(0),
            Self::Paused { left, .. } => left,
            _ => 0,
        }
    }

    /// How much is left, from 1 to 0.
    pub fn fraction(self, now: i64) -> f64 {
        match self {
            Self::Running { total, .. } | Self::Paused { total, .. } => {
                (self.left(now) as f64 / total as f64).clamp(0.0, 1.0)
            }
            _ => 0.0,
        }
    }

    pub fn pause_or_resume(self, now: i64) -> Self {
        match self {
            Self::Running { total, .. } => Self::Paused { left: self.left(now), total },
            Self::Paused { left, total } => Self::Running { ends: now + left, total },
            other => other,
        }
    }

    pub fn add(self, more: i64, now: i64) -> Self {
        let left = (self.left(now) + more).min(LONGEST);
        match self {
            Self::Running { total, .. } => Self::Running { ends: now + left, total: total.max(left) },
            Self::Paused { total, .. } => Self::Paused { left, total: total.max(left) },
            other => other,
        }
    }

    /// Goes on to ringing, or to rest, when it's time. A PC that wakes late still gets the whole alert.
    pub fn update(self, now: i64) -> Self {
        match self {
            Self::Running { ends, .. } if now >= ends => Self::Ringing { since: now },
            Self::Ringing { since } if now - since >= RINGS => Self::Idle,
            other => other,
        }
    }

    /// How long until it reads differently, in ticks.
    pub fn next(self, now: i64) -> Option<i64> {
        matches!(self, Self::Running { .. }).then(|| (self.left(now) - 1).max(0) % SECOND + 1)
    }

    /// What to keep in a file, if it's counting.
    pub fn save(self) -> Option<String> {
        match self {
            Self::Running { ends, total } => Some(json!({ "EndsAt": ends, "Total": total }).to_string()),
            Self::Paused { left, total } => Some(json!({ "Left": left, "Total": total }).to_string()),
            _ => None,
        }
    }

    /// Goes on with a saved one, unless it makes no sense or ended too long ago.
    pub fn restore(text: &str, now: i64) -> Self {
        let saved: Value = serde_json::from_str(text).unwrap_or_default();
        let number = |name: &str| saved[name].as_i64();
        let Some(total) = number("Total").filter(|t| (1..=LONGEST).contains(t)) else { return Self::Idle };
        match (number("EndsAt"), number("Left")) {
            (Some(ends), _) if (now - MISSED..=now + LONGEST).contains(&ends) => Self::Running { ends, total }.update(now),
            (None, Some(left)) if (1..=total).contains(&left) => Self::Paused { left, total },
            _ => Self::Idle,
        }
    }
}

/// The same, rounded up to whole seconds, so it reads 0:00 only at the very end.
pub fn whole_seconds(left: i64) -> i64 {
    (left.max(0) + SECOND - 1) / SECOND * SECOND
}

/// At most two letters, for inside the circle: 45 seconds, 12 minutes, 3H.
pub fn short(left: i64) -> String {
    match whole_seconds(left) / SECOND {
        seconds @ ..60 => seconds.to_string(),
        seconds @ ..=3600 => ((seconds + 59) / 60).to_string(),
        seconds => match (seconds + 3599) / 3600 {
            hours @ ..10 => format!("{hours}H"),
            hours => hours.to_string(),
        },
    }
}

/// A letter's rows of dots.
pub type Dots = [&'static str; 7];

pub fn dots(letter: char) -> Option<Dots> {
    Some(match letter {
        '0' => [".###.", "#...#", "#..##", "#.#.#", "##..#", "#...#", ".###."],
        '1' => ["..#..", ".##..", "..#..", "..#..", "..#..", "..#..", ".###."],
        '2' => [".###.", "#...#", "....#", "...#.", "..#..", ".#...", "#####"],
        '3' => [".###.", "#...#", "....#", "..##.", "....#", "#...#", ".###."],
        '4' => ["...#.", "..##.", ".#.#.", "#..#.", "#####", "...#.", "...#."],
        '5' => ["#####", "#....", "####.", "....#", "....#", "#...#", ".###."],
        '6' => ["..##.", ".#...", "#....", "####.", "#...#", "#...#", ".###."],
        '7' => ["#####", "....#", "...#.", "..#..", ".#...", ".#...", ".#..."],
        '8' => [".###.", "#...#", "#...#", ".###.", "#...#", "#...#", ".###."],
        '9' => [".###.", "#...#", "#...#", ".####", "....#", "...#.", ".##.."],
        'H' => ["#...#", "#...#", "#...#", "#####", "#...#", "#...#", "#...#"],
        ':' => [".", ".", "#", ".", "#", ".", "."],
        _ => return None,
    })
}

/// How the light at the end looks: hard, with a short tail, or with a glow as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alert {
    Flash,
    Fade,
    Bloom,
}

pub const STRIPS: usize = 3;
/// One round of flickers, in seconds. The sound is as long.
const ROUND: f64 = 1.6;

/// When each flicker starts, how long it lasts, and which strips light up: one by one, then together.
const FLICKERS: [(f64, f64, [bool; STRIPS]); 6] = [
    (0.00, 0.06, [true, false, false]),
    (0.11, 0.06, [false, true, false]),
    (0.22, 0.06, [false, false, true]),
    (0.36, 0.05, [true; 3]),
    (0.44, 0.05, [true; 3]),
    (0.52, 0.14, [true; 3]),
];

/// How bright a strip is, this many seconds into the alert.
pub fn brightness(alert: Alert, strip: usize, seconds: f64) -> f64 {
    const TAIL: f64 = 0.09;
    let t = seconds.max(0.0) % ROUND;
    let lit = FLICKERS.iter().filter(|f| f.2[strip] && t >= f.0).map(|(start, length, _)| {
        let after = t - start - length;
        if after <= 0.0 { 1.0 } else if alert == Alert::Flash { 0.0 } else { (1.0 - after / TAIL).max(0.0) }
    });
    lit.fold(0.0, f64::max)
}

/// Points along a strip on the island's edge: one on each top corner and one along the bottom.
pub fn strip(which: usize, width: f64, height: f64, radius: f64) -> [(f64, f64); 17] {
    let radius = radius.clamp(0.0, width.min(height) / 2.0);
    let (across, down) = (width - 2.0 * radius, height - 2.0 * radius);
    let arc = std::f64::consts::FRAC_PI_2 * radius;
    let around = 2.0 * (across + down) + 4.0 * arc;
    let corner = (across + arc) / 2.0;
    let (middle, longest, share) =
        [(around - corner, 64.0, 0.13), (corner, 40.0, 0.09), (around / 2.0, 52.0, 0.11)][which];
    let length = f64::min(longest, around * share);
    std::array::from_fn(|i| {
        let mut left = (middle + length * (i as f64 / 16.0 - 0.5)).rem_euclid(around.max(1.0));
        // Clockwise from the middle of the top: each side, then the corner after it.
        let (right, bottom) = (width - radius, height - radius);
        let sides = [
            (across / 2.0, (width / 2.0, 0.0), (1.0, 0.0), (right, radius)),
            (down, (width, radius), (0.0, 1.0), (right, bottom)),
            (across, (right, height), (-1.0, 0.0), (radius, bottom)),
            (down, (0.0, bottom), (0.0, -1.0), (radius, radius)),
        ];
        for (turn, (length, from, way, centre)) in sides.into_iter().enumerate() {
            if left <= length {
                return (from.0 + way.0 * left, from.1 + way.1 * left);
            }
            left -= length;
            if left <= arc {
                let angle = left / radius + (turn as f64 - 1.0) * std::f64::consts::FRAC_PI_2;
                return (centre.0 + radius * angle.cos(), centre.1 + radius * angle.sin());
            }
            left -= arc;
        }
        (radius + left, 0.0)
    })
}

/// One round as a WAV file to repeat: a short blip for each flicker.
pub fn sound() -> Vec<u8> {
    const RATE: u32 = 44_100;
    const VOLUME: f64 = 0.45;
    const PITCHES: [f64; STRIPS] = [1760.0, 2093.0, 2637.0];
    let mut samples = vec![0.0; (ROUND * f64::from(RATE)) as usize];
    for (start, length, strips) in FLICKERS {
        let from = (start * f64::from(RATE)) as usize;
        let count = ((length + 0.03) * f64::from(RATE)) as usize;
        let playing = strips.iter().filter(|&&s| s).count() as f64;
        for (i, sample) in samples[from..].iter_mut().take(count).enumerate() {
            let t = i as f64 / f64::from(RATE);
            // A click in, then a fast end.
            let loud = (t / 0.001).min(1.0) * (-t / (length * 0.45)).exp();
            let wave = |pitch: f64| {
                let turn = std::f64::consts::TAU * pitch * t;
                turn.sin() + 0.3 * (3.0 * turn).sin()
            };
            let tone: f64 = PITCHES.iter().zip(strips).filter(|p| p.1).map(|p| wave(*p.0)).sum();
            *sample += VOLUME * loud * tone / (1.3 * playing);
        }
    }
    let size = samples.len() as u32 * 2;
    let mut file = Vec::with_capacity(44 + size as usize);
    file.extend(b"RIFF");
    file.extend((36 + size).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    file.extend([1, 0, 1, 0]); // plain samples, one channel
    file.extend(RATE.to_le_bytes());
    file.extend((RATE * 2).to_le_bytes());
    file.extend([2, 0, 16, 0]); // two bytes, 16 bits each
    file.extend(b"data");
    file.extend(size.to_le_bytes());
    file.extend(samples.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes()));
    file
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::corner_radius;
    use crate::playback::TimeText;

    const NOW: i64 = 134_000_000 * SECOND;

    fn at(seconds: f64) -> i64 {
        NOW + (seconds * SECOND as f64) as i64
    }

    #[test]
    fn counts_down_rings_for_its_full_length_and_rests() {
        let timer = Timer::start(60 * SECOND, NOW);
        assert_eq!((timer.left(at(15.0)), timer.fraction(at(15.0))), (45 * SECOND, 0.75));
        assert_eq!(timer.update(at(59.9)), timer);
        // The PC slept through the end, and wakes an hour later.
        let ringing = timer.update(at(3600.0));
        assert_eq!(ringing, Timer::Ringing { since: at(3600.0) });
        assert_eq!(ringing.update(at(3629.0)), ringing);
        assert_eq!(ringing.update(at(3630.0)), Timer::Idle);
    }

    #[test]
    fn pausing_holds_the_time_and_more_can_be_added() {
        let paused = Timer::start(60 * SECOND, NOW).pause_or_resume(at(20.0));
        assert_eq!(paused.left(at(500.0)), 40 * SECOND);
        let paused = paused.add(60 * SECOND, at(500.0));
        assert_eq!((paused.left(at(900.0)), paused.fraction(at(900.0))), (100 * SECOND, 1.0));
        let running = paused.pause_or_resume(at(1000.0));
        assert_eq!(running.left(at(1010.0)), 90 * SECOND);
        assert_eq!(running.add(LONGEST, at(1010.0)).left(at(1010.0)), LONGEST);
        for still in [Timer::Idle, Timer::Ringing { since: NOW }] {
            assert_eq!((still.pause_or_resume(NOW), still.add(SECOND, NOW)), (still, still));
        }
    }

    #[test]
    fn the_next_look_is_when_the_reading_changes() {
        let timer = Timer::start(60 * SECOND, NOW);
        assert_eq!(timer.next(NOW), Some(SECOND));
        assert_eq!(timer.next(at(0.25)), Some(SECOND * 3 / 4));
        let read = |now| whole_seconds(timer.left(now)) / SECOND;
        assert_eq!((read(NOW), read(at(0.999)), read(at(1.0))), (60, 60, 59));
        assert_eq!(timer.pause_or_resume(NOW).next(NOW), None);
    }

    #[test]
    fn readings_round_up() {
        for (seconds, clock, brief) in [
            (0.0, "0:00", "0"),
            (0.2, "0:01", "1"),
            (45.0, "0:45", "45"),
            (60.0, "1:00", "1"),
            (61.0, "1:01", "2"),
            (3600.0, "1:00:00", "60"),
            (3601.0, "1:00:01", "2H"),
            (86_399.0, "23:59:59", "24"),
        ] {
            let left = (seconds * SECOND as f64) as i64;
            let text = TimeText::new(whole_seconds(left), false);
            assert_eq!(String::from_utf16_lossy(text.as_slice()), clock);
            assert_eq!(short(left), brief);
            assert!(clock.chars().chain(brief.chars()).all(|c| dots(c).is_some()));
        }
    }

    #[test]
    fn a_saved_timer_goes_on_and_nonsense_is_ignored() {
        let running = Timer::start(600 * SECOND, NOW);
        let text = running.save().unwrap();
        assert_eq!(Timer::restore(&text, at(100.0)), running);
        assert_eq!(Timer::restore(&text, at(700.0)), Timer::Ringing { since: at(700.0) });
        assert_eq!(Timer::restore(&text, at(600.0 + 3601.0)), Timer::Idle);
        let paused = running.pause_or_resume(at(5.0));
        assert_eq!(Timer::restore(&paused.save().unwrap(), at(1e6)), paused);
        assert_eq!((Timer::Idle.save(), Timer::Ringing { since: NOW }.save()), (None, None));
        for odd in ["", "{}", "[1]", r#"{"Total":-5,"Left":3}"#, r#"{"Total":5,"Left":9}"#, r#"{"Total":5,"EndsAt":9e30}"#] {
            assert_eq!(Timer::restore(odd, NOW), Timer::Idle, "{odd}");
        }
    }

    #[test]
    fn strips_flicker_one_by_one_then_together_then_go_dark() {
        let lit = |alert, t| [0, 1, 2].map(|s| brightness(alert, s, t));
        assert_eq!(lit(Alert::Flash, 0.03), [1.0, 0.0, 0.0]);
        assert_eq!(lit(Alert::Flash, 0.13), [0.0, 1.0, 0.0]);
        assert_eq!(lit(Alert::Flash, 0.55 + 1.6), [1.0; 3]);
        assert_eq!(lit(Alert::Bloom, 1.2), [0.0; 3]);
        assert_eq!(brightness(Alert::Flash, 0, 0.08), 0.0);
        assert!((0.5..0.9).contains(&brightness(Alert::Fade, 0, 0.08)));
    }

    #[test]
    fn strips_stay_on_the_islands_edge_and_never_touch() {
        for (w, h) in [(236.0, 38.0), (38.0, 38.0), (112.0, 30.0), (400.0, 216.0)] {
            let radius = corner_radius(w, h);
            let strips = [0, 1, 2].map(|s| strip(s, w, h, radius));
            for &(x, y) in strips.iter().flatten() {
                // How far it is outside the shape, which on the edge is nothing.
                let (dx, dy) = ((x - w / 2.0).abs() - (w / 2.0 - radius), (y - h / 2.0).abs() - (h / 2.0 - radius));
                let outside = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
                assert!(outside.abs() < 1e-6, "{w}x{h}: {x},{y} is {outside} off");
            }
            let gap = |a: usize, b: usize| {
                let near = strips[a].iter().flat_map(|p| strips[b].iter().map(move |q| (p.0 - q.0).hypot(p.1 - q.1)));
                near.fold(f64::MAX, f64::min)
            };
            assert!(gap(0, 1).min(gap(1, 2)).min(gap(0, 2)) > 5.0, "{w}x{h}");
        }
    }

    #[test]
    fn the_sound_is_one_round_with_a_blip_at_each_flicker() {
        let file = sound();
        let size = u32::from_le_bytes(file[40..44].try_into().unwrap()) as usize;
        assert_eq!((&file[..4], size, file.len()), (&b"RIFF"[..], 70_560 * 2, 44 + size));
        let loud = |from: f64, to: f64| {
            let place = |s: f64| 44 + (s * 44_100.0) as usize * 2;
            let samples = file[place(from)..place(to)].as_chunks::<2>().0;
            samples.iter().map(|&s| i16::from_le_bytes(s).unsigned_abs()).max().unwrap()
        };
        assert!(FLICKERS.iter().all(|f| loud(f.0, f.0 + f.1) > 3000));
        assert_eq!(loud(0.8, 1.59), 0);
    }
}
