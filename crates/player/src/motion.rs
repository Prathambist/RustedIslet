//! Everything that moves in the player, worked out from the time that passed. Nothing here draws,
//! so it can be tested. The times and speeds are Islet's, but for opening and closing, which took longer there.

use islet_core::cover::{NO_COVER, blend, tone_between};
use islet_core::lyrics;
use islet_core::playback::SECOND;
use islet_core::show::{Show, lit};

const OPENS: f64 = 0.3;
const CLOSES: f64 = 0.2;
/// Reading the cover and the very first picture take a while, which mustn't skip the fade.
const MOST_AT_ONCE: f64 = 1.0 / 30.0;
const NEW_SONG: f64 = 1.4;
const NEW_COVER: f64 = 0.6;
/// A line is lit a little early, so it's there as the voice starts.
pub const LEAD: i64 = SECOND / 5;
/// The controls stay this long after the mouse last moved, in seconds.
const LINGERS: f64 = 3.0;

/// What the mouse can be on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Previous,
    PlayPause,
    Next,
    Exit,
    Bar,
    Line(usize),
}

pub const BUTTONS: [Spot; 4] = [Spot::Previous, Spot::PlayPause, Spot::Next, Spot::Exit];

pub struct Motion {
    /// 0 closed, 1 open.
    open: f64,
    pub closing: bool,
    /// How much of the song before still shows: its backdrop, and its cover and names.
    backdrop_before: f64,
    cover_before: f64,
    /// Seconds since it opened, which moves the backdrop.
    time: f64,
    tint: [f64; 3],
    tint_to: [f64; 3],
    /// How far down the lyrics are, and how fast they go.
    pub scroll: f64,
    speed: f64,
    /// How lit each line is.
    pub glow: Vec<f64>,
    /// Each line's top and height, from the first line's top.
    pub rows: Vec<(f64, f64)>,
    pub on: Option<Spot>,
    pub pressed: Option<Spot>,
    /// How lit and how pressed each button is.
    pub lights: [(f64, f64); 4],
    controls: f64,
    still: f64,
    /// Windows is set to show no animations.
    pub calm: bool,
}

fn channels(argb: u32) -> [f64; 3] {
    [16, 8, 0].map(|shift| f64::from(argb >> shift & 0xFF))
}

fn smooth(x: f64) -> f64 {
    x * x * (3.0 - 2.0 * x)
}

/// Goes `step` towards `to`, and says whether it's still on its way.
fn walk(value: &mut f64, to: f64, step: f64) -> bool {
    *value = if *value < to { (*value + step).min(to) } else { (*value - step).max(to) };
    *value != to
}

impl Motion {
    pub fn new(calm: bool) -> Self {
        let tint = channels(backdrop_tint(NO_COVER));
        Self {
            open: 0.0,
            closing: false,
            backdrop_before: 0.0,
            cover_before: 0.0,
            time: 0.0,
            tint,
            tint_to: tint,
            scroll: 0.0,
            speed: 0.0,
            glow: vec![],
            rows: vec![],
            on: None,
            pressed: None,
            lights: [(0.0, 1.0); 4],
            controls: 1.0,
            still: 0.0,
            calm,
        }
    }

    /// The song's colours changed. The first are there at once.
    pub fn new_cover(&mut self, colour: u32, first: bool) {
        self.tint_to = channels(backdrop_tint(colour));
        if first || self.calm {
            self.tint = self.tint_to;
            return;
        }
        self.backdrop_before = 1.0;
        self.cover_before = 1.0;
    }

    /// New lyrics, each line's top and height. They start in place rather than sliding in.
    pub fn new_lines(&mut self, rows: Vec<(f64, f64)>, focus: f64, line: usize) {
        self.glow = vec![0.6; rows.len()];
        self.rows = rows;
        self.speed = 0.0;
        self.scroll = self.rest(line, focus);
    }

    /// Where the lyrics are with this line in the middle.
    fn rest(&self, line: usize, focus: f64) -> f64 {
        self.rows.get(line).map_or(0.0, |(top, height)| focus - top - height / 2.0)
    }

    pub fn mouse_moved(&mut self) {
        self.still = 0.0;
    }

    /// Whether the pointer and the controls are to be seen.
    pub fn awake(&self) -> bool {
        let on_one = self.on.is_some_and(|spot| BUTTONS.contains(&spot));
        self.still < LINGERS || on_one || self.pressed.is_some()
    }

    /// One step. Returns whether something still moves, other than the slow backdrop.
    pub fn step(&mut self, dt: f64, show: &Show, now: i64, focus: f64) -> bool {
        self.time += dt;
        self.still += dt;
        let mut moving = false;
        let dt_or_all = if self.calm { 1e3 } else { dt };
        let (to, takes) = if self.closing { (0.0, CLOSES) } else { (1.0, OPENS) };
        moving |= walk(&mut self.open, to, if self.calm { 1.0 } else { dt.min(MOST_AT_ONCE) / takes });
        moving |= walk(&mut self.backdrop_before, 0.0, dt_or_all / NEW_SONG);
        moving |= walk(&mut self.cover_before, 0.0, dt_or_all / NEW_COVER);
        let (to, takes) = if self.awake() { (1.0, 0.2) } else { (0.0, 0.6) };
        moving |= walk(&mut self.controls, to, dt_or_all / takes);
        for (light, spot) in self.lights.iter_mut().zip(BUTTONS) {
            moving |= walk(&mut light.0, f64::from(u8::from(self.on == Some(spot))), dt_or_all / 0.14);
            let to = if self.pressed == Some(spot) && self.on == Some(spot) { 0.9 } else { 1.0 };
            moving |= walk(&mut light.1, to, dt_or_all * 0.1 / 0.11);
        }
        let near = 1.0 - (-dt_or_all * 2.2).exp();
        for (is, to) in self.tint.iter_mut().zip(self.tint_to) {
            *is += (to - *is) * near;
        }
        moving | self.step_lyrics(dt_or_all, show, now, focus)
    }

    fn step_lyrics(&mut self, dt: f64, show: &Show, now: i64, focus: f64) -> bool {
        if self.rows.is_empty() {
            return false;
        }
        let line = lyrics::line_at(&show.lines, show.timeline.at(now) + LEAD);
        let to = self.rest(line.unwrap_or(0), focus);
        let mut moving = false;
        // Critically damped: it eases into each line and rests there, without going past it.
        const STIFF: f64 = 55.0;
        let steps = (dt.min(0.25) / 0.008).ceil().max(1.0);
        let h = dt.min(0.25) / steps;
        for _ in 0..steps as u32 {
            self.speed += (STIFF * (to - self.scroll) - 2.0 * STIFF.sqrt() * self.speed) * h;
            self.scroll += self.speed * h;
        }
        if self.calm || ((to - self.scroll).abs() < 0.08 && self.speed.abs() < 0.4) {
            (self.scroll, self.speed) = (to, 0.0);
        } else {
            moving = true;
        }
        let near = 1.0 - (-dt * 5.5).exp();
        for (i, glow) in self.glow.iter_mut().enumerate() {
            let to = lit(i, line, show.timeline.playing);
            if (to - *glow).abs() > 0.004 {
                *glow += (to - *glow) * near;
                moving = true;
            } else {
                *glow = to;
            }
        }
        moving
    }

    pub fn closed(&self) -> bool {
        self.closing && self.open == 0.0
    }

    /// The whole picture's opacity. It only fades, over the desktop.
    pub fn opening(&self) -> f64 {
        smooth(self.open)
    }

    /// How large the backdrop is, and its shift as a share of the screen.
    pub fn drift(&self) -> (f64, f64, f64) {
        let t = if self.calm { 0.0 } else { self.time };
        (1.12 + 0.035 * (t * 0.07).sin(), 0.014 * (t * 0.045).sin(), 0.014 * (t * 0.037).cos())
    }

    pub fn tint(&self) -> u32 {
        self.tint.iter().fold(0xFF, |made, c| made << 8 | c.round() as u32)
    }

    pub fn before(&self) -> (f64, f64) {
        (smooth(self.backdrop_before), smooth(self.cover_before))
    }

    pub fn controls(&self) -> f64 {
        self.controls
    }
}

/// The colour laid over the backdrop.
fn backdrop_tint(colour: u32) -> u32 {
    tone_between(colour, 0.2, 0.4, 0.75)
}

/// The cover's glow, and the light one for the bar and the words being sung.
pub fn accents(colour: u32) -> (u32, u32) {
    let accent = tone_between(colour, 0.66, 0.45, 0.95);
    (accent, blend(accent, 0xFFFF_FFFF, 0.45))
}

#[cfg(test)]
mod tests {
    use super::*;
    use islet_core::lyrics::Line;
    use islet_core::playback::Timeline;

    fn show(at: i64) -> Show {
        let line = |s: i64| Line { at: s * SECOND, text: vec![65; 9], words: vec![] };
        let timeline = Timeline { playing: false, position: at * SECOND, duration: 99 * SECOND, updated: 0, rate: 1.0 };
        Show { title: "a".into(), artist: "b".into(), timeline, lines: [0, 10, 20].map(line).into() }
    }

    fn settle(motion: &mut Motion, show: &Show) -> usize {
        (1..2000).find(|_| !motion.step(1.0 / 60.0, show, 0, 500.0)).expect("it comes to rest")
    }

    fn with_lines(calm: bool) -> Motion {
        let mut motion = Motion::new(calm);
        motion.new_lines(vec![(0.0, 60.0), (80.0, 120.0), (220.0, 60.0)], 500.0, 0);
        motion
    }

    #[test]
    fn opens_scrolls_to_the_line_and_rests() {
        let mut motion = with_lines(false);
        assert_eq!((motion.scroll, motion.opening()), (470.0, 0.0));
        settle(&mut motion, &show(0));
        assert_eq!((motion.scroll, motion.opening()), (470.0, 1.0));
        // Never past the line on its way.
        let next = show(10);
        while motion.step(1.0 / 60.0, &next, 0, 500.0) {
            assert!((360.0..=470.0).contains(&motion.scroll), "{}", motion.scroll);
        }
        assert_eq!(motion.scroll, 360.0);
        assert!((motion.glow[1] - 0.9).abs() < 0.01 && motion.glow[0] < motion.glow[1]);
    }

    #[test]
    fn a_long_pause_between_steps_does_no_harm() {
        let mut motion = with_lines(false);
        motion.step(5.0, &show(20), 0, 500.0);
        assert!((250.0..=470.0).contains(&motion.scroll), "{}", motion.scroll);
        assert!(motion.opening() < 0.1, "the fade starts at its start");
    }

    #[test]
    fn without_animations_it_is_there_at_once() {
        let mut motion = with_lines(true);
        motion.new_cover(0xFFFF_0000, false);
        assert!(!motion.step(0.0, &show(20), 0, 500.0) || !motion.step(0.0, &show(20), 0, 500.0));
        assert_eq!((motion.scroll, motion.opening(), motion.before()), (250.0, 1.0, (0.0, 0.0)));
        motion.closing = true;
        motion.step(0.0, &show(20), 0, 500.0);
        assert!(motion.closed());
    }

    #[test]
    fn the_controls_go_while_the_mouse_is_still_but_not_from_under_it() {
        let mut motion = with_lines(false);
        let show = show(0);
        settle(&mut motion, &show);
        motion.step(3.0, &show, 0, 500.0);
        settle(&mut motion, &show);
        assert_eq!((motion.awake(), motion.controls()), (false, 0.0));
        motion.mouse_moved();
        motion.on = Some(Spot::Next);
        settle(&mut motion, &show);
        motion.step(9.0, &show, 0, 500.0);
        assert_eq!((motion.awake(), motion.controls(), motion.lights[2].0), (true, 1.0, 1.0));
    }
}
