//! The pocket: a small button beside the island for what was just copied or captured, and the little
//! window it opens. Here is where things go, in units, and when it's over.

use crate::dock::Span;
use std::time::Duration;

/// How long the button stays after the last copy or screenshot.
pub const STAYS: Duration = Duration::from_secs(120);

pub const WIDTH: f64 = 264.0;
pub const PAD: f64 = 12.0;
/// The row with both tabs, and the search under it.
pub const TABS: f64 = 28.0;
pub const SEARCH: f64 = 28.0;
/// Between the rows, and between pictures.
pub const GAP: f64 = 8.0;
/// A picture's width and height, which suit a screen. Two by two fill the window.
pub const PICTURE: (f64, f64) = ((WIDTH - 2.0 * PAD - GAP) / 2.0, 84.0);
pub const TEXT: f64 = 28.0;
/// The corners of pictures and of the rows of text.
pub const CORNER: f64 = 8.0;
/// Where the pictures start, and the texts, and where both end.
pub const PICTURES_TOP: f64 = PAD + TABS + GAP;
pub const TEXTS_TOP: f64 = PICTURES_TOP + SEARCH + GAP;
pub const BOTTOM: f64 = TEXTS_TOP + 5.0 * TEXT;
/// The button under them that clears the tab.
pub const CLEAR: f64 = 26.0;

/// Left, top, width and height.
pub type Area = (f64, f64, f64, f64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Screens,
    Clips,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Tab(Tab),
    Search,
    Clear,
    Picture(usize),
    Text(usize),
}

/// What the window shows: one tab, how much is on it, and how far that is scrolled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shows {
    pub tab: Tab,
    pub count: usize,
    pub scroll: f64,
}

impl Shows {
    /// The same whatever it shows, so changing tabs moves nothing.
    pub fn size(self) -> (f64, f64) {
        (WIDTH, BOTTOM + GAP + CLEAR + PAD)
    }

    /// Where what scrolls starts.
    pub fn top(self) -> f64 {
        if self.tab == Tab::Screens { PICTURES_TOP } else { TEXTS_TOP }
    }

    /// Where it is, or would be if there were that many.
    pub fn area(self, part: Part) -> Area {
        let wide = WIDTH - 2.0 * PAD;
        match part {
            Part::Tab(tab) => (PAD + if tab == Tab::Clips { wide / 2.0 } else { 0.0 }, PAD, wide / 2.0, TABS),
            Part::Search => (PAD, PICTURES_TOP, wide, SEARCH),
            Part::Clear => (PAD, BOTTOM + GAP, wide, CLEAR),
            Part::Picture(i) => {
                let (w, h) = PICTURE;
                (PAD + (i % 2) as f64 * (w + GAP), PICTURES_TOP + (i / 2) as f64 * (h + GAP) - self.scroll, w, h)
            }
            Part::Text(i) => (PAD, TEXTS_TOP + i as f64 * TEXT - self.scroll, wide, TEXT),
        }
    }

    /// The most it can scroll.
    pub fn farthest(self) -> f64 {
        let high = match self.tab {
            Tab::Screens => self.count.div_ceil(2) as f64 * (PICTURE.1 + GAP) - GAP,
            Tab::Clips => self.count as f64 * TEXT,
        };
        (high - (BOTTOM - self.top())).max(0.0)
    }

    /// The scroll nearest to this one with all of that row or picture in sight.
    pub fn scrolled_to(self, i: usize) -> f64 {
        let part = if self.tab == Tab::Screens { Part::Picture(i) } else { Part::Text(i) };
        let (_, top, _, h) = Shows { scroll: 0.0, ..self }.area(part);
        self.scroll.max(top + h - BOTTOM).min(top - self.top()).clamp(0.0, self.farthest())
    }

    pub fn under(self, x: f64, y: f64) -> Option<Part> {
        let on = |&part: &Part| {
            let (left, top, w, h) = self.area(part);
            (left..left + w).contains(&x) && (top..top + h).contains(&y)
        };
        let tabs = [Tab::Screens, Tab::Clips].map(Part::Tab).into_iter();
        let fixed = tabs.chain((self.tab == Tab::Clips).then_some(Part::Search)).chain((self.count > 0).then_some(Part::Clear)).find(on);
        // What's scrolled out of sight is under the rest.
        let scrolls = (self.top()..BOTTOM).contains(&y);
        let mut all = (0..self.count).map(if self.tab == Tab::Screens { Part::Picture } else { Part::Text });
        fixed.or_else(|| all.find(on).filter(|_| scrolls))
    }
}

/// Where an arrow key takes the choice among `count`: `by` is 1 to the next one, or a whole row's worth.
/// It stops at the ends, and with none chosen the first one is.
pub fn chosen_after(chosen: Option<usize>, by: isize, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let Some(at) = chosen.map(|at| at.min(last)) else { return Some(0) };
    let (to, row) = (at.checked_add_signed(by), by.unsigned_abs().max(1));
    Some(match to {
        None => at,
        Some(to) if to <= last => to,
        // The last row is shorter: down still gets there.
        Some(_) if last / row > at / row => last,
        Some(_) => at,
    })
}

/// Where the button's middle goes: right of the island if there's room, or else left. `None` if neither.
/// In pixels, like everything below. `taken` are the taskbar's buttons.
pub fn beside(own: Span, taken: &[Span], screen: f64, size: f64, gap: f64) -> Option<f64> {
    let free = |middle: &f64| {
        // With the gap on both sides of it.
        let (from, to) = (middle - size / 2.0 - gap, middle + size / 2.0 + gap);
        from >= 0.0 && to <= screen && taken.iter().all(|t| t.1 <= from || t.0 >= to)
    };
    [own.1 + gap + size / 2.0, own.0 - gap - size / 2.0].into_iter().find(free)
}

/// The window's left and top for a button there, and whether it's above it.
pub fn window_at(button: (f64, f64), size: f64, window: (f64, f64), screen: (f64, f64), gap: f64) -> (f64, f64, bool) {
    let above = button.1 > screen.1 / 2.0;
    let away = size / 2.0 + gap;
    let top = if above { button.1 - away - window.1 } else { button.1 + away };
    // Not `clamp`, which panics when the window is larger than the screen.
    let on_screen = |at: f64, window: f64, screen: f64| at.min(screen - window - gap).max(gap);
    (on_screen(button.0 - window.0 / 2.0, window.0, screen.0), on_screen(top, window.1, screen.1), above)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shows(tab: Tab, count: usize, scroll: f64) -> Shows {
        Shows { tab, count, scroll }
    }

    fn middle((x, y, w, h): Area) -> (f64, f64) {
        (x + w / 2.0, y + h / 2.0)
    }

    #[test]
    fn only_the_open_tab_is_under_the_pointer() {
        let (screens, clips) = (shows(Tab::Screens, 3, 0.0), shows(Tab::Clips, 9, 0.0));
        let under = |s: Shows, part| {
            let (x, y) = middle(s.area(part));
            s.under(x, y)
        };
        for part in [Part::Tab(Tab::Screens), Part::Tab(Tab::Clips), Part::Picture(0), Part::Picture(2)] {
            assert_eq!(under(screens, part), Some(part));
        }
        for part in [Part::Tab(Tab::Screens), Part::Search, Part::Text(0), Part::Text(4)] {
            assert_eq!(under(clips, part), Some(part));
        }
        assert_eq!((under(clips, Part::Clear), under(shows(Tab::Clips, 0, 0.0), Part::Clear)), (Some(Part::Clear), None));
        // No fourth picture, no search among pictures, and no sixth text, as the button is there.
        assert_eq!((under(screens, Part::Picture(3)), under(screens, Part::Search)), (None, None));
        assert_eq!((under(clips, Part::Text(5)), clips.under(-1.0, 50.0)), (Some(Part::Clear), None));
    }

    #[test]
    fn it_scrolls_to_its_last_row_and_no_further() {
        for (tab, few, many, last) in [(Tab::Screens, 4, 19, Part::Picture(18)), (Tab::Clips, 5, 40, Part::Text(39))] {
            assert_eq!((shows(tab, 0, 0.0).farthest(), shows(tab, few, 0.0).farthest()), (0.0, 0.0));
            let far = shows(tab, many, 0.0).farthest();
            let end = shows(tab, many, far);
            let (_, top, _, h) = end.area(last);
            assert_eq!(top + h, BOTTOM);
            let (x, y) = middle(end.area(last));
            assert_eq!(end.under(x, y), Some(last));
        }
        // A row that went up under the search is out of reach.
        let part_way = shows(Tab::Clips, 40, 14.0);
        assert_eq!(part_way.under(50.0, TEXTS_TOP - 1.0), None);
        assert_eq!(part_way.under(50.0, TEXTS_TOP + 1.0), Some(Part::Text(0)));
    }

    #[test]
    fn arrows_move_the_choice_and_stop_at_the_ends() {
        let after = |at, by| chosen_after(at, by, 5);
        assert_eq!((chosen_after(None, 1, 0), chosen_after(Some(3), 1, 0)), (None, None));
        assert_eq!((after(None, 1), after(None, -1), after(None, 2)), (Some(0), Some(0), Some(0)));
        assert_eq!((after(Some(0), -1), after(Some(0), 1), after(Some(4), 1)), (Some(0), Some(1), Some(4)));
        // Two across: a row up or down, and from beside the last row's only one down to it.
        assert_eq!((after(Some(1), -2), after(Some(3), -2), after(Some(1), 2)), (Some(1), Some(1), Some(3)));
        assert_eq!((after(Some(3), 2), after(Some(4), 2), after(Some(2), 2)), (Some(4), Some(4), Some(4)));
    }

    #[test]
    fn the_chosen_one_is_scrolled_into_sight() {
        let clips = shows(Tab::Clips, 40, 0.0);
        assert_eq!((clips.scrolled_to(0), clips.scrolled_to(4), clips.scrolled_to(5)), (0.0, 0.0, TEXT));
        let down = shows(Tab::Clips, 40, 10.0 * TEXT);
        assert_eq!((down.scrolled_to(12), down.scrolled_to(3)), (10.0 * TEXT, 3.0 * TEXT));
        assert_eq!(down.scrolled_to(39), down.farthest());
        let screens = shows(Tab::Screens, 9, 0.0);
        assert_eq!((screens.scrolled_to(3), screens.scrolled_to(4)), (0.0, PICTURE.1 + GAP));
        assert_eq!(screens.scrolled_to(8), screens.farthest());
    }

    #[test]
    fn the_button_goes_right_of_the_island_or_else_left() {
        let at = |own, taken: &[Span]| beside(own, taken, 1000.0, 30.0, 6.0);
        let own = (400.0, 600.0);
        assert_eq!(at(own, &[]), Some(621.0));
        // Just enough room, then a pixel too little.
        assert_eq!(at(own, &[(642.0, 700.0), (0.0, 300.0)]), Some(621.0));
        assert_eq!(at(own, &[(641.0, 700.0), (0.0, 358.0)]), Some(379.0));
        // Never further along, and in any order, one over another.
        assert_eq!(at(own, &[(900.0, 950.0), (610.0, 620.0), (605.0, 800.0), (350.0, 380.0), (0.0, 390.0)]), None);
        // The screen's ends.
        assert_eq!((at((758.0, 958.0), &[]), at((759.0, 959.0), &[])), (Some(979.0), Some(738.0)));
        assert_eq!((at((41.0, 990.0), &[]), at((42.0, 990.0), &[])), (None, Some(21.0)));
    }

    #[test]
    fn the_window_opens_over_or_under_its_button_and_stays_on_the_screen() {
        let at = |button, window| window_at(button, 30.0, window, (1920.0, 1080.0), 6.0);
        let window = (264.0, 246.0);
        assert_eq!(at((960.0, 1050.0), window), (828.0, 783.0, true));
        assert_eq!(at((960.0, 30.0), window), (828.0, 51.0, false));
        assert_eq!((at((20.0, 30.0), window).0, at((1900.0, 30.0), window).0), (6.0, 1650.0));
        // Larger than the screen, it starts at its top left.
        assert_eq!(at((960.0, 1050.0), (3000.0, 2000.0)), (6.0, 6.0, true));
    }
}
