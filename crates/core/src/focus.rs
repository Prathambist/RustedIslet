//! Focus sessions on top of the timer: 25 minutes of work, 5 of break, four rounds.

use crate::playback::SECOND;
use crate::timer::{MISSED, Timer};
use serde_json::Value;

const WORK: i64 = 25 * 60 * SECOND;
const BREAK: i64 = 5 * 60 * SECOND;
const ROUNDS: u8 = 4;

/// The part the timer is on. Kept beside the `Timer`, which counts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Focus {
    /// From 1.
    pub round: u8,
    pub rest: bool,
}

impl Focus {
    pub const FIRST: Self = Self { round: 1, rest: false };

    pub fn length(self) -> i64 {
        if self.rest { BREAK } else { WORK }
    }

    /// The part after this one. There's no break after the last, as the session is done.
    pub fn next(self) -> Option<Self> {
        match self.rest {
            true => Some(Self { round: self.round + 1, rest: false }),
            false => (self.round < ROUNDS).then_some(Self { rest: true, ..self }),
        }
    }

    pub fn label(self) -> String {
        if self.rest { "Break".into() } else { format!("Focus {}/{ROUNDS}", self.round) }
    }
}

/// Whether it's a break now: counting one, or ringing into one.
pub fn on_break(timer: Timer, focus: Option<Focus>) -> bool {
    match timer {
        Timer::Ringing { .. } => focus.and_then(Focus::next).is_some_and(|f| f.rest),
        Timer::Running { .. } | Timer::Paused { .. } => focus.is_some_and(|f| f.rest),
        Timer::Idle => false,
    }
}

/// Ends an alert. In a session the next part counts from when the ringing began, so nothing drifts.
pub fn end_alert(timer: Timer, focus: Option<Focus>, now: i64) -> (Timer, Option<Focus>) {
    let (Timer::Ringing { since }, Some(next)) = (timer, focus.and_then(Focus::next)) else { return (Timer::Idle, None) };
    // The PC slept through it: long ago it's over, and a part already past counts from now instead.
    if now - since > MISSED {
        return (Timer::Idle, None);
    }
    let total = next.length();
    let from = if since + total > now { since } else { now };
    (Timer::Running { ends: from + total, total }, Some(next))
}

/// `Timer::update`, going on to the next part of a session.
pub fn update(timer: Timer, focus: Option<Focus>, now: i64) -> (Timer, Option<Focus>) {
    match (timer, focus) {
        // Too long ago to ring, as at a start.
        (Timer::Running { ends, .. }, Some(_)) if now - ends > MISSED => (Timer::Idle, None),
        (Timer::Ringing { .. }, _) if timer.update(now) == Timer::Idle => end_alert(timer, focus, now),
        _ => (timer.update(now), focus),
    }
}

/// What to keep in a file: the timer's, and the part. While ringing, that's the next one.
pub fn save(timer: Timer, focus: Option<Focus>, now: i64) -> Option<String> {
    let (timer, focus) = match (timer, focus) {
        (Timer::Ringing { .. }, Some(_)) => end_alert(timer, focus, now),
        _ => (timer, focus),
    };
    let text = timer.save()?;
    let Some(focus) = focus else { return Some(text) };
    let mut saved: Value = serde_json::from_str(&text).unwrap_or_default();
    saved["Round"] = focus.round.into();
    saved["Break"] = focus.rest.into();
    Some(saved.to_string())
}

/// The part in a saved file. An ordinary timer's has none.
pub fn restore(text: &str) -> Option<Focus> {
    let saved: Value = serde_json::from_str(text).ok()?;
    let round = u8::try_from(saved["Round"].as_u64()?).ok().filter(|r| (1..=ROUNDS).contains(r))?;
    let focus = Focus { round, rest: saved["Break"].as_bool()? };
    // There's no last break.
    (!(focus.rest && round == ROUNDS)).then_some(focus)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 134_000_000 * SECOND;
    const MINUTE: i64 = 60 * SECOND;

    fn running(part: Focus, from: i64) -> (Timer, Option<Focus>) {
        (Timer::start(part.length(), from), Some(part))
    }

    #[test]
    fn four_rounds_then_rest_and_nothing_drifts() {
        let (mut timer, mut focus) = running(Focus::FIRST, NOW);
        let (mut at, mut parts) = (NOW, vec![]);
        while let Some(part) = focus {
            parts.push((part.label(), part.length() / MINUTE));
            at += part.length();
            (timer, focus) = update(timer, focus, at);
            assert_eq!((timer, focus), (Timer::Ringing { since: at }, Some(part)));
            assert_eq!(on_break(timer, focus), !part.rest && part.round < 4);
            // It ends by itself, and the next part has counted since the ringing began.
            (timer, focus) = update(timer, focus, at + 30 * SECOND);
            if let Some(next) = focus {
                assert_eq!((timer, focus), running(next, at));
                assert_eq!(on_break(timer, focus), next.rest);
            }
        }
        assert_eq!(timer, Timer::Idle);
        let work = |n| (format!("Focus {n}/4"), 25);
        let rest = || ("Break".to_owned(), 5);
        assert_eq!(parts, [work(1), rest(), work(2), rest(), work(3), rest(), work(4)]);
    }

    #[test]
    fn clicking_away_goes_on_and_an_ordinary_timer_just_rests() {
        let ringing = Timer::Ringing { since: NOW };
        assert_eq!(end_alert(ringing, Some(Focus::FIRST), NOW + 3 * SECOND), running(Focus { round: 1, rest: true }, NOW));
        assert_eq!(end_alert(ringing, Some(Focus { round: 4, rest: false }), NOW), (Timer::Idle, None));
        assert_eq!(end_alert(ringing, None, NOW), (Timer::Idle, None));
        let plain = Timer::start(MINUTE, NOW);
        for seconds in [1, 60, 90, 7200] {
            let now = NOW + seconds * SECOND;
            assert_eq!(update(plain, None, now), (plain.update(now), None));
        }
    }

    #[test]
    fn a_pause_keeps_the_part_and_a_sleeping_pc_rings_once_at_most() {
        let (timer, focus) = running(Focus::FIRST, NOW);
        let paused = timer.pause_or_resume(NOW + MINUTE);
        assert_eq!(update(paused, focus, NOW + 900 * MINUTE), (paused, focus));
        // Woken 20 minutes after the end: one alert, then the break counts from then.
        let late = NOW + 45 * MINUTE;
        let (ringing, part) = update(timer, focus, late);
        assert_eq!((ringing, part), (Timer::Ringing { since: late }, focus));
        assert_eq!(update(ringing, part, late + 30 * SECOND), running(Focus { round: 1, rest: true }, late));
        // Asleep while it rang, for longer than the next part: that counts from now, without ringing.
        let woke = late + 20 * MINUTE;
        assert_eq!(update(ringing, part, woke), running(Focus { round: 1, rest: true }, woke));
        // Hours later it's all over, without a sound.
        let night = NOW + 600 * MINUTE;
        assert_eq!(update(timer, focus, night), (Timer::Idle, None));
        assert_eq!(update(ringing, part, night), (Timer::Idle, None));
    }

    #[test]
    fn a_saved_session_goes_on_and_old_files_still_read() {
        let part = Focus { round: 3, rest: true };
        let (timer, focus) = running(part, NOW);
        let text = save(timer, focus, NOW).unwrap();
        assert_eq!((Timer::restore(&text, NOW + SECOND), restore(&text)), (timer, focus));
        let paused = timer.pause_or_resume(NOW + SECOND);
        let text = save(paused, focus, NOW).unwrap();
        assert_eq!((Timer::restore(&text, NOW), restore(&text)), (paused, focus));
        // Closed while it rang: the next part is kept.
        let text = save(Timer::Ringing { since: NOW }, focus, NOW).unwrap();
        let next = running(Focus { round: 4, rest: false }, NOW);
        assert_eq!((Timer::restore(&text, NOW), restore(&text)), (next.0, next.1));
        assert_eq!(save(Timer::Ringing { since: NOW }, Some(Focus { round: 4, rest: false }), NOW), None);
        assert_eq!((save(Timer::Idle, None, NOW), save(Timer::Ringing { since: NOW }, None, NOW)), (None, None));
        // An ordinary timer's file is as it always was.
        assert_eq!(save(timer, None, NOW), timer.save());
        for odd in ["", "{}", r#"{"Total":5,"Left":3}"#, r#"{"Round":9,"Break":false}"#, r#"{"Round":4,"Break":true}"#, r#"{"Round":1}"#] {
            assert_eq!(restore(odd), None, "{odd}");
        }
    }
}
