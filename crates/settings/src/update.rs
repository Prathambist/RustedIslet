//! Looks for a newer version on GitHub and puts it in place of this one. From Islet's
//! `UpdateService.cs` and `ReleaseSignature.cs`, with the same signing key.
//!
//! Nothing is unpacked unless it was signed with that key, and the version it says it is must be
//! signed with it, so an old release can't be passed off as a new one.

use islet_core::release::{Latest, Version, latest};
use islet_shared::web::{Limits, Web};
use islet_shared::{ISLAND, PLAYER, SETTINGS, home, installed, island};
use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Security::Cryptography::*;
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, PostMessageW, WM_CLOSE};
use windows::core::{Error, Owned, w};

const HOST: &str = "github.com";
const REPO: &str = "/Prathambist/RustedIslet";
const ZIP: &str = "RustedIslet-win-x64.zip";
/// The public half of the release key, as `install.ps1` has it too. Its exponent is 65537.
const KEY: &str = "pNGdcQG3b4/+tGyz8nOOuKAg5bt235ti/0gbMawJifyY9cAMgk66W4/OnbUbXT9wc/2Gj7i+l9L1stssQHLdjWrfTC+H9luGw8QBkjTUkbbbs4WwixZi3Uihdi4F9RYk3I4pexhGh4m7drgZgP6COcrnPca66cc4HPbGigoNKCUHl7cdoDg+cy0oZyWV1ikJeBI1fqmA13de0rxS2kp8EkQw7SM/LSuJE1qXVy9M0aO5z3quChpasZurkoDM/tPThDJlZtQAVtXuUP4uqXMOu4kJa9KAdxvcNu1B+hEpuSYLDYN3/7d8pKA3Ux/hsIwP9y0CqHMOGpahGoehvvJqPEGgJm9NjqqvWi8d21j0ARqnUhQ+53OAgqxOdmrXmCCel7u5/Hf90vSAVDSGzhovoKnZRlcbHkHZVs6Nb6ql1CyU2Rux9ZOWHvi1lmE+zGJPr8dm9T1NzECIe7pp2lCOeePwWglghT0pwl1qZvd7HAf6eDA6x02DsRqmHxLyAuhJ";

/// What a release holds. The version only has to match.
const FILES: [&str; 4] = [ISLAND, SETTINGS, "islet.ico", PLAYER];
const VERSION: &str = "version.txt";
/// Left in the program's folder: a version that didn't start.
const FAILED: &str = "failed.txt";

pub fn current() -> Version {
    Version::read(env!("CARGO_PKG_VERSION")).expect("Cargo's versions are three numbers")
}

fn web() -> windows::core::Result<Web> {
    Web::open(w!("RustedIslet-Updater"))
}

fn file(version: Version, more: &str) -> String {
    format!("{REPO}/releases/download/v{version}/{ZIP}{more}")
}

/// The newest version, if it's newer than this one and signed. An error means there was no answer.
pub fn check() -> windows::core::Result<Option<Version>> {
    let web = web()?;
    let version = match latest(&web.leads_to(HOST, &format!("{REPO}/releases/latest"))?) {
        Latest::Release(version) => version,
        Latest::None => return Ok(None),
        Latest::Unknown => return Err(Error::empty()),
    };
    if version <= current() {
        return Ok(None);
    }
    let (status, _) = web.get(HOST, &file(version, ".sig"), SIGNATURE)?;
    Ok((status == 200).then_some(version))
}

const SIGNATURE: Limits = Limits { bytes: 4096, time: Duration::from_secs(20) };

/// Whether that version was tried by itself before and didn't start.
pub fn failed_before(version: Version) -> bool {
    let known = home().and_then(|home| fs::read_to_string(home.join(FAILED)).ok());
    known.is_some_and(|known| known.trim() == version.to_string())
}

/// Puts that version in place and starts it. Says what went wrong, for the owner.
pub fn install(version: Version) -> Result<(), &'static str> {
    let home = home().filter(|_| installed()).ok_or("This copy wasn't put here by the installer.")?;
    let _lock = lock().ok_or("It's already being installed.")?;
    let get = |more, limits| match web().and_then(|web| web.get(HOST, &file(version, more), limits)) {
        Ok((200, answer)) => Ok(answer),
        _ => Err("Couldn't download it. Try again later."),
    };
    let zip = get("", Limits { bytes: 40 << 20, time: Duration::from_secs(300) })?;
    let signature = get(".sig", SIGNATURE)?;
    if !signed(&zip, &String::from_utf8_lossy(&signature), KEY) {
        return Err("The download isn't signed with the release key, so it wasn't installed.");
    }
    let new = home.join("new");
    let unpacked = unpack(&zip, &new, version);
    let swapped = unpacked.and_then(|()| swap(&home, &new));
    let _ = fs::remove_dir_all(&new);
    swapped.map_err(|_| "Couldn't put the new files in place, so nothing changed.")?;
    if restart(&home) {
        let _ = fs::remove_file(home.join(FAILED));
        return Ok(());
    }
    let _ = fs::write(home.join(FAILED), version.to_string());
    let _ = undo(&home, &FILES);
    let _ = start(&home);
    Err("The new version didn't start, so the old one is back.")
}

/// Held while installing, so two can't at once. Let go when dropped, so a failed one can be tried again.
fn lock() -> Option<Owned<HANDLE>> {
    // SAFETY: takes a name, and the handle is this function's own. The error is read right after.
    unsafe {
        let made = CreateMutexW(None, false, w!("RustedIsletUpdate"));
        let taken = GetLastError() == ERROR_ALREADY_EXISTS;
        let made = Owned::new(made.ok()?);
        (!taken).then_some(made)
    }
}

/// Clears what an update leaves behind, which can't go while the old program still runs.
pub fn tidy() {
    if let Some(home) = home().filter(|_| installed()) {
        for name in FILES {
            let _ = fs::remove_file(old(&home, name));
        }
    }
}

/// An RSA SHA-256 signature in Base64, as the release workflow writes it.
fn signed(data: &[u8], signature: &str, key: &str) -> bool {
    let (Some(signature), Some(modulus)) = (base64(signature.trim()), base64(key)) else { return false };
    let mut blob = vec![];
    let exponent = [1u8, 0, 1];
    for number in [BCRYPT_RSAPUBLIC_MAGIC.0, modulus.len() as u32 * 8, exponent.len() as u32, modulus.len() as u32, 0, 0] {
        blob.extend(number.to_le_bytes());
    }
    blob.extend(exponent);
    blob.extend(modulus);
    let mut hash = [0u8; 32];
    let padding = BCRYPT_PKCS1_PADDING_INFO { pszAlgId: BCRYPT_SHA256_ALGORITHM };
    // SAFETY: every buffer is as long as said, `padding` outlives its use, and the key is freed once.
    unsafe {
        let mut made = BCRYPT_KEY_HANDLE::default();
        if BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut hash).is_err()
            || BCryptImportKeyPair(BCRYPT_RSA_ALG_HANDLE, None, BCRYPT_RSAPUBLIC_BLOB, &mut made, &blob, 0).is_err()
        {
            return false;
        }
        let padding = Some((&raw const padding).cast());
        let good = BCryptVerifySignature(made, padding, &hash, &signature, BCRYPT_PAD_PKCS1).is_ok();
        let _ = BCryptDestroyKey(made);
        good
    }
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let text: Vec<u16> = text.encode_utf16().collect();
    if text.is_empty() {
        // Windows takes a length of 0 as "up to the next zero".
        return None;
    }
    let mut bytes = vec![0; text.len()];
    let mut size = bytes.len() as u32;
    // SAFETY: the bytes are never more than the letters, and `size` says how many there's room for.
    let read = unsafe { CryptStringToBinaryW(&text, CRYPT_STRING_BASE64, Some(bytes.as_mut_ptr()), &mut size, None, None) };
    bytes.truncate(size as usize);
    read.is_ok().then_some(bytes)
}

/// Unpacks a release that was found to be signed, and checks it's all there and that version.
fn unpack(zip: &[u8], into: &Path, version: Version) -> io::Result<()> {
    if into.exists() {
        fs::remove_dir_all(into)?;
    }
    fs::create_dir_all(into)?;
    let packed = into.join("release.zip");
    fs::write(&packed, zip)?;
    // Windows' own, and only these names, so nothing lands anywhere else.
    let done = Command::new(system()?.join("tar.exe"))
        .arg("-xf")
        .arg(&packed)
        .arg("-C")
        .arg(into)
        .args(FILES)
        .arg(VERSION)
        .creation_flags(CREATE_NO_WINDOW.0)
        .status()?;
    let says = fs::read_to_string(into.join(VERSION))?;
    let whole = FILES.iter().all(|name| into.join(name).is_file());
    if done.success() && whole && Version::read(says.trim()) == Some(version) {
        return Ok(());
    }
    Err(io::Error::other("not that release"))
}

fn system() -> io::Result<PathBuf> {
    let mut path = [0u16; 260];
    // SAFETY: the buffer is live, and its length is known.
    let length = unsafe { GetSystemDirectoryW(Some(&mut path)) } as usize;
    let path = path.get(..length).filter(|p| !p.is_empty()).ok_or_else(io::Error::last_os_error)?;
    Ok(PathBuf::from(String::from_utf16_lossy(path)))
}

fn old(home: &Path, name: &str) -> PathBuf {
    home.join(format!("{name}.old"))
}

/// Moves the new files in. The old ones stay beside them, as a running program can be renamed but
/// not replaced. If one can't be moved, all go back.
fn swap(home: &Path, new: &Path) -> io::Result<()> {
    for (i, name) in FILES.iter().enumerate() {
        let (place, aside) = (home.join(name), old(home, name));
        // One from the update before may still run. Then this file isn't touched, nor its old one brought back.
        let cleared = if aside.exists() { fs::remove_file(&aside) } else { Ok(()) };
        let moved = cleared.and_then(|()| if place.exists() { fs::rename(&place, &aside) } else { Ok(()) });
        let touched = if moved.is_ok() { i + 1 } else { i };
        if let Err(error) = moved.and_then(|()| fs::rename(new.join(name), &place)) {
            let _ = undo(home, &FILES[..touched]);
            return Err(error);
        }
    }
    Ok(())
}

fn undo(home: &Path, names: &[&str]) -> io::Result<()> {
    for name in names {
        if old(home, name).exists() {
            fs::rename(old(home, name), home.join(name))?;
        }
    }
    Ok(())
}

/// Closes the island that's running and starts the one in place now. Says whether it stays open.
fn restart(home: &Path) -> bool {
    if !close_island() {
        return false;
    }
    let Ok(mut started) = start(home) else { return false };
    let until = Instant::now() + Duration::from_secs(15);
    while island().is_none() {
        if Instant::now() > until || !matches!(started.try_wait(), Ok(None)) {
            let _ = started.kill();
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_secs(2));
    matches!(started.try_wait(), Ok(None))
}

fn start(home: &Path) -> io::Result<Child> {
    Command::new(home.join(ISLAND)).current_dir(home).spawn()
}

fn close_island() -> bool {
    let Some(window) = island() else { return true };
    let mut process = 0;
    // SAFETY: plain calls on a window that may be gone, in which case they fail; the handle is closed once.
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut process));
        let Ok(running) = OpenProcess(PROCESS_SYNCHRONIZE, false, process) else { return island().is_none() };
        let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
        let ended = WaitForSingleObject(running, 10_000) == WAIT_OBJECT_0;
        let _ = CloseHandle(running);
        ended
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    /// Made by .NET, as the release workflow does.
    const TEST_KEY: &str = "yKsNE/4FOeLoYIV9UIEQgNsmbOM7z4FwFWqDrhMQrBMPZl1evc8d3Oy5CUwo0kLVgK1SfqwODJNmejRhnUZEnIkeAArNmBbnCH05JwGwFeUMS6Ad4HUIFgkJp3Zzf+boYv7MSbbrf8Aqbf+h6tpeV1YehRvRD2pDv3lWWrGFu9wIT9Hsb98oTpSBvSsCpx2W2MTu6XCp2ZG3E88w+JdfbOMVveZtVEw//2lq7tW7BBXhSBDVQuj4gOGB+gcMp7xBtxXoocqIzdJAjaNmGusoBqbYX3t/vHunfwjwoFcM1nIC1J1JD3MYJW4+BXPUCAmI0TeSnqnHZ1OTBiFaCaiGXQ==";
    const TEST_SIGNATURE: &str = "lSt0dkRsfs7G7Sn8lPHGRzdL1ukBs9+NEHJdVhJYF6QZQtAMZ7yl2VuMaHo58dq++6AWwaXO7uDJMwLyn7XvFmVzc7oj3zNErm1XiKOSYvkmS3bFe9eBgaPEXsOsmfvv8q2w8Y2r/reRiJz/t14mMnSlWgOh0O+wc0iZxh3hLoboWcIMb0G78l0KbSfpZzO4mdY/iibCrA5MGE2qHvDvuoMD0dyamvKUzomB2AGUGgscmJDGuROaqyfUNNurgfCJspvlRX2wnn+zk+YV+ppS80ypJ2mwbywtWbVBDL7IqqZetzAmSSAZWLkQKl5B/Eb4HSefecZgZ2fxUK2PIe4Ecg==";

    #[test]
    fn only_what_the_key_signed_is_accepted() {
        assert!(signed(b"a release", TEST_SIGNATURE, TEST_KEY));
        assert!(signed(b"a release", &format!("{TEST_SIGNATURE}\r\n"), TEST_KEY));
        assert!(!signed(b"a Release", TEST_SIGNATURE, TEST_KEY));
        assert!(!signed(b"a release", TEST_SIGNATURE, KEY));
        for odd in ["", "AAAA", "not base64!", &TEST_SIGNATURE[4..]] {
            assert!(!signed(b"a release", odd, TEST_KEY), "{odd}");
        }
    }

    #[test]
    fn the_installer_trusts_the_same_key() {
        assert!(include_str!("../../../install.ps1").contains(&format!("<Modulus>{KEY}</Modulus><Exponent>AQAB</Exponent>")));
    }

    #[test]
    fn a_failed_install_can_be_tried_again() {
        let first = lock();
        assert!(first.is_some() && lock().is_none());
        drop(first);
        assert!(lock().is_some());
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("rustedislet-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn zip(of: &Path, names: &[&str]) -> Vec<u8> {
        let zip = of.join("made.zip");
        let mut tar = Command::new(system().unwrap().join("tar.exe"));
        assert!(tar.args(["-a", "-cf"]).arg(&zip).arg("-C").arg(of).args(names).status().unwrap().success());
        fs::read(zip).unwrap()
    }

    #[test]
    fn a_release_is_unpacked_only_if_whole_and_the_version_it_should_be() {
        let from = folder("from");
        for name in FILES {
            fs::write(from.join(name), name).unwrap();
        }
        fs::write(from.join(VERSION), "1.2.3\r\n").unwrap();
        let whole = zip(&from, &[&FILES[..], &[VERSION]].concat());
        let into = from.join("into");
        unpack(&whole, &into, Version(1, 2, 3)).unwrap();
        assert_eq!(fs::read_to_string(into.join(SETTINGS)).unwrap(), SETTINGS);
        assert!(unpack(&whole, &into, Version(1, 2, 4)).is_err(), "an old release under a new name");
        assert!(unpack(&zip(&from, &[ISLAND, VERSION]), &into, Version(1, 2, 3)).is_err());
        let without_player = zip(&from, &[ISLAND, SETTINGS, "islet.ico", VERSION]);
        assert!(unpack(&without_player, &into, Version(1, 2, 3)).is_err());
        assert!(unpack(b"oops", &into, Version(1, 2, 3)).is_err());
        fs::remove_dir_all(from).unwrap();
    }

    #[test]
    fn a_swap_that_fails_puts_everything_back() {
        let home = folder("home");
        let new = home.join("new");
        fs::create_dir(&new).unwrap();
        let read = |name: &str| fs::read_to_string(home.join(name)).unwrap();
        for name in FILES {
            fs::write(home.join(name), "1").unwrap();
            fs::write(new.join(name), "2").unwrap();
        }
        swap(&home, &new).unwrap();
        assert!(FILES.iter().all(|name| read(name) == "2"));
        // The version after that lacks its last file.
        for name in &FILES[..FILES.len() - 1] {
            fs::write(new.join(name), "3").unwrap();
        }
        assert!(swap(&home, &new).is_err());
        assert!(FILES.iter().all(|name| read(name) == "2"));
        // The version before still runs, so its file can't be cleared.
        for name in FILES {
            fs::write(new.join(name), "3").unwrap();
        }
        fs::write(home.join("rustedislet-settings.exe.old"), "1").unwrap();
        let running = fs::OpenOptions::new().read(true).share_mode(1).open(home.join("rustedislet-settings.exe.old")).unwrap();
        assert!(swap(&home, &new).is_err());
        assert!(FILES.iter().all(|name| read(name) == "2"));
        drop(running);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_swap_adds_a_file_the_old_version_never_had() {
        let home = folder("without-player");
        let new = home.join("new");
        fs::create_dir(&new).unwrap();
        for name in FILES {
            fs::write(new.join(name), "2").unwrap();
            if name != PLAYER {
                fs::write(home.join(name), "1").unwrap();
            }
        }
        swap(&home, &new).unwrap();
        assert!(FILES.iter().all(|name| fs::read_to_string(home.join(name)).unwrap() == "2"));
        fs::remove_dir_all(home).unwrap();
    }

    /// Needs the internet: `cargo test -p settings -- --ignored`
    #[test]
    #[ignore]
    fn github_still_answers_as_expected() {
        check().unwrap();
        let web = web().unwrap();
        let Latest::Release(version) = latest(&web.leads_to(HOST, "/Prathambist/Islet/releases/latest").unwrap()) else {
            panic!("Islet has releases");
        };
        let path = format!("/Prathambist/Islet/releases/download/v{version}/Islet-win-x64.zip.sig");
        let (status, signature) = web.get(HOST, &path, SIGNATURE).unwrap();
        // The key is 3072 or 4096 bits long.
        assert!(status == 200 && base64(String::from_utf8(signature).unwrap().trim()).unwrap().len() >= 384);
    }
}
