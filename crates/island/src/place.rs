//! Puts the island where it belongs: on its edge, in the taskbar, or under the pointer that carries it.

use crate::backdrop::Slot;
use crate::draw::surfaces::{self, BEHIND, DOCKED_RADIUS, Look, Outside, View};
use crate::shelf::STAYS;
use crate::watch::notices::Notice;
use crate::watch::taskbar::is_light;
use crate::{App, MARGIN, net, ticks_now};
use islet_core::dock::{self, Edge};
use islet_core::files;
use islet_core::motion::{Motion, corner_radius};
use islet_core::pets::{Mood, Pet, Petting, on_pet, paint_pet};
use islet_core::playback::SECOND;
use islet_core::scene::{falling, paint_scene};
use islet_core::settings::{Change, Performance};
use islet_core::smooth::{Seen, trip};
use islet_core::state::Surface;
use islet_core::timer::Timer;
use islet_core::weather::{Quarter, Weather, weather_path};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{HWND, POINT};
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
/// The same with the cat or the dogs in it, and in the pill: large enough to know them.
const PET_CELL: f64 = 3.4;
const PET_PILL_CELL: f64 = 1.7;
/// Between Smooth's pills, in its units, 40 of which are a pill's height.
pub const SMOOTH_GAP: f64 = 8.0;
/// How high Smooth's bar is taken to be before it was seen, in units.
const UNSEEN_BAR: f64 = 48.0;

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
        if self.among {
            return self.dock_among(shape);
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

    /// For another song's name: the wide pill, where it fits as the look is now. Nothing comes out of the
    /// taskbar for it.
    pub fn dock_peek(&mut self, usual: Surface) -> Surface {
        match self.dock(Surface::Music) {
            _ if self.settings.edge != Edge::Taskbar => Surface::Music,
            // In there the wide pill has buttons. This one is as large, with the name.
            Surface::MusicControls if self.docked.is_some() => Surface::Music,
            _ => self.dock(usual),
        }
    }

    /// The same among Smooth's pills. It stays with them until they're out of sight.
    fn dock_among(&mut self, shape: Surface) -> Surface {
        if self.bar.is_none() || !self.bar_out && self.carrier.gone() {
            return Surface::Hidden;
        }
        let found = self.fit_among(shape, self.settings.x * self.screen.width);
        self.docked_at = found.map(|f| f.1);
        self.docked = self.docked_at;
        match found {
            Some((look, _)) => look,
            None if self.bar_out => shape,
            None => Surface::Hidden,
        }
    }

    /// The look among Smooth's pills nearest to `x`, and where its middle goes.
    pub fn fit_among(&self, shape: Surface, x: f64) -> Option<(Surface, f64)> {
        let (bar, scale) = (self.bar.as_ref()?, self.pill_scale());
        // `fit` keeps a gap of its own, and Smooth's is a little wider.
        let more = SMOOTH_GAP * bar.height / 40.0 - dock::PAD * scale;
        let pills: Vec<_> = bar.islands.iter().map(|p| (p.0 - more, p.1 + more)).collect();
        dock::fit(shape, x, &pills, (self.screen.width, bar.height + 1.0), scale)
    }

    /// How big a unit is in the taskbar. Among Smooth's pills it's as high as they are.
    pub fn pill_scale(&self) -> f64 {
        self.bar.as_ref().map_or(self.canvas.scale, |bar| bar.height / Surface::Clock.size().1)
    }

    /// How big a unit is now. Opening from there, it turns into its own size.
    pub fn shown_scale(&self) -> f64 {
        self.canvas.scale + (self.pill_scale() - self.canvas.scale) * self.place.docked.value.clamp(0.0, 1.0)
    }

    /// Where Smooth's pills start, while they're out.
    fn bar_top(&self) -> Option<f64> {
        self.bar.as_ref().filter(|_| self.bar_out).map(|bar| bar.middle - bar.height / 2.0)
    }

    /// Where the taskbar starts, whoever's it is, or the screen ends.
    pub fn floor(&self) -> f64 {
        let strip = self.taskbar.strip.filter(|_| !self.taskbar.hidden(self.screen.height));
        let top = if self.among { self.bar_top() } else { strip.map(|s| s.top) };
        top.map_or(self.screen.bottom, |top| top.min(self.screen.bottom))
    }

    /// Sends it to where its shape goes now.
    pub fn settle(&mut self) {
        let scale = self.canvas.scale;
        let margin = (MARGIN * scale / self.settings.size).round();
        let bottom = self.floor();
        let middle = match &self.bar {
            Some(bar) => Some(bar.middle),
            None => self.taskbar.strip.map(|s| (s.top + s.bottom) / 2.0),
        };
        let (x, line) = match (self.docked, middle, self.settings.edge) {
            (Some(x), Some(middle), _) => (x, middle + self.motion.shape.size().1 * self.pill_scale() / 2.0),
            (_, _, Edge::Top) => (self.settings.x * self.screen.width, margin),
            // The card opens above where the island was.
            (_, _, edge) => {
                let docked = self.docked_at.filter(|_| edge == Edge::Taskbar);
                (docked.unwrap_or(self.settings.x * self.screen.width), bottom - margin)
            }
        };
        // The pocket's button is in there also while the island hides.
        if self.settings.edge == Edge::Taskbar {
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
        Look { theme: self.settings.theme, docked, on_light: self.on_light, lit: self.inside && self.docked.is_some(), smooth: self.among }
    }

    /// Follows the taskbar where the island has to do with it.
    pub fn follow_taskbar(&mut self) {
        let edge = self.settings.edge;
        self.taskbar.follow(edge != Edge::Top);
        let in_it = (edge == Edge::Taskbar).then(Instant::now);
        (self.strip_at, self.taskbar.read_at) = (in_it, in_it);
        self.find_smooth();
        self.keep_in_front();
    }

    /// Looks for the taskbar and its buttons anew, as what was known of them may be old.
    fn find_taskbar(&mut self) {
        self.taskbar.follow(self.settings.edge != Edge::Top);
        self.taskbar.read_at = self.strip_at.map(|_| Instant::now());
    }

    /// Smooth may have started, stopped or gone to another edge.
    pub fn find_smooth(&mut self) {
        self.smooth.follow(self.settings.edge != Edge::Top || self.place.held);
        self.smooth_moved();
    }

    /// Smooth's pills changed, came or went.
    pub fn smooth_moved(&mut self) {
        let seen = self.smooth.look();
        // Halfway through a change it's neither here nor there. It's told again right after.
        if self.among && seen == Seen::Unclear {
            return;
        }
        let was_among = std::mem::replace(&mut self.among, self.smooth.runs());
        if !self.among {
            if was_among {
                (self.bar, self.bar_out) = (None, false);
                self.carrier.stow();
                self.find_taskbar();
                self.reshape_at_once();
            }
            return;
        }
        // Windows' own taskbar has no say meanwhile.
        self.taskbar.slides_until = None;
        let was_out = self.bar_out;
        match seen {
            Seen::Out(bar) if was_out && self.bar.as_ref() == Some(&bar) => return,
            Seen::Out(bar) => (self.bar, self.bar_out) = (Some(bar), true),
            Seen::Away => self.bar_out = false,
            Seen::Unclear => {}
        }
        if self.bar_out == was_out {
            // Some pill is wider, or another one came.
            if self.bar_out || !was_among {
                self.reshape();
            }
            return;
        }
        // Only what's among the pills travels with them. An open card stays.
        let rested = self.docked.is_some() || self.motion.shape == Surface::Hidden;
        let trip = self.bar.as_ref().filter(|_| rested && Self::animates()).map(|bar| {
            let unit = bar.height / 40.0;
            (trip(self.docks_at(), &bar.islands, self.pointer().0, unit), unit)
        });
        match (trip, self.bar_out) {
            (Some((trip, unit)), true) => self.carrier.enter(&trip, unit),
            (Some((trip, unit)), false) => self.carrier.leave(&trip, unit),
            (None, true) => self.carrier.rest(),
            (None, false) => self.carrier.stow(),
        }
        self.reshape_at_once();
    }

    /// From where to where it is among the pills, or would be.
    fn docks_at(&self) -> dock::Span {
        let half = Surface::Clock.size().0 * self.pill_scale() / 2.0;
        let x = self.docked.unwrap_or(self.settings.x * self.screen.width);
        (x - half, x + half)
    }

    /// How it's carried by Smooth's pills: its size, how far to the side and down, and how much of it shows.
    pub fn carried(&self) -> (f64, f64, f64, f64) {
        let c = &self.carrier;
        if !self.among || c.gone() || self.docked.is_none() && self.motion.shape != Surface::Hidden {
            return (1.0, 0.0, 0.0, 1.0);
        }
        (c.scale(), c.x(), c.y(), c.opacity())
    }

    pub fn carry_step(&mut self, gap: f64) {
        let was_gone = self.carrier.gone();
        self.carrier.step(gap);
        if self.carrier.gone() && !was_gone {
            self.reshape_at_once();
        }
    }

    /// The taskbar may have moved.
    pub fn strip_moved(&mut self) {
        let before = self.taskbar.strip;
        if !self.taskbar.look() {
            return;
        }
        if self.among {
            self.taskbar.slides_until = None;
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
        self.pocket.windows().for_each(raise);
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
            // Smooth hides it while it runs, and it comes back a little after.
            if self.taskbar.strip.is_none() && !self.among {
                self.find_taskbar();
                if self.taskbar.strip.is_some() {
                    self.reshape();
                }
            }
            self.strip_moved();
            self.find_smooth();
            self.keep_in_front();
        }
        // Hidden, its buttons aren't there to be seen.
        if self.taskbar.read_at.is_some_and(|at| now >= at) {
            self.taskbar.read(&self.hears, self.among || self.taskbar.hidden(self.screen.height));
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

    /// The taskbar comes in front of the island when it's used, unless the island belongs to it.
    fn keep_in_front(&self) {
        let belongs = self.settings.edge == Edge::Taskbar && !self.among;
        for window in [self.window].into_iter().chain(self.pocket.windows()) {
            self.taskbar.own(window, belongs);
            if self.taskbar.covers(window) {
                raise(window);
            }
        }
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

    pub fn lively(&self) -> bool {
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
        self.find_smooth();
        // For where it could land. The buttons are only known while it's in the taskbar.
        self.taskbar.read_at = Some(Instant::now());
        self.backdrop.show(self.window, (self.screen.width, self.screen.height));
        self.reshape();
    }

    pub fn carry(&mut self) {
        if self.place.held {
            let screen = (self.screen.width, self.screen.height);
            self.place.carry(self.pointer(), screen, self.shown.3, self.canvas.scale, self.lively());
            let over = self.taskbar_zone().is_some_and(|top| self.pointer().1 >= top);
            let landing = if over { self.landing() } else { None };
            self.backdrop.land(self.window, landing);
        }
    }

    /// From how far down it goes into the taskbar. A hidden one still has its place at the very bottom.
    fn taskbar_zone(&self) -> Option<f64> {
        if self.among {
            let top = self.bar.as_ref().map(|bar| bar.middle - bar.height / 2.0);
            return Some(top.unwrap_or(self.screen.height - UNSEEN_BAR * self.canvas.scale));
        }
        self.taskbar.strip.map(|s| s.top.min(self.screen.height - (s.bottom - s.top)))
    }

    /// Where it would be in the taskbar.
    fn landing(&self) -> Option<Slot> {
        let (resting, shape) = (self.resting().0, self.motion.shape);
        let shape = if shape == resting { dock::resting(Edge::Taskbar, shape, false).0 } else { shape };
        let x = self.place.x();
        let (look, x, middle, scale) = match (&self.bar, self.taskbar.strip) {
            (Some(bar), _) => {
                let (look, x) = self.fit_among(shape, x)?;
                (look, x, bar.middle, self.pill_scale())
            }
            (None, Some(strip)) if !self.among => {
                let (high, scale) = (strip.bottom - strip.top, self.canvas.scale);
                let (look, x) = dock::fit(shape, x, self.taskbar.buttons.as_ref()?, (self.screen.width, high), scale)?;
                (look, x, strip.bottom.min(self.screen.height) - high / 2.0, scale)
            }
            _ => return None,
        };
        let (w, h) = look.size();
        let radius = if self.among { corner_radius(w, h) } else { DOCKED_RADIUS } * scale;
        let (w, h) = (w * scale, h * scale);
        Some(Slot { left: x - w / 2.0, top: middle - h / 2.0, w, h, radius })
    }

    /// Lets it go, to the nearest edge or into the taskbar under it.
    pub fn let_go(&mut self) {
        if !self.place.held {
            return;
        }
        let edge = Edge::at(self.pointer().1, self.screen.height, self.taskbar_zone());
        self.backdrop.hide();
        let x = self.place.drop(self.screen.width, self.lively());
        // SAFETY: undoes the capture, if there is one.
        let _ = unsafe { ReleaseCapture() };
        let before = self.settings.edge;
        // If it can't be written, it still stays there until the island closes.
        (self.settings.edge, self.settings.x) = (edge, x);
        if self.pretend.is_none() {
            let _ = files::save(Change::Place(edge, x));
        }
        if edge != Edge::Taskbar {
            self.follow_taskbar();
        } else if before != edge {
            // It was followed while carried. What's known of its buttons stays, or the island would shrink away until they're read.
            let now = Some(Instant::now());
            (self.strip_at, self.taskbar.read_at) = (now, now);
            self.find_smooth();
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

    pub fn hear_weather(&mut self, weather: Option<Weather>, ahead: &[Quarter]) {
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
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs() as i64);
        // While notices wait it isn't used up, so the next answer can still tell of it.
        if let Some(coming) = self.rain.heard(ahead, weather.code, now)
            && self.settings.rain_warning
            && !self.notices_wait()
        {
            self.rain.warned(now);
            let town = self.settings.town.as_ref().map_or("", |t| &t.name);
            self.add_notice(Notice::rain(&coming.title(), town));
        }
    }

    /// The look while nothing plays, and whether its clock has the weather.
    pub fn resting(&self) -> (Surface, bool) {
        dock::resting(self.settings.edge, self.settings.idle, self.settings.clock_weather)
    }

    /// Whether the pet is up. Anything else that should wake it goes here.
    pub fn pet_awake(&self) -> bool {
        self.petting.awake(unix_now()) || self.on_break()
    }

    /// The pointer is at this place on the open card, and on nothing that can be pressed, or `None`.
    pub fn point_at_pet(&mut self, at: Option<(f64, f64)>) {
        let still = self.motion.shape == Surface::ClockCard && !self.motion.moving();
        let on = match (at.filter(|_| still), self.settings.pet, &self.card_view, self.weather) {
            (Some((x, y)), Some(pet), Some(view), Some(weather)) => {
                let y = y - surfaces::lift(&self.motion, view, self.motion.height.value);
                let cells = (view.across, view.cells.len() / view.across);
                let clear = pet_clear(1.0, view.size);
                on_pet(pet, cells, &weather, self.painted_at, clear, (x / view.size, y / view.size))
            }
            _ => false,
        };
        // Without Windows' animations there's nothing to show for it.
        self.dirty |= self.petting.point(on && Self::animates(), unix_now());
    }

    /// Paints the view of the weather if the clock shows it, and says when it's due again.
    pub fn paint_view(&mut self) {
        self.view_at = None;
        let moves = self.settings.scenes && self.profile.scenes;
        let pet = self.settings.pet;
        // They come and go apart from the texts, and one blends into the other.
        let (behind, card) = (self.motion.behind(), self.motion.behind_card());
        let shows = behind > 0.003 && card < 0.997 && self.timer == Timer::Idle;
        let Some(weather) = self.weather.filter(|_| self.settings.scenes) else {
            (self.view, self.card_view) = (None, None);
            return;
        };
        let now = unix_now();
        let open = behind * card > 0.003;
        // A petted one is painted until it's asleep again, even where the picture otherwise stands still.
        let petted = self.petting.petted();
        let mood = Mood { awake: self.pet_awake(), hearts: self.petting.hearts(now) };
        if !open || self.shows_artist() || self.settings.performance == Performance::Low {
            self.card_view = None;
            self.petting = Petting::default();
        } else if moves || self.card_view.is_none() || pet.is_some() && (self.motion.moving() || petted) {
            self.petting.settle(now);
            self.painted_at = now;
            let scale = self.canvas.scale;
            let pill_scale = if self.among { self.pill_scale() } else { scale };
            let view = self.card_view.get_or_insert_with(|| View { cells: vec![], across: 0, size: 1.0 });
            match pet {
                Some(pet) => paint_card_pet(view, pet, &weather, now, &self.motion, (scale, pill_scale), mood),
                None => {
                    // Larger cells than the pill's, or it would be too fine to see.
                    let size = (CARD_CELL * scale).round() / scale;
                    let (across, down) = ((BEHIND.0 / size).ceil() as usize, (BEHIND.1 / size).ceil() as usize);
                    (view.across, view.size) = (across, size);
                    view.cells.resize(across * down, 0);
                    paint_scene(&mut view.cells, across, &weather, now, (200.0 / size, 90.0 / size));
                }
            }
        }
        let pill = moves && shows && self.resting().1;
        if self.card_view.is_some() && (moves || self.petting.petted()) || pill {
            // Rain and snow need it, but clouds, stars and waves are too slow to.
            let pace = if pet.is_none() && falling(weather.code) == (0.0, 0.0) { 166 } else { 50 };
            self.view_at = Self::animates().then(|| Instant::now() + Duration::from_millis(pace));
        }
        if !pill {
            self.view = None;
            return;
        }
        // Each cell is a whole number of pixels, or some would be wider than others.
        let scale = if self.among { self.pill_scale() } else { self.canvas.scale };
        let size = cell(if pet.is_some() { PET_PILL_CELL } else { 1.0 }, scale);
        let (w, h) = Surface::Clock.size();
        let more = usize::from(pet.is_none());
        let (across, down) = ((w / size).ceil() as usize + more, (h / size).ceil() as usize + more);
        let view = self.view.get_or_insert_with(|| View { cells: vec![], across, size });
        (view.across, view.size) = (across, size);
        view.cells.resize(across * down, 0);
        match pet {
            Some(pet) => paint_pet(&mut view.cells, across, pet, &weather, now, pet_clear(0.0, size), mood),
            None => paint_scene(&mut view.cells, across, &weather, now, (50.0 / size, 42.0 / size)),
        }
    }
}

/// The time in seconds since 1970. Windows counts from 1601.
fn unix_now() -> f64 {
    const SINCE_1601: f64 = 11_644_473_600.0;
    ticks_now() as f64 / SECOND as f64 - SINCE_1601
}

/// What's kept clear for the texts at both ends of a pet's picture, in cells, from the pill (0) to the card (1).
fn pet_clear(open: f64, size: f64) -> (f64, f64) {
    ((50.0 + 40.0 * open) / size, (42.0 + 18.0 * open) / size)
}

/// Each cell is a whole number of pixels, or some would be wider than others.
fn cell(units: f64, scale: f64) -> f64 {
    (units * scale).round().max(1.0) / scale
}

/// A pet's room on the way from the pill (`pill_scale`) to the card: one picture that opens up, painted for the
/// shape as it is now. Its cells and what's kept clear for the texts grow from the pill's into the card's.
pub fn paint_card_pet(view: &mut View, pet: Pet, weather: &Weather, now: f64, motion: &Motion, (scale, pill_scale): (f64, f64), mood: Mood) {
    let open = motion.behind_card();
    let between = |pill: f64, card: f64| pill + (card - pill) * open;
    let size = between(cell(PET_PILL_CELL, pill_scale), cell(PET_CELL, scale));
    // On the card it swells a little past the shape.
    let (wide, high) = (motion.width.value + between(0.0, 12.0), motion.height.value + between(0.0, 6.0));
    let (across, down) = ((wide / size).ceil() as usize, (high / size).ceil() as usize);
    (view.across, view.size) = (across, size);
    view.cells.resize(across * down, 0);
    paint_pet(&mut view.cells, across, pet, weather, now, pet_clear(open, size), mood);
}

/// Brings a window in front of everything, where it is, and leaves the taskbar where that is.
fn raise(window: HWND) {
    let how = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    // SAFETY: only this thread's own windows are given.
    let _ = unsafe { SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, how) };
}
