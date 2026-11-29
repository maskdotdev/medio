//! A command-line check of the screen recorder.
//!
//! ```sh
//! cargo run -p medio-screen --example screen -- displays
//! cargo run -p medio-screen --example screen -- apps
//! cargo run -p medio-screen --example screen -- record 5 /tmp/take.mp4 [h264|hevc|prores|proreshq] [fps] [720|1080|native] [area|app:BUNDLE_ID]
//! cargo run -p medio-screen --example screen -- cut /tmp/take.mp4 /tmp/cut.mp4 1.5-4,6-8.25
//! ```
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
            // Parts to keep as START-END,START-END in seconds.
            let (from, to) = (std::path::PathBuf::from(&args[1]), std::path::PathBuf::from(&args[2]));
            let keep: Vec<(f64, f64)> = args[3].split(',').filter_map(|p| p.split_once('-')).map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap())).collect();
            let _ = std::fs::remove_file(&to);
            let started = std::time::Instant::now();
            match medio_screen::cut(&from, &to, &keep, |p| println!("{:.0}%", p * 100.0)) {
                Ok(seconds) => println!("cut to {} · {seconds:.3}s · {} bytes in {:.2}s", to.display(), std::fs::metadata(&to).map_or(0, |m| m.len()), started.elapsed().as_secs_f64()),
                Err(e) => println!("failed: {e}"),
            }
        }
        _ => eprintln!("usage: screen displays | record SECONDS PATH [codec] [fps] [res] [area|app:BUNDLE_ID] | cut FROM TO START-END,..."),
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}
