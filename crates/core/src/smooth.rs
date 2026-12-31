//! Sits the island among the pills of Smooth, a replacement for the taskbar, and brings it in and out
//! with them.

use crate::dock::Span;
use crate::spring::Spring;

/// In screen pixels: its pills from left to right, the line through their middles, and how high an
/// ordinary one is.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub islands: Vec<Span>,
    pub middle: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Seen {
    /// Hidden, or only the middle pill tells some news.
    Away,
    Out(Bar),
    /// Something hides where the pills are. What was known before still holds.
    Unclear,
}

/// What the region tells about one pill.
struct Pill {
    top: f64,
    /// Its middle, and whether that's exact.
    middle: Option<(f64, bool)>,
}

/// Reads the part of the screen where Smooth takes the mouse, as rows of boxes: left, top, right, bottom.
pub fn seen(region: &[[i32; 4]], screen: (f64, f64)) -> Seen {
    let (width, height) = (screen.0 as i32, screen.1 as i32);
    if region.iter().any(|b| b[0] <= 0 && b[1] <= 0 && b[2] >= width && b[3] >= height) {
        return Seen::Unclear;
    }
    let mut feet: Vec<_> = region.iter().filter(|b| b[3] >= height).collect();
    feet.sort_by_key(|b| b[0]);
    // A hidden bar leaves a thin strip that waits for the pointer. A panel beside a pill can cut its
    // foot in slices as thin as that, so they're put together first.
    let start = |foot: &[i32; 4]| {
        let mut top = foot[1];
        while let Some(b) = region.iter().find(|b| (b[0], b[2], b[3]) == (foot[0], foot[2], top)) {
            top = b[1];
        }
        top
    };
    if feet.iter().all(|foot| height - start(foot) <= height / 120) {
        return Seen::Away;
    }
    let pills: Vec<_> = feet.iter().filter_map(|foot| pill(region, foot, start(foot), (width, height))).collect();
    // All pills have the same middle, so one that's sure tells it for the others too.
    let sure = pills.iter().filter_map(|p| p.middle).filter(|m| m.1).map(|m| m.0).max_by(f64::total_cmp);
    let sizes: Vec<(f64, f64)> = pills.iter()
        .filter_map(|p| sure.or(p.middle.map(|m| m.0)).map(|middle| (2.0 * (middle - p.top), middle)))
        .filter(|&(high, middle)| high > 0.0 && high <= 2.0 * (screen.1 - middle) + 2.0)
        .collect();
    // The one in the middle of the screen is higher than the others.
    let alike = |high: f64| sizes.iter().filter(|s| (s.0 - high).abs() < 2.0).count();
    let ordinary = sizes.iter().max_by(|a, b| alike(a.0).cmp(&alike(b.0)).then(b.0.total_cmp(&a.0)));
    let Some(&(high, middle)) = ordinary else { return Seen::Unclear };
    let islands = feet.iter().map(|b| (f64::from(b[0]), f64::from(b[2]))).collect();
    Seen::Out(Bar { islands, middle, height: high })
}

/// Follows a pill up from `start`, where its foot ends. `None` if something else lies over it.
fn pill(region: &[[i32; 4]], foot: &[i32; 4], start: i32, (width, height): (i32, i32)) -> Option<Pill> {
    let (left, right) = (foot[0], foot[2]);
    let above = |y: i32| region.iter().filter(move |b| b[3] == y && b[0] < right && b[2] > left);
    let mut top = start;
    while let Some(b) = above(top).next() {
        if above(top).any(|b| b[0] < left || b[2] > right) {
            return None;
        }
        top = b[1];
    }
    let Some(first) = above(start).next() else {
        // Square corners don't show where its middle is.
        return Some(Pill { top: f64::from(top), middle: None });
    };
    let (from, to) = (first[0] - left, right - first[2]);
    // The feet of the outer pills reach the screen's side, past the gap beside it. The step there is
    // right at the middle.
    let most = |outer: bool| if outer { height / 12 } else { 4 };
    if from > most(left <= 0) || to > most(right >= width) {
        return None;
    }
    let sure = from.max(to) > 2;
    // Round sides are so steep near the middle that Windows' last step comes a few pixels early.
    // shortcut: takes the corners to be fully round, matters only if they aren't and no pill is at a side.
    let early = if sure { 0.0 } else { (0.45 * f64::from(start - top).sqrt()).round() };
    Some(Pill { top: f64::from(top), middle: Some((f64::from(start) + early, sure)) })
}

/// How the island goes along with the pills, which spread out from the pointer and gather there again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trip {
    /// 1 at the pointer, 0 far from it.
    pub near: f64,
    /// To the side, towards the pointer, in pixels.
    pub pull: f64,
    /// In seconds.
    pub comes_after: f64,
    pub goes_after: f64,
}

/// `islands` are Smooth's own, without ours.
pub fn trip(own: Span, islands: &[Span], pointer: f64, unit: f64) -> Trip {
    let far = |s: &Span| (s.0 - pointer).max(pointer - s.1).max(0.0) / unit;
    let wave = |far: f64| (far / 8.0).clamp(0.0, 120.0) / 1000.0;
    let mine = far(&own);
    let (first, last) = islands.iter().map(far).fold((mine, mine), |(a, b), f| (a.min(f), b.max(f)));
    Trip {
        near: (1.0 - mine / 600.0).max(0.0),
        pull: ((pointer - (own.0 + own.1) / 2.0) / unit * 0.24).clamp(-150.0, 150.0) * unit,
        comes_after: wave(mine - first),
        // The furthest go first.
        goes_after: wave((last - mine) * 0.4),
    }
}

/// How far down it goes, in units: 68 and the gap beneath the pills.
/// shortcut: takes the gap to be Smooth's usual 8, as `Bar` doesn't tell. It fades out on the way anyway.
const DOWN: f64 = 68.0 + 8.0;
/// Seconds to fade in and out.
const FADE_IN: f64 = 0.08;
const FADE_OUT: f64 = 0.26;
/// How fast the spring is that takes it away.
const SINK: f64 = 18.0;

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Gone,
    /// On its way in, or there.
    In,
    /// About to go, once it's its turn.
    Staying,
    Out,
}

/// Takes the island over the screen's edge and back.
pub struct Carrier {
    way: Way,
    /// Seconds until it sets off.
    wait: f64,
    x: Spring,
    y: Spring,
    /// In percent, as springs stop when they're within 0.01.
    size: Spring,
    /// Where it goes when it leaves, and how much of that way per second it first goes back.
    to: (f64, f64),
    run_up: f64,
    /// The fade: from which opacity, and for how long already.
    from: f64,
    faded: f64,
}

impl Default for Carrier {
    fn default() -> Self {
        let at = |value| Spring::new(value, 1.0, 1.0);
        Self { way: Way::Gone, wait: 0.0, x: at(0.0), y: at(0.0), size: at(100.0), to: (0.0, 0.0), run_up: 0.0, from: 0.0, faded: 0.0 }
    }
}

impl Carrier {
    /// Doing it again changes nothing. On its way out, it turns round where it is.
    pub fn enter(&mut self, trip: &Trip, unit: f64) {
        match self.way {
            Way::In => return,
            Way::Staying => {
                (self.way, self.wait) = (Way::In, 0.0);
                return;
            }
            Way::Out => (self.from, self.wait) = (self.opacity(), 0.0),
            Way::Gone => {
                self.x.snap(trip.pull);
                self.y.snap(DOWN * unit);
                self.size.snap(66.0 - 36.0 * trip.near);
                (self.from, self.wait) = (0.0, trip.comes_after);
            }
        }
        (self.way, self.faded) = (Way::In, 0.0);
        self.head((0.0, 0.0, 100.0), 23.0 + 4.0 * trip.near, 0.78 - 0.24 * trip.near);
    }

    pub fn leave(&mut self, trip: &Trip, unit: f64) {
        if self.way != Way::In {
            return;
        }
        // Nothing of it was seen yet.
        if self.wait > 0.0 {
            return self.stow();
        }
        (self.way, self.wait) = (Way::Staying, trip.goes_after);
        self.to = (trip.pull * 0.6, DOWN * unit);
        self.run_up = SINK * (0.36 + 0.22 * trip.near);
    }

    /// Out of sight at once.
    pub fn stow(&mut self) {
        *self = Self::default();
    }

    /// Fully there at once.
    pub fn rest(&mut self) {
        *self = Self { way: Way::In, faded: FADE_IN, ..Self::default() };
    }

    pub fn step(&mut self, mut dt: f64) {
        if self.way == Way::Gone {
            return;
        }
        let waited = self.wait.min(dt);
        self.wait -= waited;
        dt -= waited;
        // It finishes coming while it waits to go.
        if self.way == Way::Staying {
            self.advance(waited);
        }
        if self.wait > 0.0 {
            return;
        }
        if self.way == Way::Staying {
            (self.way, self.from, self.faded) = (Way::Out, self.opacity(), 0.0);
            self.head((self.to.0, self.to.1, 72.0), SINK, 1.0);
            (self.x.velocity, self.y.velocity) = (-self.to.0 * self.run_up, -self.to.1 * self.run_up);
        }
        self.advance(dt);
        if self.way == Way::Out && self.faded >= FADE_OUT {
            self.stow();
        }
    }

    fn advance(&mut self, dt: f64) {
        self.faded += dt;
        for spring in [&mut self.x, &mut self.y, &mut self.size] {
            spring.step(dt);
            if spring.settled() {
                spring.snap(spring.target);
            }
        }
    }

    fn head(&mut self, (x, y, size): (f64, f64, f64), omega: f64, damping: f64) {
        for (spring, target) in [(&mut self.x, x), (&mut self.y, y), (&mut self.size, size)] {
            spring.configure(std::f64::consts::TAU / omega, damping);
            spring.target = target;
        }
    }

    pub fn moving(&self) -> bool {
        match self.way {
            Way::Gone => false,
            Way::In => self.wait > 0.0 || self.faded < FADE_IN || [&self.x, &self.y, &self.size].iter().any(|s| !s.settled()),
            Way::Staying | Way::Out => true,
        }
    }

    /// Nothing of it can be seen, and it isn't about to come either.
    pub fn gone(&self) -> bool {
        self.way == Way::Gone
    }

    /// Pixels from its place.
    pub fn x(&self) -> f64 {
        self.x.value
    }

    /// Downwards.
    pub fn y(&self) -> f64 {
        self.y.value
    }

    pub fn scale(&self) -> f64 {
        self.size.value / 100.0
    }

    pub fn opacity(&self) -> f64 {
        match self.way {
            Way::Gone => 0.0,
            Way::In | Way::Staying => self.from + (1.0 - self.from) * ease(self.faded / FADE_IN, (0.16, 1.0), (0.3, 1.0)),
            // Most of it goes late, so it's seen leaving.
            Way::Out => self.from * (1.0 - ease(self.faded / FADE_OUT, (0.4, 0.0), (0.85, 1.0))),
        }
    }
}

/// A curve from 0 to 1 over the time `t`, drawn by two handles as in CSS.
pub(crate) fn ease(t: f64, a: (f64, f64), b: (f64, f64)) -> f64 {
    if t >= 1.0 {
        return 1.0;
    }
    let curve = |s: f64, a: f64, b: f64| 3.0 * s * (1.0 - s) * ((1.0 - s) * a + s * b) + s * s * s;
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..20 {
        let s = (low + high) / 2.0;
        if curve(s, a.0, b.0) < t { low = s } else { high = s }
    }
    curve(low, a.1, b.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (f64, f64) = (1920.0, 1080.0);
    const UNIT: f64 = 1.1;
    const STRIP: Shape = (0, 1078, 1920, 1080, 0);
    /// Left, top, right, bottom and how round.
    type Shape = (i32, i32, i32, i32, i32);

    /// The rows Windows makes of shapes laid over each other. Its corners are like this to the pixel.
    fn rows(shapes: &[Shape]) -> Vec<[i32; 4]> {
        let mut out: Vec<[i32; 4]> = vec![];
        let mut last: Vec<Span> = vec![];
        for y in 0..1080 {
            let row = shapes.iter().filter(|s| (s.1..s.3).contains(&y)).map(|s| {
                let (r, up) = (f64::from(s.4), f64::from((s.4 - (y - s.1).min(s.3 - 1 - y)).max(0)));
                let inset = (r - (r * r - up * up).sqrt() - 0.1).ceil().max(0.0);
                (f64::from(s.0) + inset, f64::from(s.2) - inset)
            });
            let mut runs: Vec<Span> = vec![];
            let mut row: Vec<Span> = row.collect();
            row.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (l, r) in row {
                match runs.last_mut() {
                    Some(run) if l <= run.1 => run.1 = run.1.max(r),
                    _ => runs.push((l, r)),
                }
            }
            if runs == last {
                let n = out.len() - runs.len();
                out[n..].iter_mut().for_each(|b| b[3] = y + 1);
            } else {
                out.extend(runs.iter().map(|r| [r.0 as i32, y, r.1 as i32, y + 1]));
                last = runs;
            }
        }
        out
    }

    /// An ordinary pill, and its foot down to the screen's edge.
    fn island(left: i32, right: i32) -> [Shape; 2] {
        let foot = (if left < 10 { 0 } else { left }, if right > 1910 { 1920 } else { right });
        [(left, 1024, right, 1068, 22), (foot.0, 1046, foot.1, 1080, 0)]
    }

    /// The one in the middle, which is higher.
    const PILL: [Shape; 2] = [(860, 1021, 1060, 1071, 25), (860, 1046, 1060, 1080, 0)];

    fn whole_bar() -> Vec<Shape> {
        [island(9, 300), island(309, 851), PILL, island(1600, 1911)].concat()
    }

    fn out() -> Seen {
        let islands = vec![(0.0, 300.0), (309.0, 851.0), (860.0, 1060.0), (1600.0, 1920.0)];
        Seen::Out(Bar { islands, middle: 1046.0, height: 44.0 })
    }

    #[test]
    fn the_helper_cuts_corners_as_windows_does() {
        // Read back from GetRegionData.
        let real = [[502, 1035, 898, 1038], [501, 1038, 899, 1042], [500, 1042, 900, 1080]];
        assert!(rows(&[(500, 1022, 900, 1066, 22), (500, 1044, 900, 1080, 0)]).ends_with(&real));
    }

    #[test]
    fn a_hidden_bar_is_away_also_while_the_middle_pill_tells_news() {
        assert_eq!(seen(&[], SCREEN), Seen::Away);
        assert_eq!(seen(&rows(&[STRIP]), SCREEN), Seen::Away);
        assert_eq!(seen(&rows(&[STRIP, PILL[0], PILL[1]]), SCREEN), Seen::Away);
        // The strip can leave a corner free.
        assert_eq!(seen(&rows(&[(0, 1078, 1900, 1080, 0)]), SCREEN), Seen::Away);
    }

    #[test]
    fn a_bar_that_is_out_tells_where_its_pills_are() {
        assert_eq!(seen(&rows(&whole_bar()), SCREEN), out());
        // Everything in the middle, so no pill reaches a side.
        let middle = [island(400, 851), PILL, island(1069, 1500)].concat();
        let Seen::Out(bar) = seen(&rows(&middle), SCREEN) else { panic!() };
        assert_eq!((bar.islands, bar.middle, bar.height), (vec![(400.0, 851.0), (860.0, 1060.0), (1069.0, 1500.0)], 1046.0, 44.0));
        // One wide island.
        let one = Bar { islands: vec![(0.0, 1920.0)], middle: 1046.0, height: 44.0 };
        assert_eq!(seen(&rows(&island(9, 1911)), SCREEN), Seen::Out(one));
    }

    #[test]
    fn what_opens_above_the_bar_does_not_spoil_it() {
        let with = |shape: Shape| seen(&rows(&[whole_bar(), vec![shape]].concat()), SCREEN);
        // Above it, right on top with square corners, over a pill, and down beside one.
        for shape in [(320, 500, 700, 1008, 20), (320, 700, 700, 1024, 0), (200, 700, 500, 1040, 20), (1100, 500, 1500, 1071, 28)] {
            assert_eq!(with(shape), out(), "{shape:?}");
        }
    }

    #[test]
    fn it_is_unclear_when_the_pills_are_hidden() {
        let with = |shape: Shape| seen(&rows(&[whole_bar(), vec![shape]].concat()), SCREEN);
        assert_eq!(with((0, 0, 1920, 1080, 0)), Seen::Unclear);
        assert_eq!(with((0, 1016, 1920, 1080, 0)), Seen::Unclear);
        // A higher pill in the middle comes out of the backing.
        let news = [(0, 1016, 1920, 1080, 0), (860, 990, 1060, 1071, 26)];
        assert_eq!(seen(&rows(&news), SCREEN), Seen::Unclear);
    }

    fn bar() -> Bar {
        Bar { islands: vec![(0.0, 300.0), (1600.0, 1920.0)], middle: 1046.0, height: 44.0 }
    }

    fn at(pointer: f64) -> Trip {
        trip((700.0, 900.0), &bar().islands, pointer, UNIT)
    }

    /// Steps until it stops, and gives (x, y, scale, opacity) of every frame.
    fn run(carrier: &mut Carrier) -> Vec<[f64; 4]> {
        let mut frames = vec![];
        while carrier.moving() {
            carrier.step(1.0 / 60.0);
            frames.push([carrier.x(), carrier.y(), carrier.scale(), carrier.opacity()]);
            assert!(frames.len() < 200, "it never stops");
        }
        frames
    }

    #[test]
    fn the_wave_starts_at_the_pointer_and_ends_there() {
        let here = at(800.0);
        assert_eq!((here.near, here.pull, here.comes_after), (1.0, 0.0, 0.0));
        assert!((here.goes_after - 800.0 / UNIT * 0.4 / 8000.0).abs() < 1e-9);
        let left = at(100.0);
        assert!((left.near - (1.0 - 600.0 / UNIT / 600.0)).abs() < 1e-9);
        assert!((at(300.0).pull + 500.0 * 0.24).abs() < 1e-9);
        assert!((left.comes_after - 600.0 / UNIT / 8000.0).abs() < 1e-9);
        assert_eq!(at(-9000.0).pull, -150.0 * UNIT);
    }

    #[test]
    fn it_pops_in_further_near_the_pointer_and_rests_exactly() {
        let highest = |pointer: f64| {
            let mut carrier = Carrier::default();
            assert!(carrier.gone() && !carrier.moving() && carrier.opacity() == 0.0);
            carrier.enter(&at(pointer), UNIT);
            assert_eq!(carrier.y(), DOWN * UNIT);
            let frames = run(&mut carrier);
            assert_eq!(frames.last(), Some(&[0.0, 0.0, 1.0, 1.0]));
            // Calling it again changes nothing.
            carrier.enter(&at(pointer), UNIT);
            assert!(!carrier.moving() && !carrier.gone());
            frames.iter().map(|f| f[1]).fold(0.0, f64::min)
        };
        let (near, far) = (highest(800.0), highest(0.0));
        assert!(near < far && far < 0.0, "{near} {far}");
    }

    #[test]
    fn it_lifts_a_little_before_it_sinks_and_is_gone() {
        let mut carrier = Carrier::default();
        carrier.rest();
        assert!(!carrier.moving() && !carrier.gone());
        assert_eq!((carrier.x(), carrier.y(), carrier.scale(), carrier.opacity()), (0.0, 0.0, 1.0, 1.0));
        carrier.leave(&at(800.0), UNIT);
        let frames = run(&mut carrier);
        let highest = frames.iter().map(|f| f[1]).fold(0.0, f64::min);
        assert!((-8.0 * UNIT..-4.0 * UNIT).contains(&highest), "{highest}");
        assert!(frames[frames.len() - 2][1] > 0.8 * DOWN * UNIT);
        // Halfway through the time most of it is still there.
        assert!(frames[frames.len() - 9][3] > 0.6, "{frames:?}");
        assert!(carrier.gone() && carrier.opacity() == 0.0);
    }

    #[test]
    fn it_turns_round_where_it_is() {
        let state = |c: &Carrier| (c.x(), c.y(), c.scale(), c.opacity());
        let mut carrier = Carrier::default();
        carrier.rest();
        let far = at(100.0);
        carrier.leave(&far, UNIT);
        (0..14).for_each(|_| carrier.step(1.0 / 60.0));
        let before = state(&carrier);
        assert!(before.1 > 5.0 && before.3 > 0.0 && before.3 < 1.0, "{before:?}");
        carrier.enter(&far, UNIT);
        assert_eq!(state(&carrier), before);
        // Without waiting for its turn.
        carrier.step(1.0 / 60.0);
        assert!(carrier.opacity() > before.3);
        // And back again, before it's there.
        let before = state(&carrier);
        carrier.leave(&far, UNIT);
        assert_eq!(state(&carrier), before);
        run(&mut carrier);
        assert!(carrier.gone());
        // Sent away before it was seen.
        carrier.enter(&far, UNIT);
        carrier.leave(&far, UNIT);
        assert!(carrier.gone() && !carrier.moving());
    }
}
