<img src="docs/logo.png" alt="Rusted Islet's logo: a black pill turning to rust" width="96">

# Rusted Islet

A Dynamic Island for Windows, written in Rust. It's a rewrite of [Islet](https://github.com/Prathambist/Islet) that uses far less memory: the island takes about 6 to 12 MB, without touching the graphics card.

![The island opening into the day's artist, a song with its lyrics, the volume, a message, a cat by the fire, and the last screenshots and copied texts](docs/preview.gif)

[docs/ISLET-RUST.md](docs/ISLET-RUST.md) has the plan, what's done so far and what isn't.

## Install

This installs it for you alone, without administrator rights:

```powershell
irm https://raw.githubusercontent.com/Prathambist/RustedIslet/main/install.ps1 | iex
```

It asks first, and refuses a download that isn't signed with the release key. After that the island updates itself; you can turn that off in its settings. To remove it, which keeps your settings:

```powershell
irm https://raw.githubusercontent.com/Prathambist/RustedIslet/main/uninstall.ps1 | iex
```

## What it does

- **Music:** the song, its cover, controls, moving bars and synced lyrics.
- **Clock:** a tiny clock, a clock with the date or the weather, or a circle.
- **Song changes:** another song shows its cover and name for a moment.
- **Volume and brightness:** in the island instead of Windows' own pop-up. While Smooth runs, it shows them instead.
- **Notifications:** they come out of the island with the app's own icon, and wait during Do Not Disturb.
- **Timer:** set it from the open card, or press Focus for 25 minutes of work and 5 of break, four times.
- **Wireless devices:** connecting, disconnecting and low batteries.
- **Place:** hold the island for a second until the screen dims, then drag it along the top, the bottom or into the taskbar. Or right-click it and choose Place. If [Smooth](https://github.com/fursonek/smooth) is your taskbar, the island sits among its pills and comes and goes with them. Where the taskbar has the room, the song has its buttons there instead of its name: back, play or pause, and next.
- **Weather:** on the clock, with a small moving picture of it: a coast, a cat by the fire or dogs in a meadow.
- **The pet:** rest the pointer on it and it wakes, with little hearts. While music plays, a tiny one sits on the song's line and nods to it.
- **Rain warning:** "Rain in about 20 minutes" comes out of the island before it starts, once for each spell.
- **The open clock:** the artist you played most today behind it, or the weather.
- **Listening stats:** what you played, by day, week, month or for all time, with Islet's history brought over.
- **Clipboard history:** the texts you copied, to search and pin. Alt+V opens them from any app, and Alt+S your screenshots; Enter pastes the chosen one.
- **File shelf:** drop files on the island and drag them off later. New screenshots land there too.
- **Just copied:** copy a text or take a screenshot, and a small button pops up beside the island for two minutes. Click it for a small window with two tabs: your screenshots, to open or drag into a chat, and your copied texts, to search and copy again. Each tab has a button to clear it; pinned texts and the screenshot files stay.
- **Themes:** Midnight, Graphite, Album tint, Translucent and Glass.
- **Full-screen apps:** it hides, with a rule for each app.
- **Full-screen player:** the song fills the screen, with its cover, controls and lyrics. It's a separate program that uses the graphics card and only runs while it's showing.
- **Screensaver:** the player comes by itself when you're away for a few minutes while music plays. Neither draws with Performance on Low.

Right-click the island, or its icon beside the clock, for Settings. Ctrl+F there finds any setting, and the dots at the bottom left change the window's colours. They're kept in `%AppData%\RustedIslet\settings.json`, copied from Islet's the first time.

To show lyrics, it sends the song's artist, title, album and length to Better Lyrics and LRCLIB. If the player gives no album cover, it sends the artist and title to Apple's iTunes to find one. You can turn both off in Settings.

If you choose a town for the weather, Open-Meteo gets the name you typed, and then the town's place to about a kilometre every 15 minutes.

Your listening stats, copied texts and shelf stay on this PC. The texts are encrypted for your Windows account, and what password managers copy isn't kept. For songs played without a cover, the stats page asks Apple's iTunes for one, with the artist and title. If you use Islet too, run only one of them, as what Islet counts after the first start isn't brought over.

If a music video's lyrics are early or late, right-click the island and choose Lyrics timing. It's remembered for that song. An installed copy also asks GitHub for a newer version, unless you turn that off too.

## Build and run

You need Windows 11 and [Rust](https://rustup.rs) with the `x86_64-pc-windows-gnu` toolchain.

```powershell
cargo build --release
```
```powershell
.\target\release\rustedislet.exe
```

## Test

```powershell
cargo test
```

The tests save a picture of every shape in `target/pictures`. With the island running, `tools/check.ps1` measures its memory.

## Folders

| Folder | What's in it |
| --- | --- |
| `crates/core` | The rules, without any Windows calls |
| `crates/island` | The island: `draw` is what you see, `watch` is what Windows tells it |
| `crates/settings` | The Settings window, which also installs updates |
| `crates/player` | The full-screen player and screensaver, a program of its own |
| `crates/shared` | What the programs need from Windows |
| `docs` | The plan |
| `tools` | The memory check, and packing a release |

## Release

This needs one thing set up once: a repository secret named `RELEASE_SIGNING_KEY`, holding the same private key that signs Islet's releases.

1. Raise `version` in `Cargo.toml`, run `cargo build` so `Cargo.lock` follows, and commit both.
2. Push a tag with that version, such as `v0.2.0`.

GitHub then tests, builds, signs and publishes it (`.github/workflows/release.yml`). Installed copies find it within an hour.

## Licence

[MIT](LICENSE). The licences of the code built into the programs are in [LICENSES.txt](LICENSES.txt). The album cover in `docs/preview.gif` belongs to its owners and isn't covered by it. The Discord, WhatsApp and Messenger logos are trademarks of Discord Inc. and Meta Platforms, Inc., and only show which app a message came from.
