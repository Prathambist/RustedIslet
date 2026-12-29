//! What's playing, from Windows, and the buttons that control it. Players can be slow to answer,
//! so this has a thread of its own, which sleeps until a player says something changed.

use islet_core::card::Control;
use islet_core::cover;
use islet_core::playback::Timeline;
use islet_core::players::{Allowed, Playing, Source, Tab, identify, pick};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Media::MediaPlaybackAutoRepeatMode as Repeat;
use windows::Storage::Streams::IRandomAccessStreamReference;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, IUnknown, Interface, PWSTR, Result};

/// Sizes of the cover, in units: in the pill and on the card.
pub const COVERS: [f64; 2] = [24.0, 56.0];
/// Their rounded corners.
const CORNERS: [f64; 2] = [7.0, 13.0];

#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    /// The name of the player's program.
    pub process: String,
    pub title: Vec<u16>,
    pub artist: Vec<u16>,
    pub album: String,
    pub from_browser: bool,
    pub cover: Option<Arc<Cover>>,
    pub timeline: Timeline,
    /// `None` if the player can't.
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Cover {
    /// One for each of `COVERS`: its size in pixels, and the pixels.
    pub pictures: [(usize, Vec<u32>); 2],
    pub colour: u32,
    square: bool,
}

#[cfg(test)]
impl Cover {
    pub fn test(pictures: [(usize, Vec<u32>); 2], colour: u32) -> Self {
        Self { pictures, colour, square: true }
    }
}

pub enum Order {
    /// The window's scale changed, so covers need another size.
    Scale(f64),
    /// Other players may show now.
    Allow(Allowed),
    Press(Control),
    /// From the players: some came or went, one plays something else, or it paused or moved.
    Players,
    Properties,
    Playback,
}

/// Starts watching. `tell` is called on the watching thread, only when something changed.
pub fn watch(scale: f64, allowed: Allowed, tell: impl Fn(Option<Song>) + Send + 'static) -> Sender<Order> {
    let (orders, inbox) = channel();
    let ours = orders.clone();
    // If no thread can be made, the island works without music.
    let _ = thread::Builder::new().name("media".into()).spawn(move || {
        // SAFETY: once, first thing on this thread, which lasts as long as the program.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mut watcher =
            Watcher { orders: ours, scale, allowed, players: vec![], shown: None, properties: None, cover: None, start: 0 };
        let mut told = None;
        // It fails if Windows' own media service isn't there yet or restarts, so try again.
        while watcher.run(&inbox, &mut told, &tell).is_err() {
            watcher.players.clear();
            watcher.shown = None;
            thread::sleep(Duration::from_secs(5));
        }
    });
    orders
}

struct Watcher {
    orders: Sender<Order>,
    scale: f64,
    allowed: Allowed,
    players: Vec<Player>,
    /// The player on the island, and what's known of its song.
    shown: Option<IUnknown>,
    properties: Option<Properties>,
    cover: Option<Arc<Cover>>,
    /// Where its timeline starts, which is nearly always 0.
    start: i64,
}

impl Watcher {
    /// Ends well only when the program does.
    fn run(&mut self, inbox: &Receiver<Order>, told: &mut Option<Song>, tell: &impl Fn(Option<Song>)) -> Result<()> {
        let manager = Manager::RequestAsync()?.join()?;
        manager.SessionsChanged(&self.sends(|| Order::Players))?;
        manager.CurrentSessionChanged(&self.sends(|| Order::Players))?;
        let (mut players_changed, mut properties_changed) = (true, true);
        loop {
            if players_changed {
                self.find_players(&manager)?;
            }
            let look_again = self.choose(&manager, properties_changed);
            let song = self.song();
            if song != *told {
                told.clone_from(&song);
                tell(song);
            }

            (players_changed, properties_changed) = (false, false);
            let first = match look_again {
                Some(at) => inbox.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let first = match first {
                Ok(order) => order,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            };
            // One change comes as several messages, so give the rest a moment. A press can't wait.
            if !matches!(first, Order::Press(_)) {
                thread::sleep(Duration::from_millis(40));
            }
            for order in std::iter::once(first).chain(inbox.try_iter()) {
                match order {
                    Order::Press(control) => _ = self.press(control),
                    Order::Scale(scale) => (self.scale, properties_changed) = (scale, true),
                    Order::Allow(allowed) => {
                        self.allowed = allowed;
                        // Those known already are asked again too.
                        self.players.clear();
                        players_changed = true;
                    }
                    Order::Players => players_changed = true,
                    Order::Properties => properties_changed = true,
                    Order::Playback => {}
                }
            }
        }
    }

    fn sends<A, B>(&self, order: fn() -> Order) -> TypedEventHandler<A, B>
    where
        A: windows::core::RuntimeType + 'static,
        B: windows::core::RuntimeType + 'static,
    {
        let orders = self.orders.clone();
        TypedEventHandler::new(move |_, _| {
            let _ = orders.send(order());
            Ok(())
        })
    }

    fn find_players(&mut self, manager: &Manager) -> Result<()> {
        let mut found = vec![];
        for session in manager.GetSessions()? {
            let Ok(id) = session.cast::<IUnknown>() else { continue };
            if let Some(known) = self.players.iter().position(|p| p.id == id) {
                found.push(self.players.swap_remove(known));
                continue;
            }
            // A player can vanish between any two calls, which is no reason to stop.
            let Ok(app) = session.SourceAppUserModelId() else { continue };
            let app = app.to_string_lossy();
            let source = identify(&app).0;
            if !self.allowed.source(source) {
                continue;
            }
            found.push(Player {
                id,
                app,
                tab: (source == Source::Browser).then(Tab::default),
                events: [
                    session.MediaPropertiesChanged(&self.sends(|| Order::Properties)).ok(),
                    session.PlaybackInfoChanged(&self.sends(|| Order::Playback)).ok(),
                    session.TimelinePropertiesChanged(&self.sends(|| Order::Playback)).ok(),
                ],
                session,
            });
        }
        self.players = found;
        Ok(())
    }

    /// Chooses the player to show and reads its song. Says when to choose again, if a browser has
    /// something that may be worth showing later.
    fn choose(&mut self, manager: &Manager, mut properties_changed: bool) -> Option<Instant> {
        let now = Instant::now();
        let mut look_again: Option<Instant> = None;
        let mut candidates = vec![];
        for player in &mut self.players {
            let playing = player.playing();
            let Some(tab) = &mut player.tab else {
                candidates.push((player.id.clone(), playing));
                continue;
            };
            let Ok(properties) = read(&player.session) else { continue };
            learn(tab, now, playing, &properties, identify(&player.app).2);
            let (shows, later) = tab.may_show(now, self.allowed);
            if shows {
                candidates.push((player.id.clone(), playing));
            } else if playing {
                // Its page may come to the front, and nothing tells when that happens.
                let soon = now + Duration::from_secs(5);
                let later = later.map_or(soon, |at| at.min(soon));
                look_again = Some(look_again.map_or(later, |at| at.min(later)));
            }
        }
        let ids: Vec<_> = candidates.iter().map(|c| c.0.clone()).collect();
        // Windows gives this one as another object than in its list, so only the name can be compared.
        let current = manager.GetCurrentSession().and_then(|s| s.SourceAppUserModelId()).unwrap_or_default();
        let current = self.players.iter().find(|p| current == *p.app).map(|p| &p.id);
        let playing = |id: &IUnknown| candidates.iter().any(|c| c.0 == *id && c.1);
        let chosen = pick(&ids, playing, self.shown.as_ref(), current).cloned();
        if chosen != self.shown {
            self.shown = chosen;
            properties_changed = true;
        }
        if properties_changed {
            self.properties = self.shown_player().and_then(|p| read(&p.session).ok());
            let cover = self.properties.as_ref().and_then(|p| read_cover(p, self.scale).ok().flatten());
            // The same picture again keeps its place in memory.
            if cover.as_ref() != self.cover.as_deref() {
                self.cover = cover.map(Arc::new);
            }
        }
        look_again
    }

    fn shown_player(&self) -> Option<&Player> {
        self.players.iter().find(|p| Some(&p.id) == self.shown.as_ref())
    }

    fn song(&mut self) -> Option<Song> {
        let player = self.shown_player()?;
        let properties = self.properties.as_ref()?;
        let session = &player.session;
        let info = session.GetPlaybackInfo().ok()?;
        let controls = info.Controls().ok();
        let can = |ask: fn(&_) -> Result<bool>| controls.as_ref().is_some_and(|c| ask(c).unwrap_or(false));
        let ticks = |time: Result<windows::Foundation::TimeSpan>| time.map_or(0, |t| t.duration);
        let time = session.GetTimelineProperties().ok();
        let time = time.as_ref();
        let start = time.map_or(0, |t| ticks(t.StartTime()));
        let or = |text: Result<HSTRING>, other: &str| {
            let text = text.unwrap_or_default();
            let text = if text.to_string_lossy().trim().is_empty() { HSTRING::from(other) } else { text };
            // Longer than fits, and never more than one line.
            text.iter().take(200).map(|&c| if c < 32 { 32 } else { c }).collect()
        };
        let song = Song {
            process: identify(&player.app).2.to_string(),
            album: properties.AlbumTitle().unwrap_or_default().to_string_lossy().chars().take(200).collect(),
            from_browser: player.tab.is_some(),
            title: or(properties.Title(), "Unknown track"),
            artist: or(properties.Artist(), identify(&player.app).1),
            cover: self.cover.clone(),
            timeline: Timeline {
                playing: info.PlaybackStatus() == Ok(Status::Playing),
                position: time.map_or(0, |t| ticks(t.Position())) - start,
                duration: time.map_or(0, |t| ticks(t.EndTime())) - start,
                updated: time.and_then(|t| t.LastUpdatedTime().ok()).map_or(0, |t| t.universal_time),
                rate: info.PlaybackRate().and_then(|r| r.Value()).unwrap_or(1.0),
            },
            shuffle: can(|c| c.IsShuffleEnabled())
                .then(|| info.IsShuffleActive().and_then(|s| s.Value()).unwrap_or(false)),
            repeat: can(|c| c.IsRepeatEnabled())
                .then(|| info.AutoRepeatMode().and_then(|r| r.Value()).unwrap_or(Repeat::None)),
        };
        self.start = start;
        Some(song)
    }

    /// The player says what came of it, like any other change.
    fn press(&mut self, control: Control) -> Result<()> {
        let Some(song) = self.song() else { return Ok(()) };
        let Some(player) = self.shown_player() else { return Ok(()) };
        let session = &player.session;
        match control {
            Control::Previous => session.TrySkipPreviousAsync()?,
            Control::PlayPause => session.TryTogglePlayPauseAsync()?,
            Control::Next => session.TrySkipNextAsync()?,
            Control::Shuffle => session.TryChangeShuffleActiveAsync(song.shuffle != Some(true))?,
            Control::Repeat => session.TryChangeAutoRepeatModeAsync(match song.repeat {
                Some(Repeat::None) => Repeat::List,
                Some(Repeat::List) => Repeat::Track,
                _ => Repeat::None,
            })?,
            Control::Seek(place) => {
                let to = self.start + (song.timeline.duration as f64 * place) as i64;
                session.TryChangePlaybackPositionAsync(to)?
            }
            // A line is sent as the place it stands for, and the others aren't the player's.
            Control::Line(_) | Control::Timer(_) | Control::Notice => return Ok(()),
        };
        Ok(())
    }
}

struct Player {
    session: Session,
    id: IUnknown,
    app: String,
    /// For browsers only.
    tab: Option<Tab>,
    events: [Option<i64>; 3],
}

impl Player {
    fn playing(&self) -> bool {
        self.session.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()) == Ok(Status::Playing)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let [properties, playback, timeline] = self.events;
        // These fail if the player is already gone, which is just as good.
        let _ = properties.map(|t| self.session.RemoveMediaPropertiesChanged(t));
        let _ = playback.map(|t| self.session.RemovePlaybackInfoChanged(t));
        let _ = timeline.map(|t| self.session.RemoveTimelinePropertiesChanged(t));
    }
}

fn read(session: &Session) -> Result<Properties> {
    session.TryGetMediaPropertiesAsync()?.join()
}

fn learn(tab: &mut Tab, now: Instant, playing: bool, properties: &Properties, process: &str) {
    let text = |text: Result<HSTRING>| text.unwrap_or_default().to_string_lossy();
    let (title, artist, album) = (text(properties.Title()), text(properties.Artist()), text(properties.AlbumTitle()));
    let window = window_showing(process, &title);
    let what = Playing { title: &title, artist: &artist, album: &album, window: window.as_deref() };
    tab.learn(now, playing, &what, || read_cover(properties, 1.0).ok().flatten().map(|c| c.square));
}

/// `None` if there isn't one, or it's only a browser's logo.
fn read_cover(properties: &Properties, scale: f64) -> Result<Option<Cover>> {
    let Some((width, height, mut pictures)) = shrink(&properties.Thumbnail()?, COVERS, scale)? else { return Ok(None) };
    let (size, large) = &pictures[1];
    if cover::looks_like_icon(width, height, large, *size) {
        return Ok(None);
    }
    let colour = cover::colour(large, *size);
    for ((size, pixels), radius) in pictures.iter_mut().zip(CORNERS) {
        cover::round_corners(pixels, *size, radius * scale);
    }
    Ok(Some(Cover { pictures, colour, square: cover::is_square(width, height) }))
}

/// A square picture's size in pixels, and the pixels.
type Square = (usize, Vec<u32>);

/// A picture's own width and height, and the middle of it in each of the sizes, in units. Shrinks
/// it while reading, so the full picture never stays in memory.
pub fn shrink<const N: usize>(
    picture: &IRandomAccessStreamReference,
    sizes: [f64; N],
    scale: f64,
) -> Result<Option<(u32, u32, [Square; N])>> {
    let stream = picture.OpenReadAsync()?.join()?;
    if stream.Size()? > 20 << 20 {
        return Ok(None);
    }
    // SAFETY: COM is ready on this thread, and every pointer outlives its call.
    unsafe {
        let stream: IStream = CreateStreamOverRandomAccessStream(&stream)?;
        let pictures: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = pictures.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height)?;
        if width == 0 || height == 0 {
            return Ok(None);
        }
        let mut made = [const { (0, vec![]) }; N];
        for (made, units) in made.iter_mut().zip(sizes) {
            let size = ((units * scale).round() as u32).clamp(1, 256);
            // Fills a square with the picture's middle.
            let short = f64::from(width.min(height));
            let fit = |side: u32| ((f64::from(side) * f64::from(size) / short).round() as u32).clamp(size, size * 8);
            let (w, h) = (fit(width), fit(height));
            let shrunk = pictures.CreateBitmapScaler()?;
            shrunk.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
            let colours = pictures.CreateFormatConverter()?;
            colours.Initialize(
                &shrunk,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            let side = size as i32;
            let middle = WICRect { X: (w - size) as i32 / 2, Y: (h - size) as i32 / 2, Width: side, Height: side };
            let mut bytes = vec![0; (size * size * 4) as usize];
            colours.CopyPixels(&middle, size * 4, &mut bytes)?;
            let pixels = bytes.as_chunks().0.iter().map(|&b| u32::from_le_bytes(b)).collect();
            *made = (size as usize, pixels);
        }
        Ok(Some((width, height, made)))
    }
}

/// The title of that browser's window which has `title` in it, if one is open.
fn window_showing(process: &str, title: &str) -> Option<String> {
    struct Search<'a> {
        process: &'a str,
        title: String,
        found: Option<String>,
    }

    extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `search` is the one below, live for the whole search on this same thread.
        unsafe {
            let search = &mut *(search.0 as *mut Search);
            let mut text = [0; 512];
            if IsWindowVisible(window).as_bool() {
                let length = GetWindowTextW(window, &mut text) as usize;
                let text = String::from_utf16_lossy(&text[..length.min(512)]);
                if text.to_lowercase().contains(&search.title) && belongs_to(window, search.process) {
                    search.found = Some(text);
                }
            }
            search.found.is_none().into()
        }
    }

    let title = title.trim().to_lowercase();
    if title.is_empty() {
        return None;
    }
    let mut search = Search { process, title, found: None };
    // SAFETY: `look` only uses the search during this call. Stopping early counts as an error.
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut search as isize)) };
    search.found
}

fn belongs_to(window: HWND, process: &str) -> bool {
    let mut id = 0;
    // SAFETY: `id` is live; if the window is gone it stays 0, which is no program.
    unsafe { GetWindowThreadProcessId(window, Some(&mut id)) };
    program_of(id).is_some_and(|name| name.to_lowercase() == process.to_lowercase())
}

/// The name of a running program, without its folder and ".exe".
pub fn program_of(id: u32) -> Option<String> {
    let mut path = [0; 1024];
    let mut length = path.len() as u32;
    // SAFETY: the length is the buffer's own, and the handle is closed once.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let read = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length);
        let _ = CloseHandle(handle);
        read.ok()?;
    }
    let path = String::from_utf16_lossy(&path[..length as usize]);
    Some(std::path::Path::new(&path).file_stem()?.to_string_lossy().into_owned())
}
