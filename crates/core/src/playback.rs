/// Windows counts time in ticks of 100 nanoseconds.
pub const SECOND: i64 = 10_000_000;

/// Where a song is. Players only say now and then, so the rest is worked out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timeline {
    pub playing: bool,
    pub position: i64,
    pub duration: i64,
    /// When `position` was true, or 0 if never said.
    pub updated: i64,
    pub rate: f64,
}

impl Timeline {
    pub fn at(&self, now: i64) -> i64 {
        let moved = if self.playing && self.updated > 0 { (now - self.updated) as f64 * self.rate } else { 0.0 };
        (self.position + moved as i64).clamp(0, self.duration.max(0))
    }
}

/// "3:05", "-1:02:09". Needs no memory of its own, as it's made for every frame.
pub struct TimeText {
    text: [u16; 16],
    length: usize,
}

impl TimeText {
    pub fn new(ticks: i64, remaining: bool) -> Self {
        let mut made = Self { text: [0; 16], length: 0 };
        // A day is longer than any song, and keeps the text within its space.
        let seconds = (ticks / SECOND).clamp(0, 86_399);
        let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
        if remaining {
            made.push('-');
        }
        if hours > 0 {
            made.number(hours, false);
            made.push(':');
        }
        made.number(minutes, hours > 0);
        made.push(':');
        made.number(seconds, true);
        made
    }

    pub fn as_slice(&self) -> &[u16] {
        &self.text[..self.length]
    }

    fn number(&mut self, value: i64, two_digits: bool) {
        for (digit, wanted) in [(value / 10, two_digits || value >= 10), (value % 10, true)] {
            if wanted {
                self.push((b'0' + digit as u8) as char);
            }
        }
    }

    fn push(&mut self, letter: char) {
        self.text[self.length] = letter as u16;
        self.length += 1;
    }
}

/// Tells when another song comes on, by its title and artist.
#[derive(Default)]
pub struct LastSong(Vec<u16>, Vec<u16>);

impl LastSong {
    /// Not for the first one, and not while it's paused: that one counts once it plays.
    pub fn another(&mut self, title: &[u16], artist: &[u16], playing: bool) -> bool {
        let first = self.0.is_empty();
        if title.is_empty() || !first && (!playing || self.0 == title && self.1 == artist) {
            return false;
        }
        (self.0, self.1) = (title.to_vec(), artist.to_vec());
        !first
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(playing: bool, rate: f64) -> Timeline {
        Timeline { playing, position: 10 * SECOND, duration: 180 * SECOND, updated: 1000 * SECOND, rate }
    }

    #[test]
    fn a_playing_song_moves_at_its_speed_and_a_paused_one_stays() {
        for (rate, expected) in [(1.0, 14), (1.5, 16), (0.5, 12)] {
            assert_eq!(song(true, rate).at(1004 * SECOND), expected * SECOND);
        }
        assert_eq!(song(false, 1.0).at(1004 * SECOND), 10 * SECOND);
    }

    #[test]
    fn never_leaves_the_song() {
        assert_eq!(song(true, 1.0).at(9999 * SECOND), 180 * SECOND);
        assert_eq!(Timeline { duration: 0, ..song(true, 1.0) }.at(1004 * SECOND), 0);
        assert_eq!(Timeline { updated: 0, ..song(true, 1.0) }.at(1004 * SECOND), 10 * SECOND);
    }

    #[test]
    fn times_read_like_a_clock() {
        for (seconds, remaining, expected) in [
            (0, false, "0:00"),
            (65, false, "1:05"),
            (754, true, "-12:34"),
            (3729, true, "-1:02:09"),
            (i64::MAX / SECOND, true, "-23:59:59"),
        ] {
            let text = TimeText::new(seconds * SECOND, remaining);
            assert_eq!(String::from_utf16(text.as_slice()).unwrap(), expected);
        }
    }

    #[test]
    fn only_another_song_that_plays_counts() {
        let mut last = LastSong::default();
        let mut hear = |title: &str, artist: &str, playing| {
            let utf16 = |t: &str| t.encode_utf16().collect::<Vec<_>>();
            last.another(&utf16(title), &utf16(artist), playing)
        };
        // The first, even if it's found paused.
        assert!(!hear("One", "A", false));
        assert!(!hear("One", "A", true));
        assert!(hear("Two", "A", true));
        // Paused, resumed, and told again.
        assert!(!hear("Two", "A", false));
        assert!(!hear("Two", "A", true));
        assert!(!hear("Three", "A", false));
        assert!(hear("Three", "A", true));
        assert!(hear("Three", "B", true));
        assert!(!hear("", "", true));
        assert!(!hear("Three", "B", true));
    }
}
