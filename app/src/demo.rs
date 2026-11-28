//! Scripted apps, recordings and a running take for scenes, headless
//! snapshots and `--demo`. Nothing here touches Core Audio.

use crate::library::{Recording, WAVE_POINTS, FormatTag};
use crate::state::{Mode, Rec, Screen, Session, State};
use medio_tap::{AppSource, PEAKS_PER_SECOND, Permission};
use std::path::PathBuf;

fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

fn noise(i: usize, seed: u32) -> f32 {
    hash(i as u32 ^ seed.wrapping_mul(0x9e37_79b9)) as f32 / u32::MAX as f32
}

/// One live peak of a beat-driven track.
pub fn peak(i: usize, seed: u32) -> f32 {
    let t = i as f32 / PEAKS_PER_SECOND as f32;
    let beat = (t * 2.0).fract();
    let kick = (-beat * 5.0).exp();
    let phrase = 0.6 + 0.4 * (t * 0.31 + seed as f32).sin();
    let n = noise(i, seed);
    (phrase * (0.72 * kick * kick + 0.1 * n * n + 0.05 * n) + 0.002).clamp(0.0, 1.0)
}

/// A whole recording's display waveform: sections, a quiet bridge, a fade.
fn wave(seed: u32) -> Vec<u8> {
    (0..WAVE_POINTS)
        .map(|i| {
            let x = i as f32 / WAVE_POINTS as f32;
            let section = 0.62 + 0.25 * (x * 9.0 + seed as f32 * 1.7).sin() + 0.13 * (x * 31.0 + seed as f32).sin();
            let bridge = if (0.46..0.53).contains(&x) && seed.is_multiple_of(2) { 0.35 } else { 1.0 };
            let fade = (x / 0.02).min(1.0) * ((1.0 - x) / 0.04).min(1.0);
            let level = section * bridge * fade * (0.78 + 0.22 * noise(i, seed));
            (level.clamp(0.0, 1.0) * 255.0) as u8
        })
        .collect()
}

pub fn step(session: &mut Session, wall: f64) {
    let target = (wall.max(0.0) * PEAKS_PER_SECOND) as usize;
    let seed = session.draft.created as u32;
    while session.peaks.len() < target {
        let i = session.peaks.len();
        session.peaks.push(peak(i, seed));
    }
    session.seconds = wall.max(0.0);
    session.flowing = true;
    session.heard = true;
}

fn app(name: &str, key: &str, path: &str, playing: bool) -> AppSource {
    AppSource {
        key: key.into(),
        name: name.into(),
        bundle_id: Some(key.into()),
        app_path: Some(PathBuf::from(path)),
        pids: vec![1],
        playing,
    }
}

pub fn apps() -> Vec<AppSource> {
    vec![
        app("Discord", "com.hnc.Discord", "/Applications/Discord.app", true),
        app("FaceTime", "com.apple.FaceTime", "/System/Applications/FaceTime.app", false),
        app("Fractara", "com.fractara.game.desktop.direct", "/Applications/Fractara.app", true),
        app("Google Chrome", "com.google.Chrome", "/Applications/Google Chrome.app", false),
        app("Music", "com.apple.Music", "/System/Applications/Music.app", true),
        app("Podcasts", "com.apple.podcasts", "/System/Applications/Podcasts.app", false),
        app("QuickTime Player", "com.apple.QuickTimePlayerX", "/System/Applications/QuickTime Player.app", false),
        app("Safari", "com.apple.Safari", "/Applications/Safari.app", false),
        app("TV", "com.apple.TV", "/System/Applications/TV.app", false),
    ]
}

pub fn library(now: i64) -> Vec<Recording> {
    let hour = 3600;
    let day = 86_400;
    let take = |n: u32, title: &str, source: &str, app: Option<&str>, ago: i64, seconds: f64, format: FormatTag| {
        let bytes = crate::state::estimate_bytes(format.into(), 48_000.0, seconds);
        Recording {
            id: format!("demo-{n}"),
            title: title.into(),
            path: crate::library::recordings_dir().join(format!("{n}.m4a")),
            source: source.into(),
            apps: app.map(PathBuf::from).into_iter().collect(),
            created: now - ago,
            seconds,
            bytes,
            format,
            sample_rate: 48_000.0,
            wave: wave(n),
            silent: false,
        }
    };
    vec![
        take(1, "Stage night with the guild", "Discord", Some("/Applications/Discord.app"), 2 * hour, 2538.0, FormatTag::Aac),
        take(2, "Boss theme, final mix", "Fractara", Some("/Applications/Fractara.app"), 5 * hour, 222.0, FormatTag::Alac),
        take(3, "Interview clip", "Podcasts", Some("/System/Applications/Podcasts.app"), day + 3 * hour, 485.0, FormatTag::Aac),
        take(4, "Late night playlist", "Music", Some("/System/Applications/Music.app"), 2 * day, 1450.0, FormatTag::Aac),
        take(5, "Entire Mac", "Entire Mac", None, 3 * day, 48.0, FormatTag::Wav),
        take(6, "Trailer voiceover take 3", "QuickTime Player", Some("/System/Applications/QuickTime Player.app"), 6 * day, 130.0, FormatTag::Wav),
        take(7, "Conference talk", "Safari", Some("/Applications/Safari.app"), 9 * day, 4360.0, FormatTag::Aac),
    ]
}

/// The default scripted world: a few apps playing and a filled library.
pub fn fill(s: &mut State) {
    s.apps = apps();
    s.library = library(s.now);
    s.permission = Permission::Granted;
}

pub fn scene_apps(s: &mut State) {
    s.mode = Mode::Apps;
    s.picked = vec!["com.hnc.Discord".into(), "com.apple.Music".into()];
}

pub fn scene_recording(s: &mut State) {
    scene_apps(s);
    s.picked = vec!["com.hnc.Discord".into()];
    let draft = Recording {
        id: "demo-live".into(),
        title: "Discord".into(),
        path: crate::library::recordings_dir().join("live.m4a"),
        source: "Discord".into(),
        apps: vec![PathBuf::from("/Applications/Discord.app")],
        created: s.now,
        seconds: 0.0,
        bytes: 0,
        format: FormatTag::Aac,
        sample_rate: 48_000.0,
        wave: Vec::new(),
        silent: false,
    };
    let mut session = Session::new(None, draft);
    session.backdate(83.4);
    s.rec = Rec::Recording(session);
}

pub fn scene_library(s: &mut State) {
    s.screen = Screen::Library;
}

pub fn scene_detail(s: &mut State) {
    s.screen = Screen::Detail("demo-2".into());
    s.demo_position = Some(("demo-2".into(), 84.0));
}

pub fn scene_permission(s: &mut State) {
    s.permission = Permission::Denied;
}

pub fn scene_saved(s: &mut State) {
    let id = s.library[0].id.clone();
    s.notify("Saved “Stage night with the guild”", "42:18 · 81.2 MB", Some(id), false);
    if let Some(n) = &mut s.notice {
        n.until = f64::INFINITY;
    }
}

pub fn scene_empty(s: &mut State) {
    s.library.clear();
    s.screen = Screen::Library;
}
