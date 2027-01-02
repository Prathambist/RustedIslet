use crate::spring::Spring;
use crate::state::Surface;

/// How the island moves between shapes: the old content goes, the shape changes, then the new
/// content arrives near the end.
pub struct Motion {
    pub shape: Surface,
    /// Multiplies how long each change takes, from the performance mode.
    pub quick: f64,
    pub width: Spring,
    pub height: Spring,
    /// How much higher the music card is, with lyrics on it.
    pub room: Spring,
    /// How much higher either card is, for the timer at its bottom.
    pub timer_room: Spring,
    /// The same two, for when a card next opens.
    wanted: (f64, f64),
    /// How wide the notice is, for its words.
    notice: f64,
    fades: [Spring; Surface::ALL.len()],
    behind: Spring,
    behind_card: Spring,
    from: (f64, f64),
}

impl Motion {
    pub fn new(shape: Surface, quick: f64) -> Self {
        let (width, height) = shape.size();
        Self {
            shape,
            quick,
            width: Spring::new(width, 1.0, 1.0),
            height: Spring::new(height, 1.0, 1.0),
            room: Spring::new(0.0, 1.0, 1.0),
            timer_room: Spring::new(0.0, 1.0, 1.0),
            wanted: (0.0, 0.0),
            notice: Surface::Notice.size().0,
            fades: Surface::ALL.map(|s| Spring::new(f64::from(s == shape), 0.2, 1.0)),
            behind: Spring::new(f64::from(has_picture(shape)), 0.2, 1.0),
            behind_card: Spring::new(f64::from(shape == Surface::ClockCard), 0.3, 1.0),
            from: (width, height),
        }
    }

    /// With `animate` off, as set in Windows, the shape jumps and only the content fades.
    pub fn change(&mut self, to: Surface, animate: bool) {
        if to == self.shape {
            return;
        }
        // Opening swells a little past its size; closing hardly does.
        let (response, damping) = match (self.shape, to) {
            (_, to) if to.is_card() => (0.42, 0.78),
            (from, _) if from.is_card() => (0.33, 0.9),
            _ => (0.29, 0.82),
        };
        self.shape = to;
        self.from = (self.width.value, self.height.value);
        if to.is_card() {
            self.room.snap(self.wanted.0);
            self.timer_room.snap(self.wanted.1);
        }
        let (width, height) = self.size_of(to);
        for (spring, target) in [(&mut self.width, width), (&mut self.height, height)] {
            spring.configure(response * self.quick, damping);
            spring.target = target;
            if !animate {
                spring.snap(target);
            }
        }
        for (fade, surface) in self.fades.iter_mut().zip(Surface::ALL) {
            let arriving = surface == to;
            fade.target = f64::from(arriving);
            fade.configure(if !arriving { 0.1 } else if to.is_card() { 0.3 } else { 0.2 }, 1.0);
        }
        self.behind.target = f64::from(has_picture(to));
        // Any other shape leaves the picture as it is while it fades out.
        if has_picture(to) {
            self.behind_card.target = f64::from(to == Surface::ClockCard);
            // Nothing shows yet, so there's no picture to turn from.
            if self.behind.value < 0.003 {
                self.behind_card.snap(self.behind_card.target);
            }
        }
    }

    /// A shape's size, with room on the cards for what they have now.
    pub fn size_of(&self, surface: Surface) -> (f64, f64) {
        let (mut width, height) = surface.size();
        if surface == Surface::Notice {
            width = self.notice;
        }
        let more = match surface {
            Surface::MusicCard => self.room.value + self.timer_room.value,
            Surface::ClockCard => self.timer_room.value,
            _ => 0.0,
        };
        (width, height + more)
    }

    /// Sets how wide the notice is. Now, if it shows.
    pub fn widen(&mut self, width: f64, animate: bool) {
        self.notice = width;
        if self.shape != Surface::Notice {
            return;
        }
        // As on a card, what shows already stays while the shape changes.
        if self.reveal() > 0.99 {
            self.from = (width, self.height.target);
        }
        self.width.configure(0.29 * self.quick, 0.82);
        self.width.target = width;
        if !animate {
            self.width.snap(width);
        }
    }

    /// Makes room on the cards for lyrics, which only the music card has, and for the timer. Now, if
    /// one is open.
    pub fn make_room(&mut self, room: f64, timer: f64, animate: bool) {
        if self.wanted == (room, timer) {
            return;
        }
        self.wanted = (room, timer);
        if !self.shape.is_card() || self.shape == Surface::Shelf {
            return;
        }
        let height = self.shape.size().1 + timer + if self.shape == Surface::MusicCard { room } else { 0.0 };
        // What's on the card already stays while it grows.
        if self.reveal() > 0.99 {
            self.from = (self.width.target, height);
        }
        for (spring, target) in [(&mut self.room, room), (&mut self.timer_room, timer), (&mut self.height, height)] {
            spring.configure(0.42 * self.quick, 0.78);
            spring.target = target;
            if !animate {
                spring.snap(target);
            }
        }
    }

    pub fn step(&mut self, dt: f64) {
        self.springs_mut().for_each(|s| s.step(dt));
    }

    /// Jumps to the end of the change.
    pub fn finish(&mut self) {
        self.springs_mut().for_each(|s| s.snap(s.target));
    }

    pub fn moving(&self) -> bool {
        [&self.width, &self.height, &self.room, &self.timer_room, &self.behind, &self.behind_card]
            .into_iter()
            .chain(&self.fades)
            .any(|s| !s.settled())
    }

    /// How much of a shape's content shows, from 0 to 1.
    pub fn opacity(&self, surface: Surface) -> f64 {
        let fade = self.fades[surface as usize].value.clamp(0.0, 1.0);
        if surface == self.shape { fade * self.reveal() } else { fade }
    }

    /// How much the pictures behind the clock show, from 0 to 1: all of the time between the pill and the open card.
    pub fn behind(&self) -> f64 {
        self.behind.value.clamp(0.0, 1.0)
    }

    /// How far that has turned from the pill's picture (0) into the card's (1).
    pub fn behind_card(&self) -> f64 {
        self.behind_card.value.clamp(0.0, 1.0)
    }

    fn springs_mut(&mut self) -> impl Iterator<Item = &mut Spring> {
        [&mut self.width, &mut self.height, &mut self.room, &mut self.timer_room, &mut self.behind, &mut self.behind_card]
            .into_iter()
            .chain(&mut self.fades)
    }

    /// 0 while the shape has far to go, 1 near the end.
    fn reveal(&self) -> f64 {
        let farthest = |w: f64, h: f64| (self.width.target - w).abs().max((self.height.target - h).abs());
        let span = farthest(self.from.0, self.from.1);
        if span < 24.0 {
            return 1.0; // too small a change to stage
        }
        let progress = 1.0 - farthest(self.width.value, self.height.value) / span;
        let t = ((progress - 0.45) / 0.45).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
}

/// Whether a shape has a picture behind its clock.
fn has_picture(shape: Surface) -> bool {
    matches!(shape, Surface::Clock | Surface::ClockCard)
}

/// A capsule when small, opening into a rounded card.
pub fn corner_radius(width: f64, height: f64) -> f64 {
    (height / 2.0).min(19.0 + (height - 38.0) * 0.16).clamp(0.0, width.min(height).max(0.0) / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(motion: &mut Motion, frames: usize) {
        (0..frames).for_each(|_| motion.step(1.0 / 60.0));
    }

    #[test]
    fn content_waits_for_the_shape_then_shows_fully() {
        let mut motion = Motion::new(Surface::Clock, 0.85);
        assert_eq!(motion.opacity(Surface::Clock), 1.0);
        motion.change(Surface::ClockCard, true);
        run(&mut motion, 3);
        assert_eq!(motion.opacity(Surface::ClockCard), 0.0);
        run(&mut motion, 120);
        assert!(!motion.moving());
        assert_eq!((motion.width.value, motion.height.value), (400.0, 150.0));
        assert_eq!(motion.opacity(Surface::ClockCard), 1.0);
        assert_eq!(motion.opacity(Surface::Clock), 0.0);
    }

    #[test]
    fn turning_back_midway_keeps_its_speed_and_ends_where_it_began() {
        let mut motion = Motion::new(Surface::TinyClock, 0.85);
        motion.change(Surface::ClockCard, true);
        run(&mut motion, 6);
        let speed = motion.width.velocity;
        assert!(speed > 0.0);
        motion.change(Surface::TinyClock, true);
        assert_eq!(motion.width.velocity, speed);
        run(&mut motion, 180);
        assert!(!motion.moving());
        assert_eq!((motion.width.value, motion.height.value), (64.0, 24.0));
        assert_eq!(motion.opacity(Surface::TinyClock), 1.0);
    }

    #[test]
    fn with_animations_off_only_the_content_moves() {
        let mut motion = Motion::new(Surface::Circle, 0.85);
        motion.change(Surface::ClockCard, false);
        assert_eq!((motion.width.value, motion.height.value), (400.0, 150.0));
        assert!(motion.moving());
        run(&mut motion, 120);
        assert_eq!(motion.opacity(Surface::ClockCard), 1.0);
    }

    #[test]
    fn the_open_card_grows_for_lyrics_and_keeps_showing_what_it_has() {
        let mut motion = Motion::new(Surface::Clock, 0.85);
        motion.change(Surface::MusicCard, true);
        run(&mut motion, 180);
        assert_eq!(motion.height.value, 172.0);
        motion.make_room(94.0, 0.0, true);
        for _ in 0..180 {
            run(&mut motion, 1);
            assert_eq!(motion.opacity(Surface::MusicCard), 1.0);
        }
        assert_eq!((motion.height.value, motion.room.value), (266.0, 94.0));
        // Closed, the room waits for the next opening, and is there from its start.
        motion.change(Surface::Clock, true);
        motion.make_room(48.0, 44.0, true);
        run(&mut motion, 180);
        assert_eq!((motion.height.value, motion.room.value), (38.0, 94.0));
        motion.change(Surface::MusicCard, true);
        assert_eq!((motion.room.value, motion.height.target), (48.0, 264.0));
        // The clock's card has the timer too, but no lyrics.
        motion.change(Surface::ClockCard, true);
        run(&mut motion, 180);
        assert_eq!((motion.height.value, motion.size_of(Surface::ClockCard).1), (194.0, 194.0));
        motion.make_room(48.0, 0.0, true);
        run(&mut motion, 180);
        assert_eq!(motion.height.value, 150.0);
    }

    #[test]
    fn a_notice_takes_the_width_of_its_words_and_keeps_showing_when_the_next_differs() {
        let mut motion = Motion::new(Surface::Clock, 0.85);
        motion.widen(250.0, true);
        assert_eq!(motion.width.target, 210.0);
        motion.change(Surface::Notice, true);
        run(&mut motion, 180);
        assert_eq!(motion.width.value, 250.0);
        motion.widen(340.0, true);
        for _ in 0..180 {
            run(&mut motion, 1);
            assert_eq!(motion.opacity(Surface::Notice), 1.0);
        }
        assert_eq!((motion.width.value, motion.size_of(Surface::Notice)), (340.0, (340.0, 54.0)));
    }

    #[test]
    fn finishing_lands_on_the_new_shape() {
        let mut motion = Motion::new(Surface::Clock, 0.85);
        motion.change(Surface::ClockCard, true);
        run(&mut motion, 3);
        motion.finish();
        assert!(!motion.moving());
        assert_eq!((motion.width.value, motion.height.value), (400.0, 150.0));
        assert_eq!((motion.opacity(Surface::ClockCard), motion.opacity(Surface::Clock)), (1.0, 0.0));
    }

    #[test]
    fn the_picture_stays_between_the_pill_and_the_card() {
        let mut motion = Motion::new(Surface::Clock, 0.85);
        assert_eq!((motion.behind(), motion.behind_card()), (1.0, 0.0));
        // Opens, turns back midway, then opens and closes fully.
        for (to, frames) in [(Surface::ClockCard, 6), (Surface::Clock, 6), (Surface::ClockCard, 120), (Surface::Clock, 120)] {
            let before = motion.behind_card();
            motion.change(to, true);
            assert_eq!(motion.behind_card(), before);
            for _ in 0..frames {
                run(&mut motion, 1);
                assert_eq!(motion.behind(), 1.0);
            }
            if frames == 6 {
                assert!(motion.behind_card() > 0.0 && motion.behind_card() < 1.0);
            } else {
                assert!(!motion.moving());
                assert_eq!(motion.behind_card(), f64::from(to == Surface::ClockCard));
            }
        }
    }

    #[test]
    fn the_picture_only_turns_while_it_shows() {
        let mut motion = Motion::new(Surface::Music, 0.85);
        assert_eq!(motion.behind(), 0.0);
        motion.change(Surface::ClockCard, false);
        assert_eq!((motion.behind(), motion.behind_card()), (0.0, 1.0));
        run(&mut motion, 120);
        assert!(!motion.moving());
        assert_eq!(motion.behind(), 1.0);
        // The card's picture fades out as it is, and is still there to turn from if the pill comes soon.
        motion.change(Surface::Music, true);
        run(&mut motion, 4);
        assert!(motion.behind() > 0.0 && motion.behind() < 1.0);
        motion.change(Surface::Clock, true);
        assert_eq!(motion.behind_card(), 1.0);
        motion.change(Surface::Music, true);
        motion.finish();
        assert_eq!(motion.behind(), 0.0);
        motion.change(Surface::ClockCard, true);
        assert_eq!(motion.behind_card(), 1.0);
    }
}
