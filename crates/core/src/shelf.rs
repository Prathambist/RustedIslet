//! Files parked on the island, to drag somewhere else later. The shelf remembers where they are and never
//! touches them. Only what wasn't a file yet, like an image from a web page, is saved, in its own folder,
//! and deleted when it leaves the shelf. The list is Islet's.

use crate::date::Moment;
use crate::files::write;
use serde_json::{Value, json};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const MOST: usize = 20;
/// How long a screenshot stays, in seconds. What was dropped by hand stays until it's removed.
const SCREENSHOTS_STAY: f64 = 24.0 * 3600.0;
const LIST: &str = "shelf.json";

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub path: PathBuf,
    /// When a screenshot put itself here, in UTC.
    pub caught: Option<Moment>,
}

impl Item {
    pub fn name(&self) -> String {
        self.path.file_name().unwrap_or(self.path.as_os_str()).to_string_lossy().into_owned()
    }
}

/// Newest last.
pub struct Shelf {
    folder: PathBuf,
    pub items: Vec<Item>,
}

impl Shelf {
    /// The first time, Islet's list is brought over.
    pub fn open(folder: PathBuf) -> Self {
        let read = |file: PathBuf| items(&fs::read_to_string(file).ok()?);
        let ours = folder.join(LIST);
        let found = read(ours.clone()).or_else(|| read(ours.with_extension("json.bak")));
        let items = found.or_else(|| read(folder.with_file_name("Islet").join(LIST))).unwrap_or_default();
        Self { folder, items }
    }

    /// Where its own files go.
    pub fn own_folder(&self) -> PathBuf {
        self.folder.join("Shelf")
    }

    /// Adds a file, unless it's there already. Past the most, the oldest screenshot goes, or else the oldest
    /// file. Returns whether it's on the shelf because of this.
    pub fn add(&mut self, path: PathBuf, caught: Option<Moment>) -> bool {
        if let Some(known) = self.items.iter_mut().find(|i| same(&i.path, &path)) {
            // A screenshot dropped here by hand is one to keep.
            if caught.is_none() {
                known.caught = None;
            }
            return false;
        }
        self.items.push(Item { path, caught });
        if self.items.len() <= MOST {
            return true;
        }
        // With only dropped files there, a new screenshot is the one that goes.
        let goes = self.items.iter().position(|i| i.caught.is_some()).unwrap_or(0);
        self.remove(goes);
        goes != MOST
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.items.len() {
            let gone = self.items.remove(index);
            self.forget(&gone);
        }
    }

    pub fn clear(&mut self) {
        for gone in std::mem::take(&mut self.items) {
            self.forget(&gone);
        }
    }

    /// Drops old screenshots, and with `look` files that are no longer there. Returns whether there were any.
    pub fn prune(&mut self, now: Moment, look: bool) -> bool {
        let before = self.items.len();
        let old = |i: &Item| i.caught.is_some_and(|at| now.at() - at.at() >= SCREENSHOTS_STAY);
        self.items.retain(|i| !old(i) && (!look || i.path.exists()));
        self.items.len() < before
    }

    pub fn save(&self) -> io::Result<()> {
        let one = |i: &Item| json!({ "Path": i.path.to_string_lossy(), "CaughtAt": i.caught.map(|at| format!("{at}Z")) });
        fs::create_dir_all(&self.folder)?;
        write(&self.folder.join(LIST), &Value::from_iter(self.items.iter().map(one)).to_string())
    }

    /// Saves something that isn't a file yet, and returns its path.
    pub fn keep(&self, name: &str, what: &[u8]) -> io::Result<PathBuf> {
        let folder = self.own_folder();
        fs::create_dir_all(&folder)?;
        let path = free_name(&folder, name);
        fs::write(&path, what)?;
        Ok(path)
    }

    /// Deletes what's gone from the shelf, if it was the shelf's own.
    fn forget(&self, gone: &Item) {
        if gone.path.parent().is_some_and(|p| same(p, &self.own_folder())) {
            // If it's in use somewhere, a copy stays behind.
            let _ = fs::remove_file(&gone.path);
        }
    }
}

fn items(text: &str) -> Option<Vec<Item>> {
    let all: Vec<Value> = serde_json::from_str(text.trim_start_matches('\u{FEFF}')).ok()?;
    let one = |i: &Value| {
        // Islet's older lists are plain paths.
        let path = i.as_str().or_else(|| i["Path"].as_str()).map(PathBuf::from).filter(|p| p.is_absolute())?;
        Some(Item { path, caught: i["CaughtAt"].as_str().and_then(Moment::parse) })
    };
    Some(all.iter().filter_map(one).take(MOST).collect())
}

fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// "name.png" in that folder, then "name (2).png", and so on.
fn free_name(folder: &Path, name: &str) -> PathBuf {
    let name: String = name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).take(120).collect();
    let name = name.trim_matches([' ', '.']);
    let (stem, end) = name.rfind('.').map_or((name, ""), |dot| name.split_at(dot));
    let numbered = (2..).map(|n| folder.join(format!("{stem} ({n}){end}")));
    std::iter::once(folder.join(name)).chain(numbered).find(|p| !p.exists()).unwrap_or_default()
}

/// What text dropped on the shelf becomes: a link opens its page, other text is a note.
pub fn as_file(text: &str, stamp: &str) -> Option<(String, String)> {
    let text = text.trim();
    let host = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")).map(|rest| rest.split(['/', '?', '#', ':']).next().unwrap_or(""));
    match host {
        _ if text.is_empty() => None,
        Some(host) if !host.is_empty() && !text.contains(char::is_whitespace) => {
            Some((format!("{host}.url"), format!("[InternetShortcut]\r\nURL={text}\r\n")))
        }
        _ => Some((format!("Note {stamp}.txt"), text.into())),
    }
}

/// Whether a file from a web page is only a picture, going by its name.
pub fn is_picture(name: &str) -> bool {
    let end = name.rsplit('.').next().unwrap_or("").to_lowercase();
    ["png", "jpg", "jpeg", "gif", "webp", "bmp", "avif"].contains(&end.as_str())
}

pub fn is_screenshot(path: &Path) -> bool {
    path.extension().is_some_and(|e| ["png", "jpg", "jpeg"].contains(&e.to_string_lossy().to_lowercase().as_str()))
}

// ---------- Where things are on its card, in units ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Opens it, from another card.
    Open,
    Files,
    Clips,
    Clear,
    DragAll,
    SearchAll,
    File(usize),
    RemoveFile(usize),
    Clip(usize),
    Back,
    Forward,
    TurnOn,
}

/// The tabs' ends, and the middle of their row, which is 24 high.
pub const TABS: [(Part, f64, f64); 2] = [(Part::Files, 16.0, 84.0), (Part::Clips, 84.0, 178.0)];
pub const TOP: f64 = 24.0;
/// The row of files or texts: its ends, and its top.
pub const ROW: (f64, f64) = (16.0, 364.0);
pub const ROW_TOP: f64 = 46.0;
/// How far apart they are, and how big: a file's box, and a text's card.
pub const FILE: (f64, f64) = (72.0, 56.0);
pub const CLIP: (f64, f64, f64) = (158.0, 150.0, 70.0);
/// The arrows' size and the middle of the left one.
pub const ARROW: (f64, f64, f64) = (22.0, 25.0, 80.0);
/// The button for when no history is kept.
pub const TURN_ON: (f64, f64, f64, f64) = (105.0, 88.0, 170.0, 26.0);

/// What's on the shelf's card now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shows {
    pub on_clips: bool,
    pub files: usize,
    pub clips: usize,
    /// Whether what's copied is kept at all.
    pub keeps: bool,
    pub scroll: f64,
}

impl Shows {
    fn count(&self) -> usize {
        if self.on_clips { self.clips } else { self.files }
    }

    fn step(&self) -> f64 {
        if self.on_clips { CLIP.0 } else { FILE.0 }
    }

    /// How far the row can be scrolled.
    pub fn farthest(&self) -> f64 {
        (self.count() as f64 * self.step() - 4.0 - (ROW.1 - ROW.0)).max(0.0)
    }

    /// The buttons at the right end of the top row, with their ends.
    pub fn buttons(&self) -> &'static [(Part, f64, f64)] {
        match (self.on_clips, self.count()) {
            (true, _) if !self.keeps => &[],
            (true, 0) => &[(Part::SearchAll, 288.0, 364.0)],
            (true, _) => &[(Part::SearchAll, 234.0, 310.0), (Part::Clear, 316.0, 364.0)],
            (false, 0) => &[],
            (false, 1) => &[(Part::Clear, 316.0, 364.0)],
            (false, _) => &[(Part::DragAll, 246.0, 310.0), (Part::Clear, 316.0, 364.0)],
        }
    }

    /// The left end of one of the row.
    pub fn left(&self, index: usize) -> f64 {
        ROW.0 + index as f64 * self.step() - self.scroll
    }

    /// Whether there's more to the left and to the right.
    pub fn more(&self) -> [bool; 2] {
        [self.scroll > 1.0, self.scroll < self.farthest() - 1.0]
    }

    pub fn under(&self, x: f64, y: f64) -> Option<Part> {
        if (y - TOP).abs() <= 12.0 {
            return TABS.iter().chain(self.buttons()).find(|b| (b.1..b.2).contains(&x)).map(|b| b.0);
        }
        let arrows = [(Part::Back, ARROW.1), (Part::Forward, 380.0 - ARROW.1)];
        for ((part, middle), more) in arrows.into_iter().zip(self.more()) {
            if more && (x - middle).hypot(y - ARROW.2) <= ARROW.0 / 2.0 {
                return Some(part);
            }
        }
        if self.on_clips && !self.keeps {
            let (left, top, w, h) = TURN_ON;
            return ((left..left + w).contains(&x) && (top..top + h).contains(&y)).then_some(Part::TurnOn);
        }
        if !(ROW.0 - 4.0..ROW.1 + 4.0).contains(&x) || !(ROW_TOP - 6.0..126.0).contains(&y) {
            return None;
        }
        let along = x - ROW.0 + self.scroll;
        let index = (along / self.step()).floor().max(0.0) as usize;
        let inside = along - index as f64 * self.step();
        if index >= self.count() {
            return None;
        }
        if self.on_clips {
            return (inside < CLIP.1).then_some(Part::Clip(index));
        }
        // At the box's top right corner.
        let removes = (inside - (6.0 + FILE.1)).hypot(y - ROW_TOP) <= 10.0;
        Some(if removes { Part::RemoveFile(index) } else { Part::File(index) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hour: u32) -> Moment {
        Moment::parse(&format!("2026-12-{:02}T{:02}:00:00", 1 + hour / 24, hour % 24)).unwrap()
    }

    fn folder(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("rustedislet-shelf-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("Ours")).unwrap();
        fs::create_dir_all(root.join("Islet")).unwrap();
        root
    }

    #[test]
    fn screenshots_make_room_for_files_and_leave_after_a_day() {
        let root = folder("limits");
        let mut shelf = Shelf::open(root.join("Ours"));
        let path = |n: usize| PathBuf::from(format!(r"C:\x\{n}.png"));
        assert!(shelf.add(path(0), None) && shelf.add(path(1), Some(at(0))));
        assert!(!shelf.add(PathBuf::from(r"c:\X\0.PNG"), None));
        for n in 2..=MOST {
            assert!(shelf.add(path(n), None));
        }
        assert!(shelf.items.len() == MOST && shelf.items.iter().all(|i| i.caught.is_none()));
        assert!(!shelf.add(path(50), Some(at(0))), "a screenshot never pushes out a file");
        assert!(shelf.add(path(51), None));
        assert_eq!((shelf.items[0].path.clone(), shelf.items.len()), (path(2), MOST));
        shelf.items.truncate(3);
        shelf.add(path(60), Some(at(0)));
        assert!(!shelf.prune(at(23), false) && shelf.prune(at(24), false));
        assert_eq!(shelf.items.len(), 3);
        assert!(shelf.prune(at(24), true) && shelf.items.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_its_own_files_are_deleted_and_the_list_reads_back() {
        let root = folder("own");
        let theirs = root.join("theirs.txt");
        fs::write(&theirs, "x").unwrap();
        let islets = json!([theirs.to_string_lossy(), { "Path": "relative.txt" }, 7]).to_string();
        fs::write(root.join("Islet").join(LIST), islets).unwrap();
        let mut shelf = Shelf::open(root.join("Ours"));
        assert_eq!(shelf.items.len(), 1);
        let (one, two) = (shelf.keep("a:b.png", b"1").unwrap(), shelf.keep("a:b.png", b"2").unwrap());
        assert_eq!([&one, &two].map(|p| p.file_name().unwrap().to_owned()), ["a_b.png", "a_b (2).png"]);
        assert!(shelf.keep(r"..\..\up.png", b"3").unwrap().starts_with(shelf.own_folder()));
        shelf.add(one.clone(), Some(at(3)));
        shelf.save().unwrap();
        let mut again = Shelf::open(root.join("Ours"));
        assert_eq!(again.items, shelf.items);
        again.clear();
        assert!(theirs.exists() && !one.exists());
        again.save().unwrap();
        assert!(Shelf::open(root.join("Ours")).items.is_empty(), "Islet's list only comes over once");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn links_become_shortcuts_and_other_text_notes() {
        let (name, text) = as_file(" https://example.com:80/a?b ", "now").unwrap();
        assert_eq!((name.as_str(), text.as_str()), ("example.com.url", "[InternetShortcut]\r\nURL=https://example.com:80/a?b\r\n"));
        // A line break would let a page write more into the shortcut.
        assert_eq!(as_file("https://a.b/\r\nIconFile=x", "now").unwrap().0, "Note now.txt");
        assert_eq!(as_file("hello", "now"), Some(("Note now.txt".into(), "hello".into())));
        assert_eq!(as_file("  ", "now"), None);
        assert!(is_picture("a.PNG") && !is_picture("a.png.exe") && !is_picture("png2"));
    }

    #[test]
    fn finds_what_is_under_the_pointer() {
        let shows = Shows { files: 8, clips: 1, keeps: true, ..Default::default() };
        assert_eq!(shows.under(50.0, TOP), Some(Part::Files));
        assert_eq!(shows.under(340.0, TOP), Some(Part::Clear));
        assert_eq!(shows.under(50.0, 80.0), Some(Part::File(0)));
        assert_eq!(shows.under(16.0 + 62.0, ROW_TOP), Some(Part::RemoveFile(0)));
        assert_eq!((shows.farthest(), shows.more()), (224.0, [false, true]));
        assert_eq!(shows.under(355.0, ARROW.2), Some(Part::Forward));
        let end = Shows { scroll: shows.farthest(), ..shows };
        assert_eq!((end.under(330.0, 80.0), end.under(25.0, ARROW.2)), (Some(Part::File(7)), Some(Part::Back)));
        let clips = Shows { on_clips: true, ..shows };
        assert_eq!((clips.under(50.0, 80.0), clips.under(250.0, 80.0)), (Some(Part::Clip(0)), None));
        let off = Shows { keeps: false, ..clips };
        assert_eq!((off.under(190.0, 100.0), off.under(340.0, TOP)), (Some(Part::TurnOn), None));
    }
}
