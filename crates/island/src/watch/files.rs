//! Files coming to the shelf and leaving it: dropped on the island, dragged off it, and new screenshots.
//! Everything here is Windows' own dragging, so any app can be at the other end.

use crate::watch::media::{Square, shrink_stream};
use crate::watch::notices::BADGE;
use crate::{Heard, WM_NEWS, post};
use islet_core::cover::round_corners;
use islet_core::shelf::{MOST, is_picture, is_screenshot};
use islet_shared::clipboard::TEXT;
use std::ffi::OsString;
use std::fs::DirEntry;
use std::mem::ManuallyDrop;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;
use windows::Win32::Foundation::{E_FAIL, HANDLE, HGLOBAL, HWND, POINTL, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::core::{Error, HSTRING, PCWSTR, Ref, Result, implement, w};

/// Whether the island takes what's dropped on it. Not what came from its own shelf.
pub static TAKES: AtomicBool = AtomicBool::new(false);
static ITS_OWN: AtomicBool = AtomicBool::new(false);

/// Larger pictures from a web page aren't taken.
const LARGEST: usize = 50 << 20;

pub enum Dropped {
    Files(Vec<PathBuf>),
    /// From a web page: its name and the file.
    Picture(String, Vec<u8>),
    Text(String),
}

pub fn take_drops(window: HWND, hears: Sender<Heard>) {
    let target: IDropTarget = Target { hears, gives: AtomicU32::new(0) }.into();
    // SAFETY: the window is live and this thread's, which has OLE ready. If it fails, nothing can be dropped.
    let _ = unsafe { RegisterDragDrop(window, &target) };
}

#[implement(IDropTarget)]
struct Target {
    hears: Sender<Heard>,
    /// What the pointer shows would happen, as a `DROPEFFECT`.
    gives: AtomicU32,
}

impl Target {
    fn say(&self, heard: Heard) {
        let _ = self.hears.send(heard);
        post(WM_NEWS, 0, 0);
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let takes = TAKES.load(Ordering::Relaxed) && !ITS_OWN.load(Ordering::Relaxed);
        // SAFETY: Windows gives a live effect: what the app at the other end allows.
        let allowed = unsafe { *effect };
        let gives = [DROPEFFECT_COPY, DROPEFFECT_LINK].into_iter().find(|e| allowed.contains(*e));
        let gives = gives.filter(|_| takes && data.as_ref().is_some_and(wanted)).unwrap_or(DROPEFFECT_NONE);
        self.gives.store(gives.0, Ordering::Relaxed);
        // SAFETY: as above.
        unsafe { *effect = gives };
        if gives != DROPEFFECT_NONE {
            self.say(Heard::DraggedOver(true));
        }
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        // SAFETY: as above.
        unsafe { *effect = DROPEFFECT(self.gives.load(Ordering::Relaxed)) };
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if self.gives.swap(0, Ordering::Relaxed) != 0 {
            self.say(Heard::DraggedOver(false));
        }
        Ok(())
    }

    fn Drop(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let gives = DROPEFFECT(self.gives.swap(0, Ordering::Relaxed));
        // SAFETY: as above.
        unsafe { *effect = gives };
        if gives != DROPEFFECT_NONE {
            self.say(Heard::Dropped(data.as_ref().and_then(read)));
        }
        Ok(())
    }
}

fn format(kind: u32, index: i32, how: TYMED) -> FORMATETC {
    FORMATETC { cfFormat: kind as u16, ptd: null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: index, tymed: how.0 as u32 }
}

fn named(name: PCWSTR) -> u32 {
    // SAFETY: the name is a constant.
    unsafe { RegisterClipboardFormatW(name) }
}

fn wanted(data: &IDataObject) -> bool {
    // SAFETY: the object is live for the call, and only asked.
    let has = |kind: u32| unsafe { data.QueryGetData(&format(kind, -1, TYMED_HGLOBAL)) }.is_ok();
    has(CF_HDROP.0.into()) || has(TEXT) || has(named(w!("FileGroupDescriptorW")))
}

/// Files first, then a web page's picture, then its link or text.
fn read(data: &IDataObject) -> Option<Dropped> {
    if let Ok(files) = get(data, &format(CF_HDROP.0.into(), -1, TYMED_HGLOBAL), |medium| {
        // SAFETY: that kind is always a list of files, live until this returns.
        let list = HDROP(unsafe { medium.u.hGlobal }.0);
        // SAFETY: as above; each buffer is as long as its name and the zero after it.
        let files = unsafe { (0..DragQueryFileW(list, u32::MAX, None).min(MOST as u32)).map(|i| {
            let mut name = vec![0; DragQueryFileW(list, i, None) as usize + 1];
            let length = DragQueryFileW(list, i, Some(&mut name)) as usize;
            PathBuf::from(OsString::from_wide(&name[..length.min(name.len())]))
        }) };
        Ok(files.filter(|f| f.is_absolute()).collect::<Vec<_>>())
    }) && !files.is_empty()
    {
        return Some(Dropped::Files(files));
    }
    if let Some(name) = picture_name(data)
        && let Ok(file) = get(data, &format(named(w!("FileContents")), 0, TYMED(TYMED_ISTREAM.0 | TYMED_HGLOBAL.0)), contents)
        && !file.is_empty()
    {
        return Some(Dropped::Picture(name, file));
    }
    let text = get(data, &format(TEXT, -1, TYMED_HGLOBAL), contents).ok()?;
    let letters: Vec<u16> = text.as_chunks().0.iter().map(|c| u16::from_ne_bytes(*c)).take_while(|c| *c != 0).collect();
    Some(Dropped::Text(String::from_utf16_lossy(&letters)))
}

/// The name of the first file that isn't on the disk yet, if it's only a picture.
fn picture_name(data: &IDataObject) -> Option<String> {
    let list = get(data, &format(named(w!("FileGroupDescriptorW")), -1, TYMED_HGLOBAL), contents).ok()?;
    // How many there are, then the first one, whose name is at its end.
    let start = size_of::<u32>() + std::mem::offset_of!(FILEDESCRIPTORW, cFileName);
    let letters: Vec<u16> = list.get(start..start + 520)?.as_chunks().0.iter().map(|c| u16::from_ne_bytes(*c)).take_while(|c| *c != 0).collect();
    Some(String::from_utf16_lossy(&letters)).filter(|name| is_picture(name))
}

/// Lets `read` see one kind of the data, and frees it.
fn get<T>(data: &IDataObject, format: &FORMATETC, read: impl FnOnce(&STGMEDIUM) -> Result<T>) -> Result<T> {
    // SAFETY: the object is live, and what it gives is freed once, after it was read.
    unsafe {
        let mut medium = data.GetData(format)?;
        let known = format.tymed & medium.tymed != 0;
        let found = if known { read(&medium) } else { Err(E_FAIL.into()) };
        ReleaseStgMedium(&mut medium);
        found
    }
}

fn contents(medium: &STGMEDIUM) -> Result<Vec<u8>> {
    // SAFETY: `tymed` says which one it is, and it's live until the caller frees it.
    unsafe {
        if medium.tymed == TYMED_ISTREAM.0 as u32 {
            let stream: &ManuallyDrop<Option<IStream>> = &medium.u.pstm;
            let stream = stream.as_ref().ok_or(E_FAIL)?;
            let (mut all, mut part) = (vec![], vec![0u8; 64 << 10]);
            // It starts wherever the other app left it.
            let _ = stream.Seek(0, STREAM_SEEK_SET, None);
            loop {
                let mut length = 0;
                stream.Read(part.as_mut_ptr().cast(), part.len() as u32, Some(&mut length)).ok()?;
                if length == 0 {
                    return Ok(all);
                }
                all.extend_from_slice(&part[..part.len().min(length as usize)]);
                if all.len() > LARGEST {
                    return Err(E_FAIL.into());
                }
            }
        }
        let memory: HGLOBAL = medium.u.hGlobal;
        let (from, size) = (GlobalLock(memory), GlobalSize(memory));
        if from.is_null() || size > LARGEST {
            return Err(E_FAIL.into());
        }
        let bytes = std::slice::from_raw_parts(from.cast::<u8>(), size).to_vec();
        let _ = GlobalUnlock(memory);
        Ok(bytes)
    }
}

/// Drags files off the island. Returns once they're let go. Only copies: a folder on the same drive would
/// otherwise move them from where they're kept.
pub fn drag_out(window: HWND, files: &[PathBuf]) -> Result<()> {
    let lists: Vec<_> = files.iter().filter_map(|f| Id::new(f).ok()).collect();
    if lists.is_empty() {
        return Ok(());
    }
    let ids: Vec<_> = lists.iter().map(|l| l.0.cast_const()).collect();
    ITS_OWN.store(true, Ordering::Relaxed);
    // SAFETY: the lists live until the end of this function, and the window is this thread's.
    let done = unsafe {
        SHCreateShellItemArrayFromIDLists(&ids)
            .and_then(|all| all.BindToHandler::<_, IDataObject>(None, &BHID_DataObject))
            .and_then(|data| SHDoDragDrop(Some(window), &data, None, DROPEFFECT_COPY))
    };
    ITS_OWN.store(false, Ordering::Relaxed);
    done.map(|_| ())
}

/// The shell's own name for a file.
struct Id(*mut ITEMIDLIST);

impl Id {
    fn new(path: &Path) -> Result<Self> {
        let mut id = null_mut();
        // SAFETY: `id` is live, and freed in `drop`.
        unsafe { SHParseDisplayName(&HSTRING::from(path), None, &mut id, 0, None)? };
        Ok(Self(id))
    }
}

impl Drop for Id {
    fn drop(&mut self) {
        // SAFETY: made in `new`, and freed once.
        unsafe { CoTaskMemFree(Some(self.0.cast())) };
    }
}

/// Reads the files' small pictures on a thread that then ends, as some take long.
pub fn read_thumbnails(files: Vec<PathBuf>, size: usize, hears: Sender<Heard>) {
    let read = move || {
        for file in files {
            if let Ok(picture) = thumbnail(&file, size) {
                let _ = hears.send(Heard::Thumbnail(file, picture));
                post(WM_NEWS, 0, 0);
            }
        }
    };
    // Without one, there are only names.
    let _ = thread::Builder::new().name("thumbnails".into()).spawn(|| with_com(COINIT_APARTMENTTHREADED, read));
}

fn with_com(how: COINIT, act: impl FnOnce()) {
    // SAFETY: first thing on this thread, and undone last.
    let ready = unsafe { CoInitializeEx(None, how) };
    act();
    if ready.is_ok() {
        // SAFETY: see above.
        unsafe { CoUninitialize() };
    }
}

/// What Explorer shows for it, in the middle of a square that many pixels wide.
fn thumbnail(file: &Path, size: usize) -> Result<Square> {
    explorers(&HSTRING::from(file), size, SIIGBF_RESIZETOFIT)
}

/// An app's own icon, from the name Windows knows it by.
pub fn app_icon(id: &str, size: usize) -> Result<Square> {
    explorers(&HSTRING::from(format!("shell:AppsFolder\\{id}")), size, SIIGBF_ICONONLY)
}

fn explorers(path: &HSTRING, size: usize, what: SIIGBF) -> Result<Square> {
    // SAFETY: every pointer outlives its call, the pixels are as long as the picture, and it's freed at the end.
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(path, None)?;
        let picture = item.GetImage(SIZE { cx: size as i32, cy: size as i32 }, what)?;
        let mut about = BITMAP::default();
        let known = GetObjectW(picture.into(), size_of::<BITMAP>() as i32, Some((&raw mut about).cast()));
        let (w, h) = (about.bmWidth, about.bmHeight.abs());
        let mut pixels = vec![];
        let screen = GetDC(None);
        if known != 0 && (1..=size as i32).contains(&w) && (1..=size as i32).contains(&h) {
            pixels = vec![0u32; (w * h) as usize];
            let header = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top row first
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            };
            let mut info = BITMAPINFO { bmiHeader: header, ..Default::default() };
            if GetDIBits(screen, picture, 0, h as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS) == 0 {
                pixels.clear();
            }
        }
        ReleaseDC(None, screen);
        let _ = DeleteObject(picture.into());
        if pixels.is_empty() {
            return Err(Error::from(E_FAIL));
        }
        // Photos come without any alpha, and are solid.
        let solid = if pixels.iter().all(|p| p >> 24 == 0) { 0xFF00_0000 } else { 0 };
        // Some icons come with colours that aren't multiplied by their alpha yet, which shows as a colour above it.
        if solid == 0 && pixels.iter().any(|p| (p & 0xFF).max(p >> 8 & 0xFF).max(p >> 16 & 0xFF) > p >> 24) {
            for p in &mut pixels {
                let times = |shift: u32| (((*p >> shift & 0xFF) * (*p >> 24) + 127) / 255) << shift;
                *p = *p & 0xFF00_0000 | times(16) | times(8) | times(0);
            }
        }
        let (w, h) = (w as usize, h as usize);
        let mut square = vec![0; size * size];
        for (y, row) in pixels.chunks(w).enumerate() {
            let start = ((size - h) / 2 + y) * size + (size - w) / 2;
            square[start..start + w].iter_mut().zip(row).for_each(|(to, from)| *to = from | solid);
        }
        Ok((size, square))
    }
}

fn screenshots() -> Result<PathBuf> {
    // SAFETY: Windows gives a path ending in a zero, which is copied and freed.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Screenshots, KF_FLAG_DEFAULT, None)?;
        let copied = PathBuf::from(OsString::from_wide(path.as_wide()));
        CoTaskMemFree(Some(path.0.cast()));
        Ok(copied)
    }
}

/// How long after it was made a file still counts as new. An app may first give it another name.
const NEW: Duration = Duration::from_secs(10);

/// Watches a folder for new screenshots.
pub struct Screenshots {
    folder: PathBuf,
    /// Set once a file there was made or renamed.
    pub changed: HANDLE,
    /// The last ones it told of.
    told: Vec<PathBuf>,
}

impl Screenshots {
    pub fn watch() -> Result<Self> {
        Self::watch_in(screenshots()?)
    }

    fn watch_in(folder: PathBuf) -> Result<Self> {
        // SAFETY: the name outlives the call, and the handle is closed in `drop`.
        let changed = unsafe { FindFirstChangeNotificationW(&HSTRING::from(folder.as_path()), false, FILE_NOTIFY_CHANGE_FILE_NAME) }?;
        Ok(Self { folder, changed, told: vec![] })
    }

    /// The new ones, once `changed` is set. Fails if the folder is gone.
    // shortcut: looks through the whole folder each time, a few milliseconds for thousands of files.
    pub fn new_ones(&mut self) -> Result<Vec<PathBuf>> {
        // First, so nothing that comes meanwhile is missed.
        // SAFETY: the handle is live until `drop`.
        unsafe { FindNextChangeNotification(self.changed)? };
        let is_new = |file: &DirEntry| {
            let made = file.metadata().and_then(|about| about.created());
            made.is_ok_and(|at| at.elapsed().is_ok_and(|ago| ago < NEW))
        };
        let new = std::fs::read_dir(&self.folder)?.flatten().filter(|f| is_screenshot(&f.path()) && is_new(f)).map(|f| f.path());
        let new: Vec<_> = new.filter(|f| !self.told.contains(f)).collect();
        self.told.extend_from_slice(&new);
        self.told.drain(..self.told.len().saturating_sub(MOST));
        Ok(new)
    }
}

impl Drop for Screenshots {
    fn drop(&mut self) {
        // SAFETY: made in `watch_in`, and closed once.
        let _ = unsafe { FindCloseChangeNotification(self.changed) };
    }
}

/// Waits on a thread until it's all there, and then tells of it.
pub fn catch_screenshot(file: PathBuf, scale: f64, hears: Sender<Heard>) {
    let catch = move || {
        for _ in 0..20 {
            if let Ok(Some((_, _, [mut picture]))) = open(&file).and_then(|stream| shrink_stream(&stream, [BADGE.0], scale)) {
                round_corners(&mut picture.1, picture.0, BADGE.1 * scale);
                let _ = hears.send(Heard::Screenshot(file, picture));
                post(WM_NEWS, 0, 0);
                return;
            }
            thread::sleep(Duration::from_millis(150));
        }
    };
    // Without one, this screenshot isn't caught.
    let _ = thread::Builder::new().name("screenshot".into()).spawn(|| with_com(COINIT_MULTITHREADED, catch));
}

fn open(file: &Path) -> Result<IStream> {
    // SAFETY: the name outlives the call.
    unsafe { SHCreateStreamOnFileEx(&HSTRING::from(file), (STGM_READ | STGM_SHARE_DENY_NONE).0, 0, false, None) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc};
    use windows::Win32::System::Threading::WaitForSingleObject;

    /// Two real files in a folder of their own, the second not a picture.
    fn folder(name: &str) -> (PathBuf, [PathBuf; 2]) {
        let folder = std::env::temp_dir().join(format!("rustedislet-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let files = ["क्षितिज a.png", "b.txt"].map(|f| folder.join(f));
        crate::draw::canvas::start().unwrap();
        let mut canvas = crate::draw::canvas::Canvas::new(60.0, 40.0, 1.0).unwrap();
        canvas.fill(crate::draw::canvas::Rect { x: 0.0, y: 0.0, w: 60.0, h: 40.0 }, 0.0, 0xFFFF_0000, 1.0);
        canvas.save(&files[0]).unwrap();
        std::fs::write(&files[1], "text").unwrap();
        (folder, files)
    }

    fn give(data: &IDataObject, kind: u32, bytes: &[u8]) {
        // SAFETY: the memory is as long as the bytes, and the object owns it afterwards.
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(memory).cast(), bytes.len());
            let _ = GlobalUnlock(memory);
            let mut medium = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, ..Default::default() };
            medium.u.hGlobal = memory;
            let index = if kind == named(w!("FileContents")) { 0 } else { -1 };
            data.SetData(&format(kind, index, TYMED_HGLOBAL), &medium, true).unwrap();
        }
    }

    fn empty() -> IDataObject {
        // SAFETY: nothing is passed.
        unsafe { SHCreateDataObject(None, None, None) }.unwrap()
    }

    fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16().chain([0]).flat_map(u16::to_ne_bytes).collect()
    }

    #[test]
    fn reads_what_other_apps_drop() {
        with_com(COINIT_APARTMENTTHREADED, || {
            let (folder, files) = folder("drop");
            let ids = files.each_ref().map(|f| Id::new(f).unwrap());
            // SAFETY: the ids outlive the call.
            let data: IDataObject = unsafe {
                let all = SHCreateShellItemArrayFromIDLists(&ids.each_ref().map(|i| i.0.cast_const())).unwrap();
                all.BindToHandler(None, &BHID_DataObject).unwrap()
            };
            assert!(wanted(&data));
            assert!(matches!(read(&data), Some(Dropped::Files(found)) if found == files));

            let data = empty();
            assert!(read(&data).is_none());
            give(&data, TEXT, &wide("https://example.com/"));
            assert!(matches!(read(&data), Some(Dropped::Text(text)) if text == "https://example.com/"));

            // A picture dragged from a web page comes with its link too, and wins.
            for (name, is_taken) in [("photo.jpg", true), ("setup.exe", false)] {
                let mut list = vec![0; size_of::<FILEGROUPDESCRIPTORW>()];
                list[0] = 1;
                let start = 4 + std::mem::offset_of!(FILEDESCRIPTORW, cFileName);
                list[start..start + wide(name).len()].copy_from_slice(&wide(name));
                give(&data, named(w!("FileGroupDescriptorW")), &list);
                give(&data, named(w!("FileContents")), b"bytes");
                let found = read(&data);
                assert_eq!(matches!(&found, Some(Dropped::Picture(n, b)) if n == name && b.starts_with(b"bytes")), is_taken);
                assert_eq!(matches!(&found, Some(Dropped::Text(_))), !is_taken);
            }
            std::fs::remove_dir_all(folder).unwrap();
        });
    }

    #[test]
    fn makes_a_small_picture_of_any_file() {
        with_com(COINIT_APARTMENTTHREADED, || {
            let (folder, files) = folder("thumbnail");
            for file in &files {
                let (size, pixels) = thumbnail(file, 92).unwrap();
                assert!(size == 92 && pixels.len() == 92 * 92 && pixels.iter().any(|p| p >> 24 == 255));
            }
            assert!(thumbnail(&folder.join("gone.png"), 92).is_err());
            std::fs::remove_dir_all(folder).unwrap();
        });
    }

    #[test]
    fn hears_of_a_new_screenshot_once() {
        with_com(COINIT_APARTMENTTHREADED, || {
            let (folder, files) = folder("screenshot");
            let mut watched = Screenshots::watch_in(folder.clone()).unwrap();
            // SAFETY: the handle is live.
            let waited = || unsafe { WaitForSingleObject(watched.changed, 2000) };
            // Written under another name first, as some apps do.
            std::fs::copy(&files[0], folder.join("new.tmp")).unwrap();
            assert_eq!(waited(), WAIT_OBJECT_0);
            std::fs::rename(folder.join("new.tmp"), folder.join("new.png")).unwrap();
            let mut found = watched.new_ones().unwrap();
            found.sort();
            assert_eq!(found, [folder.join("new.png"), files[0].clone()]);
            assert!(watched.new_ones().unwrap().is_empty());
            std::fs::remove_dir_all(folder).unwrap();
        });
    }
}
