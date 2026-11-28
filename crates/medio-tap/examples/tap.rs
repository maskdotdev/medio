//! Command-line check of the capture engine.
//!
//! ```sh
//! cargo run -p medio-tap --example tap -- list
//! cargo run -p medio-tap --example tap -- permission
//! cargo run -p medio-tap --example tap -- record 5 /tmp/mac.m4a            # entire Mac
//! cargo run -p medio-tap --example tap -- record 5 /tmp/app.wav com.apple.Music
//! ```

#[cfg(target_os = "macos")]
fn main() {
    use medio_tap::{Capture, CaptureOptions, Format, Target};
    use std::time::{Duration, Instant};

    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("list") => {
            for app in medio_tap::list_apps().expect("list apps") {
                let state = if app.playing { "▶" } else { " " };
                println!("{state} {:<28} {:<40} pids {:?}", app.name, app.key, app.pids);
            }
        }
        Some("permission") => println!("{:?}", medio_tap::permission()),
        Some("record") => {
            let seconds: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(5.0);
            let path = std::path::PathBuf::from(args.get(2).cloned().unwrap_or("/tmp/medio-tap.m4a".into()));
            let format = match path.extension().and_then(|e| e.to_str()) {
                Some("wav") => Format::Wav,
                _ => Format::Aac,
            };
            let target = if args.len() > 3 { Target::Apps(args[3..].to_vec()) } else { Target::EntireMac };
            println!("permission: {:?}", medio_tap::permission());
            let capture = Capture::start(CaptureOptions { target, path, format }).expect("start");
            println!("recording at {} Hz", capture.sample_rate());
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
        _ => eprintln!("usage: tap list | permission | record <seconds> <path> [app-key...]"),
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}
