//! Turns sound into seven bars, bass to treble. From Islet's `AudioVisualizer.cs`.

use std::f64::consts::TAU;

pub const BARS: usize = 7;
const SAMPLES: usize = 2048;
/// Where each bar's sounds begin and end, in Hz.
const EDGES: [f64; BARS + 1] = [35.0, 80.0, 180.0, 400.0, 900.0, 2000.0, 4500.0, 12000.0];

/// How tall the bars are drawn: quick to rise, slower to fall.
pub fn follow(shown: &mut [f64; BARS], levels: [f64; BARS], dt: f64) {
    for (bar, level) in shown.iter_mut().zip(levels) {
        let rate = if level > *bar { 38.0 } else { 11.0 };
        *bar += (level - *bar) * (1.0 - (-rate * dt).exp());
    }
}

/// Listens to sound and says how loud each bar's part of it is, from 0 to 1.
pub struct Analyser {
    sound: Box<[f32; SAMPLES]>,
    next: usize,
    /// How much of each sample counts: faded at both ends, so the cut itself isn't heard.
    fade: Box<[f64; SAMPLES]>,
    work: Box<[(f64, f64); SAMPLES]>,
    peaks: [f64; BARS],
    loudest: f64,
}

impl Default for Analyser {
    fn default() -> Self {
        let fade = Box::new(std::array::from_fn(|i| 0.5 - 0.5 * (TAU * i as f64 / (SAMPLES - 1) as f64).cos()));
        Self { sound: Box::new([0.0; SAMPLES]), next: 0, fade, work: Box::new([(0.0, 0.0); SAMPLES]), peaks: [20.0; BARS], loudest: 20.0 }
    }
}

impl Analyser {
    pub fn hear(&mut self, sample: f32) {
        self.sound[self.next] = sample;
        self.next = (self.next + 1) % SAMPLES;
    }

    /// `dt` is the time since it was last asked, in seconds.
    pub fn levels(&mut self, samples_per_second: f64, dt: f64) -> [f64; BARS] {
        for (i, w) in self.work.iter_mut().enumerate() {
            *w = (f64::from(self.sound[(self.next + i) % SAMPLES]) * self.fade[i], 0.0);
        }
        fft(&mut self.work[..]);

        let step = samples_per_second / SAMPLES as f64;
        let db: [f64; BARS] = std::array::from_fn(|b| {
            let low = ((EDGES[b] / step) as usize).clamp(1, SAMPLES / 2 - 1);
            let high = ((EDGES[b + 1] / step) as usize).clamp(low + 1, SAMPLES / 2);
            let power: f64 = self.work[low..high].iter().map(|(re, im)| re * re + im * im).sum();
            10.0 * (power / (high - low) as f64 + 1e-9).log10()
        });

        // The loudest so far fades slowly, so quiet and loud songs both fill the bars. It never
        // goes so low that hiss does.
        const FADE: f64 = 9.0;
        const RANGE: f64 = 34.0;
        let fade = FADE * dt.clamp(0.0, 0.25);
        self.loudest = db.iter().fold((self.loudest - fade).max(4.0), |a, &b| a.max(b));
        std::array::from_fn(|b| {
            self.peaks[b] = (self.peaks[b] - fade).max(db[b]).max(self.loudest - 18.0);
            ((db[b] - (self.peaks[b] - RANGE)) / RANGE).clamp(0.0, 1.0).powf(1.4)
        })
    }
}

/// Fourier transform in place, for a power of two.
fn fft(x: &mut [(f64, f64)]) {
    let n = x.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            x.swap(i, j);
        }
    }
    let mut length = 2;
    while length <= n {
        let (sin, cos) = (-TAU / length as f64).sin_cos();
        for block in x.chunks_exact_mut(length) {
            let (left, right) = block.split_at_mut(length / 2);
            let (mut re, mut im) = (1.0, 0.0);
            for (a, b) in left.iter_mut().zip(right) {
                let turned = (b.0 * re - b.1 * im, b.0 * im + b.1 * re);
                *b = (a.0 - turned.0, a.1 - turned.1);
                *a = (a.0 + turned.0, a.1 + turned.1);
                (re, im) = (re * cos - im * sin, re * sin + im * cos);
            }
        }
        length *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn levels_of(sound: impl Fn(f64) -> f64) -> [f64; BARS] {
        let mut analyser = Analyser::default();
        (0..SAMPLES).for_each(|i| analyser.hear(sound(i as f64 / 48000.0) as f32));
        analyser.levels(48000.0, 0.033)
    }

    #[test]
    fn a_tone_fills_its_own_bar() {
        for (hz, bar) in [(120.0, 1), (280.0, 2), (600.0, 3), (1400.0, 4), (3000.0, 5), (8000.0, 6)] {
            let levels = levels_of(|t| (TAU * hz * t).sin());
            let tallest = (0..BARS).max_by(|&a, &b| levels[a].total_cmp(&levels[b]));
            assert_eq!(tallest, Some(bar), "{hz} Hz gave {levels:?}");
            assert!(levels[bar] > 0.9, "{hz} Hz gave {levels:?}");
        }
    }

    #[test]
    fn silence_and_hiss_stay_flat() {
        assert_eq!(levels_of(|_| 0.0), [0.0; BARS]);
        assert!(levels_of(|t| (t * 48000.0 * 12.9898).sin() * 1e-5).iter().all(|&l| l < 0.05));
    }

    #[test]
    fn a_tone_has_the_right_strength() {
        // A full-strength tone exactly on a step gives a quarter of the samples, squared.
        let mut x: Vec<_> = (0..64).map(|i| ((TAU * 5.0 * i as f64 / 64.0).cos(), 0.0)).collect();
        fft(&mut x);
        for (i, (re, im)) in x.iter().enumerate() {
            let expected = if i == 5 || i == 59 { 32.0 } else { 0.0 };
            assert!((re - expected).abs() < 1e-9 && im.abs() < 1e-9, "{i}: {re} {im}");
        }
    }

    #[test]
    fn bars_rise_faster_than_they_fall() {
        let mut bars = [0.0; BARS];
        follow(&mut bars, [1.0; BARS], 0.033);
        let risen = bars[0];
        follow(&mut bars, [0.0; BARS], 0.033);
        assert!(risen > 0.7 && bars[0] > risen * 0.6);
    }
}
