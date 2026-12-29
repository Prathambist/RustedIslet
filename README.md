# Rusted Islet

A Dynamic Island for Windows, written in Rust. It's a rewrite of [Islet](https://github.com/Prathambist/Islet) that uses far less memory: about 8 MB, without touching the graphics card.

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
- **Clock:** a tiny clock, a clock with the date, or a circle.
- **Volume and brightness:** in the island instead of Windows' own pop-up.
- **Notifications:** they come out of the island, and wait during Do Not Disturb.
- **Timer:** set it from the open card.
- **Wireless devices:** connecting, disconnecting and low batteries.
- **Full-screen apps:** it hides, with a rule for each app.

Right-click the island, or its icon beside the clock, for Settings. They're kept in `%AppData%\RustedIslet\settings.json`, copied from Islet's the first time.

To show lyrics, it sends the song's artist, title, album and length to Better Lyrics and LRCLIB. You can turn that off in Settings. An installed copy also asks GitHub for a newer version, unless you turn that off too.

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
| `crates/shared` | What both programs need from Windows |
| `docs` | The plan |
| `tools` | The memory check, and packing a release |

## Release

This needs one thing set up once: a repository secret named `RELEASE_SIGNING_KEY`, holding the same private key that signs Islet's releases.

1. Raise `version` in `Cargo.toml`, run `cargo build` so `Cargo.lock` follows, and commit both.
2. Push a tag with that version, such as `v0.2.0`.

GitHub then tests, builds, signs and publishes it (`.github/workflows/release.yml`). Installed copies find it within an hour.
