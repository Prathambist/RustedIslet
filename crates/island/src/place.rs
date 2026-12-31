//! Puts the island where it belongs: on its edge, in the taskbar, or under the pointer that carries it.

use crate::draw::surfaces::{BEHIND, Look, Outside, View};
use crate::shelf::STAYS;
use crate::watch::taskbar::is_light;
use crate::{App, MARGIN, net, ticks_now};
use islet_core::dock::{self, Edge};
use islet_core::files;
use islet_core::playback::SECOND;
use islet_core::scene::{falling, paint_scene};
use islet_core::settings::{Change, Performance};
use islet_core::state::Surface;
use islet_core::timer::Timer;
use islet_core::weather::{Weather, weather_path};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;

/// How long it's held before it can be carried, and how far the pointer may move meanwhile, in units.
const HOLD: Duration = Duration::from_secs(1);
const STEADY: f64 = 4.0;
/// Windows doesn't always say that the taskbar moved.
const LOOK_AT_STRIP: Duration = Duration::from_secs(2);
/// Opened from the taskbar, the card is above the pointer, so it waits for it to come, and after it left.
const WAITS_FOR_POINTER: Duration = Duration::from_secs(4);
const WAITS_AFTER: Duration = Duration::from_millis(800);

/// How large the open clock's view of the weather is painted, in units.
const CARD_CELL: f64 = 2.0;

const WEATHER_EVERY: Duration = Duration::from_secs(15 * 60);
const WEATHER_AGAIN: Duration = Duration::from_secs(3 * 60);

impl App {
    // ---------- Its place ----------

    /// The look for the taskbar, if that's where it belongs, and whether it's in there.
    pub fn dock(&mut self, shape: Surface) -> Surface {
        self.docked = None;
        let ringing = matches!(self.timer, Timer::Ringing { .. });
        if self.settings.edge != Edge::Taskbar || self.place.held || ringing || !dock::rests(shape) {
            return shape;
        }
        let Some(strip) = self.taskbar.strip else { return shape };
        // It slides away with the taskbar, and is only gone once that's over.
        let rides = self.taskbar.slides_until.is_some() && self.motion.shape != Surface::Hidden;
        if self.taskbar.hidden(self.screen.height) && !rides {
            return Surface::Hidden;
        }
        if self.taskbar.lifted {
            return shape;
        }
        let Some(buttons) = &self.taskbar.buttons else { return Surface::Hidden };
        let bar = (self.screen.width, strip.bottom - strip.top);
        match dock::fit(shape, self.settings.x * self.screen.width, buttons, bar, self.canvas.scale) {
            Some((look, x)) => {
                (self.docked, self.docked_at) = (Some(x), Some(x));
                look
            }
            None => {
                self.docked_at = None;
                shape // full, so it's just above it
            }
        }
    }

    /// Sends it to where its shape goes now.
    pub fn settle(&mut self) {
        let scale = self.canvas.scale;
        let margin = (MARGIN * scale / self.settings.size).round();
        let strip = self.taskbar.strip.filter(|_| !self.taskbar.hidden(self.screen.height));
        let bottom = strip.map_or(self.screen.bottom, |s| s.top.min(self.screen.bottom));
        let within = self.docked.and(self.taskbar.strip);
        let (x, line) = match (self.docked, within, self.settings.edge) {
            (Some(x), Some(strip), _) => (x, (strip.top + strip.bottom + self.motion.shape.size().1 * scale) / 2.0),
            (_, _, Edge::Top) => (self.settings.x * self.screen.width, margin),
            // The card opens above where the island was.
            (_, _, edge) => {
                let docked = self.docked_at.filter(|_| edge == Edge::Taskbar);
                (docked.unwrap_or(self.settings.x * self.screen.width), bottom - margin)
            }
        };
        if self.docked.is_some() {
            self.on_light = is_light();
        }
        self.place.go(x, line, self.settings.edge != Edge::Top, self.docked.is_some(), self.shown.3);
        if !Self::animates() && !self.place.held {
            self.place.finish();
        }
        self.dirty = true;
    }

    pub fn look(&self) -> Look {
        let docked = self.place.docked.value;
        Look { theme: self.settings.theme, docked, on_light: self.on_light, lit: self.inside && self.docked.is_some() }
    }

    /// Follows the taskbar where the island has to do with it.
    pub fn follow_taskbar(&mut self) {
        let edge = self.settings.edge;
        self.taskbar.follow(edge != Edge::Top);
        let in_it = (edge == Edge::Taskbar).then(Instant::now);
        (self.strip_at, self.taskbar.read_at) = (in_it, in_it);
    }

    /// The taskbar may have moved.
    pub fn strip_moved(&mut self) {
        let before = self.taskbar.strip;
        if !self.taskbar.look() {
            return;
        }
        if let (Some(before), Some(now)) = (before, self.taskbar.strip) {
            let down = now.top - before.top;
            let still = !self.motion.moving() && !self.place.moving();
            if self.docked.is_some() {
                self.place.ride(down);
                if still && self.visible && now.bottom - now.top == before.bottom - before.top {
                    return self.ride(down);
                }
            }
            if before.top >= self.screen.height - 6.0 && !self.taskbar.hidden(self.screen.height) {
                self.taskbar.read_soon();
            }
            // It comes up in front of everything.
            self.keep_in_front();
        }
        self.reshape_at_once();
        if self.docked.is_none() {
            self.place.hurry();
        }
    }

    /// One step of the taskbar's slide: only the window moves, at once. Drawing it anew each time stutters.
    fn ride(&mut self, down: f64) {
        self.shown.1 += down;
        let how = SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        // The taskbar comes up in front of everything.
        // SAFETY: this thread's own window. If it fails, it's put right once the slide is over.
        let _ = unsafe {
            SetWindowPos(self.window, Some(HWND_TOPMOST), self.shown.0.floor() as i32, self.shown.1.floor() as i32, 0, 0, how)
        };
    }

    /// Whether it only moves along now, and drawing waits.
    pub fn rides(&mut self) -> bool {
        self.taskbar.slides_until.is_some() && self.docked.is_some() && self.visible && !self.motion.moving() && !self.place.moving()
    }

    /// Coming or going with the taskbar, it's whole from the first step to the last, without fading.
    fn reshape_at_once(&mut self) {
        let (before, was_docked) = (self.motion.shape, self.docked.is_some());
        self.reshape();
        let came = before == Surface::Hidden && self.docked.is_some();
        if came || was_docked && self.motion.shape == Surface::Hidden {
            self.motion.finish();
            self.place.finish();
        }
    }

    pub fn strip_checks(&mut self, now: Instant) {
        if self.taskbar.slides_until.is_some_and(|at| now >= at) {
            self.taskbar.slides_until = None;
            self.reshape_at_once();
        }
        if self.strip_at.is_some_and(|at| now >= at) {
            self.strip_at = Some(now + LOOK_AT_STRIP);
            self.strip_moved();
            self.keep_in_front();
        }
        // Hidden, its buttons aren't there to be seen.
        if self.taskbar.read_at.is_some_and(|at| now >= at) {
            self.taskbar.read(&self.hears, self.taskbar.hidden(self.screen.height));
        }
    }

    pub fn hear_buttons(&mut self, buttons: Option<Vec<dock::Span>>) {
        let shows = !self.taskbar.hidden(self.screen.height);
        let known = self.taskbar.buttons.is_some();
        // If Windows won't say where they are, there's no room that's sure to be free.
        if let Some(buttons) = buttons.or((shows && !known).then(|| vec![(0.0, self.screen.width)])) {
            self.taskbar.buttons = Some(buttons);
            self.reshape();
        }
    }

    /// Another window came in front.
    pub fn front_changed(&mut self) {
        if self.settings.edge != Edge::Taskbar {
            return;
        }
        self.taskbar.stir();
        if self.hovering && !self.inside {
            self.hover_change = Some(Instant::now()); // a click elsewhere
        }
        self.reshape();
        self.keep_in_front();
    }

    /// The taskbar comes in front of the island when it's used.
    fn keep_in_front(&self) {
        if !self.taskbar.covers(self.window) {
            return;
        }
        let how = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        // SAFETY: this thread's own window, which stays where it is.
        let _ = unsafe { SetWindowPos(self.window, Some(HWND_TOPMOST), 0, 0, 0, 0, how) };
    }

    // ---------- From the taskbar, a click opens the card ----------

    pub fn open_from_taskbar(&mut self) {
        self.hovering = true;
        self.wait_for_pointer = true;
        self.hover_change = Some(Instant::now() + WAITS_FOR_POINTER);
        self.reshape();
    }

    /// How long until the pointer coming or going counts. `None` if it never does.
    pub fn hover_wait(&mut self, inside: bool) -> Option<Duration> {
        if self.parked.is_open && !inside && self.settings.edge != Edge::Taskbar {
            return Some(STAYS);
        }
        if self.settings.edge != Edge::Taskbar {
            return Some(if inside { self.profile.open_after } else { self.profile.close_after });
        }
        if inside {
            if self.docked.is_none() {
                self.wait_for_pointer = false;
            }
            return self.docked.is_none().then_some(self.profile.open_after);
        }
        Some(if self.wait_for_pointer { WAITS_FOR_POINTER } else { WAITS_AFTER })
    }

    // ---------- Carrying it ----------

    fn pointer(&self) -> (f64, f64) {
        if let Some(pretend) = self.pretend {
            return pretend;
        }
        let mut at = POINT::default();
        // SAFETY: `at` is live. If it fails, as on the lock screen, the island is dropped soon anyway.
        let _ = unsafe { GetCursorPos(&mut at) };
        (at.x.into(), at.y.into())
    }

    fn lively(&self) -> bool {
        self.settings.performance != Performance::Low && Self::animates()
    }

    pub fn hold(&mut self, at: (f64, f64)) {
        self.held_at = Some((Instant::now() + HOLD, at));
    }

    /// Moving before the hold is over is an ordinary press.
    pub fn hold_moves(&mut self, to: (f64, f64)) {
        let far = |(_, at): (Instant, (f64, f64))| (at.0 - to.0).hypot(at.1 - to.1) > STEADY * self.canvas.scale;
        if self.held_at.is_some_and(far) {
            self.held_at = None;
        }
    }

    pub fn pick_up(&mut self) {
        self.held_at = None;
        self.pressed = None;
        if let Some(playing) = &mut self.playing {
            playing.seeking = None;
        }
        // It's carried as the small island.
        (self.hovering, self.hover_change) = (false, None);
        let (left, top, w, h) = self.shown;
        self.place.pick_up(self.pointer(), (left + w / 2.0, top + h / 2.0), h, self.lively());
        if self.pretend.is_none() {
            // SAFETY: this thread's own window; it hears about the button wherever the pointer goes.
            unsafe {
                SetCapture(self.window);
                if let Ok(arrows) = LoadCursorW(None, IDC_SIZEALL) {
                    SetCursor(Some(arrows));
                }
            }
        }
        if self.settings.edge == Edge::Top {
            // Only while it's carried, to know where the taskbar is.
            self.taskbar.follow(true);
        }
        self.reshape();
    }

    pub fn carry(&mut self) {
        if self.place.held {
            let screen = (self.screen.width, self.screen.height);
            self.place.carry(self.pointer(), screen, self.shown.3, self.canvas.scale, self.lively());
        }
    }

    /// Lets it go, to the nearest edge or into the taskbar under it.
    pub fn let_go(&mut self) {
        if !self.place.held {
            return;
        }
        let strip = self.taskbar.strip.filter(|_| !self.taskbar.hidden(self.screen.height));
        let edge = Edge::at(self.pointer().1, self.screen.height, strip.map(|s| s.top));
        let x = self.place.drop(self.screen.width, self.lively());
        // SAFETY: undoes the capture, if there is one.
        let _ = unsafe { ReleaseCapture() };
        let before = self.settings.edge;
        // If it can't be written, it still stays there until the island closes.
        (self.settings.edge, self.settings.x) = (edge, x);
        if self.pretend.is_none() {
            let _ = files::save(Change::Place(edge, x));
        }
        if edge != before || edge == Edge::Top {
            self.follow_taskbar();
        }
        self.tracking = false;
        self.reshape();
    }

    // ---------- The weather ----------

    pub fn check_weather(&mut self, now: Instant) {
        if self.weather_at.is_some_and(|at| now >= at) {
            self.weather_at = Some(now + WEATHER_EVERY);
            if let Some(town) = &self.settings.town {
                net::ask_weather(self.weather_id, weather_path(town, self.settings.fahrenheit), self.finder.answers());
            }
        }
        if self.view_at.is_some_and(|at| now >= at) {
            self.view_at = None;
            self.dirty = true;
        }
    }

    /// The town changed, or there's none.
    pub fn new_town(&mut self) {
        self.weather_id += 1;
        (self.weather, self.outside, self.view) = (None, None, None);
        self.weather_at = self.settings.town.as_ref().map(|_| Instant::now());
    }

    pub fn hear_weather(&mut self, weather: Option<Weather>) {
        let Some(weather) = weather else {
            self.weather_at = Some(Instant::now() + WEATHER_AGAIN);
            return;
        };
        let utf16 = |text: String| text.encode_utf16().collect();
        let town = self.settings.town.as_ref().map_or("", |t| &t.name);
        let words = [weather.words(), town].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" · ");
        let temperature = utf16(format!("{}°", weather.temperature.round() as i32));
        self.outside = Some(Outside { icon: weather.icon(), temperature, words: utf16(words) });
        self.weather = Some(weather);
        self.dirty = true;
    }

    /// The look while nothing plays, and whether its clock has the weather.
    pub fn resting(&self) -> (Surface, bool) {
        dock::resting(self.settings.edge, self.settings.idle, self.settings.clock_weather)
    }

    /// Paints the view of the weather if the clock shows it, and says when it's due again.
    pub fn paint_view(&mut self) {
        self.view_at = None;
        let moves = self.settings.scenes && self.profile.scenes;
        // They come and go apart from the texts, and one blends into the other.
        let (behind, card) = (self.motion.behind(), self.motion.behind_card());
        let shows = behind > 0.003 && card < 0.997 && self.timer == Timer::Idle;
        let Some(weather) = self.weather.filter(|_| self.settings.scenes) else {
            (self.view, self.card_view) = (None, None);
            return;
        };
        // Windows counts from 1601.
        const SINCE_1601: f64 = 11_644_473_600.0;
        let now = ticks_now() as f64 / SECOND as f64 - SINCE_1601;
        let open = behind * card > 0.003;
        if !open || self.shows_artist() || self.settings.performance == Performance::Low {
            self.card_view = None;
        } else if moves || self.card_view.is_none() {
            // Larger cells than the pill's, or it would be too fine to see.
            let scale = self.canvas.scale;
            let size = (CARD_CELL * scale).round() / scale;
            let (across, down) = ((BEHIND.0 / size).ceil() as usize, (BEHIND.1 / size).ceil() as usize);
            let view = self.card_view.get_or_insert_with(|| View { cells: vec![], across, size });
            (view.across, view.size) = (across, size);
            view.cells.resize(across * down, 0);
            paint_scene(&mut view.cells, across, &weather, now, (200.0 / size, 90.0 / size));
        }
        let pill = moves && shows && self.resting().1;
        if self.card_view.is_some() && moves || pill {
            // Rain and snow need it, but clouds, stars and waves are too slow to.
            let pace = if falling(weather.code) == (0.0, 0.0) { 166 } else { 50 };
            self.view_at = Self::animates().then(|| Instant::now() + Duration::from_millis(pace));
        }
        if !pill {
            self.view = None;
            return;
        }
        // Each cell is a whole number of pixels, or some would be wider than others.
        let scale = self.canvas.scale;
        let size = scale.round().max(1.0) / scale;
        let (w, h) = Surface::Clock.size();
        let (across, down) = ((w / size).ceil() as usize + 1, (h / size).ceil() as usize + 1);
        let view = self.view.get_or_insert_with(|| View { cells: vec![], across, size });
        (view.across, view.size) = (across, size);
        view.cells.resize(across * down, 0);
        paint_scene(&mut view.cells, across, &weather, now, (50.0 / size, 42.0 / size));
    }
}
