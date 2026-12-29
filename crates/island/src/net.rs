//! The only file in the island that uses the internet. It looks up lyrics, and sends nothing but the
//! song's artist, title, album and length.

use crate::{WM_NEWS, post};
use islet_core::lyrics::{Line, Wanted, read_better_lyrics, read_lrclib};
use islet_shared::web::Web;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use windows::Win32::Foundation::E_FAIL;
use windows::core::{Error, Result, w};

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
    let web = Web::open(w!("desktop-lyrics/0.1"))?;
    // It only has some songs, so whatever goes wrong there, LRCLIB is next.
    if let Ok((200, answer)) = web.text("api.betterlyrics.org", &wanted.better_lyrics())
        && let Some(lines) = read_better_lyrics(&answer)
    {
        return Ok(Some(lines));
    }
    const LRCLIB: &str = "lrclib.net";
    if let Some(path) = wanted.lrclib_get()
        && let (200, answer) = web.text(LRCLIB, &path)?
        && let Some(lines) = read_lrclib(&answer)
    {
        return Ok(Some(lines));
    }
    match web.text(LRCLIB, &wanted.lrclib_search())? {
        (200, answer) => Ok(wanted.pick(&answer)),
        (status, _) => Err(Error::new(E_FAIL, format!("status {status}"))),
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
        let web = Web::open(w!("desktop-lyrics/0.1")).unwrap();
        let (status, answer) = web.text("lrclib.net", &wanted.lrclib_get().unwrap()).unwrap();
        assert!(status == 200 && read_lrclib(&answer).unwrap().len() > 10);
        let (status, answer) = web.text("lrclib.net", &wanted.lrclib_search()).unwrap();
        assert!(status == 200 && wanted.pick(&answer).unwrap().len() > 10);
        assert!(web.text("nothing.invalid", "/").is_err());
    }
}
