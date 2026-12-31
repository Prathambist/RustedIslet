//! Where the listening is kept: `listening.json`, a file for each month in `listening`, and the
//! pictures in `covers`, all as Islet writes them. They start as a copy of Islet's, which are only read.
//! The island adds to them and the Settings window reads and trims them, so each holds a lock meanwhile.

use crate::date::Date;
use crate::files::{folder, write};
use crate::listening::{self, Day, Known, Period, Unsaved, split};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

const KNOWN: &str = "listening.json";
const MONTHS: &str = "listening";
const COVERS: &str = "covers";

pub struct History {
    folder: PathBuf,
    _lock: File,
}

/// What the island shows of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Today {
    pub date: Option<Date>,
    pub seconds: f64,
    pub artist: String,
    /// The cover of that artist's most heard song today that has one, or empty.
    pub cover: String,
}

/// All of it, to look through.
#[derive(Default)]
pub struct Kept {
    pub days: BTreeMap<Date, Day>,
    pub known: Known,
    covers: HashSet<String>,
}

impl Kept {
    pub fn period(&self, first: Date, last: Date) -> Period {
        listening::period(&self.days, &self.known, (first, last), |song| {
            let cover = self.known.song(song)?["Cover"].as_str()?;
            self.covers.contains(cover).then(|| cover.to_string())
        })
    }

    /// When counting began.
    pub fn first_day(&self) -> Option<Date> {
        self.known.date("CountingSince").or_else(|| self.days.keys().next().copied())
    }

    /// Whether to look for a picture for it, as one that wasn't found is only asked for again after a week.
    pub fn may_look_for(&self, song: &str, today: Date) -> bool {
        let asked = self.known.song(song).and_then(|s| s["NotFoundOn"].as_str()).and_then(Date::parse);
        asked.is_none_or(|on| today.since(on) >= 7)
    }
}

/// Where a cover named in there is.
pub fn cover_file(name: &str) -> Option<PathBuf> {
    // Only a plain name, so nothing in the file can point elsewhere.
    let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '.') && !name.starts_with('.');
    plain.then(folder)?.map(|f| f.join(COVERS).join(name))
}

/// The name for a song's cover, the same for all of an album.
pub fn cover_name(song: &str, album: &str) -> String {
    let (title, artist) = split(song);
    let of = format!("{}|{artist}", if album.is_empty() { title } else { album }).to_lowercase();
    // FNV-1a, which is the same on every run.
    let hash = of.bytes().fold(0xCBF2_9CE4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3));
    format!("{hash:016x}.jpg")
}

impl History {
    /// Waits for the other program to be done with it. The first time, it brings Islet's over.
    pub fn open() -> io::Result<Self> {
        Self::at(folder().ok_or(ErrorKind::NotFound)?)
    }

    fn at(folder: PathBuf) -> io::Result<Self> {
        let months = folder.join(MONTHS);
        fs::create_dir_all(&months)?;
        let lock = File::options().create(true).truncate(false).write(true).open(months.join("lock"))?;
        lock.lock()?;
        let history = Self { folder, _lock: lock };
        history.bring_over()?;
        Ok(history)
    }

    /// `listening.json` comes last, so if this is cut short it's done again.
    fn bring_over(&self) -> io::Result<()> {
        let (to, from) = (self.folder.join(KNOWN), self.folder.with_file_name("Islet"));
        if to.exists() || to.with_extension("json.bak").exists() {
            return Ok(());
        }
        let Some(known) = read(&from.join(KNOWN))? else { return Ok(()) };
        fs::create_dir_all(self.folder.join(COVERS))?;
        for cover in fs::read_dir(from.join(COVERS)).into_iter().flatten().flatten() {
            // One that can't be copied is looked for online later.
            let _ = fs::copy(cover.path(), self.folder.join(COVERS).join(cover.file_name()));
        }
        for month in months(&from.join(MONTHS))? {
            if let Some(days) = read(&from.join(MONTHS).join(&month))? {
                save(&self.folder.join(MONTHS).join(&month), &days)?;
            }
        }
        save(&to, &known)
    }

    /// Adds what was heard. Returns the day so far, and which of the songs have no cover yet.
    pub fn add(&self, heard: &Unsaved, today: Date) -> io::Result<(Today, Vec<String>)> {
        let mut bare = vec![];
        // First, as if the days then can't be written, all of this can safely be done again.
        if !heard.songs.is_empty() || !heard.covers.is_empty() {
            let mut known = self.known()?;
            let mut new = known.learn(&heard.songs);
            for song in heard.songs.keys().filter(|s| !heard.covers.contains_key(*s)) {
                let has = |name: &str| self.folder.join(COVERS).join(name).exists();
                if known.song(song).and_then(|s| s["Cover"].as_str()).is_some_and(has) {
                    continue;
                }
                let name = cover_name(song, known.album(song));
                if has(&name) {
                    known.song_mut(song)["Cover"] = name.into();
                    new = true;
                } else {
                    bare.push(song.clone());
                }
            }
            for (song, cover) in &heard.covers {
                known.song_mut(song)["Cover"] = cover.as_str().into();
                new = true;
            }
            if new {
                save(&self.folder.join(KNOWN), &known.0)?;
            }
        }
        // Only the newest day is shown, which is in the newest month.
        let mut so_far = Today { date: Some(today), ..Today::default() };
        let mut months: BTreeMap<Date, Vec<(&Date, &Day)>> = BTreeMap::from([(today.month(), vec![])]);
        for day in &heard.days {
            months.entry(day.0.month()).or_default().push(day);
        }
        let mut changed = vec![];
        for (month, days) in months {
            let file = self.month(month);
            let mut all = read(&file)?.unwrap_or_default();
            for (date, more) in &days {
                let old = all.entry(date.to_string()).or_insert_with(|| Map::new().into());
                let mut day = Day::read(old);
                day.add(more);
                put(old, &day);
            }
            if let Some(day) = all.get(&today.to_string()).map(Day::read) {
                so_far.seconds = day.seconds;
                so_far.artist = day.top_artist().unwrap_or("").into();
                let known = self.known()?;
                let cover = |song| known.song(song)?["Cover"].as_str().filter(|name| self.folder.join(COVERS).join(name).exists());
                so_far.cover = day.songs_by(&so_far.artist).into_iter().find_map(cover).unwrap_or("").into();
            }
            if !days.is_empty() {
                changed.push((file, all));
            }
        }
        // shortcut: around midnight on the 1st, if only the second of two files can't be written, a minute counts twice.
        for (file, all) in changed {
            save(&file, &all)?;
        }
        Ok((so_far, bare))
    }

    pub fn read(&self) -> io::Result<Kept> {
        let mut days = BTreeMap::new();
        for month in months(&self.folder.join(MONTHS))? {
            let all = read(&self.folder.join(MONTHS).join(month))?.unwrap_or_default();
            days.extend(all.iter().filter_map(|(date, day)| Some((Date::parse(date)?, Day::read(day)))));
        }
        let covers = fs::read_dir(self.folder.join(COVERS)).into_iter().flatten().flatten();
        let covers = covers.filter_map(|f| f.file_name().into_string().ok()).collect();
        Ok(Kept { days, known: self.known()?, covers })
    }

    pub fn known(&self) -> io::Result<Known> {
        read(&self.folder.join(KNOWN)).map(|known| Known(known.unwrap_or_default()))
    }

    /// Changes what's known beyond the days.
    pub fn change(&self, how: impl FnOnce(&mut Known)) -> io::Result<()> {
        let mut known = self.known()?;
        how(&mut known);
        save(&self.folder.join(KNOWN), &known.0)
    }

    /// Takes a song out of every day.
    pub fn forget(&self, song: &str) -> io::Result<()> {
        for month in months(&self.folder.join(MONTHS))? {
            let file = self.folder.join(MONTHS).join(month);
            let mut all = read(&file)?.unwrap_or_default();
            let mut changed = false;
            for (_, old) in &mut all {
                let mut day = Day::read(old);
                if day.forget(song) {
                    put(old, &day);
                    changed = true;
                }
            }
            if changed {
                save(&file, &all)?;
            }
        }
        self.change(|known| {
            known.list("Songs").remove(song);
            known.list("FirstHeard").remove(song);
            known.list("SongGenres").remove(song); // Islet's
        })
    }

    /// Starts again from nothing, with a copy beside it. `stamp` names the copy.
    pub fn clear(&self, stamp: &str) -> io::Result<()> {
        let (from, to) = (self.folder.join(MONTHS), self.folder.join(MONTHS).join(format!("cleared-{stamp}")));
        fs::create_dir_all(&to)?;
        let months = months(&from)?;
        if self.folder.join(KNOWN).exists() {
            fs::copy(self.folder.join(KNOWN), to.join(KNOWN))?;
        }
        for month in &months {
            fs::copy(from.join(month), to.join(month))?;
        }
        for month in &months {
            let _ = fs::remove_file(from.join(month).with_extension("json.bak"));
            fs::remove_file(from.join(month))?;
        }
        // An empty one, or Islet's would be brought over again.
        save(&self.folder.join(KNOWN), &Map::new())
    }

    fn month(&self, month: Date) -> PathBuf {
        self.folder.join(MONTHS).join(format!("{}.json", &month.to_string()[..7]))
    }
}

/// Keeps whatever else the file says of that day.
fn put(old: &mut Value, day: &Day) {
    match (old.as_object_mut(), day.write()) {
        (Some(old), Value::Object(new)) => old.extend(new),
        (_, new) => *old = new,
    }
}

/// The months' files in there, oldest first.
fn months(folder: &Path) -> io::Result<Vec<String>> {
    let all = match fs::read_dir(folder) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
        all => all?,
    };
    let mut found: Vec<String> = all
        .flatten()
        .filter_map(|f| f.file_name().into_string().ok())
        // One lost between the two steps of being saved still has its backup.
        .map(|name| name.strip_suffix(".bak").unwrap_or(&name).to_string())
        .filter(|name| name.strip_suffix(".json").is_some_and(|m| Date::parse(&format!("{m}-01")).is_some()))
        .collect();
    found.sort();
    found.dedup();
    Ok(found)
}

/// The file, or its backup. One that can't be understood is kept aside. If Windows can't read it just
/// now that's an error, so it isn't taken for empty and saved over.
fn read(file: &Path) -> io::Result<Option<Map<String, Value>>> {
    for file in [file, &file.with_extension("json.bak")] {
        let bytes = match fs::read(file) {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            bytes => bytes?,
        };
        let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
        if let Ok(all) = serde_json::from_slice(text) {
            return Ok(Some(all));
        }
    }
    Ok(None)
}

fn save(file: &Path, all: &Map<String, Value>) -> io::Result<()> {
    // The one there may be the broken one, whose backup was used, and mustn't replace that.
    if fs::read(file).is_ok_and(|old| serde_json::from_slice::<Value>(old.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&old)).is_err()) {
        fs::rename(file, file.with_extension("json.unreadable"))?;
    }
    write(file, &serde_json::to_string(all)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::date::Moment;
    use crate::listening::{Listener, Track};
    use crate::players::Source;

    /// A folder of its own for each test, with Islet's beside it.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("rustedislet-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(folder.join("Islet")).unwrap();
            Self(folder)
        }

        fn open(&self) -> History {
            History::at(self.0.join("Ours")).unwrap()
        }

        fn write(&self, file: &str, text: &str) {
            let file = self.0.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }

        fn has(&self, file: &str) -> bool {
            self.0.join(file).exists()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn heard(on: &str, title: &str, minutes: f64) -> Unsaved {
        let mut listener = Listener::default();
        let track = Track { source: Source::Spotify, player: "Spotify", site: None, title, artist: "A", album: "", is_song: false, square_cover: true, length: 0.0 };
        listener.hear(Moment::parse(&format!("{on}T12:00:00")).unwrap(), minutes * 60.0, &track, None);
        listener.unsaved
    }

    fn day(text: &str) -> Date {
        Date::parse(text).unwrap()
    }

    fn minutes(kept: &Kept, on: &str) -> f64 {
        kept.period(day(on), day(on)).seconds / 60.0
    }

    #[test]
    fn adds_to_the_month_and_remembers() {
        let folder = Folder::new("add");
        let today = day("2026-12-02");
        folder.open().add(&heard("2026-11-30", "Old", 5.0), today).unwrap();
        folder.open().add(&heard("2026-12-02", "New", 5.0), today).unwrap();
        let (so_far, bare) = folder.open().add(&heard("2026-12-02", "New", 3.0), today).unwrap();
        assert_eq!((so_far.seconds, so_far.artist.as_str(), bare), (480.0, "A", vec!["New — A".to_string()]));
        assert!(folder.has("Ours/listening/2026-11.json") && folder.has("Ours/listening/2026-12.json"));
        let kept = folder.open().read().unwrap();
        assert_eq!((minutes(&kept, "2026-11-30"), minutes(&kept, "2026-12-02")), (5.0, 8.0));
        assert_eq!((kept.first_day(), kept.days.len()), (Some(day("2026-11-30")), 2));
        let nothing = folder.open().add(&Unsaved::default(), today).unwrap();
        assert_eq!((nothing.0.seconds, nothing.1.len()), (480.0, 0));
    }

    #[test]
    fn islets_are_brought_over_once_and_left_alone() {
        let folder = Folder::new("islet");
        let known = r#"{"Songs":{"S — A":{"Album":"X","Cover":"c1.jpg","NotFoundOn":null}},"FirstHeard":{"S — A":"2026-11-09"},"CountingSince":"2026-11-09","WrappedShownYear":2026}"#;
        let month = r#"{"2026-11-09":{"Seconds":600,"Songs":{"S — A":600},"Artists":{"A":600},"Plays":{"S — A":2},"Mood":"new"}}"#;
        folder.write("Islet/listening.json", known);
        folder.write("Islet/listening/2026-11.json", month);
        folder.write("Islet/listening/snapshots/2026-11-10/2026-11.json", "{}");
        folder.write("Islet/covers/c1.jpg", "picture");
        folder.open().add(&heard("2026-11-09", "S", 5.0), day("2026-11-09")).unwrap();
        let history = folder.open();
        let kept = history.read().unwrap();
        let all = kept.period(day("2026-11-09"), day("2026-11-09"));
        assert_eq!((all.seconds, all.songs[0].plays, all.songs[0].album.as_str()), (900.0, 3, "X"));
        assert_eq!(all.songs[0].cover.as_deref(), Some("c1.jpg"));
        // What isn't understood here is kept.
        assert_eq!(kept.known.0["WrappedShownYear"], 2026);
        assert!(fs::read_to_string(history.month(day("2026-11-01"))).unwrap().contains(r#""Mood":"new""#));
        // Taken out, it doesn't come back from Islet, whose files are as they were.
        history.forget("S — A").unwrap();
        assert_eq!(minutes(&history.read().unwrap(), "2026-11-09"), 0.0);
        history.clear("1").unwrap();
        drop(history);
        assert!(folder.open().read().unwrap().days.is_empty());
        assert!(folder.has("Ours/listening/cleared-1/2026-11.json") && folder.has("Ours/listening/cleared-1/listening.json"));
        assert_eq!(fs::read_to_string(folder.0.join("Islet/listening.json")).unwrap(), known);
        assert_eq!(fs::read_to_string(folder.0.join("Islet/listening/2026-11.json")).unwrap(), month);
    }

    #[test]
    fn a_broken_file_is_kept_and_its_backup_used() {
        let folder = Folder::new("broken");
        let today = day("2026-11-09");
        for title in ["One", "Two"] {
            folder.open().add(&heard("2026-11-09", title, 5.0), today).unwrap();
        }
        folder.write("Ours/listening/2026-11.json", "");
        folder.write("Ours/listening.json", "{ \"Songs\": ");
        assert_eq!(minutes(&folder.open().read().unwrap(), "2026-11-09"), 5.0);
        folder.open().add(&heard("2026-11-09", "Three", 1.0), today).unwrap();
        assert!(folder.has("Ours/listening/2026-11.json.unreadable") && folder.has("Ours/listening.json.unreadable"));
        let kept = folder.open().read().unwrap();
        assert_eq!(minutes(&kept, "2026-11-09"), 6.0);
        assert!(kept.known.song("One — A").is_some() && kept.known.song("Three — A").is_some());
        // Lost between the two steps of saving.
        fs::rename(folder.0.join("Ours/listening/2026-11.json"), folder.0.join("Ours/listening/2026-11.json.bak")).unwrap();
        assert_eq!(minutes(&folder.open().read().unwrap(), "2026-11-09"), 6.0);
    }

    #[test]
    fn covers_are_shared_by_an_album_and_looked_for_weekly() {
        let folder = Folder::new("covers");
        let today = day("2026-11-09");
        let mut one = heard("2026-11-09", "One", 5.0);
        folder.open().add(&one, today).unwrap();
        one.covers.insert("One — A".into(), "abc.jpg".into());
        folder.write("Ours/covers/abc.jpg", "picture");
        folder.write(&format!("Ours/covers/{}", cover_name("Two — A", "")), "picture");
        let (so_far, bare) = folder.open().add(&one, today).unwrap();
        assert!(bare.is_empty());
        assert_eq!(so_far.cover, "abc.jpg");
        // Another artist, heard for longer, has none.
        let mut other = heard("2026-11-09", "Long", 60.0);
        let day = other.days.values_mut().next().unwrap();
        (day.artists, day.songs) = ([("B".into(), 3600.0)].into(), [("Long — B".into(), 3600.0)].into());
        let (so_far, _) = Folder::new("covers-other").open().add(&other, today).unwrap();
        assert_eq!((so_far.artist.as_str(), so_far.cover.as_str()), ("B", ""));
        assert!(folder.open().add(&heard("2026-11-09", "Two", 1.0), today).unwrap().1.is_empty());
        folder.open().change(|k| k.song_mut("Three — A")["NotFoundOn"] = "2026-11-09".into()).unwrap();
        let kept = folder.open().read().unwrap();
        assert!(kept.period(today, today).songs.iter().all(|s| s.cover.is_some()));
        assert!(!kept.may_look_for("Three — A", today.plus(6)) && kept.may_look_for("Three — A", today.plus(7)));
        assert!(kept.may_look_for("Four — A", today));
        assert_eq!(cover_name("One — A", "X"), cover_name("Two — a", "x"));
        assert_ne!(cover_name("One — A", ""), cover_name("Two — A", ""));
        for odd in ["", "..", "../x.jpg", "C:\\x.jpg", ".x"] {
            assert_eq!(cover_file(odd), None);
        }
    }

    /// With `ISLET_COPY` naming a folder that holds a copy of Islet's own.
    #[test]
    #[ignore]
    fn real_files_add_up_the_same() {
        let copy = PathBuf::from(std::env::var_os("ISLET_COPY").unwrap());
        let history = History::at(copy.join("Ours")).unwrap();
        let kept = history.read().unwrap();
        let mut seconds = 0.0;
        for month in months(&copy.join("Islet").join(MONTHS)).unwrap() {
            let all = read(&copy.join("Islet").join(MONTHS).join(month)).unwrap().unwrap();
            seconds += all.values().map(|d| d["Seconds"].as_f64().unwrap()).sum::<f64>();
            for (date, day) in &all {
                assert_eq!(&Day::read(day), &kept.days[&Date::parse(date).unwrap()]);
                assert_eq!(&Day::read(&Day::read(day).write()), &Day::read(day));
            }
        }
        let start = std::time::Instant::now();
        let all = kept.period(kept.first_day().unwrap(), *kept.days.keys().last().unwrap());
        let covers = all.songs.iter().filter(|s| s.cover.is_some()).count();
        println!("{} days, {} songs, {covers} covers, {:.1} h, {:?}", kept.days.len(), all.songs.len(), all.seconds / 3600.0, start.elapsed());
        assert!((all.seconds - seconds).abs() < 1.0);
    }
}
