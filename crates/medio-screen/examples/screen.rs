//! A command-line check of the screen recorder.
//!
//! ```sh
//! cargo run -p medio-screen --example screen -- displays
//! cargo run -p medio-screen --example screen -- apps
//! cargo run -p medio-screen --example screen -- record 5 /tmp/take.mp4 [h264|hevc|prores|proreshq] [fps] [720|1080|native] [area|app:BUNDLE_ID]
//! cargo run -p medio-screen --example screen -- cut /tmp/take.mp4 /tmp/cut.mp4 1.5-4,6-8.25x4 [fps] [720p|low|25mb]
//! cargo run -p medio-screen --example screen -- cut /tmp/take.wav /tmp/cut.m4a 0-30 - [lossless|aac256] [48k]
//! cargo run -p medio-screen --example screen -- shot [width] [/tmp/shot.ppm]
//! ```
//! A part ending `xRATE` plays at that speed: `x4` four times as fast, `x0.5` half as fast.
//! `area` records only the middle 60% of the display; `app:` only that app's windows, cut to fit them.
//! Recording needs Screen Recording permission for the app that runs this
//! (the terminal).

#[cfg(target_os = "macos")]
fn main() {
    use medio_screen::{CaptureOptions, Codec, Resolution, Target, VideoSettings};
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("displays") => {
            println!("permission: {}", medio_screen::permission());
            for d in medio_screen::displays() {
                println!("{d:?}");
            }
        }
        Some("apps") => {
            for app in medio_screen::windowed_apps().expect("list apps") {
                println!("{:<28} {:<40} {} window(s) on {:?}  {:?}", app.name, app.key, app.windows.len(), app.windows, app.app_path);
            }
        }
        Some("record") => {
            let seconds: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(5.0);
            let path = std::path::PathBuf::from(args.get(2).cloned().unwrap_or("/tmp/medio-screen.mp4".into()));
            // The path given is the one written: the capture never writes over a file, so an old one goes first.
            let _ = std::fs::remove_file(&path);
            let codec = match args.get(3).map(String::as_str) {
                Some("h264") => Codec::H264,
                Some("prores") => Codec::ProRes422,
                Some("proreshq") => Codec::ProRes422Hq,
                _ => Codec::Hevc,
            };
            let fps = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(60);
            let resolution = match args.get(5).map(String::as_str) {
                Some("720") => Resolution::P720,
                Some("1080") => Resolution::P1080,
                _ => Resolution::Native,
            };
            let area = (args.get(6).map(String::as_str) == Some("area")).then_some(medio_screen::Area::MIDDLE);
            let display = medio_screen::displays().into_iter().next().expect("a display");
            let target = match args.get(6).and_then(|a| a.strip_prefix("app:")) {
                Some(id) => Target::Apps { display: display.id, bundle_ids: vec![id.to_owned()], pids: Vec::new() },
                None => Target::Display(display.id),
            };
            let settings = VideoSettings { codec, fps, resolution, ..Default::default() };
            println!("recording {area:?} of {display:?} with {settings:?}, ~{:.1} MB/min", settings.bytes_per_second(&display) * 60.0 / 1e6);
            let capture = medio_screen::Capture::start(CaptureOptions { target, path, settings, area })
                .unwrap_or_else(|e| panic!("{e}"));
            println!("size {:?} at {} fps", capture.size(), capture.fps());
            let started = std::time::Instant::now();
            while started.elapsed().as_secs_f64() < seconds {
                std::thread::sleep(std::time::Duration::from_millis(500));
                let lv = capture.levels();
                println!("{:.1}s frames {} dropped {} peak {:.3} heard {}", lv.seconds, lv.frames, lv.dropped_frames, lv.peak[0].max(lv.peak[1]), lv.heard_signal);
                if let Some(e) = capture.error() {
                    println!("error: {e}");
                    break;
                }
            }
            match capture.stop() {
                Ok(done) => println!(
                    "saved {} · {:.2}s · {}×{} · {} frames ({} dropped) · {} peaks · {} bytes",
                    done.path.display(), done.seconds, done.width, done.height, done.frames, done.dropped_frames, done.peaks.len(),
                    std::fs::metadata(&done.path).map_or(0, |m| m.len())
                ),
                Err(e) => println!("failed: {e}"),
            }
        }
        Some("cut") => {
            // Parts to keep as START-END,START-ENDxRATE in seconds.
            let (from, to) = (std::path::PathBuf::from(&args[1]), std::path::PathBuf::from(&args[2]));
            let parts: Vec<medio_screen::Part> = args[3]
                .split(',')
                .filter_map(|p| p.split_once('-'))
                .map(|(a, b)| {
                    let (b, rate) = b.split_once('x').map_or((b, 1.0), |(b, r)| (b, r.parse().unwrap()));
                    medio_screen::Part { start: a.parse().unwrap(), end: b.parse().unwrap(), rate }
                })
                .collect();
            // Smaller as 720p, low (or medium, high) or 25mb; a sound as lossless or aac256 (or
            // another rate), at 48k.
            let mut shrink = medio_screen::Shrink::default();
            for word in args.iter().skip(5).map(|w| w.to_ascii_lowercase()) {
                match word.as_str() {
                    "high" => shrink.quality = Some(medio_screen::Quality::High),
                    "medium" => shrink.quality = Some(medio_screen::Quality::Medium),
                    "low" => shrink.quality = Some(medio_screen::Quality::Low),
                    "lossless" => shrink.sound = Some(medio_screen::Sound::Lossless),
                    w if w.starts_with("aac") => shrink.sound = w.trim_start_matches("aac").parse().ok().map(medio_screen::Sound::Aac),
                    w if w.ends_with('k') => shrink.rate = w.trim_end_matches('k').parse::<f64>().ok().map(|k| (k * 1000.0) as u32),
                    w if w.ends_with('p') => shrink.height = w.trim_end_matches('p').parse().ok(),
                    w if w.ends_with("mb") => shrink.under = w.trim_end_matches("mb").parse::<u64>().ok().map(|m| m * 1_000_000),
                    w => eprintln!("ignoring {w}"),
                }
            }
            let how = medio_screen::Reencode { fps: args.get(4).and_then(|f| f.parse().ok()), shrink, ..Default::default() };
            let _ = std::fs::remove_file(&to);
            let started = std::time::Instant::now();
            match medio_screen::cut(&from, &to, &parts, how, |p| println!("{:.0}%", p * 100.0)) {
                Ok(made) => println!(
                    "cut to {} · {:.3}s · {} bytes in {:.2}s · {:?}",
                    to.display(), made.seconds, std::fs::metadata(&to).map_or(0, |m| m.len()), started.elapsed().as_secs_f64(), made.plan
                ),
                Err(e) => println!("failed: {e}"),
            }
        }
        Some("shot") => {
            // A picture of the main display, as Screen › Area shows it; with a path, kept as a PPM.
            if !medio_screen::permission() {
                return eprintln!("no Screen Recording permission for this terminal");
            }
            let Some(display) = medio_screen::displays().into_iter().next() else { return eprintln!("no display") };
            let width = args.get(1).and_then(|w| w.parse().ok()).unwrap_or(1600);
            for _ in 0..3 {
                let started = std::time::Instant::now();
                match medio_screen::snapshot(display.id, width) {
                    Ok(frame) => {
                        println!("{} × {} of {} in {:.0} ms", frame.width, frame.height, display.name, started.elapsed().as_secs_f64() * 1000.0);
                        if let Some(path) = args.get(2) {
                            let mut ppm = format!("P6 {} {} 255\n", frame.width, frame.height).into_bytes();
                            ppm.extend(frame.rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]));
                            std::fs::write(path, ppm).expect("write the picture");
                        }
                    }
                    Err(e) => println!("failed: {e}"),
                }
            }
        }
        _ => eprintln!("usage: screen displays | record SECONDS PATH [codec] [fps] [res] [area|app:BUNDLE_ID] | cut FROM TO START-END[xRATE],... [fps|-] [720p|low|25mb|lossless|aac256|48k] | shot [width] [path.ppm]"),
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}
