//! How the pocket's button and window pop in and out: the way Smooth's icons and panels do.

use crate::smooth::ease;
use crate::spring::Spring;
use std::f64::consts::TAU;

/// The numbers are Smooth's at its ordinary speed: how fast a spring is, and its damping.
type Feel = (f64, f64);
/// Something small arrives or is let go.
const BOUNCE: Feel = (25.0, 0.42);
/// It gives way under the finger.
const GIVE: Feel = (32.0, 1.0);
/// It rises towards the pointer.
const FOLLOW: Feel = (22.0, 0.82);
/// A panel opens, or a pill moves over for one.
const PANEL: Feel = (15.0, 0.78);
/// A panel goes back into its pill. That never swings.
const RETREAT: Feel = (19.0, 1.0);

/// Sizes in percent, as springs stop when they're within 0.01.
const BUTTON_FROM: f64 = 35.0;
const BUTTON_TO: f64 = 40.0;
const PRESSED: f64 = 80.0;
/// Units it rises under the pointer.
const LIFT: f64 = 3.0;
/// The window starts as large as the button and right on top of it: 40 of its 264 units, and the
/// button and a gap of 8 away.
const WINDOW_FROM: f64 = 15.0;
const WINDOW_AWAY: f64 = 48.0;

/// Seconds to fade in, and to go.
const FADE_IN: f64 = 0.15;
const BUTTON_OUT: f64 = 0.14;
/// Smooth fades a panel until it's within a pixel of its pill, which takes this long at our size.
const WINDOW_OUT: f64 = 0.4;

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Gone,
    /// On its way in, or there.
    In,
    Out,
}

pub struct Pop {
    way: Way,
    window: bool,
    size: Spring,
    /// What a press does to the size.
    give: Spring,
    lift: Spring,
    /// The fade: from which opacity, and for how long already.
    from: f64,
    faded: f64,
    /// The size it had when it began to leave.
    left: f64,
}

impl Pop {
    fn new(window: bool) -> Self {
        let at = |value| Spring::new(value, 1.0, 1.0);
        Self { way: Way::Gone, window, size: at(100.0), give: at(100.0), lift: at(0.0), from: 0.0, faded: 0.0, left: 100.0 }
    }

    /// The button, not there yet.
    pub fn button() -> Self {
        Self::new(false)
    }

    /// The window it opens, not there yet. It has no hover or press of its own.
    pub fn window() -> Self {
        Self::new(true)
    }

    /// Doing it again changes nothing. On its way out, it turns round where it is.
    pub fn enter(&mut self) {
        if self.way == Way::In {
            return;
        }
        if self.way == Way::Gone {
            self.size.snap(if self.window { WINDOW_FROM } else { BUTTON_FROM });
        }
        (self.from, self.way, self.faded) = (self.opacity(), Way::In, 0.0);
        head(&mut self.size, 100.0, if self.window { PANEL } else { BOUNCE });
    }

    pub fn leave(&mut self) {
        if self.way != Way::In {
            return;
        }
        // Nothing of it was seen yet.
        if self.opacity() == 0.0 {
            return self.stow();
        }
        (self.from, self.way, self.faded, self.left) = (self.opacity(), Way::Out, 0.0, self.size.value);
        if self.window {
            head(&mut self.size, WINDOW_FROM, RETREAT);
        }
    }

    /// Out of sight at once, or fully there at once.
    pub fn stow(&mut self) {
        *self = Self::new(self.window);
    }

    pub fn rest(&mut self) {
        *self = Self { way: Way::In, faded: FADE_IN, ..Self::new(self.window) };
    }

    pub fn hover(&mut self, on: bool) {
        if self.way != Way::Gone && !self.window {
            head(&mut self.lift, if on { LIFT } else { 0.0 }, FOLLOW);
        }
    }

    pub fn press(&mut self, on: bool) {
        if self.way != Way::Gone && !self.window {
            let (to, feel) = if on { (PRESSED, GIVE) } else { (100.0, BOUNCE) };
            head(&mut self.give, to, feel);
        }
    }

    pub fn step(&mut self, dt: f64) {
        if self.way == Way::Gone || dt <= 0.0 {
            return;
        }
        self.faded += dt;
        if self.way == Way::Out && self.faded >= self.takes() {
            return self.stow();
        }
        for spring in [&mut self.size, &mut self.give, &mut self.lift] {
            spring.step(dt);
            if spring.settled() {
                spring.snap(spring.target);
            }
        }
        // The button shrinks along a curve. The spring is told the speed, in case it turns round.
        if self.way == Way::Out && !self.window {
            let at = |t: f64| self.left + (BUTTON_TO - self.left) * soft(t / BUTTON_OUT);
            let before = (self.faded - 0.001).max(0.0);
            (self.size.value, self.size.velocity) = (at(self.faded), (at(self.faded) - at(before)) / (self.faded - before));
        }
    }

    pub fn moving(&self) -> bool {
        match self.way {
            Way::Gone => false,
            Way::In => self.faded < FADE_IN || [&self.size, &self.give, &self.lift].iter().any(|s| !s.settled()),
            Way::Out => true,
        }
    }

    /// Nothing of it can be seen, and it isn't about to come either.
    pub fn gone(&self) -> bool {
        self.way == Way::Gone
    }

    /// Times its own size. Can go past 1.
    pub fn scale(&self) -> f64 {
        self.size.value / 100.0 * (self.give.value / 100.0)
    }

    pub fn opacity(&self) -> f64 {
        let to = match self.way {
            Way::Gone => return 0.0,
            Way::In => 1.0,
            Way::Out => 0.0,
        };
        self.from + (to - self.from) * soft(self.faded / self.takes())
    }

    /// How far it still is from its place, in units, on the side it comes from. Less than 0 when it
    /// goes past it, or rises under the pointer.
    pub fn away(&self) -> f64 {
        // The window's way and size have the same spring, so one tells the other.
        let way = if self.window { WINDOW_AWAY * (100.0 - self.size.value) / (100.0 - WINDOW_FROM) } else { 0.0 };
        way - self.lift.value
    }

    fn takes(&self) -> f64 {
        match self.way {
            Way::Out if self.window => WINDOW_OUT,
            Way::Out => BUTTON_OUT,
            _ => FADE_IN,
        }
    }
}

fn head(spring: &mut Spring, to: f64, (omega, damping): Feel) {
    spring.configure(TAU / omega, damping);
    spring.target = to;
}

/// Quick at first, with a long soft end.
fn soft(t: f64) -> f64 {
    ease(t, (0.16, 1.0), (0.3, 1.0))
}

/// Moves the button along when the island beside it grows or shrinks, in pixels.
pub fn slide() -> Spring {
    Spring::new(0.0, TAU / PANEL.0, PANEL.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f64 = 1.0 / 60.0;

    /// Where an exact spring from 1 to 0 is after `t` seconds.
    fn exact((omega, z): Feel, t: f64) -> f64 {
        let w = omega * (1.0 - z * z).sqrt();
        (-z * omega * t).exp() * ((w * t).cos() + z * omega / w * (w * t).sin())
    }

    fn state(pop: &Pop) -> [f64; 3] {
        [pop.scale(), pop.opacity(), pop.away()]
    }

    /// Steps until it stops, and gives every frame.
    fn run(pop: &mut Pop) -> Vec<[f64; 3]> {
        let mut frames = vec![];
        while pop.moving() {
            pop.step(FRAME);
            frames.push(state(pop));
            assert!((0.0..=1.0).contains(&pop.opacity()) && pop.scale() > 0.0, "{frames:?}");
            assert!(frames.len() < 120, "it never stops");
        }
        frames
    }

    fn both() -> [Pop; 2] {
        [Pop::button(), Pop::window()]
    }

    #[test]
    fn it_swings_in_like_smooths_own_springs() {
        for (mut pop, from, feel, highest) in [(Pop::button(), 0.35, BOUNCE, 1.152), (Pop::window(), 0.15, PANEL, 1.017)] {
            assert!(pop.gone() && !pop.moving() && pop.opacity() == 0.0);
            pop.enter();
            assert_eq!(pop.scale(), from);
            let frames = run(&mut pop);
            for (i, f) in frames.iter().enumerate() {
                let e = 1.0 - (1.0 - from) * exact(feel, (i + 1) as f64 * FRAME);
                assert!((f[0] - e).abs() < 0.03, "frame {i}: {} is not {e}", f[0]);
            }
            let peak = frames.iter().map(|f| f[0]).fold(0.0, f64::max);
            assert!((peak - highest).abs() < 0.015, "{peak}");
            assert_eq!(frames.last(), Some(&[1.0, 1.0, 0.0]));
            pop.enter();
            assert!(!pop.moving() && !pop.gone());
        }
    }

    #[test]
    fn it_leaves_without_a_swing_and_is_gone() {
        for (mut pop, small, frames) in [(Pop::button(), 0.4, 9), (Pop::window(), 0.15, 24)] {
            pop.rest();
            assert!(!pop.moving() && state(&pop) == [1.0, 1.0, 0.0]);
            pop.leave();
            let seen = run(&mut pop);
            assert!(seen.len().abs_diff(frames) <= 1, "{}", seen.len());
            let last = &seen[..seen.len() - 1];
            assert!(last.windows(2).all(|w| w[1][0] < w[0][0] && w[1][1] < w[0][1]), "{seen:?}");
            assert!((last[last.len() - 1][0] - small).abs() < 0.01, "{seen:?}");
            assert!(pop.gone() && pop.opacity() == 0.0);
            pop.leave();
            assert!(!pop.moving());
        }
    }

    #[test]
    fn it_turns_round_where_it_is_with_its_speed() {
        for mut pop in both() {
            // Also in the middle of the swing, and after a frame or two.
            for (coming, going) in [(1, 1), (3, 2), (8, 5), (40, 1), (40, 3)] {
                pop.stow();
                pop.enter();
                (0..coming).for_each(|_| pop.step(FRAME));
                let before = state(&pop);
                pop.leave();
                assert_eq!(state(&pop), before);
                (0..going).for_each(|_| pop.step(FRAME));
                let (before, speed) = (state(&pop), pop.size.velocity);
                pop.leave();
                assert_eq!(state(&pop), before);
                pop.enter();
                assert_eq!((state(&pop), pop.size.velocity), (before, speed));
                pop.step(0.0001);
                assert!((pop.scale() - before[0] - speed * 0.000001).abs() < 0.0001);
                assert_eq!(run(&mut pop).last(), Some(&[1.0, 1.0, 0.0]));
            }
            // Sent away before it was seen.
            pop.stow();
            pop.enter();
            pop.leave();
            assert!(pop.gone() && !pop.moving());
        }
    }

    #[test]
    fn it_gives_way_and_bounces_back_to_exactly_its_size() {
        let mut pop = Pop::button();
        pop.rest();
        pop.hover(true);
        pop.press(true);
        assert_eq!(run(&mut pop).last(), Some(&[0.8, 1.0, -LIFT]));
        pop.press(false);
        let peak = run(&mut pop).iter().map(|f| f[0]).fold(0.0, f64::max);
        assert!((peak - 1.047).abs() < 0.005, "{peak}");
        pop.hover(false);
        assert_eq!(run(&mut pop).last(), Some(&[1.0, 1.0, 0.0]));
        // A quick click while it's still coming.
        pop.stow();
        pop.press(true);
        assert!(!pop.moving());
        pop.enter();
        pop.press(true);
        (0..3).for_each(|_| pop.step(FRAME));
        assert!(pop.scale() < pop.size.value / 100.0);
        pop.press(false);
        assert_eq!(run(&mut pop).last(), Some(&[1.0, 1.0, 0.0]));
        // It can leave while it's held, and forgets that.
        pop.press(true);
        pop.hover(true);
        pop.leave();
        run(&mut pop);
        pop.enter();
        assert_eq!(run(&mut pop).last(), Some(&[1.0, 1.0, 0.0]));
    }

    #[test]
    fn the_window_comes_out_of_the_button() {
        let mut pop = Pop::window();
        pop.enter();
        assert_eq!(pop.away(), WINDOW_AWAY);
        // A little past its place, as the panel's spring does.
        let past = run(&mut pop).iter().map(|f| f[2]).fold(0.0, f64::min);
        assert!((-1.3..-0.5).contains(&past), "{past}");
        pop.hover(true);
        pop.press(true);
        assert!(!pop.moving());
    }
}
