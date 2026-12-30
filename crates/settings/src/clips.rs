//! The list on the Clipboard page: what was copied, to copy again, pin or delete. It's Windows' own list,
//! with its rows drawn here. The texts are only in memory while the page is open.

use crate::listening::confirm;
use crate::look::{self, Look};
use islet_core::clips::{Clip, age, find, preview};
use islet_core::date::Moment;
use islet_core::files;
use islet_shared::clipboard::copy_text;
use islet_shared::clips;
use std::cell::RefCell;
use std::io::ErrorKind;
use std::rc::Rc;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

const ROW: i32 = 56;
/// How many rows are in view, and how wide the two buttons at a row's end are.
const ROWS: i32 = 7;
const BUTTON: i32 = 34;

/// What's under the pointer in a row.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Text,
    Pin,
    Delete,
}

struct State {
    list: HWND,
    /// Where it says how many there are.
    count: HWND,
    look: Rc<Look>,
    all: Vec<Clip>,
    shown: Vec<Clip>,
    query: String,
    now: Moment,
    hot: Option<(usize, Part)>,
    /// The one just copied, which says so.
    copied: Option<String>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Nothing in here may call Windows for the list, which may call right back.
fn with<T>(act: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE.with(|s| s.borrow_mut().as_mut().map(act))
}

fn hours() -> u32 {
    files::settings().clip_hours
}

pub fn height(look: &Look) -> i32 {
    look.px(ROW * ROWS)
}

/// Takes over a new, empty list, and fills it with what has the query's words.
pub fn fill(list: HWND, count: HWND, look: Rc<Look>, query: String) {
    let all = clips::all(hours()).unwrap_or_default();
    let state = State { list, count, look: look.clone(), all, shown: vec![], query, now: clips::now(), hot: None, copied: None };
    STATE.set(Some(state));
    // SAFETY: the list is live and this thread's.
    unsafe {
        SendMessageW(list, LB_SETITEMHEIGHT, Some(WPARAM(0)), Some(LPARAM(look.px(ROW) as isize)));
        if !look.colours.contrast {
            let _ = SetWindowTheme(list, w!("DarkMode_Explorer"), None);
        }
        let _ = SetWindowSubclass(list, Some(on_list), 0, 0);
    }
    show();
}

/// Forgets the texts.
pub fn leave() {
    STATE.set(None);
}

/// Reads them again, if something was copied meanwhile.
pub fn refresh() {
    if with(|_| ()).is_none() {
        return; // another page is open
    }
    let Ok(all) = clips::all(hours()) else { return };
    let changed = with(|s| {
        s.now = clips::now();
        s.copied = None;
        std::mem::replace(&mut s.all, all) != s.all
    });
    if changed == Some(true) {
        show();
    }
}

pub fn search(query: String) {
    with(|s| s.query = query);
    show();
}

/// Puts the ones with the query's words in the list, keeping its place.
fn show() {
    let Some((list, count, rows, says)) = with(|s| {
        s.shown = find(&s.all, &s.query).into_iter().cloned().collect();
        s.hot = None;
        let rows: Vec<_> = s.shown.iter().map(|c| HSTRING::from(preview(&c.text, 200))).collect();
        let says = match (s.all.len(), s.shown.len()) {
            (0, _) => "Nothing yet. Text you copy shows up here.".into(),
            (1, 1) => "1 item".into(),
            (all, shown) if all == shown => format!("{all} items"),
            (all, shown) => format!("{shown} of {all}"),
        };
        (s.list, s.count, rows, says)
    }) else {
        return;
    };
    // SAFETY: both are live and this thread's, and copy the texts.
    unsafe {
        let at = [LB_GETCURSEL, LB_GETTOPINDEX].map(|ask| SendMessageW(list, ask, None, None).0);
        SendMessageW(list, WM_SETREDRAW, Some(WPARAM(0)), None);
        SendMessageW(list, LB_RESETCONTENT, None, None);
        for row in &rows {
            SendMessageW(list, LB_ADDSTRING, None, Some(LPARAM(row.as_ptr() as isize)));
        }
        let last = rows.len() as isize - 1;
        SendMessageW(list, LB_SETCURSEL, Some(WPARAM(at[0].clamp(0, last.max(0)) as usize)), None);
        SendMessageW(list, LB_SETTOPINDEX, Some(WPARAM(at[1].clamp(0, last.max(0)) as usize)), None);
        SendMessageW(list, WM_SETREDRAW, Some(WPARAM(1)), None);
        let _ = InvalidateRect(Some(list), None, true);
        let _ = SetWindowTextW(count, &HSTRING::from(says));
    }
}

/// Copies the chosen one, for Enter in the list or the search box.
pub fn copy_chosen() {
    if let Some(row) = chosen() {
        act(row, Part::Text);
    }
}

fn chosen() -> Option<usize> {
    let list = with(|s| s.list)?;
    // SAFETY: as above.
    usize::try_from(unsafe { SendMessageW(list, LB_GETCURSEL, None, None).0 }).ok()
}

fn act(row: usize, part: Part) {
    let Some((list, Some(text))) = with(|s| (s.list, s.shown.get(row).map(|c| c.text.clone()))) else { return };
    let changed = match part {
        Part::Text => {
            if copy_text(list, &text).is_ok() {
                with(|s| s.copied = Some(text));
                // SAFETY: as above.
                let _ = unsafe { InvalidateRect(Some(list), None, false) };
                return;
            }
            Err(ErrorKind::ResourceBusy.into())
        }
        Part::Pin => clips::change(hours(), |all| all.iter_mut().filter(|c| c.text == text).for_each(|c| c.pinned = !c.pinned)),
        Part::Delete => clips::change(hours(), |all| all.retain(|c| c.text != text)),
    };
    done(list, changed);
}

/// Deletes everything, if the owner is sure.
pub fn clear(owner: HWND) {
    if confirm(owner, "Delete your whole clipboard history, pinned entries too?", MB_ICONWARNING) {
        done(owner, clips::change(hours(), Vec::clear));
    }
}

fn done(owner: HWND, changed: std::io::Result<Vec<Clip>>) {
    match changed {
        Ok(all) => {
            with(|s| s.all = all);
            show();
        }
        Err(_) => {
            let text = w!("That couldn't be done. The clipboard or its history is in use. Try again.");
            // SAFETY: the window is live, and the texts are constants.
            unsafe { MessageBoxW(Some(owner), text, w!("Rusted Islet"), MB_ICONWARNING) };
        }
    }
}

/// Lets the wheel scroll the list while the pointer is over it, rather than the page.
pub fn wheel(message: &MSG) -> bool {
    let Some(list) = with(|s| s.list) else { return false };
    // SAFETY: the list is live and this thread's.
    unsafe {
        let over = WindowFromPoint(message.pt) == list;
        if over {
            SendMessageW(list, WM_MOUSEWHEEL, Some(message.wParam), Some(message.lParam));
        }
        over
    }
}

pub fn draw(item: &DRAWITEMSTRUCT) {
    with(|s| {
        let (dc, area, look) = (item.hDC, item.rcItem, &s.look);
        let c = &look.colours;
        // SAFETY: Windows lends the surface for this call.
        unsafe { FillRect(dc, &area, look.card) };
        let row = item.itemID as usize;
        let Some(clip) = s.shown.get(row) else { return };
        let state = |is: ODS_FLAGS| item.itemState.0 & is.0 != 0;
        let hot = s.hot.filter(|h| h.0 == row).map(|h| h.1);
        let inside = RECT { left: area.left + look.px(4), right: area.right - look.px(4), bottom: area.bottom - look.px(2), ..area };
        if hot.is_some() || state(ODS_FOCUS) {
            look::round(dc, inside, look.px(7), c.hot_row, None);
        }
        if state(ODS_FOCUS) && !state(ODS_NOFOCUSRECT) {
            look::round(dc, inside, look.px(7), c.text, Some(look.px(2) as f32));
        }
        let [pin, delete] = buttons(look, area);
        let words = RECT { left: area.left + look.px(14), top: area.top + look.px(8), right: pin.left - look.px(8), ..area };
        let line = DT_SINGLELINE | DT_END_ELLIPSIS;
        look::write(dc, look.text, c.text, &preview(&clip.text, 200), words, line);
        let below = RECT { top: words.top + look.px(21), ..words };
        if s.copied.as_ref() == Some(&clip.text) {
            look::write(dc, look.small, c.text, "Copied", below, line);
        } else {
            let pinned = if clip.pinned { "Pinned · " } else { "" };
            look::write(dc, look.small, c.dim, &format!("{pinned}{}", age(clip.copied, s.now)), below, line);
        }
        let middle = DT_SINGLELINE | DT_CENTER | DT_VCENTER;
        for (part, icon, place) in [(Part::Pin, if clip.pinned { "\u{E840}" } else { "\u{E718}" }, pin), (Part::Delete, "\u{E74D}", delete)] {
            let here = hot == Some(part);
            if here {
                look::round(dc, place, look.px(7), c.hot, None);
            }
            look::write(dc, look.icons, if here || part == Part::Pin && clip.pinned { c.text } else { c.dim }, icon, place, middle);
        }
    });
}

/// Where a row's two buttons are.
fn buttons(look: &Look, row: RECT) -> [RECT; 2] {
    let (size, middle) = (look.px(BUTTON), (row.top + row.bottom) / 2);
    let right = row.right - look.px(10);
    [2, 1].map(|n| RECT { left: right - n * size, top: middle - size / 2, right: right - (n - 1) * size, bottom: middle + size / 2 })
}

/// The row there, and what of it.
fn under(list: HWND, l: LPARAM) -> Option<(usize, Part)> {
    let (x, y) = (i32::from(l.0 as i16), i32::from((l.0 >> 16) as i16));
    let mut area = RECT::default();
    // SAFETY: the list is live and this thread's, and writes one RECT.
    let row = unsafe {
        let row = SendMessageW(list, LB_ITEMFROMPOINT, None, Some(l)).0 as usize;
        // Its high half says that the point is below the last one.
        if row >> 16 != 0 || SendMessageW(list, LB_GETITEMRECT, Some(WPARAM(row)), Some(LPARAM(&raw mut area as isize))).0 < 0 {
            return None;
        }
        row
    };
    with(|s| {
        let [pin, delete] = buttons(&s.look, area);
        let on = |b: RECT| (b.left..b.right).contains(&x) && (b.top..b.bottom).contains(&y);
        (row < s.shown.len()).then(|| (row, if on(pin) { Part::Pin } else if on(delete) { Part::Delete } else { Part::Text }))
    })?
}

fn point(list: HWND, hot: Option<(usize, Part)>) {
    let before = with(|s| std::mem::replace(&mut s.hot, hot)).flatten();
    if before == hot {
        return;
    }
    for (row, _) in [before, hot].into_iter().flatten() {
        let mut area = RECT::default();
        // SAFETY: as above.
        unsafe {
            SendMessageW(list, LB_GETITEMRECT, Some(WPARAM(row)), Some(LPARAM(&raw mut area as isize)));
            let _ = InvalidateRect(Some(list), Some(&area), false);
        }
    }
}

unsafe extern "system" fn on_list(list: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    // SAFETY: Windows calls this with a live list on the thread that made it.
    unsafe {
        match message {
            WM_MOUSEMOVE => {
                let size = size_of::<TRACKMOUSEEVENT>() as u32;
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size, dwFlags: TME_LEAVE, hwndTrack: list, dwHoverTime: 0 });
                point(list, under(list, l));
            }
            WM_MOUSELEAVE => point(list, None),
            WM_LBUTTONUP => {
                let answer = DefSubclassProc(list, message, w, l);
                // Pressed and let go on the same row.
                if let Some((row, part)) = under(list, l).filter(|u| chosen() == Some(u.0)) {
                    act(row, part);
                }
                return answer;
            }
            WM_KEYDOWN if [VK_SPACE.0, VK_DELETE.0].contains(&(w.0 as u16)) => {
                if let Some(row) = chosen() {
                    act(row, if w.0 as u16 == VK_SPACE.0 { Part::Pin } else { Part::Delete });
                }
                return LRESULT(0);
            }
            WM_CHAR if w.0 as u16 == VK_SPACE.0 => return LRESULT(0),
            _ => {}
        }
        DefSubclassProc(list, message, w, l)
    }
}
