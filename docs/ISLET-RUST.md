# Islet in Rust: features and guidelines

A plan for rewriting Islet as a separate Rust project that uses as little memory as possible. Copy this file into the new project; it doesn't depend on anything here except where it points to the C# code as a reference.

Written on 26 December 2026 against Islet 2.10.0. Numbers marked *measured* come from the owner's PC. Numbers marked *target* are goals nobody has reached yet.

## 1. The goal

An always-on island that looks and moves like Islet and stays out of the way of games.

| | Islet 2.10.0 (measured) | C# test without WPF (measured) | Rust (target) |
| --- | --- | --- | --- |
| Private memory, idle | not measured on its own | 10 MB | under 8 MB |
| Private memory, music playing | 249 MB | 11 MB, 18 MB at most | under 15 MB |
| Private memory, every always-on feature | 249 MB | not built | under 25 MB, never more |
| Processor, music playing | 122 M cycles/s | 41 M cycles/s | under 40 M cycles/s |
| Program size | 243 MB | 18 MB | under 5 MB |

The C# test only had a clock, the current song, its controls and the hover animation, so it isn't a like-for-like comparison. It does show that most of the memory belongs to WPF, not to what Islet does. **Rust alone won't make it small. Leaving out the graphics card and the heavy interface library will.**

Always say which number you mean. "Private memory" is what the program itself has reserved, and is the one to judge by. "Memory in use" can be pushed down for show without saving anything.

## 2. The three decisions that matter most

### Draw without the graphics card

This is the biggest saving, and may also fix the NVIDIA "Unable to change display mode" problem. Measured in a small test program on this PC, drawing one 424 x 196 picture:

| Drawing with | Added private memory | Graphics files loaded |
| --- | --- | --- |
| GDI+ | 0.6 MB | none |
| DirectWrite, for text | 0.5 MB | none |
| Direct2D, set to software | about 3 MB | `d3d11`, `dxgi`, `d3d10warp`, `dxcore` |
| Direct2D, default | about 28 MB | the above without `d3d10warp`, plus the graphics driver |

So Direct2D is out for the island, **even in software mode**, because it still loads Direct3D. The same goes for anything built on it or on the graphics card: wgpu, Skia with a GPU, egui, iced, Slint's GPU renderers, WinUI, Tauri and other web views.

### Split it into separate programs

| Program | Runs | May use the graphics card |
| --- | --- | --- |
| `islet.exe` | always | no |
| `islet-settings.exe` | while Settings, clipboard history or stats is open | yes |
| `rustedislet-player.exe` | while the full-screen lyrics player or screensaver is showing | yes |

When a program closes, Windows takes back all of its memory. In Islet, private memory stayed at 233-246 MB after the full-screen player closed, against about 152 MB before it was opened. Separate programs make that impossible.

They share `settings.json`. After saving, the Settings program posts a message to the island's window, which reads the file again. The island closes the other two when a game starts.

As built in step 6, the Settings program (`rustedislet-settings.exe`) doesn't use the graphics card either, so it needn't close for games.

### Sleep unless something happens

One thread waits for Windows messages. No timer runs while the island is still, except one per minute for the clock.

## 3. Features

The order of building is in section 8. **Core** is always loaded. **On demand** is loaded for a moment and let go. **Separate** lives in another program.

### Music

| Feature | How Windows provides it | Where |
| --- | --- | --- |
| Current song, artist, cover, progress | `GlobalSystemMediaTransportControlsSessionManager` | Core |
| Play, pause, skip, seek, shuffle, repeat | the same session | Core |
| Choosing between players, and hiding videos and previews | rules in `MediaController.cs` and `BrowserPreviews.cs` | Core |
| Colours from the cover | small copy of the cover, see `AlbumPalette.cs` | Core |
| Seven bars moving with the sound | WASAPI loopback and an FFT, see `AudioVisualizer.cs` | Core, only while bars show |
| Synced lyrics, by word where available | Better Lyrics first, then LRCLIB | On demand, one song kept |
| Timing nudge per song | small file | On demand |
| YouTube music videos shown as songs | title rules, then Deezer and iTunes lookups | On demand |
| Listening stats and yearly recap | monthly files | Island writes, Settings program shows |
| Like button | Spotify Web API, Premium only | On demand |
| Full-screen lyrics player, music screensaver | | Separate |

### The island

| Feature | Notes |
| --- | --- |
| Shapes for music | pill, circle, small pill, tiny pill, slim line |
| Shapes when idle | tiny clock, clock, clock and weather, circle, hidden |
| Open card | music card, or clock and weather |
| Position | top or bottom, dragged after holding for a second; or in the taskbar, never over app icons |
| Themes and sizes | five themes, three sizes |
| Clock and dates | 12 or 24 hour, Nepali date in Latin or Devanagari letters |
| Weather | Open-Meteo, plus pixel-art scenes in High |
| Hiding for full-screen apps | with a rule per app |
| Performance modes | Low, Medium and High. Keep them as one table of values, as in `Performance.cs` |

### Everything else

| Feature | How | Where |
| --- | --- | --- |
| Notifications | `UserNotificationListener` | Core |
| Volume and brightness, replacing Windows' pop-up | Core Audio events, a keyboard hook, WMI for brightness | Core |
| Devices connecting, Bluetooth battery | device events; battery every 5 minutes | Core |
| Mic and camera dots | audio sessions, privacy registry keys | Core |
| Timer and focus sessions | plain logic, saved so it survives a restart | Core |
| Do Not Disturb | shell state, see `DoNotDisturb.cs`; no public function exists | Core |
| Clipboard history | clipboard events, encrypted with DPAPI | Island records, Settings program shows |
| File shelf and screenshots | OLE drag and drop, folder watching | Core, thumbnails on demand |
| Colour picker | | On demand |
| Which app is using a file | Restart Manager | On demand |
| Tray icon, start at sign-in, signed updates | | Core |

### Leave out unless you miss it

Closing for games on NVIDIA laptops (not needed if the first test passes), migration from the old MusicIsland name, and the legacy launcher.

## 4. Memory rules

1. **Keep small copies only.** Shrink a cover while reading it and drop the original. The card shows it at 56 units, so at 200% scaling it needs 112 x 112 pixels, or 50 KB. A 3000 x 3000 cover left at full size is 36 MB.
2. **One drawing surface**, as big as the largest shape in use. The open card with room for the bounce is 424 x 196 units: 0.5 MB at 125% scaling, 1.3 MB at 200%. Free it down to pill size a few seconds after closing the card if measuring shows it helps.
3. **Keep one of each thing:** one song, one cover, one set of lyrics. No cache without a fixed limit written beside it.
4. **Start things late and stop them early.** Sound capture runs only while bars are visible and music plays. The web code loads on the first request.
5. **Limit everything from outside.** Cap the size of downloads, covers, lyrics and notification text before reading them.
6. **Few threads.** One for the window, one worker for web and files that ends when it has nothing to do, one for sound while bars show, one for the volume-key hook. A slow keyboard hook delays every key press on the PC, so it keeps its own thread.
7. **No async runtime.** Tokio is built for thousands of connections; this makes a few requests an hour. A thread and a channel are enough.
8. **Let Windows do the work.** Pictures, HTTPS, encryption and signatures are already in Windows, so they don't need libraries inside the program.
9. **Read stats and history only when showing them.** While playing, keep only the current song's running total and add it to the file.
10. **Reuse buffers.** Drawing a frame shouldn't allocate memory. Keep brushes, fonts and text layouts until the text or size changes.
11. **After a big job, give memory back** with `HeapSetInformation(HeapOptimizeResources)`. Don't empty the working set to look good in Task Manager.

## 5. Drawing and motion

**Window:** one borderless window with `WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`, updated through `UpdateLayeredWindowIndirect`. Make the window exactly the size of the island each frame. Its fully see-through pixels let clicks pass to what's behind.

**Shapes and pictures:** start with GDI+, which the C# test used for everything at 60 frames a second. Keep all drawing behind one small `Canvas` type so it can be swapped. `tiny-skia` is the alternative: it's plain Rust and easier to test, but compare both before switching.

**Text:** GDI+ is fine for the first version. Then move to DirectWrite, which handles colour emoji, Devanagari and fonts for other languages in song titles. It can draw without Direct2D: lay text out with `IDWriteTextLayout`, get each letter's shape with `IDWriteFactory2::CreateGlyphRunAnalysis` in greyscale, and blend it into the surface. Emoji go through `TranslateColorGlyphRun`. I haven't built this part, so try it early.

**Glow and blur:** without the graphics card these are slow if done every frame. Blur a tiny copy once per song and stretch it. If an effect still costs too much, drop it.

**When to draw:**

| What's happening | Frames a second |
| --- | --- |
| Changing shape | the screen's own rate; `DwmFlush` kept the C# test at 60 |
| Music card open, bars moving | up to the screen's rate in High, else 30 |
| Pill with moving bars | 30, redrawing only the bars with `prcDirty` |
| Weather and idle scenes | 6 to 20 |
| Still | 0 |

**Springs:** copy `Spring.cs` exactly, including its fixed steps of 1/240 second. A spring keeps its speed when its target changes, which is why interrupted animations look smooth. Current values, as (response in seconds, damping):

| | Growing open | Closing | Between small shapes |
| --- | --- | --- | --- |
| Width and height | 0.42, 0.78 | 0.33, 0.9 | 0.29, 0.82 |

High and Low multiply the response by 0.85. The wait before opening on hover is 80 ms in High and 120 ms otherwise; before closing it's 120 ms and 160 ms.

**Main sizes:** pill about 236 x 38, small and timer pill 112 x 30, tiny pill 84 x 24, circle 38 x 38, volume 264 x 38, new song 340 x 64, notification 320 x 54 (370 x 76 in Islet), open card 400 wide. The open music card was 400 x 172 in the C# test.

**Reduced motion:** if animations are off in Windows, jump to the final size and keep only short fades.

## 6. Project layout

```
rustedislet/
  Cargo.toml          workspace
  docs/               this plan, with what each step did
  tools/              check.ps1 measures the memory of the running island, pack.ps1 packs a release
  install.ps1  uninstall.ps1
  .github/workflows/  tests, builds, signs and publishes a release
  crates/
    core/             plain logic, no Windows calls, most of the tests
      state.rs        which shape to show
      spring.rs  motion.rs  card.rs
      lyrics.rs       parsing and timing
      players.rs      which player to follow
      alerts.rs  timer.rs  settings.rs  files.rs
      pages.rs        what the Settings window shows, and what each choice writes
      listening.rs  history.rs   counting what was heard, and its files
      clips.rs  shelf.rs         copied texts and parked files
      pocket.rs  pop.rs          the button beside the island for what was just copied, and how it pops
      release.rs      version numbers
    island/           rustedislet.exe
      assets/         the tray icon
      src/
        main.rs       window and message loop
        draw/         the picture, its letters, and each shape
        watch/        media, sound, volume, notifications, full screen, devices, dragged files
        keep.rs  copied.rs  shelf.rs   stats, clipboard history and the file shelf
        pocket.rs     the button beside the island and its small window
        net.rs        looks up lyrics
        tray.rs  alarm.rs
    settings/         rustedislet-settings.exe
      src/
        window.rs  look.rs  palette.rs  fade.rs   the Settings window
        listening.rs  clips.rs   its stats and clipboard pages
        update.rs     finds, checks and installs updates
    shared/           what both programs need: web requests, the icon, messages between them
    player/           rustedislet-player.exe: the full-screen player and screensaver
```

`core` never calls Windows, so its rules can be tested in milliseconds. Everything Windows reports arrives as an event; the window thread is the only one that changes state.

```rust
// Watchers run on other threads: they send an event, then wake the window with PostMessageW.
enum Event {
    Song(Option<Song>),
    Volume(u8),
    Notification(Message),
    Fullscreen(bool),
}

// Pure, so every rule is a test. The order is the priority.
fn choose(i: &Inputs) -> Surface {
    if i.hidden_for_app {
        return if i.timer_ringing { Surface::TimerPill } else { Surface::Hidden };
    }
    if i.hovering {
        return if i.has_track { Surface::MusicCard } else { Surface::ClockCard };
    }
    // ...
}
```

The full priority, from `IslandState.cs`: hidden for a full-screen app (a ringing timer still shows), shelf, files in use, colours, hovering, volume and devices, notification, hidden when idle, taskbar, new song, then the chosen music or idle shape.

## 7. Tools and libraries

Versions are the newest stable ones on 26 December 2026. Rust was at 1.101.0.

| Need | Use | Why |
| --- | --- | --- |
| Windows functions | [`windows`](https://crates.io/crates/windows) 0.101 | From Microsoft, covers Win32, COM and WinRT. Turn on only the parts you use |
| Settings and web answers | `serde`, [`serde_json`](https://crates.io/crates/serde_json) 1.0 | Read into exact types, not `serde_json::Value`, which is larger |
| Sound analysis | [`realfft`](https://crates.io/crates/realfft) 3.5 | Or a small FFT by hand; 2048 samples and seven bands is all it needs |
| Web requests | WinHTTP, through `windows` | HTTPS from Windows, no extra library |
| Pictures | Windows Imaging Component | Some formats can be shrunk while being read |
| Encryption | DPAPI | Same as Islet today |
| Checking updates | CNG (`BCryptVerifySignature`) | Same RSA and SHA-256 scheme as today |
| Settings window | Windows' own controls, through `windows` | Text boxes, lists and screen-reader support without a new library or the graphics card. The first choice was [`windows-ui`](https://github.com/microsoft/windows-rs/blob/master/crates/libs/ui/readme.md), but on 29 December 2026 the published package was only an empty placeholder |

Avoid Tokio, reqwest, the full `image` library, and any interface library inside `islet.exe`. Before adding a library, note its effect on program size and private memory.

```toml
[profile.release]
opt-level = "s"      # try 3 as well, and keep whichever measures better
lto = "fat"
codegen-units = 1
panic = "abort"
strip = true
```

Add `-C target-feature=+crt-static` so nobody needs Microsoft's C++ runtime installed. With `panic = "abort"`, any panic closes the island, so never `unwrap()` something that came from Windows, a file or the internet.

**Setup:** Rust 1.101.0, GNU version, was installed on 26 December 2026, so Microsoft's C++ Build Tools aren't needed. If a library ever requires them, see [Microsoft's setup page](https://learn.microsoft.com/en-us/windows/dev-environment/rust/setup). The setting in `.cargo/config.toml` stops an older MinGW on this PC from breaking every build.

```powershell
cargo run -p island
```
```powershell
cargo test --workspace
```
```powershell
cargo clippy --workspace -- -D warnings
```
```powershell
cargo build --release
```

## 8. Order of building

Each step ends with something you can run. Don't start the next until its check passes.

| Step | Build | Check before going on |
| --- | --- | --- |
| **0. Prove it** | An empty black pill and nothing else | On the NVIDIA laptop, with Islet closed, Rocket League changes resolution. Private memory under 5 MB |
| **1. Motion** | Shapes, springs, hover, clock, right-click to quit | 60 frames a second, and feels like Islet next to it |
| **2. Music** | Song, cover, controls, player rules, real sound bars | Under 15 MB with music for an hour |
| **3. Daily use** | Settings file, tray, volume, hiding for full-screen apps, start at sign-in | You use it instead of Islet for a day |
| **4. Lyrics and text** | Lyrics, DirectWrite, emoji and other languages | Nepali, Japanese and emoji titles look right |
| **5. Alerts** | Notifications, Do Not Disturb, timer, focus, batteries, mic and camera dots | Matches Islet side by side |
| **6. Settings program** | Settings, updates, installer | Memory returns when it closes |
| **7. Taskbar and weather** | Docking, dragging, themes, weather and its scenes | Works with a full and a hidden taskbar |
| **8. The rest** | Clipboard, shelf, colour picker, stats, files in use | Still under 25 MB with everything on |
| **9. Full-screen player** | Player and screensaver | Closing it leaves the island's memory unchanged |
| **10. Replace Islet** | Carrying data over, release as an Islet update | The list in section 12 |

**Step 0 so far (26 December 2026):** built, 252 KB, 1.17 MB of private memory, no graphics files loaded (`tools/check.ps1`). Rocket League on the NVIDIA laptop is still to be tested. The owner chose to build step 1 before that.

**Step 1 (26 December 2026):** built. Tiny clock, clock, circle and the open clock card, with Islet's springs, fades and hover waits for High mode, at Small size. Right-click has the three looks and Quit. 60 frames a second (16.6 ms on average, 19.4 ms at worst, `rustedislet.exe --demo 20`), 292 KB, about 2.7 MB of private memory, which stays level over 50 openings (`--demo 102` shows 3.0 to 3.2 MB, 0.4 MB of it the demo's own notes), no graphics files, and no processor time at rest. Still to do: the owner compares it with Islet side by side. Left for later: the turning ring in the circle, Nepali dates, and remembering the chosen look (step 3).

**Step 2 (26 December 2026):** built. The owner shortened the hour of music to 15 minutes: memory rose from 4.1 to 6.3 MB, then stayed near 6.1 MB for the last 7 minutes, with 36 M cycles/s on average (29 to 46). A music pill and an open music card with cover, title, artist, progress line, shuffle, previous, play, next and repeat, seven bars from the real sound, and Islet's rules for choosing players and holding back browser previews. A paused song keeps its pill for 5 seconds. With Spotify playing: about 28 M cycles/s and 5 MB of private memory, 5.6 MB after 150 quick song changes, no graphics files. New threads: one for the players and one for sound, the second only while bars show and music plays. No new libraries (`windows-core` is now named directly, but was already part of `windows`). Two things Islet's code doesn't tell you: `GetCurrentSession` returns another object than the same player has in `GetSessions`, so compare `SourceAppUserModelId`; and Spotify's covers are half see-through along their outermost pixels, so look for a logo's clear corners one pixel in. Letters are drawn by DirectWrite as planned in section 5's Text paragraph, because GDI+ spaced small text unevenly: `CreateGlyphRunAnalysis` in greyscale, no fitting to pixels so nothing jitters while opening, and slightly strengthened edges. Emoji are still one colour. Greys are brighter than Islet's, as the owner found those dim. Left for later: YouTube's ordinary music videos (they need the online lookup of step 4), scrolling long titles, the full-screen button, the heart, and hiding for full-screen apps.

**Step 3 (29 December 2026):** built; the day of using it instead of Islet is still to come. Settings are in `%AppData%\RustedIslet\settings.json`, copied from Islet's the first time and read at the start; the menu changes only its own values and keeps the rest. Used so far: size, place, top or bottom edge, looks, performance mode, music sources, pause delay, 24-hour clock, volume, scrolling and full-screen rules. The tray icon and right-click open the same menu, with the idle look, hiding in full-screen apps, a rule for the app that's full screen, starting at sign-in (the registry's Run key, not a shortcut) and Quit. Volume and brightness show as a pill, small pill or ring, or on the open music card, and the volume keys no longer bring up Windows' pop-up. Scrolling changes the player's own volume, or the PC's. The small music pill is new too. 520 KB. With music, 5.5 MB of private memory, 6.3 MB while the card opens and closes, and about 29 M cycles/s, the same as step 2 beside it. One new library, `serde_json`, and one new thread, for the volume keys. Two things Islet does differently: brightness comes from `RegisterPowerSettingNotification` (`GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS`), so WMI isn't needed; and nothing checks for full-screen apps every 0.4 seconds: Windows says when the window in front changes or moves, and the island then looks for 3 seconds. Left for later: dragging the island, following a taskbar that hides itself (step 7), devices connecting (step 5), Nepali dates, the circle, tiny and line looks for music, and reading the file again when another program changes it (step 6).

**Step 4 (29 December 2026):** built. Lyrics show on the open music card: in High mode the lines around the one being sung, lighting up word by word; in Medium only that line; in Low none. They come from Better Lyrics, then LRCLIB, through Windows' own HTTPS (`net.rs`, WinHTTP), and one song's are kept. Clicking a line goes there. `ShowLyrics` and `LookUpOnline` in the settings file turn them off, and with the second off no connection is made (checked with `netstat`). Only the song's artist, title, album and length are sent, under a neutral program name. Answers are capped at 4 MB, 1000 lines and 300 letters a line. A failed connection is tried again after 20 and 40 seconds; a song without lyrics isn't. One new thread, which ends once it has the answer, and no new libraries. Emoji have their colours; Nepali, Japanese, Korean, Chinese, Arabic and Thai titles were checked in the pictures the tests save in `target/pictures`. Windows has no pictures of flags, so those show as two letters. 590 KB. With music, 6.2 MB of private memory and about 30 M cycles/s, the same as step 3; 7.2 MB while the card opens and closes, and then about 143 M cycles/s against step 3's 114, as the lyrics are drawn again every frame. `cargo test -p island -- --ignored` asks both services for a real song. Left for later, without a step yet: YouTube's ordinary music videos shown as songs (they need Deezer and iTunes), moving a song's lyrics earlier or later, and scrolling long titles.

**Step 5 (29 December 2026):** built. Notifications were tested with invented ones sent through Windows: each shows once, about a second after it's sent (when Windows' own pop-up appears), three in a row take turns, Windows' pop-up stays see-through while `HideWindowsPopups` is on and comes back after, and a click closes the notice. With Do Not Disturb on, six messages in a row waited and stayed in Windows' list. Windows can also turn it on by itself while an app is full screen, so notifications wait then too. Not tested: a real chat app's message and picture. The main Notifications switch in Windows (Settings, System, Notifications) must be on, or nothing arrives. Reading them is allowed for an ordinary program, as it was for Islet. Focus sessions and the mic and camera dots were skipped at the owner's request. **Notifications** (`notices.rs`): the window hears Windows' pop-up appear, and a thread then reads the list for 1.5 seconds and ends. Windows shows no pop-up for some, for example while its notification centre is open, so the list is also read once every 2 seconds, except while notifications wait; `NotificationChanged` gives "element not found" without a package. Only ones less than 10 seconds old show, so nothing held back is replayed. Names and messages are capped at 200 letters and never written down. **Do Not Disturb** is asked for when a pop-up appears, through an undocumented call (`NtQueryWnfStateData`); if Windows stops answering, it counts as off. **Timer** (`core/src/timer.rs`, `alarm.rs`): on every look, with its row on both cards, kept in `timer.json`, and still counting after the program was stopped by force. **Devices** (`devices.rs`): connecting, disconnecting and a change of speakers show as a pill; batteries are read every 5 minutes and 6 seconds after connecting, with warnings at 20 and 10%, and a Devices menu. No Bluetooth device was connected, so the pill and the levels were only checked in pictures and with no devices found. 690 KB. Closed: 8.1 to 8.7 MB of private memory (step 4 beside it 5.6), the same processor time as step 4, about 3 M cycles/s with a timer counting and 42 while it rings. No new thread stays: notifications and batteries each use one that ends. No new libraries (`windows-collections` is now named, but was already part of `windows`). `cargo test -p island -- --ignored` also asks for real devices and plays the alarm for a moment. Different from Islet: the last tick doesn't breathe, chat apps show a message icon when Windows has no picture of theirs. Left for later, without a step yet: the yellow and orange dots for waiting notifications and the list behind the orange one, and finding Windows' pop-up to hide it when Windows isn't in English. **Clicks (2 January 2027):** a click on a notice goes to the very chat. Discord puts no channel in its notifications, so the island presses Windows' own pop-up, hidden or not, through UI Automation, and the sender gets a real click. So a notification now stays in Windows' list until its notice ends, and the hidden pop-up lets the mouse through. Taking one out while its pop-up is up makes Windows skip the next pop-up, so it's put away first when more wait. If the pop-up is gone, the app opens instead. Tested with invented notifications: one, two 1 and 2.5 seconds apart, and three at once. The first click adds about 1 MB, and later ones nothing. The owner tried a real Discord message, and it opened the right chat. One from the app in front isn't shown, unless it's a browser, as that may well show another page. **Speed (2 January 2027):** a friend on 0.4.2 saw them late. Reading the whole list turned out to take Windows about 0.3 seconds for each notification still in it, so 1.1 with four, and it was read every 2 seconds besides. Now the island waits for Windows to write in the folder it keeps them in (`%LocalAppData%\Microsoft\Windows\Notifications`), pop-up or not, and reads the new ones straight from its database there (`store.rs`), with the SQLite that comes with Windows, read only and only if Windows lets the island see notifications. A new one is in it 5 to 70 milliseconds after it's sent. Nine invented ones were ready to show after 21 to 109 ms, 46 in the middle, against about 540 when Windows was asked for just the new one. At rest nothing wakes for them any more. The tables aren't documented: if a Windows update changes them, it asks Windows as before, slower and without faces. **Look (2 January 2027):** like in Smooth, a message shows its sender's picture, which only that database has, and a button to close it, which also takes it out of Windows' list. The app's icon shows only without a picture, and its name never, at the owner's wish. The width follows the words, 170 to 340. A picture on the network is never opened, as that would send the PC's sign-in to whoever sent it. No code is from Smooth, whose licence is another. The Notifications page in Settings says so, with a button to Windows' own page, while notifications are switched off in Windows itself (`ToastEnabled`), as then none ever come.

**Step 6 (29 December 2026):** built. **Memory:** the island has 6.1 to 6.3 MB of private memory before, while and after Settings is open, and 0.03 MB more after seven visits with changes; Settings' own 3.8 MB go when it closes. Neither loads graphics files. **Settings window** (`rustedislet-settings.exe`, 464 KB; the island is 745 KB): six pages, with only the settings the island uses so far. They're Windows' own controls drawn over, so the keyboard works and screen readers get each one's name, kind and state. A change is saved at once and the island follows it at once; unknown settings are kept. **Updates:** an installed copy starts the Settings program with `--check` a minute after starting and every hour, so the island itself has no web code for it. The program must be signed with Islet's release key, and `version.txt` inside must be the version it's offered as, so an old release can't be passed off as a new one. It's installed when the island isn't in use, or offered as a notice if `AutoInstallUpdates` is off. If the new version doesn't stay open, the old one comes back and that version isn't tried by itself again. **Installer:** `install.ps1` and `uninstall.ps1`, into `%LocalAppData%\RustedIslet`, without administrator rights. The whole chain was tested in a separate folder with a test key and invented releases: install, a changed download refused, updating itself from 0.1.0 to 0.2.0, an old release under a new name refused, going back from one that doesn't start, and uninstalling. Not tested: a real release from GitHub, as there is none yet, so neither the workflow nor its signing has run; starting at sign-in from the installer; other scalings than 125%; and high contrast. No new libraries and no new thread in the island. Different from Islet: no search box and no colour themes for the window, and no settings for things not built yet; those come with their step.

**Step 7 (30 December 2026):** built, with dragging: hold the island for a second, then drag it; let go, it glides to the top, the bottom or into the taskbar, and stays there. In the taskbar it keeps off the buttons, takes a smaller look where there's less room, floats just above if there's none, and hides with a taskbar that hides itself. A click opens its card. **Memory:** 8.8 to 9.3 MB docked, with the moving weather and rain, and no graphics files. **Processor:** about 6% of one core with that; the slower scenes need fewer pictures. **Smoothness while dragged:** 16.6 ms between frames, 99% under 17.7, and 0.6 ms to draw one. **Tested** with a stand-in taskbar: free, full, hiding and coming back. **Not checked:** the real taskbar's buttons, as it hides itself on this PC and didn't come up during the test (`cargo test -p island -- --ignored finds_the_real` while it shows), a light taskbar on screen, and Windows 10.

**With Smooth (31 December 2026):** if [Smooth](https://github.com/fursonek/smooth) stands in for the taskbar, the island is one of its pills: as high as they are, on the same line, in their colours and round. It comes and goes with them, with the same spring and in the same wave from the pointer. It only reads the shape of Smooth's window, and none of its code or files. **Measured** with a stand-in for Smooth on a hidden desktop: 5.8 MB, 1 to 3% of one core with the moving picture and nothing while it's hidden; no more GDI objects after 20 rounds. **Can't do:** Smooth's blur and shadow, and its looks for a timer or a small song stay lower than the pills. **Not checked:** beside the real bar, and Smooth on another edge or a second screen.

**While it's carried (31 December 2026):** the screen dims behind it, a little darker than in Islet, and over the taskbar an outline shows where it would land. Let go there, also at the very bottom while the taskbar is hidden, it docks. Both windows are there only while they show (`backdrop.rs`). Checked with stand-ins for Windows' taskbar and Smooth's bar: it lands in its outline, and both windows are gone afterwards. Not seen on a real screen yet. Left out: Islet's glow along the top and its mark for the middle.

**The song's cover behind its card (31 December 2026):** with Album tint, the open music card is filled with the cover, blurred, darkened and a little more colourful. It's made once for each cover, 48 pixels wide, on the thread that reads covers, and fades in as the card opens. The pill keeps the tint, as the owner asked, and so does a song without a cover.

**The next song's name and a rain warning (2 January 2027):** another song shows the pill with its cover and name for 2.5 seconds; in the taskbar only where the wide pill fits, and not while the pointer is on the island. The weather request also asks for the next two hours in quarters, and a notice warns once for each spell of rain or snow. **Not checked:** the peek with real players, some of which may change title and artist one at a time, or in either taskbar; a warning against real rain; how good the quarters are outside North America and Central Europe, where Open-Meteo works them out from hourly values.

**Two colours in Album tint (2 January 2027):** the pill runs from the cover's main colour to a second of another hue, found as Islet finds it. The middle stop is a hue between the two, as a plain mix of far-apart colours went grey, and the lightness stays near 0.19 to 0.24, as the old dark middle looked like a patch. Judged on saved pictures only, not yet on the running island.

**Volume and brightness with Smooth (1 January 2027):** both showed a bar. While Smooth runs, the island leaves the volume keys and both bars to it. Turning the wheel over the island still shows the volume there.

**It rises for Start and the search only (1 January 2027):** like Islet, the island came out above the taskbar while any of Windows' own menus was open, also the list on a taskbar button. Now only Start and the search do that, as Windows lifts the taskbar above all other windows for those two (measured on build 26300), and the island would be behind it. A window that belongs to the taskbar before Start opens is lifted along with it, so since the next note the island could also stay in place and still show.

**No flicker on a right click (1 January 2027):** a click on the taskbar brought it in front of the island, which only then came back: measured over three right clicks, it was covered for up to 0.4 s at a time. The island's window now belongs to the taskbar (`Taskbar::own`), so Windows keeps it in front: covered 0 times in the same test. The owner must not be set while Start or the search is open, or the window stays above everything until the island starts again, so it's left alone then. Such a window lives on when its owner is gone (tried with two small programs). **Not checked:** a real restart of Explorer, and beside Smooth, where the window belongs to nobody.

**Gone without a full-screen app (1 January 2027):** the island sometimes stayed away until another app came in front. An auto-hiding taskbar lets a maximised window cover the screen, and only a title bar told it from a full-screen one, so apps that draw their own title bar counted as full screen, also after leaving it for a smaller window. Edges that can be dragged now count like a title bar. WhatsApp also has its page in a borderless window as large as the screen, which is passed over now, as it says it never comes in front (`WS_EX_NOACTIVATE`). Seen with look-alikes of both before the change. **Not checked:** WhatsApp itself, and the look-alikes after the change.

**Buttons in the taskbar (1 January 2027):** in the taskbar, the music pill (`MusicControls`) has back, play or pause, and next where the song's name is elsewhere. A timer takes their place, and the small pill, for a fuller taskbar, has no room for them. Only for the Pill look. Clicked on a hidden desktop with a stand-in for Smooth and a silent song: pause and play reached the player, and the cover still opened the card. **Not checked:** back and next with a real player, and beside Windows' own taskbar.

**App icons on notices (1 January 2027):** Windows has a logo only for apps from its store, so Discord showed a speech bubble. The island now takes the icon from Windows' list of apps (`shell:AppsFolder`), and for Discord, WhatsApp and Messenger in a browser uses Islet's logos (`assets`). Looked at with the apps on this PC; not yet with a real message.

**Installer (1 January 2027):** it has Islet's look, and asks the running island to close before it insists. If the new one closes by itself within 3 seconds, it shows why. Tested in folders and keys of its own: new, over a running one, a wrong signature, without a connection, a build that crashes, and uninstalling.

**Opening the full-screen player (1 January 2027):** it only fades now, in 0.3 seconds and out in 0.2, without growing out of the island.

**Crash with a song's cover (1 January 2027):** since 0.3.0 the island closed as soon as it found a song with a cover, with the size on Large at 125%, 175% or 225%, on Small at 100%, 150%, 200% and up, or at some custom scalings. The tiny pill's cover was rounded down to a little less than its own two corners, and `round_corners` stopped the program. A corner is now at most half the picture. Seen in the released 0.4.0, and gone in a new build.

**What was just copied (31 December 2026):** after a copy or a screenshot, a button pops up right or left of the island, wherever there's room, or just above it in a full taskbar. A click opens a small window with two tabs: screenshots, or copied texts with a search. Two minutes after the last one it's gone. Both are windows of the island, not a program of their own, and only the open tab's things are in memory. They move with Smooth's numbers (`pop.rs`). **Measured** on a hidden desktop with stand-ins for Smooth and Windows' taskbar, and at the top and bottom: about 0.4 MB for the button and 3 MB while the window is open, no processor time at rest, and no window or GDI object left after 10 rounds. The first search has Windows load its keyboard input, up to 3 MB and 45 GDI objects that stay but don't grow. **Not checked:** typing in the search, dragging a screenshot off and copying a text with a real mouse and keyboard, and beside the real bar.

**Pictures behind the clock (31 December 2026):** a cat by the fire with a kitten, or two dogs in a meadow, in place of the coast (`ClockPicture`: `Cat` or `Dog`, on the Weather page). The weather and the time of day are in both. See `pets.rs`; `cargo test -p islet-core pets_sheet -- --ignored` saves them all.

**A pet on the open card (2 January 2027):** the pill's room and the card's were two pictures of different sizes, fading over each other, so there seemed to be two cats. A pet now has one picture while it opens or closes, painted for the shape as it is (`paint_card_pet`). The card's dark sides are gone for a pet: a soft shade sits behind the words instead, which have a shadow. **Not checked:** on a running island.

**Petting the pet, and on the song's line (2 January 2027):** the pointer coming onto the pet on the open card wakes it for 5 s, with three hearts for 1.5 s (`Petting`, `on_pet` in `pets.rs`). Windows with animations off gets neither. A tiny one sits at the end of the played part on the music card (`tiny`), nods with the low bars, and sleeps when paused; with the bars it's drawn again only when its pose changes. The partial redraw of a card with lyrics over Album tint's cover can differ from a full one by one step of a colour, also without a pet. **Not checked:** on a running island, with a real pointer or real music, and at other screen scalings than 125%.

**Focus timer (2 January 2027):** a Focus button beside Start counts 25 minutes of work and 5 of break, four rounds, then rests (`core/src/focus.rs`, on the same timer). Each part rings as usual; when that's clicked away or ends, the next one counts from when the ringing began. Stop ends the session. The card names the part, a break's digits are green, and the pet on the clock's card is awake until it ends. A PC that sleeps through a part rings once and goes on from then; over an hour late, the session is just over. The part is kept in `timer.json`, and old files still read. Checked by tests and saved pictures. **Not checked:** on a running island, with its sound, through a real sleep, and the green on a light taskbar.

**Faster pictures (2 January 2027):** GDI+ took about 9 ms to fill a card with a picture, however it was asked, so `Canvas::cells` now writes the pixels itself. In an off-screen test at 125%, a frame of the music card with Album tint went from 10.7 to 1.1 ms, and of the clock card with a pet from 5 to 8.6 down to about 0.7. Tried first and dropped: no colour matrix, and a picture already at its final size, as neither helped. GDI+ had always drawn pixel art softly, whatever it was told, and that look is kept. **Not checked:** on a running island.

**Less work at rest (2 January 2027):** the pill with a pet or the weather is the island's largest steady cost, about 46 million cycles a second on the owner's PC, and nothing when hidden. Nothing is drawn, and the sound isn't listened to, while the screen is off. Painting takes 15 to 54% less time with a plain square root instead of `hypot`, and the bars' sums went from 167 to 57 µs as their fade is worked out once; every picture stayed the same to the bit. Tried and dropped: `opt-level = 3` for `islet-core`, 0.04 ms less for a pill's picture but 186 KB more. **Not checked:** the screen really going off.

**Shelf shortcuts (2 January 2027):** Alt+V opens the pocket on the copied texts and Alt+S on the screenshots, from any app (`RegisterHotKey`, so nothing waits for them). `ShelfShortcut` changes them to Win+Alt or turns them off, and a notice says when another app has one. The window takes the keyboard in the same moment, as Windows allows it only right after the key. Arrows choose, Tab changes tabs, Esc closes, and Enter copies, gives the keyboard back and sends Ctrl+V, only if the window from before is really in front. A screenshot goes as its file. An administrator's window takes no keys from it, so there one pastes by hand. Nothing opens over a full-screen app. Checked by tests and saved pictures. **Not checked:** with real keys, and pasting into real apps.

**Year in music, in the island and Settings (2 January 2027):** it counts only 1 January to 4 December (`core/src/year.rs`), and shows from 5 to 31 December. The year before is compared over the same days, from when counting began, and places last year are only given if all of it was counted; with less than 14 days of it, or under an hour of music in either year, nothing is compared. Under an hour of music there's no year. The island asks once a day, on a thread that then ends, and tells of it with a notice the first time, marked as Islet does (`WrappedShownYear`), not over a full-screen app. The right-click menu and the Listening page have a way to it until the month ends. The island hides for the year's window like for the player's, and pauses the music while the year plays songs of its own. The window asks Apple's catalogue about artist and song names for genres and previews, only with `LookUpOnline` on. The window is `rustedislet-player.exe year` (`player/src/year`): a card of about 25 slides on which a dot stands for each day, 1.2 ms a picture on this PC's Intel graphics. A debug build takes a date as a third argument to try it out. Checked by tests, and by saved pictures of every slide, also with real listening, and of the Listening page. **Not checked:** the window on a real screen, and on a running island: the notice, the menu row, the pause and play with a real player, and hiding behind the real window.

**Taskbar clock (31 December 2026):** while nothing plays, the island in the taskbar is always the clock with the weather, whichever idle look is chosen, unless that is Hidden. With less room it's a 112 × 30 clock with the temperature, and with less than that it floats just above as before.

- **Sliding with the taskbar:** each step only moves the window, at once, and drawing waits until 0.1 seconds after the last one. Drawing every step, fading, and asking for the buttons meanwhile left it up to 19 pixels behind on the way up and 53 on the way down; now it's 0 at every frame, measured beside a stand-in.
- Where the buttons are is read through UI Automation, on a short thread, every 20 seconds and after another window comes in front. The weather and the search for a town also use short threads that end.
- Left out of what Islet has: the idle scenes and seasons (about 2,000 lines of pictures), the line that shows where a hidden taskbar's island is, the outline of the landing place, and the dimmed screen while dragging.
- The Settings window has options side by side in place of dropdowns, new icons, dividers and a Weather page. Its controls are still Windows' own. It has Islet's search and ten palettes too, and Album, whose colour it asks the island for every two seconds. Found settings can be changed right in the results.

**Step 8 (30 December 2026):** built, except the colour picker and files in use, which the owner left out. **Memory** of the island, with the weather, 19 copied texts and 20 files: 7.3 MB at the start, 10.8 MB with the shelf open and 10.7 MB after, and no graphics files. No new libraries and no thread that stays.

**Right-click menu (31 December 2026):** Windows still runs the menus, so the keyboard and screen readers work, but `menu.rs` draws the rows as in Islet: icons, a green tick, a rounded highlight. How it looks when idle moved into "When idle", now with "Clock and weather". With high contrast on, Windows draws them. The dark edge uses a function of `uxtheme.dll` that Windows doesn't document (number 135); without it only the edge would be light. Tried with keys on a hidden desktop; the edge and a screen reader haven't been checked.

**Open clock (31 December 2026):** behind it is the saved cover of the day's most played artist, blurred and darkened, with the cover itself, the name and the day's listening at the bottom. It's the cover of that artist's most heard song today that has one, read on a thread that ends, and nothing is fetched for it. On days without one, or with the daily summary off, it's the moving picture of the weather, twice as large as in the taskbar: moving on High, still on Medium, and the plain card on Low. It's painted only while the card is open. Both this and the pill's scenery are the island's own background: they fill whatever shape it has up to its edge, and one blends into the other as it opens and closes, where Islet's keeps its size and fades. Checked in pictures at 125%, not yet on a real screen.

**Step 9 (31 December 2026):** built. `rustedislet-player.exe` (430 KB) fills the screen with the song: its cover, a blurred copy of it drifting behind, and the lyrics lit word by word, or a large clock without lyrics. The button beside the title on the open card, or "Full screen" in the right-click menu, opens it with controls, a bar to seek with and lines to click; Esc, Space and the button at the top right work. As the screensaver it comes after 2, 5 or 10 minutes away while music plays, and goes with any key or mouse movement. "Screensaver now" in the menu starts it at once. It stays away from calls, full-screen apps, anything that keeps the display on, and a browser that plays the song in front. In the Low mode neither exists.

- **How they talk:** the island starts it with its own window's number, and hides once the player says it's ready. The island sends the song and the cover's file with `WM_COPYDATA`; the player posts `WM_PLAYER` back. Each checks who the other is. The player closes itself if the island goes, or sends no song within 3 seconds.
- **Drawing:** Direct2D through DirectComposition, every frame only while something moves, otherwise 4 times a second. The island itself still loads no graphics files.
- **Measured** on its own, on a hidden desktop with a stand-in island: ready after 65 to 90 ms, 98 MB while open, 2.5% of one core with lyrics and 0.8% paused, and closed 0.2 to 0.4 seconds after being asked.
- **Nothing is left behind** (release build, hidden desktop, a silent song): opened and closed 12 times, the island went from 7.4 to 9.3 MB in the first few and stayed there, handles too, with next to no processor time at rest. The player ended within half a second each time, also when the island was closed or killed. It empties Direct2D's cache after each song, which saves about 40 MB; over 240 songs it rose from 113 to 123 MB and fell back to 113. If it hangs, it ends itself within 20 seconds. 45 menus in a row left nothing, and Settings ends within 0.1 seconds.
- **Not checked:** the player on a real screen, the screensaver coming by itself, a real call, and more than one screen.
- **Copies of 0.2.0 update without it.** Their updater takes only the three files it knows, so the player is missing until the release after. The island then leaves out the button, and `install.ps1` adds the player at once.

**Music looks** (31 December 2026): the circle, tiny and line looks are built, to Islet's measures. With a timer the circle shows only the timer, and in the taskbar the line is the small pill. Checked in saved pictures, not yet with a real song.

- **Listening stats** look and count as in Islet: the six views, the details of a song, artist or album, sharing a picture, and the evening's summary. Islet's are brought over once, into `listening.json`, `listening\` and `covers\`, and counted on from there; Islet's own files are only read. What Islet counts after that isn't picked up, so don't run both. The island adds what was heard once a minute, so a power cut loses at most a minute. Left out: daily snapshots, looking up genres, the year-in-music slideshow, covers from Deezer, and links straight to a song in Spotify (it searches instead).
- **Clipboard history** is encrypted for this Windows account (`clipboard.dat`), has no backup file, so deleted text is gone, and skips what password managers mark as private. The island records; Settings has a page to search, pin and delete, and only holds the texts while that page is open. Islet's is brought over once.
- **File shelf:** drop files, pictures from web pages, links or text on the island, and drag them off again, always as copies. New screenshots land there for a day, with a notice that can be dragged into a chat. It opens from the folder button on the open cards, the right-click menu, a screenshot's notice, or a drop; Islet had a small pill beside the island. The main loop itself waits for changes in the Screenshots folder. `SHChangeNotifyRegister` would be simpler, but never said anything when tested.
- **Tested** with a copy of real stats, invented texts and files, and a test picture in the Screenshots folder. Reading a drop was tested with Windows' own data objects. **Not checked:** dragging with a real mouse, in or out of the island, and out of a browser; and the summary at 9 in the evening.

**YouTube songs (29 December 2026):** music videos, lyric videos, audio uploads, long mixes and playlists on YouTube now show. They're known by their title and channel, with Islet's rules (`is_song` in `players.rs`), and nothing new is sent anywhere. Islet also asks Deezer or iTunes whether the song exists; without that, a plain "Artist - Song" on someone else's channel doesn't show, and a video that only calls itself an official video would.

**Music videos (30 December 2026):** four fixes, from how Islet does it.

- **Sooner:** a song on the page in front shows at once instead of after 5 seconds. A new tab is looked at twice a second at first, as its window's title can be a moment behind.
- **Pointing at other videos:** YouTube gives Windows the title of the video under the pointer, and leaves it there afterwards, but the length stays the playing song's (recorded in Brave). So a new title with the old length isn't a new song, and the song stays (`Shows::Last` in `players.rs`). Islet doesn't have this rule.
- **Covers:** a missing one is asked for six more times, 0.7 seconds apart. If there still is none, or only a video's picture, Apple's iTunes is asked for the album's, with the artist and title. Islet also asks Deezer, which had none of the Paramore songs tried here. `LookUpOnline` and `FindVideoArt` turn it off.
- **Lyrics timing:** a video longer than its song gets its lyrics that much later, as in Islet. That's a guess: comparing LRCLIB's lyrics for ten songs, the extra was as often at the end as at the start. So the right-click menu can move them by half a second, remembered per song in `lyric-timing.json`. A video more than 3 seconds longer than any lyrics found shows none.

Tested with a small player that repeats what Brave reported. 790 KB. With music, 8.7 MB of private memory and steady over 32 seconds, of which about 1.6 MB is the online lookup.

**Step 0 decides the project.** If Rocket League is still blocked, the rewrite only buys memory and processor time, and it's worth asking whether that's enough. Avoiding Direct3D is a good reason to expect it to work, but nobody has tested it.

After step 3 you have a useful program even if you stop there.

## 9. Lessons from Islet worth keeping

- **Notifications:** Islet once read the whole list 10 times a second while Do Not Disturb was on. Rely on events, and only check often if events prove not to arrive.
- **Notification permission:** Microsoft's guide describes adding it to an app package. Islet has access as an ordinary program, so try the same in Rust during step 5's first day.
- **Full-screen games** can take the window size they want before the screen changes, so covering the whole screen isn't a complete test. See `LooksFullscreen`.
- **Events from Windows arrive on other threads**, and a player can vanish between two calls. Islet still logs a caught error when Windows returns no song details.
- **Browsers** report previews and feed clips as media. Wait a few seconds and compare the title with the browser window's title.
- **Volume keys:** Windows 11's own pop-up can't be hidden, so replacing it means catching the keys and changing the volume yourself.
- **Never lose data:** write to a temporary file, flush it, swap it in and keep a `.bak`. The exception is the clipboard, where deleted text mustn't stay in a backup.
- **Missing lyrics and a failed connection are different.** Only remember the first.
- **Privacy:** no analytics, and a switch that stops every online lookup.

## 10. Testing and measuring

- **Rules in `core`:** ordinary tests. Islet has 545 tests; port the ones for shapes, lyrics, players, timer, dates and stats, as they cover many odd cases.
- **Drawing:** save each shape as a picture and look at it. The C# test did this with a `--pictures` option.
- **A guard against Direct3D:** a test that starts `islet.exe`, opens every shape, and fails if `d3d*`, `dxgi`, `d2d1` or a graphics driver file is loaded. Libraries and Windows features can bring these in without warning.
- **Memory:** record private memory after 1 minute idle, 1 hour of music, and 50 openings of the card. The last two must not keep climbing.
- **Processor:** compare builds with `QueryProcessCycleTime` over several 5-second samples, side by side, with the same music. Percentages change with processor speed.
- **By hand:** 100%, 125% and 200% scaling, two screens, unplugging a screen, sleep and wake, and changing the sound output.

## 11. Ground rules

- **Always:** test before committing, measure memory at the end of every step, write a one-line reason above each `unsafe` block, and keep `unsafe` out of `core`.
- **Ask first:** new libraries, new web services, a new background thread, changing the settings format.
- **Never:** graphics-card drawing inside `islet.exe`, message contents in the log, or keys and tokens in the code.

While you build, use a different name, data folder and single-instance lock from Islet, so both can be installed. Copy settings from `%AppData%\Islet` but don't write there until the switch in section 12.

## 12. Replacing Islet

The owner decided on 26 December 2026 that the Rust version replaces Islet **if it turns out good**. Until then Islet stays the released version and still gets fixes.

**It's good enough when all of these are true:**

- Every feature in section 3 works, apart from the ones the owner chose to drop.
- The owner has used it instead of Islet for two weeks without going back.
- It meets the memory and processor targets in section 1.
- It moves at least as smoothly as Islet, side by side.
- Rocket League changes resolution on the NVIDIA laptop while it's open. If step 0 fails, it must close for games as Islet does.
- Settings, listening stats, clipboard history, shelf, colours and a running timer all carry over, tested on a copy of real data.

**How people move over:** Islet's updater can install it like any other update, with nothing for them to do. The release must be in Islet's own repository, have a higher version number, and hold `Islet.exe` in `Islet-win-x64.zip`, with a `.sig` made with the same signing key (see `UpdateService.cs` and `ReleaseSignature.cs`). The Rust version then takes over Islet's name, folders and startup shortcut.

**Before that release:**

- Read Islet's files as they are. Keep the same names and values in `settings.json`, and keep settings it doesn't know instead of dropping them.
- Copy the whole data folder to a dated backup the first time it runs.
- Update from a real installed Islet on a second PC, not only on yours.
- Keep the C# code. The updater never goes back to a lower version, so undoing the switch means releasing the C# version again with a higher number.

## 13. Decide before starting

1. **What is it called?** The folders and lock above need a name. This guide says `islet-rs`.
2. **Which features can be dropped?** It replaces Islet, so anything not dropped on purpose has to be built.
3. **Which Windows versions?** This guide assumes Windows 11 on ordinary 64-bit PCs.
4. **Which effects can go?** Glass, glow and the moving weather scenes cost the most without a graphics card.
5. **Is the source public?** Islet's repository has no licence file, so pick one for this.

## Sources

- Measured on 26 December 2026: the tables in sections 1 and 2.
- Islet's code: `README.md`, `docs/ARCHITECTURE.md`, `IslandState.cs`, `Spring.cs`, `Performance.cs`, `AppSettings.cs` and the files named above.
- Rust: [Rust for Windows](https://github.com/microsoft/windows-rs), [Cargo profiles](https://doc.rust-lang.org/cargo/reference/profiles.html), [static C runtime](https://doc.rust-lang.org/reference/linkage.html).
- Windows drawing: [UpdateLayeredWindow](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-updatelayeredwindow), [prcDirty](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-updatelayeredwindowinfo), [Direct2D target types](https://learn.microsoft.com/en-us/windows/win32/api/d2d1/ne-d2d1-d2d1_render_target_type), [CreateGlyphRunAnalysis](https://learn.microsoft.com/en-us/windows/win32/api/dwrite_2/nf-dwrite_2-idwritefactory2-createglyphrunanalysis), [colour fonts](https://learn.microsoft.com/en-us/windows/win32/directwrite/color-fonts), [shrinking while decoding](https://learn.microsoft.com/en-us/windows/win32/api/wincodec/nn-wincodec-iwicbitmapsourcetransform).
- Windows services: [loopback recording](https://learn.microsoft.com/en-us/windows/win32/coreaudio/loopback-recording), [notification listener](https://learn.microsoft.com/en-us/windows/apps/design/shell/tiles-and-notifications/notification-listener), [heap clean-up](https://learn.microsoft.com/en-us/windows/win32/api/heapapi/nf-heapapi-heapsetinformation).

The Rust snippet hasn't been compiled.
