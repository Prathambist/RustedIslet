//! Half-minute previews of the year's songs, from Apple's catalogue, each played as it comes up in a
//! countdown. One that isn't found is silence.

use islet_core::listening::What;
use islet_core::year::{Slide, Year};
use islet_core::lyrics::Wanted;
use islet_shared::web::Web;
use islet_shared::{PLAYER_HUSH, PLAYER_RESUME, WM_PLAYER};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;
use windows::Foundation::Uri;
use windows::Media::Core::MediaSource;
use windows::Media::Playback::MediaPlayer;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{HSTRING, Result, w};

const LOUD: f64 = 0.6;
/// Seconds to fade in, and out.
const IN: f64 = 0.5;
const OUT: f64 = 0.4;
const MOST: usize = 10;

/// A place in a countdown.
type Of = (What, usize);

fn of(slide: Slide) -> Option<Of> {
    match slide {
        Slide::Place(what @ (What::Song | What::Artist), place) => Some((what, place)),
        _ => None,
    }
}

/// The songs to find, in the order they'll be wanted. An artist's is their most heard.
fn wanted(year: &Year, slides: &[Slide]) -> Vec<(Of, Wanted)> {
    let song = |(what, place): Of| {
        let item = year.top(what).get(place - 1)?;
        let item = if what == What::Artist { year.all.songs.iter().find(|s| s.artist == item.name)? } else { item };
        let wanted = Wanted { artist: item.artist.clone(), title: item.name.clone(), album: String::new(), duration: 0, clip: false };
        Some(((what, place), wanted))
    };
    slides.iter().filter_map(|&s| song(of(s)?)).take(MOST).collect()
}

/// Asks for them one after another, until nobody's listening for the answers.
fn look_up(wanted: Vec<(Of, Wanted)>) -> Receiver<(Of, String)> {
    let (send, found) = channel();
    std::thread::spawn(move || {
        let Ok(web) = Web::open(w!("desktop-lyrics/0.1")) else { return };
        for (of, wanted) in wanted {
            let answer = web.text("itunes.apple.com", &wanted.itunes()).ok().filter(|a| a.0 == 200);
            let address = answer.and_then(|a| wanted.read_preview(&a.1)).map(|(host, path)| format!("https://{host}{path}"));
            if send.send((of, address.unwrap_or_default())).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    });
    found
}

/// Starts one, silent. It must never look like a player, or the island would count it as listening and show it.
fn start(address: &str) -> Result<MediaPlayer> {
    let player = MediaPlayer::new()?;
    // Without its command manager a `MediaPlayer` is no longer put in Windows' media controls by itself,
    // and the controls it could be given by hand are switched off too. `plays_unseen` checks it.
    player.CommandManager()?.SetIsEnabled(false)?;
    player.SystemMediaTransportControls()?.SetIsEnabled(false)?;
    player.SetVolume(0.0)?;
    player.SetSource(&MediaSource::CreateFromUri(&Uri::CreateUri(&HSTRING::from(address))?)?)?;
    player.Play()?;
    Ok(player)
}

struct Voice {
    of: Of,
    player: MediaPlayer,
    volume: f64,
}

impl Voice {
    /// Moves its volume towards that. A player that won't take it only stays as it was.
    fn fade(&mut self, to: f64, by: f64) {
        let next = if self.volume < to { (self.volume + by).min(to) } else { (self.volume - by).max(to) };
        if next != self.volume {
            self.volume = next;
            let _ = self.player.SetVolume(next);
        }
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        let _ = self.player.Close();
    }
}

pub struct Sound {
    coming: Receiver<(Of, String)>,
    found: Vec<(Of, String)>,
    voice: Option<Voice>,
    /// Fading out.
    going: Vec<Voice>,
    island: HWND,
    /// Whether the island was asked for quiet.
    hushed: bool,
    paused: bool,
    pub muted: bool,
}

impl Sound {
    /// Begins looking them all up. `island` is its window, or none.
    pub fn new(year: &Year, slides: &[Slide], island: HWND) -> Self {
        let coming = look_up(wanted(year, slides));
        Self { coming, found: vec![], voice: None, going: vec![], island, hushed: false, paused: false, muted: false }
    }

    /// `slide` is the one showing, or none while closing. Returns whether it's fading, so needs calling again soon.
    pub fn tick(&mut self, dt: f64, slide: Option<Slide>, paused: bool) -> bool {
        self.found.extend(self.coming.try_iter().filter(|f| !f.1.is_empty()));
        let want = slide.filter(|_| !self.muted).and_then(of);
        if self.voice.as_ref().is_some_and(|v| Some(v.of) != want) {
            self.going.extend(self.voice.take());
        }
        // In a pause what was fading out is as good as gone, and mustn't be heard again after it.
        if paused {
            self.going.clear();
        }
        if paused != self.paused {
            self.paused = paused;
            if let Some(voice) = &self.voice {
                let _ = if paused { voice.player.Pause() } else { voice.player.Play() };
            }
        }
        if paused {
            return false;
        }
        if self.voice.is_none()
            && let Some(of) = want
            && let Some((_, address)) = self.found.iter().find(|f| f.0 == of)
        {
            match start(address) {
                Ok(player) => {
                    if !self.hushed {
                        self.hushed = true;
                        self.tell(PLAYER_HUSH);
                    }
                    self.voice = Some(Voice { of, player, volume: 0.0 });
                }
                // Not to be tried again at every turn.
                Err(_) => self.found.retain(|f| f.0 != of),
            }
        }
        for voice in &mut self.going {
            voice.fade(0.0, LOUD * dt / OUT);
        }
        self.going.retain(|v| v.volume > 0.0);
        if let Some(voice) = &mut self.voice {
            voice.fade(LOUD, LOUD * dt / IN);
        }
        !self.going.is_empty() || self.voice.as_ref().is_some_and(|v| v.volume < LOUD)
    }

    fn tell(&self, what: usize) {
        // Posting to no window would post to this thread.
        if !self.island.is_invalid() {
            // SAFETY: only posts a message; if that window is gone, nothing happens.
            let _ = unsafe { PostMessageW(Some(self.island), WM_PLAYER, WPARAM(what), LPARAM(0)) };
        }
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        if self.hushed {
            self.tell(PLAYER_RESUME);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use islet_core::date::Date;
    use islet_core::history::Kept;
    use islet_core::listening::{Day, key};
    use islet_core::lyrics;
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Manager;
    use windows::Media::Playback::MediaPlaybackState;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};

    #[test]
    fn songs_are_sought_in_the_order_they_come_up() {
        let mut kept = Kept::default();
        let mut day = Day { seconds: 7200.0, ..Default::default() };
        for (title, artist, seconds) in [("One", "A", 3000.0), ("Two", "B", 2500.0), ("Three", "B", 1700.0)] {
            day.songs.insert(key(title, artist), seconds);
            *day.artists.entry(artist.into()).or_default() += seconds;
        }
        kept.days.insert(Date::new(2026, 3, 1).unwrap(), day);
        let year = Year::new(&kept, 2026).unwrap();
        let found: Vec<_> = wanted(&year, &year.slides(false)).into_iter().map(|(of, w)| (of, w.title)).collect();
        let (artist, song) = (What::Artist, What::Song);
        // B was heard most, and their most heard song is the one for them.
        let places = [(artist, 2, "One"), (artist, 1, "Two"), (song, 3, "Three"), (song, 2, "Two"), (song, 1, "One")];
        assert_eq!(found, places.map(|(what, place, title)| ((what, place), title.to_string())));
    }

    fn players() -> Vec<String> {
        let sessions = Manager::RequestAsync().unwrap().join().unwrap().GetSessions().unwrap();
        sessions.into_iter().map(|s| s.SourceAppUserModelId().unwrap().to_string_lossy()).collect()
    }

    /// `cargo test -p player -- --ignored --nocapture plays_unseen`. Asks the real catalogue, and plays
    /// the preview without any volume, on an STA thread as the window's is.
    #[test]
    #[ignore]
    fn plays_unseen() {
        std::thread::spawn(|| {
            // SAFETY: nothing is passed in, and this thread is the test's own.
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
            let web = Web::open(w!("desktop-lyrics/0.1")).unwrap();
            let wanted = Wanted { artist: "Daft Punk".into(), title: "Get Lucky".into(), album: String::new(), duration: 0, clip: false };
            let answer = web.text("itunes.apple.com", &wanted.itunes()).unwrap();
            let (host, path) = wanted.read_preview(&answer.1).expect("a preview");
            println!("preview: https://{host}{path}");
            let genre = web.text("itunes.apple.com", &lyrics::itunes_artist("Daft Punk")).unwrap();
            let genre = lyrics::read_itunes_artist("Daft Punk", &genre.1).expect("an answer");
            println!("genre: {genre}");
            assert!(!genre.is_empty());

            let before = players();
            let player = start(&format!("https://{host}{path}")).unwrap();
            for _ in 0..60 {
                let mut message = MSG::default();
                // SAFETY: `message` is live, and only this thread's messages are taken.
                while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                    // SAFETY: a message Windows just gave.
                    unsafe { DispatchMessageW(&message) };
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let session = player.PlaybackSession().unwrap();
            let (state, position) = (session.PlaybackState().unwrap(), session.Position().unwrap().duration);
            let after = players();
            player.Close().unwrap();
            println!("state {state:?}, {position} ticks in; players before {before:?}, while playing {after:?}");
            assert_eq!(state, MediaPlaybackState::Playing);
            assert!(position > 0);
            assert!(after.iter().all(|p| before.contains(p)), "it shows up among Windows' players");
        })
        .join()
        .unwrap();
    }
}
