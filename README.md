# Rusted Islet

A Dynamic Island for Windows, written in Rust. It's a rewrite of [Islet](https://github.com/Prathambist/Islet) that uses far less memory: the island takes about 8 MB, without touching the graphics card.

![The island opening into the weather, a song with its lyrics, the volume and a message](docs/preview.gif)

It's still being built. [docs/ISLET-RUST.md](docs/ISLET-RUST.md) has the plan and what's done so far.
## Install

Once there's a release, this installs it for you alone, without administrator rights:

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
- **Volume and brightness:** in the island instead of Windows' own pop-up.
- **Notifications:** they come out of the island, and wait during Do Not Disturb.
- **Timer:** set it from the open card.
- **Wireless devices:** connecting, disconnecting and low batteries.
- **Place:** hold the island for a second, then drag it along the top, the bottom or into the taskbar.
- **Weather:** on the clock, with a small moving picture of it.
- **The open clock:** the artist you played most today behind it, or the weather.
- **Listening stats:** what you played, by day, week, month or for all time, with Islet's history brought over.
- **Clipboard history:** the texts you copied, to search and pin.
- **File shelf:** drop files on the island and drag them off later. New screenshots land there too.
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
