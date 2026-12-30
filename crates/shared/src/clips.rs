//! Keeps copied text in `clipboard.dat`, encrypted so only this Windows account can read it. The island
//! writes to it as things are copied, and the Settings program shows it; neither keeps it in memory.

use islet_core::clips::{Clip, expire, read, write};
use islet_core::date::Moment;
use islet_core::files::folder;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::Path;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::*;
use windows::Win32::System::SystemInformation::GetSystemTime;
use windows::core::PCWSTR;

const NAME: &str = "clipboard.dat";

/// Now, in UTC.
pub fn now() -> Moment {
    // SAFETY: takes nothing and only reads the clock.
    let t = unsafe { GetSystemTime() };
    let (date, time) = (format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay), (t.wHour, t.wMinute, t.wSecond.min(59)));
    Moment::parse(&format!("{date}T{:02}:{:02}:{:02}", time.0, time.1, time.2)).expect("Windows knows what time it is")
}

/// Everything that hasn't expired, newest first.
pub fn all(hours: u32) -> io::Result<Vec<Clip>> {
    change(hours, |_| {})
}

/// Changes the history, one program at a time, and returns it. What expired goes too.
pub fn change(hours: u32, how: impl FnOnce(&mut Vec<Clip>)) -> io::Result<Vec<Clip>> {
    let folder = folder().ok_or(ErrorKind::NotFound)?;
    fs::create_dir_all(&folder)?;
    let lock = File::options().create(true).truncate(false).write(true).open(folder.join("clipboard.lock"))?;
    lock.lock()?;
    change_in(&folder, hours, how)
}

fn change_in(folder: &Path, hours: u32, how: impl FnOnce(&mut Vec<Clip>)) -> io::Result<Vec<Clip>> {
    let file = folder.join(NAME);
    // Left by a save that was cut off, and would outlive its text.
    let _ = fs::remove_file(file.with_extension("tmp"));
    let ours = open(&file)?;
    // The first time, Islet's is brought over. Ours is there from then on, even if it's empty.
    let first = ours.is_none();
    let mut clips = match ours {
        Some(clips) => clips,
        None => open(&folder.with_file_name("Islet").join(NAME)).ok().flatten().unwrap_or_default(),
    };
    let before = clips.clone();
    how(&mut clips);
    expire(&mut clips, now(), hours);
    if first || clips != before {
        let new = file.with_extension("tmp");
        let mut out = File::create(&new)?;
        out.write_all(&protect(write(&clips).as_bytes())?)?;
        out.sync_all()?;
        drop(out);
        // No backup, as deleted text mustn't stay in one.
        fs::rename(new, file)?;
    }
    Ok(clips)
}

/// `None` if there's no file. One that can't be understood, like another account's, counts as empty.
fn open(file: &Path) -> io::Result<Option<Vec<Clip>>> {
    match fs::read(file) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        bytes => Ok(Some(unprotect(&bytes?).ok().and_then(|json| read(&json)).unwrap_or_default())),
    }
}

fn protect(plain: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: Windows only reads `plain`, and `out` is taken over by `take`.
    unsafe {
        CryptProtectData(&blob(plain), PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)?;
        Ok(take(out))
    }
}

fn unprotect(secret: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as above.
    unsafe {
        CryptUnprotectData(&blob(secret), None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)?;
        Ok(take(out))
    }
}

fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr().cast_mut() }
}

/// Copies what Windows made, and frees it.
///
/// # Safety
/// `made` is as Windows filled it in, and isn't used after this.
unsafe fn take(made: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    // SAFETY: as the caller says.
    unsafe {
        let bytes = std::slice::from_raw_parts(made.pbData, made.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(made.pbData.cast())));
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use islet_core::clips::add;

    #[test]
    fn its_kept_encrypted_and_islets_is_brought_over_once() {
        let root = std::env::temp_dir().join(format!("rustedislet-clips-{}", std::process::id()));
        let (ours, islets) = (root.join("Ours"), root.join("Islet"));
        fs::create_dir_all(&ours).unwrap();
        fs::create_dir_all(&islets).unwrap();
        change_in(&islets, 24, |clips| add(clips, "from Islet", now())).unwrap();
        let clips = change_in(&ours, 24, |clips| add(clips, "secret words", now())).unwrap();
        assert_eq!(clips.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["secret words", "from Islet"]);
        let bytes = fs::read(ours.join(NAME)).unwrap();
        assert!(!bytes.windows(6).any(|w| w == b"secret"));
        change_in(&ours, 24, Vec::clear).unwrap();
        assert!(change_in(&ours, 24, |_| {}).unwrap().is_empty());
        fs::write(ours.join(NAME), "broken").unwrap();
        assert!(change_in(&ours, 24, |_| {}).unwrap().is_empty());
        fs::remove_dir_all(&root).unwrap();
    }
}
