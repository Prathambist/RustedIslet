//! What's playing, from Windows, and the buttons that control it. Players can be slow to answer,
//! so this has a thread of its own, which sleeps until a player says something changed.

use islet_core::card::Control;
use islet_core::cover;
use islet_core::playback::Timeline;
use islet_core::players::{Allowed, Playing, Shows, Source, Tab, identify, pick};
use std::path::{Path, PathBuf};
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
use windows::Win32::Foundation::{CloseHandle, E_FAIL, GENERIC_WRITE, HWND, LPARAM};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, IUnknown, Interface, PWSTR, Result};

/// Sizes of the cover, in units: in the pill, on the card and in the tiny pill.
pub const COVERS: [f64; 3] = [24.0, 56.0, 16.0];
/// Their rounded corners.
const CORNERS: [f64; 3] = [7.0, 13.0, 8.0];
/// How often to ask for a cover that isn't there.
const COVER_TRIES: u32 = 6;

#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    /// The name of the player's program.
    pub process: String,
    pub title: Vec<u16>,
    pub artist: Vec<u16>,
    pub album: String,
    pub source: Source,
    /// The player's name, which is also the artist if there's none.
    pub player: String,
    /// The website, if it's one that's known.
    pub site: Option<&'static str>,
    /// A video whose title says it's of a song.
    pub is_song: bool,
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
    pub pictures: [(usize, Vec<u32>); 3],
    pub colour: u32,
    /// Of another hue, or `colour` again.
    pub second: u32,
    pub square: bool,
    /// Blurred and dark, `WASH` pixels wide and high, for behind the open music card.
    pub wash: Vec<u32>,
    /// The picture file of a cover looked up on the web, for the full screen; empty for a player's own.
    pub file: Vec<u8>,
}

#[cfg(test)]
impl Cover {
    pub fn test(pictures: [(usize, Vec<u32>); 3], colour: u32) -> Self {
        let wash = wash(&pictures[1]);
        Self { pictures, colour, second: colour, square: true, wash, file: vec![] }
    }
}

pub enum Order {
    /// The window's scale changed, so covers need another size.
    Scale(f64),
    /// Other players may show now.
    Allow(Allowed),
    Press(Control),
    /// Writes the player's own cover to that file, if it still plays that title, and then says so.
    KeepCover { title: Vec<u16>, file: PathBuf, done: Box<dyn FnOnce() + Send> },
    /// Gives the player's own cover file, as the player gave it, if it still plays that title and
    /// has a cover. Says nothing otherwise.
    FullCover { title: Vec<u16>, done: Box<dyn FnOnce(Vec<u8>) + Send> },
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
        let mut watcher = Watcher {
            orders: ours,
            scale,
            allowed,
            players: vec![],
            shown: None,
            keeps_last: false,
            properties: None,
            cover: None,
            cover_tries: 0,
            start: 0,
            site: None,
            is_song: false,
        };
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
    /// Its title is wrong for now, so what's known of its song stays.
    keeps_last: bool,
    properties: Option<Properties>,
    cover: Option<Arc<Cover>>,
    /// How often a missing cover is still asked for.
    cover_tries: u32,
    /// Where its timeline starts, which is nearly always 0.
    start: i64,
    /// The website it's from, and whether it's a video of a song.
    site: Option<&'static str>,
    is_song: bool,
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
                    Order::KeepCover { title, file, done } => {
                        let properties = self.properties.as_ref().filter(|p| p.Title().is_ok_and(|t| t[..] == title[..]));
                        if properties.is_some_and(|p| keep_cover(p, &file).is_ok_and(|kept| kept)) {
                            done();
                        }
                    }
                    Order::FullCover { title, done } => {
                        // `Song::title` is what's asked with, and that's tidied from the player's.
                        let properties = self.properties.as_ref().filter(|p| self.cover.is_some() && title_of(p) == title);
                        if let Some(file) = properties.and_then(|p| cover_file(p).ok().flatten()) {
                            done(file);
                        }
                    }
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
        let mut keeps_last = vec![];
        for player in &mut self.players {
            let playing = player.playing();
            let Some(tab) = &mut player.tab else {
                candidates.push((player.id.clone(), playing));
                continue;
            };
            let Ok(properties) = read(&player.session) else { continue };
            learn(tab, now, playing, &player.session, &properties, identify(&player.app).2);
            let shows = tab.may_show(now, self.allowed);
            if !matches!(shows, Shows::No(_)) {
                candidates.push((player.id.clone(), playing));
            }
            if shows == Shows::Last {
                keeps_last.push(player.id.clone());
            }
            if shows != Shows::Yes && playing {
                // Its page may come to the front, and nothing tells when that happens.
                let soon = now + if tab.is_new(now) { Duration::from_millis(500) } else { Duration::from_secs(5) };
                let later = if let Shows::No(Some(at)) = shows { at.min(soon) } else { soon };
                look_again = Some(look_again.map_or(later, |at| at.min(later)));
            }
        }
        let ids: Vec<_> = candidates.iter().map(|c| c.0.clone()).collect();
        // Windows gives this one as another object than in its list, so only the name can be compared.
        let current = manager.GetCurrentSession().and_then(|s| s.SourceAppUserModelId()).unwrap_or_default();
        let current = self.players.iter().find(|p| current == *p.app).map(|p| &p.id);
        let playing = |id: &IUnknown| candidates.iter().any(|c| c.0 == *id && c.1);
        let chosen = pick(&ids, playing, self.shown.as_ref(), current).cloned();
        let another = chosen != self.shown;
        self.shown = chosen;
        let keeps_last = self.shown.as_ref().is_some_and(|id| keeps_last.contains(id));
        let turned = std::mem::replace(&mut self.keeps_last, keeps_last) != keeps_last;
        // shortcut: coming back from another player to a wrong title shows it, remember each player's song if that's ever seen.
        if keeps_last && !another {
            return look_again;
        }
        let tab = self.shown_player().and_then(|p| p.tab.as_ref());
        (self.site, self.is_song) = tab.map_or((None, false), |t| (t.site_name, t.song));
        properties_changed |= another || turned;
        if properties_changed {
            self.cover_tries = COVER_TRIES;
        }
        // A cover can come after the title without a word, or not be readable yet.
        if properties_changed || self.cover.is_none() && self.cover_tries > 0 {
            self.properties = self.shown_player().and_then(|p| read(&p.session).ok());
            let cover = self.properties.as_ref().and_then(|p| read_cover(p, self.scale).ok().flatten());
            // The same picture again keeps its place in memory.
            if cover.as_ref() != self.cover.as_deref() {
                self.cover = cover.map(Arc::new);
            }
            if self.cover.is_none() && self.shown.is_some() && self.cover_tries > 0 {
                self.cover_tries -= 1;
                let soon = now + Duration::from_millis(700);
                look_again = Some(look_again.map_or(soon, |at| at.min(soon)));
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
        let song = Song {
            process: identify(&player.app).2.to_string(),
            album: properties.AlbumTitle().unwrap_or_default().to_string_lossy().chars().take(200).collect(),
            source: identify(&player.app).0,
            player: identify(&player.app).1.to_string(),
            site: self.site,
            is_song: self.is_song,
            from_browser: player.tab.is_some(),
            title: title_of(properties),
            artist: tidy(properties.Artist(), identify(&player.app).1),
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
            Control::Line(_) | Control::Timer(_) | Control::Shelf(_) | Control::Notice | Control::Dismiss | Control::Full => return Ok(()),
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

fn learn(tab: &mut Tab, now: Instant, playing: bool, session: &Session, properties: &Properties, process: &str) {
    let text = |text: Result<HSTRING>| text.unwrap_or_default().to_string_lossy();
    let (title, artist, album) = (text(properties.Title()), text(properties.Artist()), text(properties.AlbumTitle()));
    let window = window_showing(process, &title);
    let times = session.GetTimelineProperties();
    let ticks = times.and_then(|t| Ok(t.EndTime()?.duration - t.StartTime()?.duration)).unwrap_or(0);
    let length = Duration::from_nanos(ticks.max(0) as u64 * 100);
    let what = Playing { title: &title, artist: &artist, album: &album, length, window: window.as_deref() };
    tab.learn(now, playing, &what, || read_cover(properties, 1.0).ok().flatten().map(|c| c.square));
}

fn title_of(properties: &Properties) -> Vec<u16> {
    tidy(properties.Title(), "Unknown track")
}

/// The player's text as shown, or `other` if there's none.
fn tidy(text: Result<HSTRING>, other: &str) -> Vec<u16> {
    let text = text.unwrap_or_default();
    let text = if text.to_string_lossy().trim().is_empty() { HSTRING::from(other) } else { text };
    // Longer than fits, and never more than one line.
    text.iter().take(200).map(|&c| if c < 32 { 32 } else { c }).collect()
}

/// The cover's file as the player gave it, `None` if it's empty or too large.
fn cover_file(properties: &Properties) -> Result<Option<Vec<u8>>> {
    let stream = properties.Thumbnail()?.OpenReadAsync()?.join()?;
    let size = stream.Size()?;
    // SAFETY: COM is ready on this thread, and the stream is live.
    Ok(bytes_of(&unsafe { CreateStreamOverRandomAccessStream(&stream) }?, size))
}

/// A stream's first `size` bytes, if that's 1 to 20 MB and they're all there.
fn bytes_of(stream: &IStream, size: u64) -> Option<Vec<u8>> {
    // The player says the size, so it's checked before any memory is taken.
    if size == 0 || size > 20 << 20 {
        return None;
    }
    let mut bytes = vec![0; size as usize];
    let mut filled = 0;
    while filled < bytes.len() {
        let rest = &mut bytes[filled..];
        let mut read = 0;
        // SAFETY: `rest` is that long, and `read` is live.
        let done = unsafe { stream.Read(rest.as_mut_ptr().cast(), rest.len() as u32, Some(&mut read)) };
        if done.is_err() || read == 0 {
            return None;
        }
        filled += read as usize;
    }
    Some(bytes)
}

/// `None` if there isn't one, or it's only a browser's logo.
fn read_cover(properties: &Properties, scale: f64) -> Result<Option<Cover>> {
    Ok(shrink(&properties.Thumbnail()?, COVERS, scale)?.and_then(|shrunk| cover_of(shrunk, scale)))
}

/// The same from a picture file's own bytes. COM must be ready on this thread.
pub fn cover_from(file: &[u8], scale: f64) -> Option<Cover> {
    // SAFETY: Windows copies the bytes.
    let stream = unsafe { SHCreateMemStream(Some(file)) }?;
    cover_of(shrink_stream(&stream, COVERS, scale).ok()??, scale)
}

fn cover_of((width, height, mut pictures): (u32, u32, [Square; 3]), scale: f64) -> Option<Cover> {
    let (size, large) = &pictures[1];
    if cover::looks_like_icon(width, height, large, *size) {
        return None;
    }
    let ((colour, second), wash) = (cover::colours(large, *size), wash(&pictures[1]));
    for ((size, pixels), radius) in pictures.iter_mut().zip(CORNERS) {
        cover::round_corners(pixels, *size, radius * scale);
    }
    Some(Cover { pictures, colour, second, square: cover::is_square(width, height), wash, file: vec![] })
}

/// Small, as it's drawn much larger and soft.
pub const WASH: usize = 48;

fn wash((size, pixels): &Square) -> Vec<u32> {
    cover::backdrop(pixels, *size, WASH, WASH, 4).into_iter().map(|p| cover::richer(p, 1.7)).collect()
}

/// A square picture's size in pixels, and the pixels.
pub type Square = (usize, Vec<u32>);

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
    // SAFETY: COM is ready on this thread, and the stream is live.
    shrink_stream(&unsafe { CreateStreamOverRandomAccessStream(&stream) }?, sizes, scale)
}

pub fn shrink_stream<const N: usize>(
    stream: &IStream,
    sizes: [f64; N],
    scale: f64,
) -> Result<Option<(u32, u32, [Square; N])>> {
    // SAFETY: COM is ready on this thread, and every pointer outlives its call.
    unsafe {
        let pictures: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = pictures.CreateDecoderFromStream(stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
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

/// Writes the player's cover for the listening page, no larger than it's ever shown there. `false`
/// if it isn't square, or hardly more than an icon.
fn keep_cover(properties: &Properties, file: &Path) -> Result<bool> {
    const MOST: u32 = 192;
    let stream = properties.Thumbnail()?.OpenReadAsync()?.join()?;
    if stream.Size()? > 20 << 20 {
        return Ok(false);
    }
    let new = file.with_extension("tmp");
    let _ = file.parent().map(std::fs::create_dir_all);
    // SAFETY: COM is ready on this thread, and every pointer outlives its call.
    unsafe {
        let pictures: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream: IStream = CreateStreamOverRandomAccessStream(&stream)?;
        let frame = pictures.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height)?;
        if width.min(height) < 64 || !cover::is_square(width, height) {
            return Ok(false);
        }
        let size = width.min(height).min(MOST);
        let shrunk = pictures.CreateBitmapScaler()?;
        shrunk.Initialize(&frame, size, size, WICBitmapInterpolationModeFant)?;
        let colours = pictures.CreateFormatConverter()?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        colours.Initialize(&shrunk, &format, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let out = pictures.CreateStream()?;
        out.InitializeFromFilename(&HSTRING::from(new.as_path()), GENERIC_WRITE.0)?;
        let encoder = pictures.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
        encoder.Initialize(&out, WICBitmapEncoderNoCache)?;
        let mut page = None;
        encoder.CreateNewFrame(&mut page, std::ptr::null_mut())?;
        let page = page.ok_or(E_FAIL)?;
        page.Initialize(None)?;
        page.SetSize(size, size)?;
        page.SetPixelFormat(&mut format)?;
        page.WriteSource(&colours, std::ptr::null())?;
        page.Commit()?;
        encoder.Commit()?;
    }
    // Only now that it's whole and closed.
    std::fs::rename(new, file)?;
    Ok(true)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cover_file_is_read_whole_and_never_too_large() {
        // SAFETY: Windows copies the bytes.
        let stream = || unsafe { SHCreateMemStream(Some(b"a picture")) }.unwrap();
        assert_eq!(bytes_of(&stream(), 9).as_deref(), Some(&b"a picture"[..]));
        assert_eq!(bytes_of(&stream(), 0), None);
        assert_eq!(bytes_of(&stream(), 10), None);
        assert_eq!(bytes_of(&stream(), u64::MAX), None);
        assert_eq!(bytes_of(&stream(), (20 << 20) + 1), None);
    }

    #[test]
    fn titles_are_one_line_and_never_empty() {
        let tidy = |text: &str| String::from_utf16_lossy(&tidy(Ok(HSTRING::from(text)), "other"));
        assert_eq!(tidy("a\nb"), "a b");
        assert_eq!(tidy("  "), "other");
        assert_eq!(tidy(&"x".repeat(300)).len(), 200);
    }
}
