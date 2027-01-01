---
name: rusted-islet
description: How to build, test, look at, review and release Rusted Islet (this repository, a Dynamic Island for Windows in Rust), with its code style and what must not be touched. Use it for any work on this project - changing or reviewing island or Settings code, adding a shape, setting, theme or page, fixing a bug, checking how something looks, comparing with the old C# app Islet, briefing Codex or another agent, or preparing a release - even for small changes.
---

# Rusted Islet

A Rust rewrite of the C# app Islet. The point of it is to stay small: no graphics card, little memory, and no processor time at rest. The owner also runs it every day on this PC.

## Don't disturb

- **The owner's running island and data.** Don't stop `rustedislet.exe` unless you started that one, and don't write to `%AppData%\RustedIslet`, `%AppData%\Islet` or `%LocalAppData%\RustedIslet`. Stats and copied texts there can't be made again.
- **Give anything you run its own data:** set `RUSTEDISLET_DATA` to a new, empty folder. It covers files only: "Start when you sign in" still changes the real registry, and a message to the island reaches the real one.
- **`C:\dynamicis\MusicIsland` is Islet, for reference.** Read it, never edit it. If it isn't there, say so instead of guessing how Islet did something.
- **Git:** don't commit, push or tag unless the owner asks for it in that task. A pushed `v*` tag publishes a release that installed copies fetch by themselves.

## Where things go

| Folder | What's in it |
| --- | --- |
| `crates/core` | Rules, without any Windows calls, so they can be tested. Put logic here |
| `crates/island` | The island: `draw` is what you see, `watch` is what Windows tells it, `main.rs` the message loop |
| `crates/settings` | The Settings window and the updater |
| `crates/player` | The full-screen player and screensaver: the only program that may use the graphics card |
| `crates/shared` | What the programs need from Windows, and the messages between them |

`docs/ISLET-RUST.md` is the plan. Section 8 says what each step built, what was measured and what nobody has checked. It's long, so search it rather than reading it all. Add a short, factual note there when a step changes.

Often needed together:

- **A setting:** `settings.rs` (read it, with Islet's name and values), `pages.rs` (offer it), then where it's used. A test fails if the island ignores a row in `pages.rs`. Unknown settings in the file are kept, never dropped.
- **A shape:** `Surface` in `state.rs`, `dock.rs` for the taskbar, `draw/surfaces.rs`, and every `match` on `Surface`. Name each case, as a catch-all arm would hide the next new one.

## Build and test

The toolchain is `x86_64-pc-windows-gnu`. A full build of the island takes a minute or two; one crate takes seconds.

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets
cargo build -p settings
```

Clippy has to be free of warnings, as the release workflow refuses them. Ignored tests need real devices, sound, the internet or real data, so run one by name only when it's about your change.

## Look at it

Passing tests don't show that something looks right. Look at the pictures.

- **The island:** `cargo test -p island` saves shapes to `target/pictures`. Open the ones you changed, and add yours if it isn't among them.
- **The Settings window:** build it, then
  `powershell -ExecutionPolicy Bypass -File .claude/skills/rusted-islet/scripts/settings-shot.ps1 -Out shot.png -Page Music -Palette Sky`
  It uses its own empty data, and closes only the window it opened. Check a dark and a light palette.
- **The full-screen player:** `cargo test -p player` saves it to `target/pictures` as `.bmp`. It covers the whole screen when it runs, so ask the owner before starting it.
- **Movement:** `rustedislet.exe --demo 6` opens and closes by itself and prints how smooth it was. `--demo 20 drag` carries it around. It can run beside the real island.
- **Memory:** `tools/check.ps1` measures the running island, which is the installed one unless the owner has closed it. The limit is 15 MB, with no graphics files loaded.

## Style

- Don't run `cargo fmt`: the code isn't laid out its way, and the whole diff would be noise.
- Smallest change that fully works, using what's there. No new dependency, thread or timer without a reason worth telling the owner.
- Nothing may wake the processor while the island is at rest. A timer has to end by itself.
- Comments are short, plain English and say why. Every `unsafe` block has a true `// SAFETY:` comment. Known limits are marked `// shortcut: <limit>, <when to fix it>`.
- Text the owner sees is plain too: short, no jargon, British spelling ("colour").
- The mouse goes straight through fully transparent pixels, so an unseen hover area needs `0x0100_0000`.
- In the Settings window, use Windows' own controls drawn over, so the keyboard and screen readers keep working. Don't hold a `RefCell` borrow across a call to Windows, which may call right back.
- Git's "LF will be replaced by CRLF" warnings are harmless.

## Working with Codex

Claude leads: it writes the brief, Codex builds in its own worktree, and Claude checks before anything reaches the owner's folder.

1. A worktree starts from the last commit, so uncommitted work is missing there. Tell the owner, and agree how to handle it.
2. The brief names the goal, the files, the matching places in Islet, what not to touch, and the checks to report. Point to this file by its full path, as an uncommitted one isn't in the worktree either.
3. Only one agent at a time edits `crates/island/src/main.rs` or `crates/settings/src/window.rs`.
4. Review the diff line by line, run the tests and clippy yourself, and look at the pictures. A report isn't proof.
5. Tell the owner what you changed or turned down.

## Release

Only when asked. Raise `version` in `Cargo.toml`, run `cargo build` so `Cargo.lock` follows, commit both, then push a tag with that version. GitHub tests, builds, signs and publishes it.

## Before you say it's done

Report what the tests and clippy really said, what you looked at, and what you couldn't check. This PC has only Intel graphics, so anything about NVIDIA laptops or Rocket League needs the owner to try it.
