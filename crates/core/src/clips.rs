//! Text that was copied, newest first. Reading and keeping it is `islet_shared::clips`'s.

use crate::date::Moment;
use serde_json::{Value, json};

/// Unpinned ones kept at most. Past this, the oldest go.
pub const MOST: usize = 500;
/// Longer copies, like a whole file, aren't kept.
pub const LONGEST: usize = 100_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub text: String,
    /// When it was last copied, in UTC.
    pub copied: Moment,
    /// Kept until it's deleted by hand.
    pub pinned: bool,
}

/// `None` if that isn't a history.
pub fn read(json: &[u8]) -> Option<Vec<Clip>> {
    let all: Vec<Value> = serde_json::from_slice(json).ok()?;
    let one = |c: &Value| {
        Some(Clip { text: c["Text"].as_str()?.into(), copied: Moment::parse(c["CopiedAt"].as_str()?)?, pinned: c["Pinned"] == true })
    };
    Some(all.iter().filter_map(one).collect())
}

pub fn write(clips: &[Clip]) -> String {
    let one = |c: &Clip| json!({ "Text": c.text, "CopiedAt": format!("{}Z", c.copied), "Pinned": c.pinned });
    Value::from_iter(clips.iter().map(one)).to_string()
}

pub fn worth_keeping(text: &str) -> bool {
    !text.trim().is_empty() && text.encode_utf16().count() <= LONGEST
}

/// Adds copied text, or moves it to the top if it's already there.
pub fn add(clips: &mut Vec<Clip>, text: &str, now: Moment) {
    let pinned = clips.iter().any(|c| c.text == text && c.pinned);
    clips.retain(|c| c.text != text);
    clips.insert(0, Clip { text: text.into(), copied: now, pinned });
    let mut unpinned = 0;
    clips.retain(|c| {
        unpinned += usize::from(!c.pinned);
        c.pinned || unpinned <= MOST
    });
}

/// Drops the unpinned ones copied longer ago than that. Returns whether there were any.
pub fn expire(clips: &mut Vec<Clip>, now: Moment, hours: u32) -> bool {
    let before = clips.len();
    clips.retain(|c| c.pinned || now.at() - c.copied.at() <= f64::from(hours) * 3600.0);
    clips.len() < before
}

/// Those with every word of the query in them, pinned first and then newest.
pub fn find<'a>(clips: &'a [Clip], query: &str) -> Vec<&'a Clip> {
    let words: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
    let has = |c: &&Clip| {
        let text = if words.is_empty() { String::new() } else { c.text.to_lowercase() };
        words.iter().all(|w| text.contains(w))
    };
    let mut found: Vec<_> = clips.iter().filter(has).collect();
    found.sort_by_key(|c| !c.pinned);
    found
}

/// How long ago that was: "Just now", "5m ago".
pub fn age(copied: Moment, now: Moment) -> String {
    let minutes = ((now.at() - copied.at()) / 60.0) as u32;
    match minutes {
        0 => "Just now".into(),
        1..60 => format!("{minutes}m ago"),
        60..1440 => format!("{}h ago", minutes / 60),
        _ => format!("{}d ago", minutes / 1440),
    }
}

/// Its beginning on one line.
pub fn preview(text: &str, most: usize) -> String {
    let mut shown = String::new();
    let mut left = most;
    for word in text.split_whitespace() {
        if left == 0 {
            shown.push('\u{2026}');
            break;
        }
        if !shown.is_empty() {
            shown.push(' ');
        }
        // A word can be a whole file on one line.
        shown.extend(word.chars().take(left));
        left = left.saturating_sub(word.chars().take(left).count() + 1);
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hour: u32) -> Moment {
        Moment::parse("2026-12-30T00:00:00Z").unwrap().plus(f64::from(hour) * 3600.0)
    }

    fn texts(clips: &[Clip]) -> Vec<&str> {
        clips.iter().map(|c| c.text.as_str()).collect()
    }

    #[test]
    fn copying_again_moves_it_up_and_keeps_its_pin() {
        let mut clips = vec![];
        for (hour, text) in ["a", "b", "c"].iter().enumerate() {
            add(&mut clips, text, at(hour as u32));
        }
        clips[2].pinned = true;
        add(&mut clips, "a", at(4));
        assert_eq!(texts(&clips), ["a", "c", "b"]);
        assert!(clips[0].pinned && clips[0].copied == at(4));
        assert_eq!(read(write(&clips).as_bytes()), Some(clips));
    }

    #[test]
    fn old_and_too_many_go_but_never_pinned_ones() {
        let mut clips = vec![Clip { text: "pin".into(), copied: at(0), pinned: true }];
        for n in 0..=MOST {
            add(&mut clips, &n.to_string(), at(1));
        }
        assert_eq!(clips.len(), MOST + 1);
        assert_eq!((texts(&clips)[0], texts(&clips)[MOST]), ("500", "pin"));
        assert!(!expire(&mut clips, at(25), 24));
        assert!(expire(&mut clips, at(26), 24));
        assert_eq!(texts(&clips), ["pin"]);
    }

    #[test]
    fn a_search_wants_every_word_in_any_case_and_shows_pins_first() {
        let clip = |text: &str, pinned| Clip { text: text.into(), copied: at(0), pinned };
        let clips = [clip("Buy milk", false), clip("MILK and tea", true), clip("tea", false)];
        let found = |query| find(&clips, query).iter().map(|c| c.text.as_str()).collect::<Vec<_>>();
        assert_eq!(found(" milk "), ["MILK and tea", "Buy milk"]);
        assert_eq!(found("tea milk"), ["MILK and tea"]);
        assert_eq!(found("").len(), 3);
    }

    #[test]
    fn islets_history_reads_and_nonsense_doesnt() {
        let islets = br#"[{"Id":"0f","Text":"x\ny","CopiedAt":"2026-12-30T01:00:00.1234567Z","Pinned":false},{"Id":"1"}]"#;
        assert_eq!(read(islets), Some(vec![Clip { text: "x\ny".into(), copied: at(1), pinned: false }]));
        assert_eq!(read(b"{}"), None);
    }

    #[test]
    fn small_words() {
        assert!(worth_keeping("a") && !worth_keeping(" \n") && !worth_keeping(&"a".repeat(LONGEST + 1)));
        assert_eq!([0, 1, 26, 50].map(|h| age(at(0), at(h))), ["Just now", "1h ago", "1d ago", "2d ago"]);
        assert_eq!(preview("  one\r\n\ttwo three", 7), "one two\u{2026}");
        assert_eq!(preview(&"é".repeat(400), 300).chars().count(), 300);
        assert_eq!(preview("one", 300), "one");
    }
}
