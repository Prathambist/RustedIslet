//! The only file that uses the internet, through Windows' own HTTPS. It looks up lyrics, and sends
//! nothing but the song's artist, title, album and length.

use crate::{WM_NEWS, post};
use islet_core::lyrics::{Line, Wanted, read_better_lyrics, read_lrclib};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{E_FAIL, ERROR_FILE_TOO_LARGE, ERROR_TIMEOUT};
use windows::Win32::Networking::WinHttp::*;
use windows::core::{Error, HSTRING, PCWSTR, Result, w};

/// The number it was asked with, and the lyrics, `None` if the song has none. An error means there
/// was no proper answer, so it's worth asking again.
pub type Answer = (u64, Result<Option<Vec<Line>>>);

/// Looks up one song at a time, on a thread that ends when there's nothing left to do.
pub struct Finder {
    waiting: Arc<Mutex<Waiting>>,
    answers: Sender<Answer>,
}

#[derive(Default)]
struct Waiting {
    working: bool,
    /// Only the last song asked for; skipping through songs drops the others.
    next: Option<(u64, Wanted)>,
}

impl Finder {
    pub fn new(answers: Sender<Answer>) -> Self {
        Self { waiting: Arc::default(), answers }
    }

    /// The answer comes through the channel, with `WM_NEWS`.
    pub fn ask(&self, id: u64, wanted: Wanted) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.next = Some((id, wanted));
        if waiting.working {
            return;
        }
        let (ours, answers) = (self.waiting.clone(), self.answers.clone());
        // If no thread can be made, there are no lyrics this time.
        let work = move || {
            loop {
                let (id, wanted) = {
                    let mut waiting = ours.lock().unwrap_or_else(PoisonError::into_inner);
                    let Some(next) = waiting.next.take() else {
                        waiting.working = false;
                        return;
                    };
                    next
                };
                let _ = answers.send((id, look_up(&wanted)));
                post(WM_NEWS, 0, 0);
            }
        };
        waiting.working = thread::Builder::new().name("web".into()).spawn(work).is_ok();
    }
}

/// Better Lyrics first, which often knows each word's time, then LRCLIB.
fn look_up(wanted: &Wanted) -> Result<Option<Vec<Line>>> {
    let web = Web::open()?;
    // It only has some songs, so whatever goes wrong there, LRCLIB is next.
    if let Ok((200, answer)) = web.get("api.betterlyrics.org", &wanted.better_lyrics())
        && let Some(lines) = read_better_lyrics(&answer)
    {
        return Ok(Some(lines));
    }
    const LRCLIB: &str = "lrclib.net";
    if let Some(path) = wanted.lrclib_get()
        && let (200, answer) = web.get(LRCLIB, &path)?
        && let Some(lines) = read_lrclib(&answer)
    {
        return Ok(Some(lines));
    }
    match web.get(LRCLIB, &wanted.lrclib_search())? {
        (200, answer) => Ok(wanted.pick(&answer)),
        (status, _) => Err(Error::new(E_FAIL, format!("status {status}"))),
    }
}

/// A WinHTTP handle, closed when dropped.
struct Handle(*mut c_void);

impl Handle {
    fn new(made: *mut c_void) -> Result<Self> {
        if made.is_null() { Err(Error::from_thread()) } else { Ok(Self(made)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: made by WinHTTP and closed once.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

struct Web(Handle);

impl Web {
    fn open() -> Result<Self> {
        // SAFETY: the names are constants, and the handle is live.
        unsafe {
            let name = w!("desktop-lyrics/0.1");
            let made = WinHttpOpen(name, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
            let session = Handle::new(made)?;
            WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 8000)?;
            Ok(Self(session))
        }
    }

    /// The status and the text. Always over HTTPS, and Windows checks who answers.
    fn get(&self, host: &str, path: &str) -> Result<(u32, String)> {
        const LARGEST: usize = 4 << 20;
        const LONGEST: Duration = Duration::from_secs(20);
        let started = Instant::now();
        let (host, path) = (HSTRING::from(host), HSTRING::from(path));
        // SAFETY: each handle outlives the ones made from it, and every buffer is as long as said.
        unsafe {
            let host = Handle::new(WinHttpConnect(self.0.0, &host, 443, 0))?;
            let none = PCWSTR::null();
            let request = WinHttpOpenRequest(host.0, w!("GET"), &path, none, none, null(), WINHTTP_FLAG_SECURE);
            let request = Handle::new(request)?;
            WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
            WinHttpReceiveResponse(request.0, null_mut())?;
            let (mut status, mut size) = (0u32, 4);
            let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
            WinHttpQueryHeaders(request.0, what, none, Some((&raw mut status).cast()), &mut size, null_mut())?;

            let mut answer = vec![];
            let mut part = [0u8; 8192];
            loop {
                let mut read = 0;
                WinHttpReadData(request.0, part.as_mut_ptr().cast(), part.len() as u32, &mut read)?;
                if read == 0 {
                    return Ok((status, String::from_utf8_lossy(&answer).into_owned()));
                }
                answer.extend_from_slice(&part[..read as usize]);
                if answer.len() > LARGEST {
                    return Err(ERROR_FILE_TOO_LARGE.into());
                }
                if started.elapsed() > LONGEST {
                    return Err(ERROR_TIMEOUT.into());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs the internet: `cargo test -p island -- --ignored`
    #[test]
    #[ignore]
    fn both_services_still_answer_as_expected() {
        let wanted =
            Wanted { artist: "Coldplay".into(), title: "Yellow".into(), album: String::new(), duration: 267 };
        let lines = look_up(&wanted).unwrap().unwrap();
        assert!(lines.len() > 10 && lines.iter().any(|l| !l.words.is_empty()));
        let web = Web::open().unwrap();
        let (status, answer) = web.get("lrclib.net", &wanted.lrclib_get().unwrap()).unwrap();
        assert!(status == 200 && read_lrclib(&answer).unwrap().len() > 10);
        let (status, answer) = web.get("lrclib.net", &wanted.lrclib_search()).unwrap();
        assert!(status == 200 && wanted.pick(&answer).unwrap().len() > 10);
        assert!(web.get("nothing.invalid", "/").is_err());
    }
}
