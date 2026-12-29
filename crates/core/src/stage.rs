//! The lyric lines on the open card. Each has its own spring and starts a moment after the one
//! before it, so they ripple into place. From Islet's `MainWindow.Lyrics.cs`.

use crate::lyrics::{Line, line_at};
use crate::spring::Spring;

/// How lyrics show, from the performance mode and settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    None,
    /// Only the line being sung.
    Line,
    /// The lines around it too, with the sung part lit.
    Stage,
}

impl Style {
    /// How much higher the card is with lyrics on it.
    pub fn room(self) -> f64 {
        match self {
            Style::None => 0.0,
            Style::Line => 48.0,
            Style::Stage => 94.0,
        }
    }

    /// How high the lyrics themselves are.
    pub fn height(self) -> f64 {
        (self.room() - 10.0).max(0.0)
    }
}

const ROWS: usize = 6;
const ANCHOR: f64 = 22.0;
const GAP: f64 = 7.0;
/// Each line shows a touch early, so it lands as it's sung.
pub const LEAD: i64 = crate::playback::SECOND / 5;
/// How much later each line starts to move than the one nearer the middle, in seconds.
const RIPPLE: f64 = 0.035;

pub struct Row {
    pub line: Option<usize>,
    pub height: f64,
    /// Its top.
    pub y: Spring,
    /// From 0 to 1, as it becomes the line being sung.
    pub focus: Spring,
    delay: f64,
    goes_to: f64,
}

pub struct Stage {
    pub style: Style,
    pub rows: [Row; ROWS],
    /// Fades in when lyrics come.
    pub shown: Spring,
    /// The line in the middle, or `Some(None)` before the first.
    current: Option<Option<usize>>,
}

impl Stage {
    pub fn new(style: Style) -> Self {
        let row = || Row {
            line: None,
            height: 0.0,
            y: Spring::new(0.0, 0.62, 0.84),
            focus: Spring::new(0.0, 0.42, 1.0),
            delay: 0.0,
            goes_to: 0.0,
        };
        Self { style, rows: std::array::from_fn(|_| row()), shown: Spring::new(0.0, 0.3, 1.0), current: None }
    }

    /// Forgets where it was. The next lines are there at once.
    pub fn reset(&mut self) {
        self.current = None;
        self.shown.snap(0.0);
        self.rows.iter_mut().for_each(|r| r.line = None);
    }

    pub fn current(&self) -> Option<usize> {
        self.current.flatten()
    }

    /// Moves to the line sung at `time`. `measure` says how high a line is.
    pub fn follow(&mut self, lines: &[Line], time: i64, mut measure: impl FnMut(&Line) -> f64) {
        let current = line_at(lines, time);
        if self.current == Some(current) || lines.is_empty() {
            return;
        }
        let first = self.current.is_none();
        let forward = current > self.current();
        let middle = current.unwrap_or(0);
        let shown = match self.style {
            Style::Stage => middle.saturating_sub(1)..(middle.saturating_sub(1) + ROWS).min(lines.len()),
            _ => middle..middle + 1,
        };
        for row in &mut self.rows {
            row.line = row.line.filter(|l| shown.contains(l));
        }
        let mut heights = [0.0; ROWS];
        let mut added = [false; ROWS];
        for (i, line) in shown.clone().enumerate() {
            let row = &mut self.rows[line % ROWS];
            if row.line != Some(line) {
                (row.line, row.height, added[i]) = (Some(line), measure(&lines[line]), true);
            }
            heights[i] = row.height;
        }
        let anchor = if self.style == Style::Stage { ANCHOR } else { (self.style.height() - heights[0]) / 2.0 };
        let (tops, coming) = (tops(&heights, middle - shown.start, anchor), if self.style == Style::Stage { 26.0 } else { 9.0 });
        for (i, line) in shown.enumerate() {
            let row = &mut self.rows[line % ROWS];
            let sung = Some(line) == current;
            (row.goes_to, row.focus.target) = (tops[i], f64::from(sung));
            row.delay = if first { 0.0 } else { line.abs_diff(middle) as f64 * RIPPLE };
            if first {
                row.y.snap(tops[i]);
                row.focus.snap(f64::from(sung));
            } else if added[i] {
                row.y.snap(tops[i] + if forward { coming } else { -coming });
                // Alone it fades in; among others it comes in as what it is.
                row.focus.value = if self.style == Style::Stage { f64::from(sung) } else { 0.0 };
                row.focus.velocity = 0.0;
            }
        }
        self.current = Some(current);
        self.shown.target = 1.0;
    }

    pub fn step(&mut self, dt: f64) {
        self.shown.step(dt);
        for row in self.rows.iter_mut().filter(|r| r.line.is_some()) {
            if row.delay > 0.0 {
                row.delay -= dt;
            } else {
                row.y.target = row.goes_to;
            }
            row.y.step(dt);
            row.focus.step(dt);
        }
    }

    pub fn moving(&self) -> bool {
        let moves = |r: &Row| r.delay > 0.0 || r.y.target != r.goes_to || !r.y.settled() || !r.focus.settled();
        !self.shown.settled() || self.rows.iter().any(|r| r.line.is_some() && moves(r))
    }

    /// The line at that height, from the top of the lyrics.
    pub fn line_under(&self, y: f64) -> Option<usize> {
        let under = |r: &&Row| (r.y.value..r.y.value + r.height).contains(&y);
        self.rows.iter().filter(|r| r.line.is_some()).find(under)?.line
    }
}

/// Where each line's top goes, so the middle one is at the anchor and the rest stack around it.
fn tops(heights: &[f64; ROWS], middle: usize, anchor: f64) -> [f64; ROWS] {
    let mut tops = [anchor; ROWS];
    for i in (0..middle).rev() {
        tops[i] = tops[i + 1] - heights[i] - GAP;
    }
    for i in middle + 1..ROWS {
        tops[i] = tops[i - 1] + heights[i - 1] + GAP;
    }
    tops
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::SECOND;

    fn lines(count: i64) -> Vec<Line> {
        (1..=count).map(|i| Line { at: i * SECOND, text: vec![65], words: vec![] }).collect()
    }

    fn places(stage: &Stage) -> Vec<(usize, f64)> {
        let mut places: Vec<_> = stage.rows.iter().filter_map(|r| Some((r.line?, r.y.value))).collect();
        places.sort_by_key(|p| p.0);
        places
    }

    #[test]
    fn lines_stack_around_the_one_being_sung() {
        assert_eq!(tops(&[20.0, 40.0, 20.0, 0.0, 0.0, 0.0], 1, 22.0)[..3], [-5.0, 22.0, 69.0]);
        let (lines, mut stage) = (lines(9), Stage::new(Style::Stage));
        // Before the first line it waits, with none lit.
        stage.follow(&lines, 0, |_| 20.0);
        assert_eq!(places(&stage)[..2], [(0, 22.0), (1, 49.0)]);
        assert!(stage.rows.iter().all(|r| r.focus.value == 0.0));
        assert_eq!((stage.line_under(30.0), stage.line_under(45.0), stage.line_under(50.0)), (Some(0), None, Some(1)));
    }

    #[test]
    fn the_next_line_moves_in_and_everything_comes_to_rest() {
        let (lines, mut stage) = (lines(9), Stage::new(Style::Stage));
        stage.follow(&lines, 3 * SECOND, |_| 20.0);
        stage.shown.snap(1.0);
        assert!(!stage.moving());
        stage.follow(&lines, 4 * SECOND, |_| 20.0);
        assert!(stage.moving());
        assert_eq!(places(&stage)[1], (3, 49.0), "it starts from where it was");
        (0..180).for_each(|_| stage.step(1.0 / 60.0));
        assert!(!stage.moving());
        assert_eq!(places(&stage)[..3], [(2, -5.0), (3, 22.0), (4, 49.0)]);
        assert_eq!(stage.rows[3].focus.value, 1.0);
    }

    #[test]
    fn alone_the_line_is_in_the_middle_of_its_room() {
        let (lines, mut stage) = (lines(3), Stage::new(Style::Line));
        stage.follow(&lines, SECOND, |_| 18.0);
        assert_eq!(places(&stage), [(0, 10.0)]);
        stage.follow(&lines, 2 * SECOND, |_| 36.0);
        assert_eq!(places(&stage), [(1, 10.0)], "comes from below");
        (0..180).for_each(|_| stage.step(1.0 / 60.0));
        assert_eq!(places(&stage), [(1, 1.0)]);
    }

    #[test]
    fn a_jump_to_the_end_and_no_lines_are_fine() {
        let (lines, mut stage) = (lines(9), Stage::new(Style::Stage));
        stage.follow(&lines, SECOND, |_| 20.0);
        stage.follow(&lines, 90 * SECOND, |_| 20.0);
        assert_eq!(places(&stage).iter().map(|p| p.0).collect::<Vec<_>>(), [7, 8]);
        stage.reset();
        stage.follow(&[], SECOND, |_| 20.0);
        assert!(places(&stage).is_empty() && !stage.moving());
    }
}
