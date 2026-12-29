# Rusted Islet

A Dynamic Island for Windows, written in Rust. It's a rewrite of [Islet](https://github.com/Prathambist/Islet) that uses far less memory: about 8 MB, without touching the graphics card.

It's still being built. [docs/ISLET-RUST.md](docs/ISLET-RUST.md) has the plan and what's done so far.

## What it does

- **Music:** the song, its cover, controls, moving bars and synced lyrics.
- **Clock:** a tiny clock, a clock with the date, or a circle.
- **Volume and brightness:** in the island instead of Windows' own pop-up.
- **Notifications:** they come out of the island, and wait during Do Not Disturb.
- **Timer:** set it from the open card.
- **Wireless devices:** connecting, disconnecting and low batteries.
- **Full-screen apps:** it hides, with a rule for each app.

Settings are in `%AppData%\RustedIslet\settings.json`, copied from Islet's the first time.

To show lyrics, it sends the song's artist, title, album and length to Better Lyrics and LRCLIB. Setting `LookUpOnline` to `false` turns that off.

## Build and run

You need Windows 11 and [Rust](https://rustup.rs) with the `x86_64-pc-windows-gnu` toolchain.

```powershell
cargo run --release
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
| `docs` | The plan |
| `tools` | The memory check |
