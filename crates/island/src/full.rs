//! The full-screen player and the screensaver. They're a program of their own (`crates/player`), so their
//! graphics memory goes when they close. The island starts it, tells it the song, and does what it asks.

use crate::watch::media::{Order, program_of};
use crate::watch::away;
use crate::{App, Heard, WM_NEWS, post, ticks_now};
use islet_core::card::Control;
use islet_core::settings::Performance;
use islet_core::show::Show;
use islet_core::state::Music;
use islet_core::timer::Timer;
use islet_shared::*;
use std::os::windows::io::AsRawHandle;
use std::process::{Child, Command};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::*;

/// How soon to ask again when something kept the screensaver away, like a film.
const AGAIN: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Player,
    /// By itself, and asked for by hand.
    Screensaver,
    ScreensaverNow,
}

#[derive(Default)]
pub struct Full {
    open: Option<Open>,
    /// The player whose music the year in music had paused.
    hushed: Option<String>,
    /// When to see whether the owner is away. Only while music plays.
    pub look_at: Option<Instant>,
}

struct Open {
    program: Child,
    kind: Kind,
    /// Once it's ready.
    window: Option<HWND>,
    /// What it was told last, and which cover it has or was promised.
    told: Option<Show>,
    cover: Option<(Vec<u16>, usize)>,
}

impl Full {
    /// Whether it covers the screen, so the island isn't needed.
    pub fn shows(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.window.is_some())
    }

    /// Something to wait for: its end.
    pub fn handle(&self) -> Option<HANDLE> {
        self.open.as_ref().map(|open| HANDLE(open.program.as_raw_handle()))
    }
}

/// Whether that's the player's program: the full-screen player, the screensaver or the year in music.
pub fn is_player(app: &str) -> bool {
    PLAYER.strip_suffix(".exe").is_some_and(|name| name.eq_ignore_ascii_case(app))
}

/// Whether the player is there. A copy that updated itself from 0.2.0 doesn't have it, as that one's
/// updater knew nothing of it.
pub fn installed() -> bool {
    beside(PLAYER).is_some_and(|program| program.is_file())
}

impl App {
    /// Whether a song could fill the screen now. In the Low mode nothing draws on the graphics card.
    pub fn can_fill(&self) -> bool {
        self.has_player && self.music != Music::None && self.settings.performance != Performance::Low
    }

    pub fn open_full(&mut self, kind: Kind) {
        let Some(program) = beside(PLAYER).filter(|_| self.full.open.is_none() && self.can_fill()) else { return };
        let name = match kind {
            Kind::Player => "player",
            Kind::Screensaver => "saver",
            Kind::ScreensaverNow => "now",
        };
        let given = [name.to_string(), (self.window.0 as isize).to_string()];
        let Ok(program) = Command::new(program).args(given).spawn() else { return };
        if kind == Kind::Player {
            // SAFETY: only a permission. Without it the player still shows, but Esc wouldn't reach it.
            let _ = unsafe { AllowSetForegroundWindow(program.id()) };
        }
        self.full.look_at = None;
        self.full.open = Some(Open { program, kind, window: None, told: None, cover: None });
    }

    /// Called whenever the island wakes: tells the player what changed, and notices when it closed.
    pub fn follow_full(&mut self, now: Instant) {
        if self.full.look_at.is_some_and(|at| now >= at) {
            self.look_whether_away(now);
        }
        let Some(open) = &mut self.full.open else { return };
        // An error means it can't be waited for, which is as good as gone.
        if !matches!(open.program.try_wait(), Ok(None)) {
            self.full.open = None;
            // Not again at once, should it have closed because it couldn't draw.
            self.full.look_at = None;
            self.expect_away(self.settings_away());
            self.hide_or_return();
            return;
        }
        let calls_it_off = open.kind != Kind::Player && self.front.app().is_some_and(|app| !PLAYER.starts_with(app));
        self.tell_full(calls_it_off);
    }

    fn tell_full(&mut self, off: bool) {
        let Some(open) = &mut self.full.open else { return };
        let Some(window) = open.window else { return };
        let Some(playing) = self.playing.as_ref().filter(|_| self.music != Music::None && !off) else {
            // SAFETY: only posts a message. It fades away by itself.
            let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            return;
        };
        let song = &playing.song;
        let [title, artist] = [&song.title, &song.artist].map(|text| String::from_utf16_lossy(text));
        let lines = self.lyrics.clone().unwrap_or_default();
        let show = Show { title, artist, timeline: song.timeline, lines };
        if open.told.as_ref() != Some(&show) {
            give(window, SENDS_SONG, show.write().as_bytes());
            if open.told.is_none() && song.cover.is_none() {
                // It opens without one, rather than waiting for it.
                give(window, SENDS_COVER, &[]);
            }
            open.told = Some(show);
        }
        // After the song it belongs to.
        let cover = song.cover.as_ref().map(|cover| (song.title.clone(), Arc::as_ptr(cover) as usize));
        if cover.is_some() && open.cover != cover {
            open.cover = cover;
            let file = song.cover.as_ref().map_or(&[][..], |cover| &cover.file);
            if file.is_empty() {
                // The player's own, which only the media thread can read.
                let (hears, title) = (self.hears.clone(), song.title.clone());
                let done = Box::new(move |file| {
                    let _ = hears.send(Heard::FullCover(title, file));
                    post(WM_NEWS, 0, 0);
                });
                let _ = self.orders.send(Order::FullCover { title: song.title.clone(), done });
            } else {
                give(window, SENDS_COVER, file);
            }
        }
    }

    /// The cover in full, unless another song plays by now.
    pub fn hear_full_cover(&mut self, title: &[u16], file: &[u8]) {
        let now = self.playing.as_ref().is_some_and(|playing| playing.song.title == title);
        if let Some(window) = self.full.open.as_ref().and_then(|open| open.window).filter(|_| now) {
            give(window, SENDS_COVER, file);
        }
    }

    /// The player's own message. Any program could send one, so it only counts while the player is open.
    pub fn hear_full(&mut self, what: usize, with: isize) {
        // The year in music's window isn't opened from here, so these two count without it. Anything could
        // send them, and the most it gets is a pause or a play.
        if what == PLAYER_HUSH || what == PLAYER_RESUME {
            return self.hush(what == PLAYER_HUSH);
        }
        let Some(open) = &mut self.full.open else { return };
        match what {
            PLAYER_READY => {
                let window = HWND(with as *mut _);
                let mut id = 0;
                // SAFETY: only asks whose window that is, if it's one.
                unsafe { GetWindowThreadProcessId(window, Some(&mut id)) };
                if id == open.program.id() {
                    open.window = Some(window);
                    self.hide_or_return();
                }
            }
            PLAYER_PLAY_PAUSE => _ = self.orders.send(Order::Press(Control::PlayPause)),
            PLAYER_NEXT => _ = self.orders.send(Order::Press(Control::Next)),
            PLAYER_PREVIOUS => _ = self.orders.send(Order::Press(Control::Previous)),
            PLAYER_SEEK => {
                let duration = self.playing.as_ref().map_or(0, |playing| playing.song.timeline.duration);
                if duration > 0 {
                    self.seek((with as f64 / duration as f64).clamp(0.0, 1.0));
                }
            }
            _ => {}
        }
    }

    /// Pauses the music if it plays, and later plays it again if it was paused here and still is.
    fn hush(&mut self, quiet: bool) {
        let Some(playing) = self.playing.as_mut().filter(|_| self.music != Music::None) else { return };
        let line = &mut playing.song.timeline;
        if !presses(&mut self.full.hushed, &playing.song.process, line.playing, quiet) {
            return;
        }
        // Taken as done at once, as the player says so only a moment later and the other may be asked first.
        let now = ticks_now();
        (line.position, line.updated) = (line.at(now), now);
        line.playing = !quiet;
        let _ = self.orders.send(Order::Press(Control::PlayPause));
        self.dirty = true;
    }

    /// Moves the song there, from 0 to 1.
    pub fn seek(&mut self, to: f64) {
        let Some(playing) = &mut self.playing else { return };
        let line = &mut playing.song.timeline;
        // Shown there at once; the player confirms a moment later.
        (line.position, line.updated) = ((to * line.duration as f64) as i64, ticks_now());
        let _ = self.orders.send(Order::Press(Control::Seek(to)));
        self.dirty = true;
    }

    fn settings_away(&self) -> Duration {
        Duration::from_secs(u64::from(self.settings.screensaver_minutes) * 60)
    }

    /// Whether to watch for the owner being away, and if so when to look first.
    pub fn expect_away(&mut self, after: Duration) {
        let plays = self.music == Music::Active && self.playing.as_ref().is_some_and(|p| p.song.timeline.playing);
        let wanted = self.keeps && self.settings.screensaver && plays && self.can_fill() && self.full.open.is_none();
        self.full.look_at = wanted.then(|| self.full.look_at.unwrap_or_else(|| Instant::now() + after));
    }

    fn look_whether_away(&mut self, now: Instant) {
        let left = self.settings_away().saturating_sub(away::idle());
        self.full.look_at = Some(now + if left.is_zero() { AGAIN } else { left });
        // Sitting still on a call, at a film or a game isn't being away.
        let busy = || {
            self.front.app().is_some()
                || matches!(self.timer, Timer::Ringing { .. })
                || self.watches_the_song()
                || away::screen_held()
                || away::being_recorded()
        };
        if left.is_zero() && !busy() {
            self.open_full(Kind::Screensaver);
        }
    }

    /// The song plays in the browser in front, so it may be a video that's being watched.
    fn watches_the_song(&self) -> bool {
        let Some(song) = self.playing.as_ref().map(|p| &p.song).filter(|song| song.from_browser) else { return false };
        let mut id = 0;
        // SAFETY: only asks whose window is in front.
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut id)) };
        program_of(id).is_some_and(|name| name.eq_ignore_ascii_case(&song.process))
    }
}

/// Whether to press play or pause, noting in `hushed` whose music was paused.
fn presses(hushed: &mut Option<String>, process: &str, playing: bool, quiet: bool) -> bool {
    if !quiet {
        return hushed.take().is_some_and(|of| of == process) && !playing;
    }
    if playing {
        *hushed = Some(process.into());
    }
    playing
}

/// Hands the player some bytes, which Windows copies over.
fn give(window: HWND, what: usize, bytes: &[u8]) {
    let data = COPYDATASTRUCT { dwData: what, cbData: bytes.len() as u32, lpData: bytes.as_ptr() as *mut _ };
    let from = WPARAM(crate::WINDOW.load(std::sync::atomic::Ordering::Relaxed) as usize);
    let data = LPARAM((&raw const data) as isize);
    // SAFETY: the bytes are only read, and live for the call. It gives up on a player that hangs.
    unsafe { SendMessageTimeoutW(window, WM_COPYDATA, from, data, SMTO_ABORTIFHUNG, 2000, None) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_was_hushed_plays_again() {
        let mut hushed = None;
        // Nothing to pause, so nothing to resume.
        assert!(!presses(&mut hushed, "Spotify", false, true) && !presses(&mut hushed, "Spotify", false, false));
        assert!(presses(&mut hushed, "Spotify", true, true));
        // Asked twice, it stays paused.
        assert!(!presses(&mut hushed, "Spotify", false, true));
        assert!(presses(&mut hushed, "Spotify", false, false));
        assert!(!presses(&mut hushed, "Spotify", false, false));
        // Played again by hand meanwhile, or another player by now.
        for (process, playing) in [("Spotify", true), ("Music", false)] {
            assert!(presses(&mut hushed, "Spotify", true, true));
            assert!(!presses(&mut hushed, process, playing, false));
        }
    }

    #[test]
    fn the_players_program_is_known_by_its_name() {
        assert!(is_player("rustedislet-player") && is_player("RustedIslet-Player") && !is_player("rustedislet") && !is_player(""));
    }
}
