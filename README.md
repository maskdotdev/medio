<p align="center">
  <img src="assets/Medio-1024.png" width="128" alt="Medio's icon: an M drawn with waveform bars">
</p>

<h1 align="center">Medio</h1>

<p align="center">
  A personal media tool for macOS. Version 1 records what your Mac plays,<br>
  from every app or only the ones you pick.
</p>

![Recording Discord: a live waveform, left and right meters, and the timer](docs/screenshots/recording.png)

## What it does

- **Records the whole Mac or chosen apps.** Pick Entire Mac, or switch to Apps and choose any mix of what's running. Apps making sound show a live "Playing" badge.
- **Shows the sound as it records.** A scrolling waveform, left and right meters, the elapsed time and the file's size as it grows. It tells you when it has heard only silence.
- **Starts from anywhere.** ⌥⌘R starts and stops a recording from any app, and the menu-bar item shows the elapsed time.
- **Saves AAC, Apple Lossless or WAV.** AAC at 256 kbps is the smallest; Apple Lossless and WAV keep 24-bit audio.
- **Keeps a library.** Takes are grouped by day, each with its waveform, length, format and size. Play one in place, or drag it into Finder, Mail or Messages.
- **Gives each take its own page.** Scrub the waveform, skip 15 seconds, rename it in place (the file is renamed too), show it in Finder or move it to the Trash.

| Picking apps | Library |
| --- | --- |
| ![Two apps picked out of everything running, with the ones playing marked](docs/screenshots/apps.png) | ![Takes grouped by day, each with its waveform, length, format and size](docs/screenshots/library.png) |
| **A take** | **Light mode** |
| ![One take: a waveform to scrub, playback controls, and the file's format, sample rate, size and location](docs/screenshots/detail.png) | ![The Record screen in light mode, set to record the entire Mac](docs/screenshots/record-light.png) |

## Requirements

- macOS 14.4 or later. Medio records through Core Audio process taps.
- Rust. `rust-toolchain.toml` pins the version, and rustup installs it on the first build.

## Build and run

```sh
cargo run -p medio     # a development build, run from the terminal
scripts/bundle.sh      # builds Medio.app, signs it and installs it to ~/Applications
```

Use the bundled app for real recordings. macOS asks for the System Audio Recording permission per app, and a binary started from a terminal falls under the terminal's permission instead. The first time you record, macOS asks you to allow Medio; you can change it later under System Settings › Privacy & Security › System Audio Recording.

`bundle.sh` signs with your first Apple Development certificate when you have one, so macOS remembers the permission across rebuilds. Without one it signs ad hoc, and macOS asks again after every rebuild. Set `MEDIO_SIGN_IDENTITY` to choose the identity, pass `--no-install` to build without installing, or `--debug` to bundle a debug build.

## Where things go

- Recordings: `~/Music/Medio`, each named for when it started and what it recorded.
- Titles and waveforms: `~/Library/Application Support/Medio/library.json`.

## Keyboard

| Keys | Does |
| --- | --- |
| ⌥⌘R | Start or stop recording, from any app |
| ⌘R | Start or stop recording |
| ⌘1, ⌘2 | Go to Record, Library |
| ⇧⌘B | Show or hide the sidebar |

On a take's page:

| Keys | Does |
| --- | --- |
| Space | Play or pause |
| ←, → | Back or forward 5 seconds |
| Return | Rename |
| ⌘⌫ | Move to the Trash |
| Esc | Back to the library |

## Project layout

- `app/`: the Medio app, built with [Rune](https://github.com/anomalyco/rune) and its `rune-kit` controls.
- `crates/medio-tap/`: the capture engine. Core Audio process taps for the whole Mac or chosen apps, encoding, and waveform peaks. Its example is a command-line check: `cargo run -p medio-tap --example tap -- list` lists apps, and `examples/tap.rs` shows the rest.
- `scripts/bundle.sh`: builds, signs and installs Medio.app.
- `scripts/make-icon.py`: draws the icon (needs Pillow).

## Development

Debug builds take Rune's headless flags, so a screen renders without opening a window:

```sh
cargo build -p medio
target/debug/medio --scene library --snap library.png --settle --size 1080x720 --scale 2 --theme dark
target/debug/medio --scene detail --script scripts/qa/rename.json --tree tree.json --at 2.4
```

The scenes with sample data are `record`, `apps`, `recording`, `library`, `detail`, `permission`, `saved` and `empty`. Release builds ignore these flags and open the app.

`cargo test` runs the unit tests.

## License

[MIT](LICENSE)
