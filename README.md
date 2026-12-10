<p align="center">
  <img src="assets/Medio-1024.png" width="128" alt="Medio's icon: an M drawn with waveform bars">
</p>

<h1 align="center">Medio</h1>

<p align="center">
  A personal media tool for macOS. It records what your Mac plays, a microphone, or the screen,<br>
  from every app or only the ones you pick.
</p>

![Recording Discord: a live waveform, left and right meters, and the timer](docs/screenshots/recording.png)

## What it does

- **Records sound or the screen.** Audio records what the Mac plays, or a microphone; Screen records a display with its sound. Switch between them in the toolbar.
- **Records the whole Mac or chosen apps.** Pick Entire Mac (or Entire Screen, on the display you choose), or switch to Apps and choose any mix of what's running. Apps making sound show a live "Playing" badge.
- **Records a microphone.** Audio › Microphone records the built-in microphone, a USB microphone, a headset or an audio interface, and none of what the Mac plays. It follows the input chosen in System Settings › Sound, or the one you pick, and takes the first two inputs of an interface as left and right. A mono microphone is recorded on both sides. If the microphone is unplugged during a take, the recording stops and keeps what it heard. Before a take, the panel shows what the microphone hears as a scrolling waveform. The microphone is open only while that panel is in view. A Bluetooth headset isn't heard until you record, because hearing its microphone drops what it plays to call quality.
- **Records part of the screen.** Screen › Area records a rectangle you draw, move and resize on a picture of the display as it is, taken again every second and with Medio's own window left out as the recording leaves it out, and remembers it for each display. A screen recording of apps is cut to fit their windows, and picking an app on another display switches to it.
- **Lets you tune the quality.** Audio: AAC at 128–320 kbps, Apple Lossless at 16 or 24-bit, WAV at 16-bit, 24-bit or 32-bit float; the Mac's own sample rate or 44.1, 48 or 96 kHz, stereo or mono. Screen: H.264, HEVC or ProRes 422 (or 422 HQ), native size down to 720p, 24–120 fps, four quality levels, and whether to show the pointer, rings around clicks and the sound. The popover shows how much space a minute takes.
- **Shows what it's recording.** A scrolling waveform, left and right meters with peak hold and peak readouts, the elapsed time and the file's size as it grows; a screen recording also shows its live picture. It tells you when it has heard only silence, when the sound drops out, and when the encoder is dropping frames.
- **Starts from anywhere.** ⌥⌘R (or a shortcut of your own) starts and stops a recording from any app, and the menu-bar item shows the elapsed time. If something stands in the way, such as no app picked or no permission yet, the menus offer the fix instead of a Start that does nothing.
- **Has a Settings window.** ⌘, sets where recordings go, the global shortcut, and whether Medio opens at login.
- **Keeps a library.** Takes are grouped by day, each with its waveform or first frame, length, format and size. Play one in place, right-click it for more, or drag it into Finder, Mail or Messages.
- **Gives each take its own page.** Watch or scrub it, skip 15 seconds, rename it in place (the file is renamed too), copy it or its path (Copy Path, ⌥⌘C, for a terminal or another app's Open), show it in Finder or move it to the Trash, with Undo.
- **Trims a take.** Trim (⌘T) turns the scrubber into a bar with yellow handles at each end: drag them, or press I and O at the playhead. To choose a part, press X (or Cut…) and click where it starts and where it ends, or drag across it. Then press ⌫ to cut it out, or pick a speed for it from Speed, 0.5× to 8× (with nothing chosen, Speed sets the whole take). Playback skips what's cut and plays each part at its speed. ⌘Z steps back. Save as New Take puts a "… Trimmed" copy beside the original; Replace moves the original to the Trash, where ⌘Z brings it back. Cuts are instant, with nothing encoded again, and land on the exact frame or sample. A take with a part at another speed is encoded again when saved, in its own codec, frame rate and sound format, with the sound kept at its pitch. It works the same on a sound, by its waveform. For a screen recording, Size makes it smaller as it's saved, with or without cuts: 1080p, 720p or 480p with its shape kept, High, Medium or Low quality, or a file that fits under 50, 25 or 10 MB, for which Medio chooses the resolution and bit rate (H.264 at up to 30 fps) and encodes it again if it comes out over. A ProRes take made smaller becomes H.264 with AAC sound. For a sound, Size writes it again as Apple Lossless, with every sample kept in about half the room of a WAV and at the same bit depth (24 bits for 32-bit float); as Apple Lossless at 48 kHz, for a take recorded faster; or as AAC at 320, 256, 192 or 128 kbps, which is far smaller. Each choice shows about how big the file will be. An AAC take is offered only lower rates. A sound made smaller is saved as .m4a.

| Picking apps | Library |
| --- | --- |
| ![Two apps picked out of everything running, with the ones playing marked](docs/screenshots/apps.png) | ![Takes grouped by day, each with its waveform, length, format and size](docs/screenshots/library.png) |
| **A take** | **Light mode** |
| ![One take: a waveform to scrub, playback controls, and the file's format, sample rate, size and location](docs/screenshots/detail.png) | ![The Record screen in light mode, set to record the entire Mac](docs/screenshots/record-light.png) |

## Requirements

- macOS 14.4 or later. Medio records sound through Core Audio process taps, a microphone straight from its Core Audio device, and the screen through ScreenCaptureKit. Rings around clicks need macOS 15.
- Rust. `rust-toolchain.toml` pins the version, and rustup installs it on the first build.

## Build and run

```sh
cargo run -p medio     # a development build, run from the terminal
scripts/bundle.sh      # builds Medio.app, signs it and installs it to ~/Applications
```

Use the bundled app for real recordings. macOS asks for recording permission per app, and a binary started from a terminal falls under the terminal's permission instead. The first time you record, macOS asks you to allow Medio; you can change it later under System Settings › Privacy & Security › Screen & System Audio Recording. Recording a microphone needs its own permission: Medio asks the first time you press Record with Microphone chosen, and you can change it under Privacy & Security › Microphone.

`bundle.sh` signs with your first Apple Development certificate when you have one, so macOS remembers the permission across rebuilds. Without one it signs ad hoc, and macOS asks again after every rebuild. Set `MEDIO_SIGN_IDENTITY` to choose the identity, pass `--no-install` to build without installing, or `--debug` to bundle a debug build.

## Where things go

- Sound recordings: `~/Music/Medio`; screen recordings: `~/Movies/Medio`. Each is named for when it started and what it recorded.
- Quality settings: `~/Library/Application Support/Medio/prefs.json`.
- Titles and waveforms: `~/Library/Application Support/Medio/library.json`.

## Keyboard

| Keys | Does |
| --- | --- |
| ⌥⌘R | Start or stop recording, from any app (change it in Settings) |
| ⌘R | Start or stop recording, when there's no global shortcut |
| ⌘1, ⌘2 | Go to Record, Library |
| ⌘F | Search the library |
| ⌃⌘S | Show or hide the sidebar |
| ⌘, | Settings |
| ⌘Z | Undo Move to Trash |

On a take's page:

| Keys | Does |
| --- | --- |
| Space | Play or pause |
| ←, → | Back or forward 5 seconds |
| ⇧←, ⇧→ | Back or forward 15 seconds |
| Return | Rename |
| ⌘C | Copy the file |
| ⌥⌘C | Copy its path (also on a take's row in the library) |
| ⇧⌘R | Show in Finder |
| ⌘⌫ | Move to the Trash |
| ⌘T | Trim |
| ⌘[, Esc | Back to the library |

While trimming:

| Keys | Does |
| --- | --- |
| I, O | Start or end at the playhead |
| X | Mark a part: click where it starts, then where it ends |
| Return, while marking | Mark at the playhead |
| ⌫ | Cut out the part marked or dragged across |
| [, ] | Play the part slower or faster (the whole take, with none chosen) |
| ⌘Z | Step back |
| Space | Play what's kept, at its speeds |
| Return | Save as New Take |
| Esc | Stop marking, or cancel |

## Project layout

- `app/`: the Medio app, built with [Rune](https://github.com/anomalyco/rune) and its `rune-kit` controls.
- `crates/medio-tap/`: the sound capture engine. Core Audio process taps for the whole Mac or chosen apps, a microphone's input, encoding, and waveform peaks. Its example is a command-line check: `cargo run -p medio-tap --example tap -- list` lists apps, `-- inputs` lists microphones, and `examples/tap.rs` shows the rest.
- `crates/medio-screen/`: the screen capture engine. ScreenCaptureKit for a display or chosen apps' windows, with their sound, encoded by AVAssetWriter. `cargo run -p medio-screen --example screen -- displays` lists displays; `examples/screen.rs` shows the rest.
- `scripts/bundle.sh`: builds, signs and installs Medio.app.
- `scripts/make-icon.py`: draws the icon (needs Pillow).

## Development

Debug builds take Rune's headless flags, so a screen renders without opening a window:

```sh
cargo build -p medio
target/debug/medio --scene library --snap library.png --settle --size 1080x720 --scale 2 --theme dark
target/debug/medio --scene detail --script scripts/qa/rename.json --tree tree.json --at 2.4
```

The scenes with sample data are `record`, `apps`, `recording`, `library`, `library-search`, `library-no-match`, `detail`, `permission`, `saved`, `last-take`, `stopped`, `stopped-take`, `stopped-detail`, `trashed`, `empty`, `blocked-apps`, `quality`, `screen`, `display-gone`, `screen-apps`, `screen-apps-away`, `screen-apps-gone`, `screen-recording`, `quality-screen`, `video-detail`, `library-recording`, `library-narrow`, `detail-narrow`, `record-narrow`, `mic`, `mic-narrow`, `mic-missing`, `mic-permission` and `mic-recording`. `--window settings` renders the Settings window instead. `target/debug/medio --list-scenes` lists them all. Release builds ignore these flags and open the app.

To click through a scene in a window, add `--demo`, as in `target/debug/medio --demo --scene kept-stage`. With `--demo`, Medio uses sample data, records nothing, and writes neither the Library's index nor the preferences. A scene without `--demo` or a snapshot isn't supported.

`cargo test` runs the unit tests.

## License

[MIT](LICENSE)
