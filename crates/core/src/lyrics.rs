//! Synced lyrics: what to ask for, reading the answers, and how far a line is sung. From Islet's
//! `LyricsService.cs`. Answers come from the internet, so nothing in them is trusted.

use crate::playback::SECOND;
use serde_json::Value;

/// Lines and letters beyond these are left out.
const MOST_LINES: usize = 1000;
const LONGEST_LINE: usize = 300;

/// Times are in Windows' ticks, places in UTF-16 units, as Windows draws them.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub at: i64,
    pub text: Vec<u16>,
    /// Empty if only the whole line is timed.
    pub words: Vec<Word>,
}

/// A word, or a syllable.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Word {
    pub start: usize,
    pub end: usize,
    pub begins: i64,
    pub ends: i64,
}

impl Line {
    fn new(at: i64, text: &str, mut words: Vec<Word>) -> Self {
        // A pause in the singing.
        let text = if text.trim().is_empty() { "♪" } else { text };
        let mut text: Vec<u16> = text.encode_utf16().collect();
        if text.len() > LONGEST_LINE {
            text.truncate(LONGEST_LINE);
            words.retain(|w| w.end <= LONGEST_LINE);
        }
        Self { at, text, words }
    }
}

/// The line being sung, if the first has begun.
pub fn line_at(lines: &[Line], time: i64) -> Option<usize> {
    lines.partition_point(|l| l.at <= time).checked_sub(1)
}

/// How much of a line is sung, in letters. `next` is when the line after it begins.
pub fn sung(line: &Line, next: Option<i64>, time: i64) -> f64 {
    let share = |from: i64, to: i64| ((time - from) as f64 / (to - from).max(1) as f64).clamp(0.0, 1.0);
    if line.words.is_empty() {
        // Before a long break it's done at a singing pace, not stretched over the break.
        let length = next.map_or(4 * SECOND, |n| n - line.at).clamp(SECOND / 2, 8 * SECOND);
        return share(line.at, line.at + length) * line.text.len() as f64;
    }
    match line.words.iter().rev().find(|w| w.begins <= time) {
        Some(w) => w.start as f64 + share(w.begins, w.ends) * (w.end - w.start) as f64,
        None => 0.0,
    }
}

/// The artist and title without what web players add, such as "The Strokes - Selfless (Official
/// Audio)" by "thestrokesVEVO".
pub fn clean(artist: &str, title: &str, from_browser: bool) -> (String, String) {
    let (given, channel) = (title, artist.to_string());
    let mut title = without_noise(title);
    let mut artist = artist.trim();
    if let Some(name) = strip_end(artist, "vevo") {
        artist = name.trim();
    } else if let Some(name) = strip_end(artist, "topic").and_then(|a| a.trim_end().strip_suffix('-')) {
        artist = name.trim();
    }
    let mut artist = artist.to_string();
    if from_browser {
        title = title.replace(" – ", " - ").replace(" — ", " - ");
        // "Paramore: Still Into You" by a label, but not a "Suite: Judy Blue Eyes" by its own band.
        if let Some((name, song)) = title.split_once(": ").filter(|_| !title.contains(" - ") && is_clip(&channel, given)) {
            title = format!("{name} - {song}");
        }
        // "Artist - Song | A COLORS SHOW"
        if let Some((song, _)) = title.split_once(" | ").filter(|(song, _)| song.contains(" - ")) {
            title.truncate(song.len());
        }
    }
    if let Some((before, after)) = title.split_once(" - ").filter(|(before, _)| !before.is_empty()) {
        let (before, after) = (before.trim().to_string(), after.trim().to_string());
        if is_version(&after) {
            title = before;
        } else if from_browser {
            (artist, title) = (before, after);
        }
    }
    (artist, title)
}

/// Whether a video is the song's own film, which often starts before the song does. YouTube's
/// "Artist - Topic" channels, lyric videos and "Official Audio" are the recording itself.
pub fn is_clip(channel: &str, title: &str) -> bool {
    let title = title.to_lowercase();
    !["lyric", "audio", "visualizer", "visualiser"].iter().any(|w| title.contains(w))
        && strip_end(channel.trim(), "- topic").is_none()
}

/// Moves lyrics later, or earlier.
pub fn shift(lines: &mut [Line], by: i64) {
    for line in lines {
        line.at += by;
        for word in &mut line.words {
            (word.begins, word.ends) = (word.begins + by, word.ends + by);
        }
    }
}

/// Lyrics, and the length of the recording they were timed to, or 0 if unknown.
pub type Timed = (Vec<Line>, i64);

/// Cuts brackets that only say what kind of recording or video it is.
fn without_noise(title: &str) -> String {
    const NOISE: [&str; 13] = [
        "official", "video", "audio", "lyric", "visualizer", "visualiser", "remaster", "hd", "hq", "4k", "explicit",
        "mv", "live",
    ];
    let (mut kept, mut rest) = (String::new(), title);
    while let Some(open) = rest.find(['(', '[']) {
        let Some(close) = rest[open..].find([')', ']']).map(|c| open + c + 1) else { break };
        let inside = rest[open..close].to_lowercase();
        kept.push_str(&rest[..open]);
        if NOISE.iter().any(|n| inside.contains(n)) {
            kept.truncate(kept.trim_end().len());
        } else {
            kept.push_str(&rest[open..close]);
        }
        rest = &rest[close..];
    }
    kept.push_str(rest);
    kept.trim().to_string()
}

/// "Remastered 2011", "2009 Remaster" or "Live at ..." after a dash is a version, not a title.
fn is_version(text: &str) -> bool {
    const VERSIONS: [&str; 15] = [
        "remaster", "live", "version", "edit", "mix", "remix", "mono", "stereo", "demo", "acoustic", "bonus", "radio",
        "single", "instrumental", "from",
    ];
    let text = text.to_lowercase();
    let year = text.chars().take_while(char::is_ascii_digit).count() == 4 && text[4..].starts_with(char::is_whitespace);
    let text = if year { text[4..].trim_start() } else { &text };
    VERSIONS.iter().any(|v| text.starts_with(v))
}

fn strip_end<'a>(text: &'a str, end: &str) -> Option<&'a str> {
    let at = text.len().checked_sub(end.len())?;
    text.get(at..)?.eq_ignore_ascii_case(end).then(|| &text[..at])
}

/// Letters and digits only, up to "feat. X", so the same name compares equal however it's written.
pub fn plain(text: &str) -> String {
    let text = text.to_lowercase();
    let guests = ["feat", "feat.", "ft", "ft.", "featuring"].iter().flat_map(|word| {
        text.match_indices(word).map(|(at, _)| at).filter(|&at| {
            !text[..at].ends_with(char::is_alphanumeric) && text[at + word.len()..].starts_with(char::is_whitespace)
        })
    });
    let end = guests.min().unwrap_or(text.len());
    text[..end].chars().filter(|c| c.is_alphanumeric()).collect()
}

/// A song to look for, cleaned. The duration is in ticks, or 0 if unknown.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub artist: String,
    pub title: String,
    pub album: String,
    pub duration: i64,
    /// It's a music video's film.
    pub clip: bool,
}

impl Wanted {
    fn seconds(&self) -> i64 {
        (self.duration + SECOND / 2) / SECOND
    }

    /// The lyrics as they go with this video. One longer than its song most likely begins with the
    /// extra, so they come that much later.
    // shortcut: wrong if the extra is at the end, which nothing here can tell. The owner can move them.
    pub fn fit(&self, (mut lines, length): Timed) -> Vec<Line> {
        let intro = self.duration - length;
        if self.clip && length > 0 && intro > SECOND / 2 {
            shift(&mut lines, intro);
        }
        lines
    }

    /// Where Apple's catalogue is asked for the song's cover.
    pub fn itunes(&self) -> String {
        let term = escape(format!("{} {}", self.artist, self.title).trim());
        format!("/search?media=music&entity=song&limit=10&term={term}")
    }

    /// The cover's place on Apple's servers, from the song itself if it's there, else from another
    /// version of it.
    pub fn read_itunes(&self, answer: &str) -> Option<(String, String)> {
        let answer: Value = serde_json::from_str(answer).ok()?;
        let songs = answer["results"].as_array()?;
        let word = |item: &Value, name: &str| item[name].as_str().unwrap_or("").to_string();
        let mut found = songs.iter().filter(|i| self.same_song(&word(i, "trackName")) && self.same_artist(&word(i, "artistName")));
        let first = found.clone().next()?;
        let song = found.find(|i| plain(&word(i, "trackName")) == plain(&self.title)).unwrap_or(first);
        let address = word(song, "artworkUrl100");
        let (host, path) = address.strip_prefix("https://")?.split_once('/')?;
        // Only ever there, whatever the answer says.
        host.ends_with(".mzstatic.com").then(|| (host.into(), format!("/{}", path.replace("100x100bb", "300x300bb"))))
    }

    /// Where the song's half-minute preview is, from an answer to `itunes`: only this song by this artist.
    pub fn read_preview(&self, answer: &str) -> Option<(String, String)> {
        let answer: Value = serde_json::from_str(answer).ok()?;
        let word = |item: &Value, name: &str| item[name].as_str().unwrap_or("").to_string();
        let mut found = answer["results"].as_array()?.iter().filter(|i| {
            self.same_song(&word(i, "trackName")) && self.same_artist(&word(i, "artistName")) && !word(i, "previewUrl").is_empty()
        });
        let first = found.clone().next()?;
        let song = found.find(|i| plain(&word(i, "trackName")) == plain(&self.title)).unwrap_or(first);
        let address = word(song, "previewUrl");
        let (host, path) = address.strip_prefix("https://")?.split_once('/')?;
        // The address is put together again to be played, so nothing in the host may make it mean another.
        let named = host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b));
        (named && (host.ends_with(".itunes.apple.com") || host.ends_with(".mzstatic.com")))
            .then(|| (host.into(), format!("/{path}")))
    }

    fn same_song(&self, name: &str) -> bool {
        let (name, title) = (plain(name), plain(&self.title));
        !name.is_empty() && !title.is_empty() && (name.starts_with(&title) || title.starts_with(&name))
    }

    fn same_artist(&self, by: &str) -> bool {
        let (by, artist) = (plain(by), plain(&self.artist));
        !artist.is_empty() && !by.is_empty() && (by.contains(&artist) || artist.contains(&by))
    }

    pub fn better_lyrics(&self) -> String {
        let (s, a, al) = (escape(&self.title), escape(&self.artist), escape(&self.album));
        format!("/getLyrics?s={s}&a={a}&al={al}&d={}", self.seconds())
    }

    /// LRCLIB's exact match, which needs the duration.
    pub fn lrclib_get(&self) -> Option<String> {
        let album = if self.album.is_empty() { String::new() } else { format!("&album_name={}", escape(&self.album)) };
        let (title, artist) = (escape(&self.title), escape(&self.artist));
        (self.duration > 0)
            .then(|| format!("/api/get?track_name={title}&artist_name={artist}{album}&duration={}", self.seconds()))
    }

    pub fn lrclib_search(&self) -> String {
        let artist = if self.artist.is_empty() { String::new() } else { format!("&artist_name={}", escape(&self.artist)) };
        format!("/api/search?track_name={}{artist}", escape(&self.title))
    }

    /// The result for the same song whose length is closest. Another length is probably another
    /// recording, whose lines would be early or late all the way through.
    pub fn pick(&self, results: &str) -> Option<Timed> {
        const FARTHEST: f64 = 3.0;
        let results: Value = serde_json::from_str(results).ok()?;
        let gap = |item: &Value| {
            let word = |name: &str| item[name].as_str().unwrap_or("");
            // Search is loose, so without a length to compare the artist must match too.
            if !self.same_song(word("trackName"))
                || !item["syncedLyrics"].is_string()
                || self.duration <= 0 && !self.same_artist(word("artistName"))
            {
                return None;
            }
            let length = item["duration"].as_f64().filter(|_| self.duration > 0);
            Some(length.map_or(0.0, |l| (l - self.duration as f64 / SECOND as f64).abs())).filter(|&g| g <= FARTHEST)
        };
        let close = results.as_array()?.iter().filter_map(|item| Some((gap(item)?, item)));
        lines_of(close.min_by(|a, b| a.0.total_cmp(&b.0))?.1)
    }
}

/// Where Apple's catalogue is asked about an artist. Only the name goes.
pub fn itunes_artist(name: &str) -> String {
    format!("/search?media=music&entity=musicArtist&limit=5&term={}", escape(name))
}

/// The artist's genre from that answer, empty if the catalogue doesn't know. `None` if it isn't an answer.
pub fn read_itunes_artist(name: &str, answer: &str) -> Option<String> {
    let answer: Value = serde_json::from_str(answer).ok()?;
    let wanted = plain(name);
    let same = |item: &&Value| !wanted.is_empty() && item["artistName"].as_str().is_some_and(|by| plain(by) == wanted);
    let mut found = answer["results"].as_array()?.iter().filter(same);
    Some(found.find_map(|i| i["primaryGenreName"].as_str()).unwrap_or("").into())
}

pub(crate) fn escape(text: &str) -> String {
    use std::fmt::Write;
    text.bytes().fold(String::new(), |mut made, b| {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            made.push(b.into());
        } else {
            let _ = write!(made, "%{b:02X}"); // writing to a String can't fail
        }
        made
    })
}

/// One song from LRCLIB.
pub fn read_lrclib(answer: &str) -> Option<Timed> {
    lines_of(&serde_json::from_str(answer).ok()?)
}

fn lines_of(item: &Value) -> Option<Timed> {
    if item["instrumental"] == true {
        return None;
    }
    let length = item["duration"].as_f64().unwrap_or(0.0).clamp(0.0, 86_400.0);
    Some((read_lrc(item["syncedLyrics"].as_str()?)?, (length * SECOND as f64) as i64))
}

/// Better Lyrics' answer. A weak match is likely another song.
pub fn read_better_lyrics(answer: &str) -> Option<Timed> {
    let answer: Value = serde_json::from_str(answer).ok()?;
    if answer["score"].as_f64().is_some_and(|score| score < 0.6) {
        return None;
    }
    let text = answer["ttml"].as_str()?;
    let body = text.split_once("<body").and_then(|(_, after)| after.split_once('>'));
    let length = body.and_then(|(body, _)| attribute(body, "dur")).and_then(clock_time);
    Some((read_ttml(text)?, length.unwrap_or(0)))
}

/// "[mm:ss.xx] text" lines. One that repeats can have several times.
fn read_lrc(text: &str) -> Option<Vec<Line>> {
    let mut lines = vec![];
    for line in text.lines() {
        let (mut rest, mut times) = (line.trim(), vec![]);
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            let Some(at) = tag.contains(':').then(|| clock_time(tag)).flatten() else { break };
            times.push(at);
            rest = after.trim_start();
        }
        lines.extend(times.into_iter().map(|at| Line::new(at, rest, vec![])));
        if lines.len() > MOST_LINES {
            break;
        }
    }
    in_order(lines)
}

fn in_order(mut lines: Vec<Line>) -> Option<Vec<Line>> {
    lines.sort_by_key(|l| l.at);
    lines.truncate(MOST_LINES);
    (!lines.is_empty()).then_some(lines)
}

/// "11.630", "3:29.868" or "1:02:03.5"
fn clock_time(text: &str) -> Option<i64> {
    let mut seconds = 0.0;
    for part in text.split(':') {
        // Not "inf", "1e9" or "-5", which would also read as numbers.
        if !part.starts_with(|c: char| c.is_ascii_digit()) || part.contains(['e', 'E']) {
            return None;
        }
        seconds = seconds * 60.0 + part.parse::<f64>().ok()?;
    }
    (seconds < 86_400.0).then(|| (seconds * SECOND as f64).round() as i64)
}

/// Apple's kind of TTML: a `<p>` for each line and, if words are timed, a `<span>` for each, with
/// the spaces in between. Background voices have a role, and are left out.
fn read_ttml(text: &str) -> Option<Vec<Line>> {
    /// A silence this long gets a line of its own, as in LRCLIB's lyrics.
    const BREAK: i64 = 4 * SECOND;
    /// The line being read.
    struct Reading {
        begins: Option<i64>,
        ends: Option<i64>,
        text: String,
        words: Vec<Word>,
    }
    let (mut lines, mut last_end) = (vec![], None);
    let mut line: Option<Reading> = None;
    // Spans that are open, how deep the one to leave out is, and the word being read.
    let (mut depth, mut skipping, mut word) = (0, None, None);
    let mut rest = text;
    while !rest.is_empty() && lines.len() < MOST_LINES {
        let (words, after) = rest.split_at(rest.find('<').unwrap_or(rest.len()));
        if let (Some(line), None) = (&mut line, skipping) {
            unescape(words, &mut line.text);
        }
        let Some((tag, after)) = after.strip_prefix('<').and_then(|a| a.split_once('>')) else { break };
        rest = after;
        let (tag, closes) = tag.strip_prefix('/').map_or((tag, false), |t| (t, true));
        let (tag, empty) = tag.strip_suffix('/').map_or((tag, false), |t| (t, true));
        let name = tag.split_whitespace().next().unwrap_or("");
        let time = |name: &str| attribute(tag, name).and_then(clock_time);
        match (name.rsplit(':').next().unwrap_or(""), closes) {
            _ if empty => {}
            ("p", false) => {
                line = Some(Reading { begins: time("begin"), ends: time("end"), text: String::new(), words: vec![] });
                (depth, skipping, word) = (0, None, None);
            }
            ("p", true) => {
                if let Some(Reading { begins: Some(begins), ends, text, words }) = line.take() {
                    if let Some(quiet) = last_end.filter(|&end| begins - end >= BREAK) {
                        lines.push(Line::new(quiet, "", vec![]));
                    }
                    lines.push(Line::new(begins, text.trim_end(), words));
                    last_end = ends;
                }
            }
            ("span", false) => {
                depth += 1;
                if skipping.is_none() && attribute(tag, "role").is_some() {
                    skipping = Some(depth);
                } else if let (1, Some(line)) = (depth, &line) {
                    word = time("begin").zip(time("end")).map(|times| (line.text.encode_utf16().count(), times));
                }
            }
            ("span", true) => {
                if let (1, None, Some(Reading { text, words, .. }), Some((start, (begins, ends)))) =
                    (depth, skipping, &mut line, word)
                {
                    words.push(Word { start, end: text.encode_utf16().count(), begins, ends });
                }
                if skipping == Some(depth) {
                    skipping = None;
                }
                word = None;
                depth -= 1;
            }
            _ => {}
        }
    }
    in_order(lines)
}

/// The value of an attribute, whatever its prefix.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some((before, after)) = rest.split_once('=') {
        let quote = after.chars().next().filter(|q| ['"', '\''].contains(q))?;
        let (value, after) = after[1..].split_once(quote)?;
        let key = before.split_whitespace().last().unwrap_or("");
        if key.rsplit(':').next() == Some(name) {
            return Some(value);
        }
        rest = after;
    }
    None
}

fn unescape(mut from: &str, to: &mut String) {
    while let Some((before, after)) = from.split_once('&') {
        to.push_str(before);
        let known = after.split_once(';').and_then(|(name, after)| {
            let number = |digits: &str, base| u32::from_str_radix(digits, base).ok().and_then(char::from_u32);
            let letter = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                _ => match name.strip_prefix('#')? {
                    hex if hex.starts_with(['x', 'X']) => number(&hex[1..], 16)?,
                    digits => number(digits, 10)?,
                },
            };
            Some((letter, after))
        });
        let (letter, after) = known.unwrap_or(('&', after));
        to.push(letter);
        from = after;
    }
    to.push_str(from);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(line: &Line) -> String {
        String::from_utf16(&line.text).unwrap()
    }

    fn seconds(s: f64) -> i64 {
        (s * SECOND as f64).round() as i64
    }

    #[test]
    fn cleans_what_web_players_add() {
        for (artist, title, want_artist, want_title) in [
            ("thestrokesVEVO", "The Strokes - Selfless (Official Audio)", "The Strokes", "Selfless"),
            ("Some Lyrics Channel", "Daft Punk - Something About Us [Official Video]", "Daft Punk", "Something About Us"),
            ("Adele - Topic", "Hello", "Adele", "Hello"),
            ("The Beatles", "Let It Be - Remastered 2009", "The Beatles", "Let It Be"),
            ("Neil Young", "Down by the River - 2009 Remaster", "Neil Young", "Down by the River"),
            ("Radiohead", "Creep - Live", "Radiohead", "Creep"),
            ("Artist", "Song (Lyrics)", "Artist", "Song"),
            ("Artist", "Song (Part 2) [HD] (é", "Artist", "Song (Part 2) (é"),
            ("米津玄師", "打上花火", "米津玄師", "打上花火"),
            ("Fueled By Ramen", "Paramore: Still Into You [OFFICIAL VIDEO]", "Paramore", "Still Into You"),
            ("Crosby, Stills & Nash - Topic", "Suite: Judy Blue Eyes", "Crosby, Stills & Nash", "Suite: Judy Blue Eyes"),
            ("Atlantic Records", "Ed Sheeran – Shape of You", "Ed Sheeran", "Shape of You"),
            ("COLORS", "Doja Cat - Juicy | A COLORS SHOW", "Doja Cat", "Juicy"),
        ] {
            assert_eq!(clean(artist, title, true), (want_artist.into(), want_title.into()), "{title}");
        }
        // Apps give the real artist, so a dash is part of the name.
        assert_eq!(clean("Artist", "Part One - Part Two", false).1, "Part One - Part Two");
    }

    #[test]
    fn names_compare_equal_however_they_are_written() {
        for same in ["Selfless", "selfless (feat. X)", "SELF-LESS ft Y", "Selfless featuring Z & Q"] {
            assert_eq!(plain(same), "selfless", "{same}");
        }
        assert_eq!(plain("Left Defeat it"), "leftdefeatit");
    }

    #[test]
    fn asks_with_every_letter_safe_in_an_address() {
        let wanted = Wanted { artist: "AC/DC & é".into(), title: "What? #1".into(), album: String::new(), duration: 200 * SECOND, clip: false };
        assert_eq!(wanted.better_lyrics(), "/getLyrics?s=What%3F%20%231&a=AC%2FDC%20%26%20%C3%A9&al=&d=200");
        assert!(wanted.lrclib_get().unwrap().ends_with("&duration=200"));
        assert_eq!(Wanted { duration: 0, ..wanted }.lrclib_get(), None);
    }

    #[test]
    fn reads_line_times_in_order_and_repeats() {
        let lrc = "[ar: Someone]\r\n[00:12.50] Second\n[00:01.00] First\n[01:02.25][00:30.00] Chorus\nno line\n[00:40.00]";
        let lines = read_lrc(lrc).unwrap();
        assert_eq!(lines.iter().map(text).collect::<Vec<_>>(), ["First", "Second", "Chorus", "♪", "Chorus"]);
        assert_eq!((lines[1].at, lines[4].at), (seconds(12.5), seconds(62.25)));
        assert!(read_lrc("just some text").is_none());
        for odd in ["[0:inf] x", "[0:1e9] x", "[-1:00] x", "[99999:00] x", "[:] x", "[0:0", "["] {
            assert!(read_lrc(odd).is_none(), "{odd}");
        }
    }

    #[test]
    fn instrumentals_and_odd_answers_have_no_lyrics() {
        assert!(read_lrclib(r#"{ "instrumental": true, "syncedLyrics": "[00:01.00] x" }"#).is_none());
        for odd in ["", "<html>", "[]", "7", r#"{ "syncedLyrics": null }"#, r#"{ "ttml": "<p begin='1'" }"#] {
            assert!(read_lrclib(odd).is_none() && read_better_lyrics(odd).is_none(), "{odd}");
        }
    }

    #[test]
    fn picks_the_same_song_with_the_closest_length() {
        const RESULTS: &str = r#"[
            { "trackName": "Selfless", "artistName": "The Strokes", "duration": 222, "syncedLyrics": "[00:01.00] album" },
            { "trackName": "Selfless", "artistName": "The Strokes", "duration": 260, "syncedLyrics": "[00:01.00] live" },
            { "trackName": "Selfless", "artistName": "Cover Band", "duration": 224, "syncedLyrics": null },
            { "trackName": "Something Else", "artistName": "The Strokes", "duration": 222, "syncedLyrics": "[00:01.00] other" }
        ]"#;
        let pick = |artist: &str, title: &str, duration| {
            let wanted = Wanted { artist: artist.into(), title: title.into(), album: String::new(), duration: duration * SECOND, clip: false };
            wanted.pick(RESULTS).map(|(l, _)| text(&l[0]))
        };
        assert_eq!(pick("The Strokes", "Selfless", 224).as_deref(), Some("album"));
        assert_eq!(pick("The Strokes", "Selfless (feat. X)", 259).as_deref(), Some("live"));
        assert_eq!(pick("The Strokes", "Selfless", 227), None);
        assert_eq!(pick("The Strokes", "Bad Decisions", 222), None);
        // With no length to compare, the artist has to match.
        assert_eq!(pick("Adele", "Selfless", 0), None);
        assert_eq!(pick("", "Selfless", 0), None);
        assert_eq!(pick("Strokes", "Selfless", 0).as_deref(), Some("album"));
        assert_eq!(pick("The Strokes", "♪♪", 222), None);
    }

    const WORDS: &str = r#"<tt xmlns:ttm="x"><head><metadata><ttm:agent xml:id="v1"/></metadata></head><body dur="3:36.019"><div>
        <p begin="11.630" end="13.660"><span begin="11.630" end="11.904">Can&apos;t</span> <span begin="11.904" end="12.091">count</span> <span begin="12.091" end="12.500">to</span><span begin="12.500" end="13.660">gether</span><span ttm:role="x-bg"><span begin="13.0" end="13.5">(ooh)</span></span></p>
        <p begin="1:20.000" end="1:22.000">Rock &#38; roll &amp;c &odd</p></div></body></tt>"#;

    #[test]
    fn timed_words_keep_their_place_and_time() {
        let lines = read_ttml(WORDS).unwrap();
        assert_eq!(lines.iter().map(text).collect::<Vec<_>>(), ["Can't count together", "♪", "Rock & roll &c &odd"]);
        assert_eq!(lines.iter().map(|l| l.at).collect::<Vec<_>>(), [11.63, 13.66, 80.0].map(seconds));
        assert_eq!(lines[0].words.len(), 4);
        assert_eq!(lines[0].words[2], Word { start: 12, end: 14, begins: seconds(12.091), ends: seconds(12.5) });
        assert_eq!(lines[0].words[3].end, 20);
        assert!(lines[2].words.is_empty());
    }

    #[test]
    fn a_music_video_longer_than_its_song_has_its_lyrics_later() {
        let answer = serde_json::json!({ "ttml": WORDS }).to_string();
        let first = |clip, video| {
            let wanted = Wanted { artist: "A".into(), title: "T".into(), album: String::new(), duration: seconds(video), clip };
            let line = wanted.fit(read_better_lyrics(&answer).unwrap()).remove(0);
            (line.at, line.words[0].begins)
        };
        // The song is 216.019 long.
        assert_eq!(first(true, 220.019), (seconds(15.63), seconds(15.63)));
        assert_eq!(first(true, 216.3), (seconds(11.63), seconds(11.63)));
        assert_eq!(first(true, 200.0), (seconds(11.63), seconds(11.63)));
        assert_eq!(first(false, 220.019), (seconds(11.63), seconds(11.63)));
        assert_eq!(read_lrclib(r#"{ "duration": 211.5, "syncedLyrics": "[00:01.00] x" }"#).unwrap().1, seconds(211.5));
        assert!(is_clip("ParamoreVEVO", "Paramore: Decode [OFFICIAL VIDEO]") && !is_clip("Prince - Topic", "Purple Rain"));
        assert!(!is_clip("thestrokesVEVO", "The Strokes - Selfless (Official Audio)"));
    }

    #[test]
    fn finds_the_songs_own_cover() {
        let item = |name: &str, by: &str, art: &str| {
            serde_json::json!({ "trackName": name, "artistName": by, "artworkUrl100": art })
        };
        let wanted = Wanted { artist: "Paramore".into(), title: "Decode".into(), album: String::new(), duration: 0, clip: true };
        let find = |items: &[Value]| wanted.read_itunes(&serde_json::json!({ "results": items }).to_string());
        let art = |n: u8| format!("https://is1-ssl.mzstatic.com/image/{n}/100x100bb.jpg");
        let live = item("Decode (Live)", "Paramore", &art(1));
        let want = |n: u8| Some(("is1-ssl.mzstatic.com".to_string(), format!("/image/{n}/300x300bb.jpg")));
        assert_eq!(find(&[item("Decode", "Cover Band", &art(3)), live.clone(), item("Decode", "Paramore", &art(2))]), want(2));
        assert_eq!(find(&[live]), want(1));
        for address in ["https://evil.example/a", "http://is1-ssl.mzstatic.com/a", "https://evilmzstatic.com/a", ""] {
            assert_eq!(find(&[item("Decode", "Paramore", address)]), None, "{address}");
        }
        assert_eq!(wanted.read_itunes("<html>"), None);
    }

    #[test]
    fn finds_the_preview_of_that_song_by_that_artist_and_only_on_apples_servers() {
        let wanted = Wanted { artist: "Paramore".into(), title: "Decode".into(), album: String::new(), duration: 0, clip: false };
        let item = |name: &str, by: &str, at: &str| serde_json::json!({ "trackName": name, "artistName": by, "previewUrl": at });
        let find = |items: &[Value]| wanted.read_preview(&serde_json::json!({ "results": items }).to_string());
        let good = "https://audio-ssl.itunes.apple.com/a/b.m4a";
        let other = "https://is1-ssl.mzstatic.com/live.m4a";
        let found = find(&[item("Decode", "Cover Band", other), item("Decode (Live)", "Paramore", other), item("Decode", "Paramore", good)]);
        assert_eq!(found, Some(("audio-ssl.itunes.apple.com".into(), "/a/b.m4a".into())));
        assert_eq!(find(&[item("Ignorance", "Paramore", good), item("Decode", "Cover Band", good)]), None);
        for at in [
            "http://audio-ssl.itunes.apple.com/a",
            "https://itunes.apple.com.evil.example/a",
            "https://evil.example#.mzstatic.com/a",
            "https://evil.example?.itunes.apple.com/a",
            "https://user@evil.mzstatic.com/a",
            "",
        ] {
            assert_eq!(find(&[item("Decode", "Paramore", at)]), None, "{at}");
        }
        assert_eq!(wanted.read_preview("<html>"), None);
    }

    #[test]
    fn an_artists_genre_is_theirs_alone() {
        let answer = serde_json::json!({ "results": [
            { "artistName": "Muse Tribute", "primaryGenreName": "Pop" },
            { "artistName": "MUSE", "primaryGenreName": "Rock" },
        ] });
        assert_eq!(read_itunes_artist("Muse", &answer.to_string()).as_deref(), Some("Rock"));
        assert_eq!(read_itunes_artist("Nobody", &answer.to_string()).as_deref(), Some(""));
        assert_eq!(read_itunes_artist("Muse", "Too many requests"), None);
        assert_eq!(itunes_artist("A & B"), "/search?media=music&entity=musicArtist&limit=5&term=A%20%26%20B");
    }

    #[test]
    fn words_light_as_they_are_sung() {
        let line = &read_ttml(WORDS).unwrap()[0];
        let at = |s| sung(line, None, seconds(s));
        assert_eq!((at(11.0), at(11.904), at(12.091), at(14.0)), (0.0, 6.0, 12.0, 20.0));
        assert!((at(13.08) - 17.0).abs() < 0.1);
    }

    #[test]
    fn a_line_without_timed_words_lights_evenly_but_not_over_a_long_break() {
        let line = Line::new(seconds(10.0), "0123456789", vec![]);
        let at = |next, s| sung(&line, next, seconds(s));
        assert_eq!((at(Some(seconds(12.0)), 9.0), at(Some(seconds(12.0)), 11.0)), (0.0, 5.0));
        assert_eq!(at(Some(seconds(60.0)), 18.0), 10.0);
        assert_eq!(at(None, 14.0), 10.0);
    }

    #[test]
    fn finds_the_line_being_sung() {
        let lines = read_lrc("[00:01.00] A\n[00:05.00] B\n[00:09.00] C").unwrap();
        for (time, line) in [(0.5, None), (1.0, Some(0)), (4.99, Some(0)), (5.0, Some(1)), (600.0, Some(2))] {
            assert_eq!(line_at(&lines, seconds(time)), line);
        }
    }

    #[test]
    fn an_endless_answer_is_cut() {
        let lines = read_lrc(&format!("[00:01.00] {}\n", "x".repeat(5000)).repeat(3000)).unwrap();
        assert_eq!((lines.len(), lines[0].text.len()), (MOST_LINES, LONGEST_LINE));
    }
}
