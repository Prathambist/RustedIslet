//! What the full-screen player shows: the message the island sends it, where things go on the screen,
//! and how lit each line of the lyrics is. From Islet's `AlbumScreensaver.cs`.

use crate::lyrics::{Line, Word};
use crate::playback::Timeline;
use serde_json::{Value, json};

/// The song as the island knows it. Sent whole each time something changes; only its cover goes separately.
#[derive(Clone, Debug, PartialEq)]
pub struct Show {
    pub title: String,
    pub artist: String,
    pub timeline: Timeline,
    pub lines: Vec<Line>,
}

impl Show {
    pub fn write(&self) -> String {
        let t = self.timeline;
        let word = |w: &Word| json!([w.start, w.end, w.begins, w.ends]);
        let line = |l: &Line| json!([l.at, String::from_utf16_lossy(&l.text), l.words.iter().map(word).collect::<Vec<_>>()]);
        json!({
            "title": self.title,
            "artist": self.artist,
            "time": [t.playing, t.position, t.duration, t.updated, t.rate],
            "lines": self.lines.iter().map(line).collect::<Vec<_>>(),
        })
        .to_string()
    }

    /// Any program can send a message, so nothing in it is trusted. `None` if it isn't one of these.
    pub fn read(text: &str) -> Option<Self> {
        let all: Value = serde_json::from_str(text).ok()?;
        let word = |of: &Value| all_text(of, 300);
        let time = &all["time"];
        let ticks = |at: usize| Some(time[at].as_i64()?.max(0));
        let timeline = Timeline {
            playing: time[0].as_bool()?,
            position: ticks(1)?,
            duration: ticks(2)?,
            updated: ticks(3)?,
            rate: time[4].as_f64()?.clamp(0.0, 16.0),
        };
        let lines = all["lines"].as_array()?.iter().take(1000).filter_map(read_line).collect();
        Some(Self { title: word(&all["title"])?, artist: word(&all["artist"])?, timeline, lines })
    }
}

fn all_text(of: &Value, most: usize) -> Option<String> {
    Some(of.as_str()?.chars().take(most).collect())
}

fn read_line(of: &Value) -> Option<Line> {
    let text: Vec<u16> = all_text(&of[1], 300)?.encode_utf16().collect();
    let place = |at: &Value| usize::try_from(at.as_u64()?).ok();
    let word = |w: &Value| {
        let word = Word { start: place(&w[0])?, end: place(&w[1])?, begins: w[2].as_i64()?, ends: w[3].as_i64()? };
        (word.start < word.end && word.end <= text.len()).then_some(word)
    };
    let words = of[2].as_array()?.iter().filter_map(word).collect();
    Some(Line { at: of[0].as_i64()?, words, text })
}

/// Where everything goes, in pixels of the screen.
#[derive(Clone, Copy, Debug)]
pub struct Places {
    /// One unit: a pixel on a screen 1080 pixels high.
    pub unit: f64,
    /// The cover's left end, top and size. The bar and the words are as wide.
    pub left: f64,
    pub top: f64,
    pub side: f64,
    pub bar: f64,
    /// The lyrics' left end and width.
    pub lyrics: (f64, f64),
    /// The large clock's own unit: smaller on an upright screen, where it wouldn't fit beside the cover.
    pub clock: f64,
    /// Lines are sharp between these two, and the one being sung has its middle at the third.
    pub sharp: (f64, f64),
    pub focus: f64,
    /// The middle of the song's buttons.
    pub buttons: (f64, f64),
}

impl Places {
    /// With its buttons as the player, or without them as the screensaver.
    pub fn new(width: f64, height: f64, buttons: bool) -> Self {
        let unit = height / 1080.0;
        let side = (height * 0.4).min(width * 0.24);
        let gap = side * 0.3;
        let wide = (width * 0.4).min(966.0 * unit);
        let left = (width - (side + gap + wide)) / 2.0;
        let row = if buttons { 76.0 * unit } else { 0.0 };
        let column = side + 202.0 * unit + row;
        let top = (height - column) / 2.0;
        let bar = top + column - 36.0 * unit - row;
        Self {
            unit,
            left,
            top,
            side,
            bar,
            lyrics: (left + side + gap, wide),
            // The longest date is just under 420 units wide.
            clock: unit.min(wide / 420.0),
            sharp: (top, height * 0.8),
            focus: height * 0.44,
            buttons: (left + side / 2.0, bar + 80.0 * unit),
        }
    }

    /// How blurred a line is whose middle is there: more the further it's out of the sharp part.
    pub fn blur(&self, middle: f64) -> f64 {
        let past = (self.sharp.0 - middle).max(middle - self.sharp.1).max(0.0);
        (past * 0.035).min(7.0 * self.unit)
    }
}

/// How lit a line should be, by how far it is from the one being sung. Before the first line begins,
/// that one waits as plain as the rest.
pub fn lit(line: usize, sung: Option<usize>, playing: bool) -> f64 {
    let away = line.abs_diff(sung.unwrap_or(0)) + usize::from(sung.is_none());
    let lit = [1.0, 0.74, 0.66].get(away).copied().unwrap_or(0.6);
    if playing { lit } else { lit * 0.9 }
}

/// The parts of a line that light up and rise one after another: its words, and where the line goes on
/// in another row, the part in each. `rows` are the rows' lengths. For languages without spaces that's a row.
pub fn pieces(text: &[u16], rows: &[usize]) -> Vec<(usize, usize)> {
    let space = |c: u16| char::from_u32(c.into()).is_some_and(char::is_whitespace);
    let mut ends = rows.iter().scan(0, |end, row| {
        *end += row;
        Some(*end)
    });
    let (mut found, mut start, mut row_end) = (vec![], None, ends.next().unwrap_or(text.len()));
    for (i, &c) in text.iter().enumerate() {
        if i >= row_end {
            found.extend(start.take().map(|s| (s, i)));
            row_end = ends.next().unwrap_or(text.len());
        }
        if space(c) {
            found.extend(start.take().map(|s| (s, i)));
        } else if start.is_none() {
            start = Some(i);
        }
    }
    found.extend(start.map(|s| (s, text.len())));
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::SECOND;

    fn show() -> Show {
        let text: Vec<u16> = "नमस्ते 🎵 \"you\"".encode_utf16().collect();
        let words = vec![Word { start: 0, end: 6, begins: SECOND, ends: 2 * SECOND }];
        Show {
            title: "A \"title\"".into(),
            artist: "米津玄師".into(),
            timeline: Timeline { playing: true, position: 5, duration: 200 * SECOND, updated: 134_000_000_000_000_000, rate: 1.0 },
            lines: vec![Line { at: SECOND, text, words }, Line { at: -SECOND, text: vec![0x266A], words: vec![] }],
        }
    }

    #[test]
    fn a_song_arrives_as_it_was_sent() {
        assert_eq!(Show::read(&show().write()), Some(show()));
    }

    #[test]
    fn a_message_that_makes_no_sense_does_no_harm() {
        for text in ["", "{}", "[1]", r#"{"title":1}"#, r#"{"title":"a","artist":"b","time":[],"lines":[]}"#] {
            assert_eq!(Show::read(text), None, "{text}");
        }
        // Words beyond the line's end would be read from beyond it.
        let text = r#"{"title":"a","artist":"b","time":[true,-5,9,0,1e9],"lines":[[1,"ab",[[0,3,0,1],[1,1,0,1],[0,2,0,1]]],7]}"#;
        let read = Show::read(text).unwrap();
        assert_eq!((read.timeline.position, read.timeline.rate), (0, 16.0));
        assert_eq!((read.lines.len(), read.lines[0].words.len()), (1, 1));
    }

    #[test]
    fn everything_fits_on_wide_and_tall_screens() {
        for (w, h) in [(1920.0, 1080.0), (3440.0, 1440.0), (1366.0, 768.0), (1080.0, 1920.0)] {
            for buttons in [false, true] {
                let p = Places::new(w, h, buttons);
                assert!(p.left > 0.0 && p.top > 0.0 && p.bar > p.top + p.side, "{w} {h}");
                assert!(p.lyrics.0 + p.lyrics.1 < w && p.buttons.1 + 32.0 * p.unit < h, "{w} {h}");
                assert_eq!((p.blur(p.focus), p.blur(-9999.0)), (0.0, 7.0 * p.unit));
            }
        }
    }

    #[test]
    fn the_line_being_sung_is_the_brightest() {
        assert_eq!([0, 1, 2, 3, 9].map(|i| lit(i, Some(1), true)), [0.74, 1.0, 0.74, 0.66, 0.6]);
        assert_eq!(lit(0, None, true), 0.74);
        assert_eq!(lit(1, Some(1), false), 0.9);
    }

    #[test]
    fn a_line_is_cut_into_its_words_and_rows() {
        let cut = |text: &str, rows: &[usize]| pieces(&text.encode_utf16().collect::<Vec<_>>(), rows);
        assert_eq!(cut("to  the moon ", &[13]), [(0, 2), (4, 7), (8, 12)]);
        assert_eq!(cut("to the moon", &[7, 4]), [(0, 2), (3, 6), (7, 11)]);
        // No spaces, over two rows.
        assert_eq!(cut("夢ならばどれほど", &[5, 3]), [(0, 5), (5, 8)]);
        assert!(cut("", &[]).is_empty() && cut("  ", &[2]).is_empty());
    }
}
