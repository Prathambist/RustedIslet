//! Islet's own icon, in the sizes a tray and a window use.

use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

const PICTURE: &[u8] = include_bytes!("../../island/assets/tray.ico");

/// `size` is one of Windows' own, like `SM_CXSMICON`.
pub fn icon(size: SYSTEM_METRICS_INDEX) -> Result<HICON> {
    // SAFETY: only reads a number.
    let wanted = unsafe { GetSystemMetrics(size) };
    let picture = picture_for(PICTURE, wanted).unwrap_or_default();
    // SAFETY: the bytes are one picture of an icon file.
    unsafe { CreateIconFromResourceEx(picture, true, 0x0003_0000, wanted, wanted, LR_DEFAULTCOLOR) }
}

/// The smallest picture in an icon file that's at least that wide, or the widest. Smallest come first.
fn picture_for(file: &[u8], wanted: i32) -> Option<&[u8]> {
    let entries = file.get(6..)?.as_chunks::<16>().0.get(..file[4].into())?;
    let entry = entries.iter().find(|e| i32::from(e[0]) >= wanted).or_else(|| entries.last())?;
    let number = |at: usize| Some(u32::from_le_bytes(entry[at..at + 4].try_into().ok()?) as usize);
    let (length, start) = (number(8)?, number(12)?);
    file.get(start..start + length)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_right_picture_for_the_tray() {
        for (wanted, width) in [(16, 16), (20, 20), (21, 24), (32, 32), (64, 32)] {
            let picture = picture_for(PICTURE, wanted).unwrap();
            // Each starts with a header: its own length, then the width.
            assert_eq!(picture[..8], [40, 0, 0, 0, width, 0, 0, 0]);
        }
        icon(SM_CXSMICON).unwrap();
    }
}
