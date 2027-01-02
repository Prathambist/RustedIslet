//! Where things are on the open cards, in units from their top left corner.

use crate::shelf::Part;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Shuffle,
    Previous,
    PlayPause,
    Next,
    Repeat,
    /// A place in the song, from 0 to 1.
    Seek(f64),
    /// A line of the lyrics.
    Line(usize),
    Timer(TimerButton),
    /// Something on the shelf, or the button that opens it.
    Shelf(Part),
    /// The whole notice.
    Notice,
    /// Puts the notice away.
    Dismiss,
    /// The song over the whole screen.
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerButton {
    /// Shows or hides the row for choosing a time.
    Open,
    /// These many minutes.
    Start(u8),
    Fewer,
    /// The minutes chosen, which the wheel changes too.
    Chosen,
    More,
    StartChosen,
    /// Rounds of work and break.
    Focus,
    Pause,
    /// Minutes more.
    Add(u8),
    Stop,
}

/// How much higher a card is with the timer on it, and the middle of its row in there.
pub const TIMER_ROOM: f64 = 44.0;
pub const TIMER_Y: f64 = 15.0;
/// Each one's middle and width: for choosing a time, and while it counts.
pub const CHOOSING: [(TimerButton, f64, f64); 8] = [
    (TimerButton::Start(1), 42.0, 40.0),
    (TimerButton::Start(5), 86.0, 40.0),
    (TimerButton::Start(10), 130.0, 40.0),
    (TimerButton::Fewer, 175.0, 30.0),
    (TimerButton::Chosen, 209.0, 38.0),
    (TimerButton::More, 243.0, 30.0),
    (TimerButton::StartChosen, 290.0, 52.0),
    (TimerButton::Focus, 350.0, 56.0),
];
pub const COUNTING: [(TimerButton, f64, f64); 4] = [
    (TimerButton::Pause, 249.0, 30.0),
    (TimerButton::Add(1), 286.0, 36.0),
    (TimerButton::Add(5), 326.0, 36.0),
    (TimerButton::Stop, 363.0, 30.0),
];
/// The middle and size of the button that opens the timer, on the clock's card and the music's.
pub const TIMER_BUTTONS: [(f64, f64, f64); 2] = [(362.0, 61.0, 32.0), (362.0, BUTTONS_Y, 28.0)];

/// The same for the shelf's.
pub const SHELF_BUTTONS: [(f64, f64, f64); 2] = [(362.0, 25.0, 32.0), (38.0, BUTTONS_Y, 28.0)];

/// The one that fills the screen with the song, beside its title.
pub const FULL_BUTTON: (f64, f64, f64) = (320.0, 48.0, 28.0);

/// The narrowest and widest a notice is. In between it follows its words.
pub const NOTICE_WIDTHS: (f64, f64) = (170.0, 340.0);
/// Where its words start, and how much of its right end is the button's.
pub const NOTICE_WORDS: f64 = 56.0;
pub const NOTICE_END: f64 = 38.0;
/// The middle of that button, from the right end, and how big it is.
pub const CLOSE_BUTTON: (f64, f64) = (21.0, 22.0);

/// The timer's button there, with `y` from the top of its room.
pub fn timer_at(x: f64, y: f64, row: &[(TimerButton, f64, f64)]) -> Option<Control> {
    let on = |b: &&(TimerButton, f64, f64)| (x - b.1).abs() <= b.2 / 2.0 && (y - TIMER_Y).abs() <= 15.0;
    row.iter().find(on).map(|b| Control::Timer(b.0))
}

/// Each button's middle and size. They share one middle line.
pub const BUTTONS: [(Control, f64, f64); 5] = [
    (Control::Shuffle, 98.0, 34.0),
    (Control::Previous, 139.0, 40.0),
    (Control::PlayPause, 200.0, 46.0),
    (Control::Next, 261.0, 40.0),
    (Control::Repeat, 302.0, 34.0),
];
pub const BUTTONS_Y: f64 = 135.0;

/// The same on the pill in the taskbar, between the cover and the bars, in the middle of its height.
pub const PILL_BUTTONS: [(Control, f64, f64); 3] =
    [(Control::Previous, 76.0, 30.0), (Control::PlayPause, 112.0, 30.0), (Control::Next, 148.0, 30.0)];

/// The whole height counts there, as it's low.
pub fn pill_control_at(x: f64) -> Option<Control> {
    PILL_BUTTONS.iter().find(|b| (x - b.1).abs() <= b.2 / 2.0).map(|b| b.0)
}

/// The progress line's ends and middle.
pub const LINE: (f64, f64) = (62.0, 338.0);
pub const LINE_Y: f64 = 98.0;

/// The left end, top and width of the lyrics. What's below them moves down to make room.
pub const LYRICS: (f64, f64, f64) = (22.0, 86.0, 356.0);

pub fn control_at(x: f64, y: f64) -> Option<Control> {
    if (LINE.0..=LINE.1).contains(&x) && (y - LINE_Y).abs() <= 8.0 {
        return Some(seek_at(x));
    }
    let button = BUTTONS.iter().find(|b| (x - b.1).abs() <= b.2 / 2.0 && (y - BUTTONS_Y).abs() <= b.2 / 2.0);
    button.map(|b| b.0)
}

/// The place in the song under `x`, also beyond the line's ends, as while dragging.
pub fn seek_at(x: f64) -> Control {
    Control::Seek(((x - LINE.0) / (LINE.1 - LINE.0)).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pill_has_three_buttons_and_the_rest_opens_the_card() {
        let at = [20.0, 76.0, 112.0, 148.0, 200.0].map(pill_control_at);
        assert_eq!(at, [None, Some(Control::Previous), Some(Control::PlayPause), Some(Control::Next), None]);
    }

    #[test]
    fn the_timers_buttons_fit_beside_each_other() {
        for row in [&CHOOSING[..], &COUNTING[..]] {
            assert!(row.windows(2).all(|b| b[0].1 + b[0].2 / 2.0 <= b[1].1 - b[1].2 / 2.0));
            assert!(row[0].1 - row[0].2 / 2.0 >= 22.0 && row.last().is_some_and(|b| b.1 + b.2 / 2.0 <= 378.0));
            for (button, x, _) in row {
                assert_eq!(timer_at(*x, TIMER_Y, row), Some(Control::Timer(*button)));
            }
        }
        assert_eq!((timer_at(100.0, TIMER_Y, &COUNTING), timer_at(42.0, 40.0, &CHOOSING)), (None, None));
    }

    #[test]
    fn finds_what_is_under_the_pointer() {
        for (control, x, _) in BUTTONS {
            assert_eq!(control_at(x, BUTTONS_Y), Some(control));
        }
        assert_eq!(control_at(200.0, LINE_Y), Some(Control::Seek(0.5)));
        assert_eq!(control_at(170.0, BUTTONS_Y), None);
        assert_eq!(control_at(200.0, 40.0), None);
        assert_eq!(seek_at(-50.0), Control::Seek(0.0));
        assert_eq!(seek_at(900.0), Control::Seek(1.0));
    }
}
