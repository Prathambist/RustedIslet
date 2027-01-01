//! Where the island sits: along the top, the bottom or in the taskbar, and how it gets there. In pixels.

use crate::spring::Spring;
use crate::state::Surface;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
    Taskbar,
}

impl Edge {
    pub fn name(self) -> &'static str {
        match self {
            Edge::Top => "Top",
            Edge::Bottom => "Bottom",
            Edge::Taskbar => "Taskbar",
        }
    }

    /// Where it goes when let go at this height. `taskbar` is where the taskbar starts, if it shows.
    pub fn at(y: f64, height: f64, taskbar: Option<f64>) -> Self {
        match taskbar {
            Some(top) if y >= top => Edge::Taskbar,
            _ if y > height / 2.0 => Edge::Bottom,
            _ => Edge::Top,
        }
    }
}

/// From left to right.
pub type Span = (f64, f64);

/// Buttons closer than this have no room between them.
const JOIN: f64 = 12.0;
/// Between the island and the buttons beside it, in units.
pub const PAD: f64 = 6.0;

/// Joins buttons that touch, or nearly.
pub fn group(mut buttons: Vec<Span>) -> Vec<Span> {
    buttons.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut groups: Vec<Span> = vec![];
    for (left, right) in buttons {
        match groups.last_mut() {
            Some(last) if left <= last.1 + JOIN => last.1 = last.1.max(right),
            _ => groups.push((left, right)),
        }
    }
    groups
}

/// The looks to try in the taskbar, largest first.
fn looks(look: Surface) -> &'static [Surface] {
    use Surface::*;
    match look {
        Music | MusicControls => &[MusicControls, SmallMusic],
        // A bare line would be lost between the buttons.
        SmallMusic | LineMusic => &[SmallMusic],
        DiscMusic => &[DiscMusic],
        TinyMusic => &[TinyMusic],
        Clock => &[Clock, SmallClock],
        TinyClock => &[TinyClock, Circle],
        Timer => &[Timer, Circle],
        Circle => &[Circle],
        _ => &[],
    }
}

/// Whether it stays in the taskbar, and doesn't come out above it.
pub fn rests(look: Surface) -> bool {
    !looks(look).is_empty()
}

/// The look while nothing plays, and whether its clock has the weather. In the taskbar that's always the
/// clock with the weather, unless it hides.
pub fn resting(edge: Edge, idle: Surface, weather: bool) -> (Surface, bool) {
    if edge == Edge::Taskbar && idle != Surface::Hidden { (Surface::Clock, true) } else { (idle, weather) }
}

/// The free part of the taskbar nearest to `x`, the largest look that fits there, and where its middle
/// goes. `None` if there's no room, or for shapes that come out above the taskbar.
pub fn fit(look: Surface, x: f64, buttons: &[Span], (width, height): (f64, f64), scale: f64) -> Option<(Surface, f64)> {
    let looks = looks(look);
    let half = |s: Surface| s.size().0 * scale / 2.0;
    let smallest = half(*looks.last()?);
    let ends = buttons.iter().map(|b| b.0).chain([width]);
    let starts = [0.0].into_iter().chain(buttons.iter().map(|b| b.1));
    let gaps = starts.zip(ends).map(|(from, to)| (from + PAD * scale, to - PAD * scale));
    let away = |g: &Span| (x - x.clamp(g.0, g.1)).abs();
    let (from, to) = gaps.filter(|g| g.1 - g.0 >= 2.0 * smallest).min_by(|a, b| away(a).total_cmp(&away(b)))?;
    let fits = |s: &&Surface| to - from >= 2.0 * half(**s) && s.size().1 * scale <= height;
    let look = *looks.iter().find(fits)?;
    Some((look, x.clamp(from + half(look), to - half(look))))
}

/// Dropped this near to the middle, in units, it goes exactly there.
const NEAR_MIDDLE: f64 = 18.0;

/// The island's place, and how it moves there.
pub struct Place {
    /// Its middle, and the edge it grows from: its bottom if `from_bottom`, or its top.
    x: Spring,
    line: Spring,
    pub from_bottom: bool,
    /// While it's carried, from the pointer to its middle. Closes, so it ends up under the pointer.
    grab: (Spring, Spring),
    pub held: bool,
    /// How much it looks like a part of the taskbar, from 0 to 1.
    pub docked: Spring,
    /// How many times its size it is, and how much longer and thinner.
    pub pop: Spring,
    pub stretch: Spring,
}

impl Default for Place {
    fn default() -> Self {
        let at = |value, response, damping| Spring::new(value, response, damping);
        Self {
            x: at(0.0, 0.5, 0.8),
            line: at(0.0, 0.5, 0.8),
            from_bottom: false,
            grab: (at(0.0, 0.28, 0.9), at(0.0, 0.28, 0.9)),
            held: false,
            docked: at(0.0, 0.24, 1.0),
            pop: at(1.0, 0.34, 0.5),
            stretch: at(0.0, 0.32, 0.36),
        }
    }
}

impl Place {
    pub fn x(&self) -> f64 {
        self.x.value + self.grab.0.value
    }

    /// Where its top is, when it's this high.
    pub fn top(&self, height: f64) -> f64 {
        self.line.value + self.grab.1.value - if self.from_bottom { height } else { 0.0 }
    }

    /// Changes which edge it grows from. It stays where it is.
    fn turn(&mut self, from_bottom: bool, height: f64) {
        if self.from_bottom != from_bottom {
            let more = if from_bottom { height } else { -height };
            self.line.value += more;
            self.line.target += more;
            self.from_bottom = from_bottom;
        }
    }

    /// Sends it to its place, unless it's being carried.
    pub fn go(&mut self, x: f64, line: f64, from_bottom: bool, docked: bool, height: f64) {
        if self.held {
            return;
        }
        self.turn(from_bottom, height);
        if (self.x.target, self.line.target) != (x, line) {
            for spring in [&mut self.x, &mut self.line] {
                spring.configure(0.42, 0.8);
            }
        }
        (self.x.target, self.line.target, self.docked.target) = (x, line, f64::from(docked));
    }

    /// Moves along with the taskbar it's in.
    pub fn ride(&mut self, down: f64) {
        self.line.value += down;
        self.line.target += down;
    }

    /// Keeps up with a taskbar that slides under it.
    pub fn hurry(&mut self) {
        if !self.held {
            self.line.configure(0.22, 0.9);
        }
    }

    /// `lively` pops up as it's picked up.
    /// `middle` is where it's seen, which near the screen's sides isn't quite where it would like to be.
    pub fn pick_up(&mut self, pointer: (f64, f64), middle: (f64, f64), height: f64, lively: bool) {
        let line = pointer.1 + if self.from_bottom { height } else { -height } / 2.0;
        for (spring, at) in [(&mut self.x, pointer.0), (&mut self.line, line)] {
            spring.configure(0.07, 1.0);
            spring.snap(at);
        }
        for (spring, off) in [(&mut self.grab.0, middle.0 - pointer.0), (&mut self.grab.1, middle.1 - pointer.1)] {
            spring.snap(off);
            spring.target = 0.0;
        }
        self.held = true;
        self.docked.target = 0.0;
        self.pop.target = if lively { 1.08 } else { 1.0 };
    }

    /// Follows the pointer, all of it on the screen.
    pub fn carry(&mut self, pointer: (f64, f64), screen: (f64, f64), height: f64, scale: f64, lively: bool) {
        let from_bottom = pointer.1 > screen.1 / 2.0;
        self.turn(from_bottom, height);
        let top = (pointer.1 - height / 2.0).clamp(0.0, (screen.1 - height).max(0.0));
        self.line.target = top + if from_bottom { height } else { 0.0 };
        self.x.target = near_middle(pointer.0.clamp(0.0, screen.0), screen.0, scale);
        self.stretch.target = if lively { (self.x.velocity.abs() / scale / 18_000.0).min(0.1) } else { 0.0 };
    }

    /// Lets go. Returns where along the edge, as a share of the screen's width.
    pub fn drop(&mut self, width: f64, lively: bool) -> f64 {
        self.held = false;
        self.pop.target = 1.0;
        self.stretch.target = 0.0;
        if lively {
            self.stretch.velocity += 1.2;
        }
        // It doesn't carry on past where it was let go.
        self.x.velocity *= 0.15;
        self.line.velocity *= 0.3;
        (self.x.target / width.max(1.0)).clamp(0.0, 1.0)
    }

    pub fn step(&mut self, dt: f64) {
        self.springs().for_each(|s| s.step(dt));
    }

    pub fn finish(&mut self) {
        self.springs().for_each(|s| s.snap(s.target));
    }

    pub fn moving(&mut self) -> bool {
        self.held || self.springs().any(|s| !s.settled())
    }

    fn springs(&mut self) -> impl Iterator<Item = &mut Spring> {
        let grab = [&mut self.grab.0, &mut self.grab.1];
        [&mut self.x, &mut self.line, &mut self.docked, &mut self.pop, &mut self.stretch].into_iter().chain(grab)
    }
}

fn near_middle(x: f64, width: f64, scale: f64) -> f64 {
    if (x - width / 2.0).abs() < NEAR_MIDDLE * scale { width / 2.0 } else { x }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (f64, f64) = (1920.0, 1080.0);

    #[test]
    fn let_go_it_belongs_to_the_nearest_edge_or_the_taskbar_under_it() {
        let at = |y, taskbar| Edge::at(y, 1080.0, taskbar);
        assert_eq!((at(100.0, None), at(541.0, None), at(1079.0, None)), (Edge::Top, Edge::Bottom, Edge::Bottom));
        assert_eq!((at(1019.0, Some(1020.0)), at(1020.0, Some(1020.0))), (Edge::Bottom, Edge::Taskbar));
    }

    #[test]
    fn in_the_taskbar_it_keeps_off_the_buttons_and_shrinks_to_fit() {
        let bar = (1920.0, 48.0);
        // Widgets at the left, apps in the middle, the clock at the right.
        let buttons = group(vec![(1700.0, 1910.0), (0.0, 120.0), (700.0, 744.0), (748.0, 1200.0)]);
        assert_eq!(buttons, [(0.0, 120.0), (700.0, 1200.0), (1700.0, 1910.0)]);
        let fit_at = |look, x| fit(look, x, &buttons, bar, 1.0);
        // On a free place it stays there; over the apps it goes beside them.
        assert_eq!(fit_at(Surface::Music, 400.0), Some((Surface::MusicControls, 400.0)));
        assert_eq!(fit_at(Surface::Music, 730.0), Some((Surface::MusicControls, 700.0 - 6.0 - 118.0)));
        assert_eq!(fit_at(Surface::Music, 1919.0), Some((Surface::MusicControls, 1700.0 - 6.0 - 118.0)));
        // A full taskbar.
        let full = |gap: f64, look| fit(look, 900.0, &[(0.0, 900.0), (900.0 + gap, 1920.0)], bar, 1.0).map(|f| f.0);
        assert_eq!(full(260.0, Surface::Clock), Some(Surface::Clock));
        assert_eq!(full(130.0, Surface::Clock), Some(Surface::SmallClock));
        assert_eq!(full(124.0, Surface::Clock), Some(Surface::SmallClock));
        assert_eq!(full(123.0, Surface::Clock), None);
        assert_eq!(full(60.0, Surface::Clock), None);
        assert_eq!(full(248.0, Surface::Music), Some(Surface::MusicControls));
        assert_eq!(full(247.0, Surface::Music), Some(Surface::SmallMusic));
        assert_eq!(full(130.0, Surface::Music), Some(Surface::SmallMusic));
        assert_eq!(full(130.0, Surface::LineMusic), Some(Surface::SmallMusic));
        assert_eq!(full(100.0, Surface::TinyMusic), Some(Surface::TinyMusic));
        assert_eq!(full(60.0, Surface::DiscMusic), Some(Surface::DiscMusic));
        assert_eq!((full(60.0, Surface::Music), full(20.0, Surface::Circle)), (None, None));
        // A low taskbar has no room for the high looks, and cards never go in it.
        assert_eq!(fit(Surface::Clock, 400.0, &buttons, (1920.0, 32.0), 1.0).map(|f| f.0), Some(Surface::SmallClock));
        assert_eq!(fit_at(Surface::MusicCard, 400.0), None);
    }

    #[test]
    fn in_the_taskbar_it_rests_as_the_clock_with_the_weather() {
        for idle in [Surface::Clock, Surface::TinyClock, Surface::Circle] {
            assert_eq!(resting(Edge::Taskbar, idle, false), (Surface::Clock, true));
            assert_eq!(resting(Edge::Top, idle, false), (idle, false));
        }
        assert_eq!(resting(Edge::Taskbar, Surface::Hidden, false), (Surface::Hidden, false));
        assert_eq!(resting(Edge::Bottom, Surface::Clock, true), (Surface::Clock, true));
    }

    #[test]
    fn carried_it_ends_up_under_the_pointer_and_let_go_it_glides_to_its_edge() {
        let mut place = Place::default();
        place.go(300.0, 10.0, false, false, 40.0);
        place.finish();
        // Held near its left end, nothing jumps.
        place.pick_up((250.0, 20.0), (300.0, 30.0), 40.0, true);
        assert_eq!((place.x(), place.top(40.0)), (300.0, 10.0));
        let carry = |place: &mut Place, pointer| (0..120).for_each(|_| {
            place.carry(pointer, SCREEN, 40.0, 1.0, true);
            place.step(1.0 / 60.0);
        });
        carry(&mut place, (700.0, 900.0));
        assert!((place.x() - 700.0).abs() < 0.1 && (place.top(40.0) - 880.0).abs() < 0.1);
        assert!(place.from_bottom && place.moving());
        // Never off the screen, and the middle holds on to it.
        carry(&mut place, (950.0, 1079.0));
        assert!((place.x() - 960.0).abs() < 0.1 && (place.top(40.0) - 1040.0).abs() < 0.1);
        let before = place.top(40.0);
        assert_eq!(place.drop(1920.0, true), 0.5);
        place.go(960.0, 10.0, false, false, 40.0);
        assert!((place.top(40.0) - before).abs() < 0.001);
        (0..600).for_each(|_| place.step(1.0 / 60.0));
        assert_eq!((place.x(), place.top(40.0), place.pop.value, place.moving()), (960.0, 10.0, 1.0, false));
    }
}
