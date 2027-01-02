//! The only file in the island that uses the internet. It looks up lyrics and missing covers, and
//! sends nothing but the song's artist, title, album and length; for a cover only the first two. For
//! the weather it sends the town's place, to about a kilometre.

use crate::{WM_NEWS, post};
use crate::watch::media::{Cover, cover_from};
use islet_core::lyrics::{Line, Wanted, read_better_lyrics, read_lrclib};
use islet_core::weather::{Quarter, WEATHER_HOST, Weather, read_ahead, read_weather};
use islet_shared::web::{Limits, Web};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::{Error, Result, w};

/// What was found, with the number it was asked with.
pub type Answer = (u64, Found);

pub enum Found {
    Cover(Cover),
    /// `None` if the song has none. An error means there was no proper answer, so it's worth asking again.
    Lyrics(Result<Option<Vec<Line>>>),
    /// `None` if there was no answer. With it, the next couple of hours.
    Weather(Option<Weather>, Vec<Quarter>),
}

pub struct Question {
    pub id: u64,
    pub song: Wanted,
    pub lyrics: bool,
    /// Wants the cover, for a window of this scale.
    pub cover: Option<f64>,
}

/// Looks up one song at a time, on a thread that ends when there's nothing left to do.
pub struct Finder {
    waiting: Arc<Mutex<Waiting>>,
    answers: Sender<Answer>,
}

#[derive(Default)]
struct Waiting {
    working: bool,
    /// Only the last song asked for; skipping through songs drops the others.
    next: Option<Question>,
}

impl Finder {
    pub fn new(answers: Sender<Answer>) -> Self {
        Self { waiting: Arc::default(), answers }
    }

    pub fn answers(&self) -> Sender<Answer> {
        self.answers.clone()
    }

    /// The answers come through the channel, with `WM_NEWS`.
    pub fn ask(&self, question: Question) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.next = Some(question);
        if waiting.working {
            return;
        }
        let (ours, answers) = (self.waiting.clone(), self.answers.clone());
        // If no thread can be made, there are no lyrics this time.
        let work = move || {
            // SAFETY: once, first thing on this thread, for reading pictures.
            let ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let tell = |id, found| {
                let _ = answers.send((id, found));
                post(WM_NEWS, 0, 0);
            };
            loop {
                let Question { id, song, lyrics, cover } = {
                    let mut waiting = ours.lock().unwrap_or_else(PoisonError::into_inner);
                    let Some(next) = waiting.next.take() else {
                        waiting.working = false;
                        break;
                    };
                    next
                };
                // The cover first, as it's on the island already. Without one there, it does without.
                if let Some(cover) = cover.and_then(|scale| find_cover(&song, scale).ok().flatten()) {
                    tell(id, Found::Cover(cover));
                }
                if lyrics {
                    tell(id, Found::Lyrics(look_up(&song)));
                }
            }
            if ready.is_ok() {
                // SAFETY: undoes the one above. Everything made since is gone.
                unsafe { CoUninitialize() };
            }
        };
        waiting.working = thread::Builder::new().name("web".into()).spawn(work).is_ok();
    }
}

/// Asks for the weather, on a thread that then ends.
pub fn ask_weather(id: u64, path: String, answers: Sender<Answer>) {
    // If no thread can be made, it's asked again next time.
    let _ = thread::Builder::new().name("weather".into()).spawn(move || {
        let answer = Web::open(w!("desktop-lyrics/0.1")).and_then(|web| web.text(WEATHER_HOST, &path));
        let answer = answer.ok().filter(|a| a.0 == 200).map(|a| a.1).unwrap_or_default();
        let _ = answers.send((id, Found::Weather(read_weather(&answer), read_ahead(&answer))));
        post(WM_NEWS, 0, 0);
    });
}

/// The song's cover from Apple's catalogue.
fn find_cover(wanted: &Wanted, scale: f64) -> Result<Option<Cover>> {
    let web = Web::open(w!("desktop-lyrics/0.1"))?;
    let (_, answer) = web.text("itunes.apple.com", &wanted.itunes())?;
    let Some((host, path)) = wanted.read_itunes(&answer) else { return Ok(None) };
    let (_, picture) = web.get(&host, &path, Limits { bytes: 2 << 20, time: Duration::from_secs(10) })?;
    Ok(cover_from(&picture, scale).map(|cover| Cover { file: picture, ..cover }))
}

/// Better Lyrics first, which often knows each word's time, then LRCLIB.
fn look_up(wanted: &Wanted) -> Result<Option<Vec<Line>>> {
    let web = Web::open(w!("desktop-lyrics/0.1"))?;
    // It only has some songs, so whatever goes wrong there, LRCLIB is next.
    if let Ok((200, answer)) = web.text("api.betterlyrics.org", &wanted.better_lyrics())
        && let Some(lines) = read_better_lyrics(&answer)
    {
        return Ok(Some(wanted.fit(lines)));
    }
    const LRCLIB: &str = "lrclib.net";
    if let Some(path) = wanted.lrclib_get()
        && let (200, answer) = web.text(LRCLIB, &path)?
        && let Some(lines) = read_lrclib(&answer)
    {
        return Ok(Some(wanted.fit(lines)));
    }
    match web.text(LRCLIB, &wanted.lrclib_search())? {
        (200, answer) => Ok(wanted.pick(&answer).map(|lines| wanted.fit(lines))),
        (status, _) => Err(Error::new(E_FAIL, format!("status {status}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use islet_core::playback::SECOND;

    /// Needs the internet: `cargo test -p island -- --ignored`
    #[test]
    #[ignore]
    fn both_services_still_answer_as_expected() {
        let wanted =
            Wanted { artist: "Coldplay".into(), title: "Yellow".into(), album: String::new(), duration: 267 * SECOND, clip: false };
        let lines = look_up(&wanted).unwrap().unwrap();
        assert!(lines.len() > 10 && lines.iter().any(|l| !l.words.is_empty()));
        let web = Web::open(w!("desktop-lyrics/0.1")).unwrap();
        let (status, answer) = web.text("lrclib.net", &wanted.lrclib_get().unwrap()).unwrap();
        assert!(status == 200 && read_lrclib(&answer).unwrap().0.len() > 10);
        let (status, answer) = web.text("lrclib.net", &wanted.lrclib_search()).unwrap();
        assert!(status == 200 && wanted.pick(&answer).unwrap().0.len() > 10);
        // SAFETY: once, first thing with COM on this thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
        let cover = find_cover(&wanted, 1.25).unwrap().unwrap();
        assert!(cover.square && cover.pictures[1].0 == 70);
        assert!(web.text("nothing.invalid", "/").is_err());
        // Kathmandu.
        let town = islet_core::settings::Town { name: String::new(), latitude: 27.7, longitude: 85.3 };
        let (status, answer) = web.text(WEATHER_HOST, &islet_core::weather::weather_path(&town, false)).unwrap();
        let weather = read_weather(&answer).unwrap();
        assert!(status == 200 && weather.sunset > weather.sunrise, "{weather:?}");
        assert_eq!(read_ahead(&answer).len(), 8);
    }
}
