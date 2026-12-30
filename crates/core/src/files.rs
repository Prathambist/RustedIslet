//! The settings file, in `%AppData%\RustedIslet`. It starts as a copy of Islet's, which is only read.

use crate::settings::{Change, Settings, change};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const NAME: &str = "settings.json";

pub fn settings() -> Settings {
    let found = Settings::read(&text());
    found.or_else(|| Settings::read("{}")).expect("an empty object is always settings")
}

/// The file as it is, or an empty one.
pub fn text() -> String {
    let found = folder().and_then(|folder| {
        let text = load(&folder);
        text.or_else(|| {
            let islets = fs::read_to_string(folder.with_file_name("Islet").join(NAME)).ok()?;
            Settings::read(&islets)?;
            // If it can't be written now, it's copied again next time.
            let _ = write(&folder.join(NAME), &islets);
            Some(islets)
        })
    });
    found.unwrap_or_else(|| "{}".into())
}

/// Changes the file as it is now, so nothing edited meanwhile is lost, and returns what it says and
/// whether it could be written.
// shortcut: two programs saving in the same few milliseconds could lose one change, lock it if they ever save often.
pub fn save(what: Change) -> Option<(Settings, io::Result<()>)> {
    let folder = folder()?;
    let text = change(&load(&folder).unwrap_or_else(|| "{}".into()), what)?;
    let written = write(&folder.join(NAME), &text);
    Some((Settings::read(&text)?, written))
}

const TIMER: &str = "timer.json";

/// Keeps the timer for when the island starts again, or forgets it.
pub fn save_timer(saved: Option<&str>) {
    let Some(file) = folder().map(|f| f.join(TIMER)) else { return };
    // If it can't be written, the timer only counts until the island closes.
    let _ = match saved {
        // Written over, as an old one is worth nothing.
        Some(text) => fs::write(file, text),
        None => fs::remove_file(file),
    };
}

pub fn timer() -> Option<String> {
    fs::read_to_string(folder()?.join(TIMER)).ok()
}

const NUDGES: &str = "lyric-timing.json";
/// How many songs' nudges are kept. Past this, the oldest go.
const MOST_NUDGES: usize = 500;

fn nudges(folder: &Path) -> Vec<(String, f64)> {
    let text = fs::read_to_string(folder.join(NUDGES)).ok();
    text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// How many seconds later the owner moved this song's lyrics.
pub fn nudge(song: &str) -> f64 {
    let found = folder().and_then(|f| nudges(&f).into_iter().find(|n| n.0 == song));
    found.map_or(0.0, |n| n.1.clamp(-30.0, 30.0))
}

pub fn save_nudge(song: &str, seconds: f64) {
    if let Some(folder) = folder() {
        keep_nudge(&folder, song, seconds);
    }
}

fn keep_nudge(folder: &Path, song: &str, seconds: f64) {
    let mut all = nudges(folder);
    all.retain(|n| n.0 != song);
    if seconds != 0.0 {
        all.push((song.into(), seconds));
    }
    all.drain(..all.len().saturating_sub(MOST_NUDGES));
    // If it can't be written, the lyrics stay moved until the next song.
    let _ = serde_json::to_string(&all).map(|text| write(&folder.join(NUDGES), &text));
}

/// Another folder can be named for testing.
pub fn folder() -> Option<PathBuf> {
    let other = std::env::var_os("RUSTEDISLET_DATA").map(PathBuf::from);
    other.or_else(|| Some(PathBuf::from(std::env::var_os("APPDATA")?).join("RustedIslet")))
}

/// The file's text, or its backup's. One that can't be read is kept aside, not saved over.
fn load(folder: &Path) -> Option<String> {
    let file = folder.join(NAME);
    let read = |file: &Path| fs::read_to_string(file).ok().filter(|text| Settings::read(text).is_some());
    read(&file).or_else(|| {
        let _ = fs::rename(&file, file.with_extension("json.unreadable"));
        read(&file.with_extension("json.bak"))
    })
}

/// Written beside the old one first, so a crash can't leave half a file.
pub(crate) fn write(file: &Path, text: &str) -> io::Result<()> {
    fs::create_dir_all(file.parent().unwrap_or(file))?;
    let (new, old) = (file.with_extension("json.tmp"), file.with_extension("json.bak"));
    let mut out = File::create(&new)?;
    out.write_all(text.as_bytes())?;
    out.sync_all()?;
    drop(out);
    if file.exists() {
        fs::rename(file, old)?;
    }
    fs::rename(new, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moved_lyrics_are_remembered_until_moved_back() {
        let folder = std::env::temp_dir().join(format!("rustedislet-nudge-{}", std::process::id()));
        keep_nudge(&folder, "first", 1.0);
        keep_nudge(&folder, "a|b", 0.5);
        keep_nudge(&folder, "a|b", -1.5);
        assert_eq!(nudges(&folder), [("first".into(), 1.0), ("a|b".into(), -1.5)]);
        keep_nudge(&folder, "a|b", 0.0);
        assert_eq!(nudges(&folder), [("first".into(), 1.0)]);
        for n in 0..MOST_NUDGES {
            keep_nudge(&folder, &n.to_string(), 1.0);
        }
        let all = nudges(&folder);
        assert!(all.len() == MOST_NUDGES && all.iter().all(|n| n.0 != "first"));
        fs::write(folder.join(NUDGES), "{").unwrap();
        assert!(nudges(&folder).is_empty());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_broken_file_is_kept_and_its_backup_used() {
        let folder = std::env::temp_dir().join(format!("rustedislet-test-{}", std::process::id()));
        let file = folder.join(NAME);
        write(&file, r#"{ "Size": "Small" }"#).unwrap();
        write(&file, r#"{ "Size": "Large" }"#).unwrap();
        assert!(load(&folder).unwrap().contains("Large"));
        fs::write(&file, "{ \"Size\": ").unwrap();
        assert!(load(&folder).unwrap().contains("Small"));
        assert_eq!(fs::read_to_string(folder.join("settings.json.unreadable")).unwrap(), "{ \"Size\": ");
        // Saving after that keeps the backup it came from.
        write(&file, r#"{ "Size": "Default" }"#).unwrap();
        assert!(load(&folder).unwrap().contains("Default"));
        assert!(fs::read_to_string(folder.join("settings.json.bak")).unwrap().contains("Small"));
        fs::remove_dir_all(&folder).unwrap();
    }
}
