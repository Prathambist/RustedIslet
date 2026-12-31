//! The menus a right click opens. Windows runs them, so the keyboard and screen readers work, and the rows
//! are drawn here to look like the island. With high contrast on, Windows draws them itself.

use crate::draw::canvas::{Canvas, Rect};
use crate::draw::text::{Align, ICONS, REGULAR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED, ODT_MENU};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCSTR, PWSTR, Result, w};

const GROUND: u32 = 0xFF1C_1C1E;
const WHITE: u32 = 0xFFFF_FFFF;
const GREEN: u32 = 0xFF1E_D760;
const LETTERS: f32 = 12.5;
/// Where the words start, and what's kept free after them: more with an arrow.
const WORDS: f64 = 41.0;
const AFTER: f64 = 18.0;
const ARROW: f64 = 14.0;

/// One row. Without a name it's a line between others.
#[derive(Default)]
pub struct Row {
    /// What `show` returns for it. With 0 it can't be chosen.
    pub id: usize,
    pub icon: &'static str,
    pub name: String,
    /// Dimmer, at the right.
    pub hint: String,
    pub ticked: bool,
    /// The menu this row opens.
    pub inner: Vec<Row>,
}

impl Row {
    pub fn opens(icon: &'static str, name: impl Into<String>, inner: Vec<Row>) -> Self {
        Self { icon, name: name.into(), inner, ..Self::default() }
    }

    fn height(&self) -> f64 {
        if self.name.is_empty() { 11.0 } else { 31.0 }
    }

    fn after(&self) -> f64 {
        if self.inner.is_empty() { AFTER } else { AFTER + ARROW }
    }

    /// Draws it on what's there already, `top` units down.
    fn draw(&self, canvas: &mut Canvas, top: f64, width: f64, hot: bool) {
        let utf16 = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        let height = self.height();
        let at = |x: f64, w: f64| Rect { x, y: top, w, h: height };
        canvas.fill(at(0.0, width), 0.0, GROUND, 1.0);
        if self.name.is_empty() {
            return canvas.fill(Rect { x: 14.0, y: top + 5.0, w: width - 28.0, h: 1.0 }, 0.0, WHITE, 0.12);
        }
        let grey = self.id == 0 && self.inner.is_empty();
        if hot && !grey {
            canvas.fill(Rect { x: 4.0, y: top + 0.5, w: width - 8.0, h: height - 1.0 }, 7.0, WHITE, 0.14);
        }
        let shown = if grey { 0.4 } else { 1.0 };
        let (icon, colour) = if self.ticked { ("\u{E73E}", GREEN) } else { (self.icon, WHITE) };
        canvas.text(&utf16(icon), (ICONS, 14.0), at(11.0, 20.0), Align::Centre, colour, shown);
        let room = width - WORDS - self.after();
        let hint = if self.hint.is_empty() { 0.0 } else { wide(&self.hint, canvas.scale) + 16.0 };
        canvas.text(&utf16(&self.name), (REGULAR, LETTERS), at(WORDS, room - hint), Align::Left, WHITE, shown);
        canvas.text(&utf16(&self.hint), (REGULAR, LETTERS), at(WORDS, room), Align::Right, WHITE, 0.45);
        if !self.inner.is_empty() {
            canvas.text(&utf16("\u{E76C}"), (ICONS, 9.0), at(width - 27.0, 14.0), Align::Centre, WHITE, 0.5);
        }
    }

    fn width(&self, scale: f64) -> f64 {
        let hint = if self.hint.is_empty() { 0.0 } else { wide(&self.hint, scale) + 16.0 };
        (WORDS + wide(&self.name, scale) + hint + self.after()).clamp(180.0, 380.0)
    }
}

/// How wide text is, in units, and a little more: these letters are spaced slightly differently when drawn.
fn wide(text: &str, scale: f64) -> f64 {
    let mut size = SIZE::default();
    // SAFETY: everything made here is deleted here, and `size` is live.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let height = -(f64::from(LETTERS) * scale).round() as i32;
        let (any, smooth) = (DEFAULT_CHARSET, CLEARTYPE_QUALITY);
        let font = CreateFontW(height, 0, 0, 0, REGULAR.1, 0, 0, 0, any, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, smooth, 0, REGULAR.0);
        let old = SelectObject(dc, font.into());
        let _ = GetTextExtentPoint32W(dc, &text.encode_utf16().collect::<Vec<_>>(), &mut size);
        SelectObject(dc, old);
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(dc);
    }
    f64::from(size.cx) / scale + 4.0
}

/// Shows the menu at the pointer until something is chosen, and returns its `id`, or 0.
pub fn show(window: HWND, rows: &[Row]) -> Result<usize> {
    let plain = high_contrast();
    let mut pointer = POINT::default();
    // SAFETY: `rows` and the brush outlive the menus, which are destroyed here, the inner ones with the outer.
    unsafe {
        if !plain {
            darken();
        }
        let ground = CreateSolidBrush(COLORREF(0x001E_1C1C));
        let menu = CreatePopupMenu()?;
        let chosen = fill(menu, rows, (!plain).then_some(ground)).map(|()| {
            // This fails while the lock screen is up, which is no reason to quit.
            let _ = GetCursorPos(&mut pointer);
            // Without this, clicking elsewhere wouldn't close the menu.
            let _ = SetForegroundWindow(window);
            TrackPopupMenu(menu, TPM_RETURNCMD, pointer.x, pointer.y, None, window, None).0 as usize
        });
        let _ = DestroyMenu(menu);
        let _ = DeleteObject(ground.into());
        chosen
    }
}

/// # Safety
/// `rows` and the brush have to outlive the menu.
unsafe fn fill(menu: HMENU, rows: &[Row], ground: Option<HBRUSH>) -> Result<()> {
    // SAFETY: the menus are live, and Windows copies the names.
    unsafe {
        if let Some(brush) = ground {
            let look = MENUINFO { cbSize: size_of::<MENUINFO>() as u32, fMask: MIM_BACKGROUND | MIM_STYLE, dwStyle: MNS_NOCHECK, hbrBack: brush, ..Default::default() };
            SetMenuInfo(menu, &look)?;
        }
        for (i, row) in rows.iter().enumerate() {
            // An "&" would underline the letter after it. Drawn here or not, screen readers read this.
            let mut name = HSTRING::from(row.name.replace('&', "&&") + if row.hint.is_empty() { "" } else { "\t" } + &row.hint).to_vec();
            name.push(0);
            let mut item = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_DATA | MIIM_STRING,
                wID: row.id as u32,
                dwItemData: std::ptr::from_ref(row) as usize,
                dwTypeData: PWSTR(name.as_mut_ptr()),
                ..Default::default()
            };
            if ground.is_some() {
                item.fType |= MFT_OWNERDRAW;
            }
            if row.name.is_empty() {
                item.fType |= MFT_SEPARATOR;
            } else if row.id == 0 && row.inner.is_empty() {
                item.fState |= MFS_DISABLED;
            }
            if row.ticked {
                item.fState |= MFS_CHECKED;
            }
            if !row.inner.is_empty() {
                item.hSubMenu = CreatePopupMenu()?;
                item.fMask |= MIIM_SUBMENU;
            }
            InsertMenuItemW(menu, i as u32, true, &item)?;
            if !row.inner.is_empty() {
                fill(item.hSubMenu, &row.inner, ground)?;
            }
        }
    }
    Ok(())
}

/// What Windows asks about the rows while a menu is open. `None` if it's about something else.
///
/// # Safety
/// The message has to come from Windows, to this thread's window.
pub unsafe fn answer(window: HWND, message: u32, l: LPARAM) -> Option<LRESULT> {
    // SAFETY: Windows gives a live structure of that message, and a menu's rows hold what `fill` gave them.
    unsafe {
        let scale = f64::from(GetDpiForWindow(window).max(96)) / 96.0;
        if message == WM_MEASUREITEM {
            let asked = &mut *(l.0 as *mut MEASUREITEMSTRUCT);
            let row = (asked.CtlType == ODT_MENU).then(|| &*(asked.itemData as *const Row))?;
            asked.itemWidth = (row.width(scale) * scale) as u32;
            asked.itemHeight = (row.height() * scale) as u32;
        } else {
            let asked = &*(l.0 as *const DRAWITEMSTRUCT);
            let row = (asked.CtlType == ODT_MENU).then(|| &*(asked.itemData as *const Row))?;
            let (at, dc) = (asked.rcItem, asked.hDC);
            let (width, height) = (at.right - at.left, at.bottom - at.top);
            let mut canvas = Canvas::new(f64::from(width) / scale, f64::from(height) / scale, scale).ok()?;
            canvas.clear((0.0, 0.0));
            row.draw(&mut canvas, 0.0, f64::from(width) / scale, asked.itemState.0 & ODS_SELECTED.0 != 0);
            let _ = GdiFlush();
            let _ = BitBlt(dc, at.left, at.top, width, height, Some(canvas.dc), 0, 0, SRCCOPY);
            // Windows would draw its own black arrow over this one.
            ExcludeClipRect(dc, at.left, at.top, at.right, at.bottom);
        }
    }
    Some(LRESULT(1))
}

fn high_contrast() -> bool {
    let mut high = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    let size = high.cbSize;
    // SAFETY: the structure is live and as long as said.
    let read = unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, size, Some((&raw mut high).cast()), Default::default()) };
    read.is_ok() && high.dwFlags.contains(HCF_HIGHCONTRASTON)
}

/// Makes the edge around this program's menus dark. Windows has no documented way; without it the edge is light.
fn darken() {
    // SAFETY: since Windows 10 1903 this number is SetPreferredAppMode, which takes and returns a number.
    unsafe {
        let Ok(theme) = GetModuleHandleW(w!("uxtheme.dll")) else { return };
        if let Some(set) = GetProcAddress(theme, PCSTR(135 as *const u8)) {
            const FORCE_DARK: i32 = 2;
            std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(i32) -> i32>(set)(FORCE_DARK);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<Row> {
        let row = |id, icon, name: &str| Row { id, icon, name: name.into(), ..Row::default() };
        vec![
            row(1, "\u{E740}", "Full screen"),
            Row { hint: "+0.5 s".into(), ..Row::opens("\u{E895}", "Lyrics timing", vec![row(2, "", "Later")]) },
            Row::default(),
            Row { ticked: true, ..row(3, "", "Hide in full-screen apps") },
            Row::opens("\u{E7F4}", "When Rocket League & friends is full screen", vec![row(4, "", "Always")]),
            Row { hint: "80%".into(), ..row(5, "", "Someone's headphones") },
            row(0, "", "No battery levels found"),
            row(6, "\u{E7E8}", "Quit"),
        ]
    }

    #[test]
    fn a_picture_of_the_menu() {
        crate::draw::canvas::start().unwrap();
        for scale in [1.0, 2.0] {
            let rows = rows();
            let width = rows.iter().map(|r| r.width(scale)).fold(0.0, f64::max);
            let mut canvas = Canvas::new(width, rows.iter().map(Row::height).sum(), scale).unwrap();
            canvas.clear((0.0, 0.0));
            let mut top = 0.0;
            for (i, row) in rows.iter().enumerate() {
                row.draw(&mut canvas, top, width, i == 0 || i == 6);
                top += row.height();
            }
            let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
            std::fs::create_dir_all(&folder).unwrap();
            canvas.save(&folder.join(format!("Menu{}.png", scale * 100.0))).unwrap();
            let middle = |row: f64| canvas.pixel((width * scale) as i32 - (8.0 * scale) as i32, (row * scale) as i32);
            assert_ne!(middle(15.0), GROUND, "the row under the pointer is lit");
            assert_eq!(middle(46.0), GROUND);
            assert_eq!(middle(181.0), GROUND, "one that can't be chosen isn't");
        }
    }
}
