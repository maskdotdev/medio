//! Command-line check of the capture engine.
//!
//! ```sh
//! cargo run -p medio-tap --example tap -- list
//! cargo run -p medio-tap --example tap -- permission
//! cargo run -p medio-tap --example tap -- record 5 /tmp/mac.m4a            # entire Mac
//! cargo run -p medio-tap --example tap -- record 5 /tmp/app.wav com.apple.Music
//! cargo run -p medio-tap --example tap -- record 5 /tmp/hi.wav --depth 32 --rate 96000 --mono
//! cargo run -p medio-tap --example tap -- record 5 /tmp/lo.m4a --kbps 128
//! cargo run -p medio-tap --example tap -- inputs
//! cargo run -p medio-tap --example tap -- record 5 /tmp/mic.m4a --mic           # the Mac's input
//! cargo run -p medio-tap --example tap -- record 5 /tmp/mic.wav --mic BuiltInMicrophoneDevice
//! cargo run -p medio-tap --example tap -- listen 5 [uid]                       # levels, no file
//! ```
//!
//! Run from a terminal, the microphone is asked for in the terminal's name.
//!
//! A `.caf`-less `.m4a` path records AAC unless `--lossless` is given.

#[cfg(target_os = "macos")]
fn main() {
    use medio_tap::{AudioSettings, Capture, CaptureOptions, Channels, Depth, Format, Target};
    use std::time::{Duration, Instant};

    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("list") => {
            for app in medio_tap::list_apps().expect("list apps") {
                let state = if app.playing { "▶" } else { " " };
                println!("{state} {:<28} {:<40} pids {:?}", app.name, app.key, app.pids);
            }
        }
        Some("inputs") => {
            for input in medio_tap::list_inputs().expect("list inputs") {
                let state = if input.default { "*" } else { " " };
                let bluetooth = if input.bluetooth { " · Bluetooth" } else { "" };
                println!("{state} {:<36} {:<48} {} ch{bluetooth}", input.name, input.uid, input.channels);
            }
        }
        Some("permission") => {
            println!("system audio {:?}, microphone {:?}", medio_tap::permission(), medio_tap::mic_permission())
        }
        Some("record") => {
            let seconds: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(5.0);
            let path = std::path::PathBuf::from(args.get(2).cloned().unwrap_or("/tmp/medio-tap.m4a".into()));
            // The path given is the one written: the capture never writes over a file, so an old one goes first.
            let _ = std::fs::remove_file(&path);
            let mut audio = AudioSettings {
                format: match path.extension().and_then(|e| e.to_str()) {
                    Some("wav") => Format::Wav,
                    _ => Format::Aac,
                },
                ..AudioSettings::default()
            };
            let mut keys = Vec::new();
            let mut mic = None;
            let mut rest = args.iter().skip(3).peekable();
            while let Some(arg) = rest.next() {
                let mut value = || rest.next().and_then(|v| v.parse::<u32>().ok()).expect("a number");
                match arg.as_str() {
                    "--lossless" => audio.format = Format::Alac,
                    "--mono" => audio.channels = Channels::Mono,
                    "--mic" => mic = Some(rest.next_if(|v| !v.starts_with("--")).cloned()),
                    "--kbps" => audio.kbps = value(),
                    "--rate" => audio.rate = Some(value()),
                    "--depth" => {
                        audio.depth = match value() {
                            16 => Depth::Bits16,
                            32 => Depth::Float32,
                            _ => Depth::Bits24,
                        }
                    }
                    key => keys.push(key.to_owned()),
                }
            }
            let target = match mic {
                Some(uid) => Target::Microphone(uid),
                None if keys.is_empty() => Target::EntireMac,
                None => Target::Apps(keys),
            };
            match target {
                Target::Microphone(_) => println!("permission: {:?}", medio_tap::mic_permission()),
                _ => println!("permission: {:?}", medio_tap::permission()),
            }
            let capture = Capture::start(CaptureOptions { target, path, audio }).expect("start");
            println!("recording at {} Hz into {}", capture.sample_rate(), audio.summary(capture.sample_rate()));
            let started = Instant::now();
            while started.elapsed().as_secs_f64() < seconds {
                std::thread::sleep(Duration::from_millis(250));
                let levels = capture.levels();
                println!(
                    "{:5.2}s  L {:.3}  R {:.3}  flowing {}  heard {}  dropped {}",
                    levels.seconds, levels.peak[0], levels.peak[1], levels.flowing, levels.heard_signal,
                    levels.dropped_frames
                );
            }
            let finished = capture.stop().expect("stop");
            println!(
                "wrote {} ({:.2}s, {} peaks, heard {}, dropped {})",
                finished.path.display(),
                finished.seconds,
                finished.peaks.len(),
                finished.heard_signal,
                finished.dropped_frames
            );
        }
        Some("listen") => {
            let seconds: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(5.0);
            let monitor = medio_tap::Monitor::start(args.get(2).map(String::as_str)).expect("start");
            let (start, mut peaks) = (Instant::now(), Vec::new());
            while start.elapsed().as_secs_f64() < seconds {
                std::thread::sleep(Duration::from_millis(200));
                monitor.take_peaks(&mut peaks);
                let level = medio_tap::display_level(monitor.levels().peak[0]);
                println!("{:<40} {}", "#".repeat((level * 40.0) as usize), peaks.len());
                if let Some(e) = monitor.error() {
                    println!("stopped: {e}");
                    break;
                }
            }
            println!("heard {:.2}s, {} peaks", monitor.levels().seconds, peaks.len());
        }
        _ => eprintln!("usage: tap list | inputs | permission | listen <seconds> [uid] | record <seconds> <path> [--lossless] [--kbps N] [--depth 16|24|32] [--rate HZ] [--mono] [--mic [uid] | app-key...]"),
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}
