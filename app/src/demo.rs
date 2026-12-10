//! Scripted apps, recordings and a running take for scenes, headless
//! snapshots and `--demo`. Nothing here touches Core Audio.

use crate::library::{Recording, Video, WAVE_POINTS};
use crate::prefs::Kind;
use crate::state::{Mode, Rec, Screen, Session, State};
use medio_screen::{Codec, Display, WindowFrame, WindowedApp};
use medio_tap::{AppSource, AudioSettings, Depth, Format, InputDevice, PEAKS_PER_SECOND, Permission};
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

/// One peak of someone talking into a microphone: syllables in phrases, a breath between them,
/// and the room's hiss under it all.
pub fn voice(i: usize) -> f32 {
    let t = i as f32 / PEAKS_PER_SECOND as f32;
    let n = noise(i, 11);
    // Levels in dBFS, as a microphone meters them: hiss near −50, a stressed syllable near −8.
    let hiss = -52.0 + 4.0 * noise(i, 7);
    let phrase = t % 4.6;
    let db = if phrase > 3.4 {
        hiss
    } else {
        let syllable = (phrase * 4.1 + 0.4 * (t * 0.9).sin()).fract();
        let shape = (syllable * std::f32::consts::PI).sin().powf(2.2);
        // Words carry more or less weight, and the end of a phrase trails off.
        let word = 0.35 + 0.65 * noise((t * 2.0) as usize, 23);
        let trail = (1.0 - (phrase / 3.4).powi(4) * 0.5).max(0.0);
        hiss.max(-50.0 + 44.0 * shape * word * trail + 4.0 * n)
    };
    10f32.powf(db / 20.0).clamp(0.0, 1.0)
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
    // A screen take with its sound off hears nothing, as the real one does; nor does one whose
    // encoder has taken none of its sound, since the meters show what the file has.
    let mute = session.draft.video.is_some_and(|v| !v.sound) || (session.sounds.1 > 0 && session.sounds.0 == 0);
    while session.peaks.len() < target {
        let i = session.peaks.len();
        session.peaks.push(if mute { 0.0 } else { peak(i, seed) });
    }
    session.seconds = wall.max(0.0);
    session.flowing = true;
    session.heard = !mute;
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

/// How a demo take was encoded.
#[derive(Clone, Copy)]
enum Enc {
    Audio(Format),
    Screen(Codec, u32, u32, u32),
}

pub fn library(now: i64) -> Vec<Recording> {
    let hour = 3600;
    let day = 86_400;
    let take = |n: u32, title: &str, source: &str, app: Option<&str>, ago: i64, seconds: f64, enc: Enc| {
        let (format, audio, video, dir, ext) = match enc {
            Enc::Audio(format) => {
                let audio = AudioSettings { format, depth: Depth::Bits24, ..AudioSettings::default() };
                (format, Some(audio), None, crate::library::recordings_dir(), format.extension())
            }
            Enc::Screen(codec, width, height, fps) => (
                Format::Aac,
                None,
                Some(Video { codec, width, height, fps, sound: true, dropped: 0, sound_gaps: 0, sounds: None }),
                crate::library::movies_dir(),
                codec.extension(),
            ),
        };
        let per_second = match (&audio, &video) {
            (Some(a), _) => a.bytes_per_second(48_000.0),
            (_, Some(v)) => (v.width as f64 * v.height as f64 * v.fps as f64 * 0.06) / 8.0,
            _ => 0.0,
        };
        // An untitled take is named the way the app names one: source and start time. Its file is
        // named for its title, as the app names a take's file (`library::fresh_path`).
        let title = if title.is_empty() { format!("{source}, {}", crate::format::title_stamp(now - ago, now)) } else { title.to_owned() };
        let file = format!("{}.{ext}", title.replace(['/', ':'], "-"));
        Recording {
            id: format!("demo-{n}"),
            title,
            path: dir.join(file),
            source: source.into(),
            mic: false,
            apps: app.map(PathBuf::from).into_iter().collect(),
            created: now - ago,
            seconds,
            bytes: (per_second * seconds) as u64,
            format,
            sample_rate: 48_000.0,
            audio,
            video,
            wave: wave(n),
            silent: false,
            stopped: None,
            file: None,
            disk: None,
            may_not_play: false,
            renamed: 0,
            gone: None,
        }
    };
    vec![
        take(1, "Stage night with the guild", "Discord", Some("/Applications/Discord.app"), 2 * hour, 2538.0, Enc::Audio(Format::Aac)),
        take(8, "Onboarding walkthrough", "Screen Recording", None, 3 * hour, 194.0, Enc::Screen(Codec::Hevc, 3024, 1964, 60)),
        take(2, "Boss theme, final mix", "Fractara", Some("/Applications/Fractara.app"), 5 * hour, 222.0, Enc::Audio(Format::Alac)),
        take(3, "Interview clip", "Podcasts", Some("/System/Applications/Podcasts.app"), day + 3 * hour, 485.0, Enc::Audio(Format::Aac)),
        take(4, "Late night playlist", "Music", Some("/System/Applications/Music.app"), 2 * day, 1450.0, Enc::Audio(Format::Aac)),
        take(5, "", "Entire Mac", None, 3 * day, 48.0, Enc::Audio(Format::Wav)),
        take(6, "Trailer voiceover take 3", "QuickTime Player", Some("/System/Applications/QuickTime Player.app"), 6 * day, 130.0, Enc::Audio(Format::Wav)),
        take(7, "Conference talk", "Safari", Some("/Applications/Safari.app"), 9 * day, 4360.0, Enc::Audio(Format::Aac)),
    ]
}

pub fn displays() -> Vec<Display> {
    vec![
        Display { id: 1, name: "Built-in Retina Display".into(), width: 3024, height: 1964, refresh: 120.0, main: true, frame: [0.0, 0.0, 1512.0, 982.0] },
        Display { id: 2, name: "Studio Display".into(), width: 5120, height: 2880, refresh: 60.0, main: false, frame: [1512.0, -458.0, 2560.0, 1440.0] },
    ]
}

/// `windows` lists each window: the display it's on, its frame in points in the desktop
/// arrangement, and how far back it is, 0 the frontmost.
fn window(name: &str, key: &str, path: &str, windows: &[(u32, [i32; 4], u32)]) -> WindowedApp {
    WindowedApp {
        key: key.into(),
        name: name.into(),
        bundle_id: Some(key.into()),
        pid: 1,
        app_path: Some(PathBuf::from(path)),
        windows: windows.iter().map(|w| w.0).collect(),
        frames: windows.iter().map(|&(_, [x, y, w, h], depth)| WindowFrame { x, y, w, h, depth }).collect(),
    }
}

pub fn windows() -> Vec<WindowedApp> {
    vec![
        window("Finder", "com.apple.finder", "/System/Library/CoreServices/Finder.app", &[(1, [180, 560, 560, 360], 3), (1, [960, 80, 500, 340], 7)]),
        window("Google Chrome", "com.google.Chrome", "/Applications/Google Chrome.app", &[(1, [80, 70, 900, 640], 2), (1, [1000, 520, 470, 400], 5), (2, [2700, -200, 1260, 980], 4)]),
        window("Keynote", "com.apple.iWork.Keynote", "/Applications/Keynote.app", &[(2, [1720, -360, 1500, 1000], 1)]),
        window("Safari", "com.apple.Safari", "/Applications/Safari.app", &[(1, [620, 150, 820, 620], 0)]),
        window("Xcode", "com.apple.dt.Xcode", "/Applications/Xcode.app", &[(1, [40, 52, 1120, 800], 6), (1, [300, 200, 900, 640], 8), (1, [520, 300, 860, 600], 9), (1, [700, 120, 760, 520], 10)]),
    ]
}

/// The Mac's microphone (its input in Sound settings), a USB one and a two-input interface.
pub fn inputs() -> Vec<InputDevice> {
    let input = |uid: &str, name: &str, channels: u32, default: bool| InputDevice { uid: uid.into(), name: name.into(), channels, default, bluetooth: false };
    vec![
        input("BuiltInMicrophoneDevice", "MacBook Pro Microphone", 1, true),
        input("demo-usb-mic", "Shure MV7+", 1, false),
        input("demo-interface", "Scarlett 2i2 USB", 2, false),
    ]
}

/// The default scripted world: a few apps playing, two displays, three microphones and a filled
/// library.
pub fn fill(s: &mut State) {
    s.apps = apps();
    s.inputs = inputs();
    s.mic_permission = Permission::Granted;
    s.library = library(s.now);
    // The index on disk lists them all, where they are.
    s.on_disk = Some(crate::library::listing(&s.library));
    s.permission = Permission::Granted;
    s.screen_allowed = Some(true);
    s.displays = displays();
    s.windows = windows();
}

pub fn scene_apps(s: &mut State) {
    s.mode = Mode::Apps;
    s.picked = vec!["com.hnc.Discord".into(), "com.apple.Music".into()];
}

fn live(s: &mut State, draft: Recording, seconds: f64) {
    let mut session = Session::new(None, draft);
    session.backdate(seconds);
    s.rec = Rec::Recording(session);
}

fn audio_draft(s: &State) -> Recording {
    Recording {
        id: "demo-live".into(),
        title: "Discord, Nov 27 at 19:26".into(),
        path: crate::library::recordings_dir().join("live.m4a"),
        source: "Discord".into(),
        mic: false,
        apps: vec![PathBuf::from("/Applications/Discord.app")],
        created: s.now,
        seconds: 0.0,
        bytes: 0,
        format: Format::Aac,
        sample_rate: 48_000.0,
        audio: Some(s.prefs.audio),
        video: None,
        wave: Vec::new(),
        silent: false,
        stopped: None,
        file: None,
        disk: None,
        may_not_play: false,
        renamed: 0,
        gone: None,
    }
}

pub fn scene_recording(s: &mut State) {
    scene_apps(s);
    s.picked = vec!["com.hnc.Discord".into()];
    let draft = audio_draft(s);
    live(s, draft, 83.4);
}

pub fn scene_library(s: &mut State) {
    s.screen = Screen::Library;
}

/// Library searched: only the takes whose title, source or app matches.
pub fn scene_library_search(s: &mut State) {
    s.screen = Screen::Library;
    s.search = rune::TextEdit::new("night");
}

/// Library scoped to screen recordings, with a search nothing matches.
pub fn scene_library_no_match(s: &mut State) {
    s.screen = Screen::Library;
    s.filter = crate::state::Filter::Screen;
    s.search = rune::TextEdit::new("podcast");
}

/// Library while a take runs: the toolbar shows it and offers Stop.
pub fn scene_library_recording(s: &mut State) {
    scene_recording(s);
    s.screen = Screen::Library;
}

/// Library while a stopped take is still being written: the toolbar says so, with no Stop.
pub fn scene_library_saving(s: &mut State) {
    scene_library(s);
    s.rec = crate::state::Rec::Stopping("Discord".into());
}

/// ⌘Q mid-take: "Stop recording and quit?" over the Library.
pub fn scene_quit_ask(s: &mut State) {
    scene_library_recording(s);
    s.quit_ask = true;
}

/// The widest sidebar in the narrowest window: the page at its tightest.
pub fn scene_library_narrow(s: &mut State) {
    s.screen = Screen::Library;
    s.sidebar.set_width(360.0);
}

pub fn scene_detail_narrow(s: &mut State) {
    scene_detail(s);
    s.sidebar.set_width(360.0);
}

pub fn scene_record_narrow(s: &mut State) {
    scene_apps(s);
    s.sidebar.set_width(360.0);
}

/// Audio › Microphone at rest, following the Mac's input.
pub fn scene_mic(s: &mut State) {
    s.mode = Mode::Mic;
}

/// Microphone in a narrow window: the picker takes a row of its own under the switch.
pub fn scene_mic_narrow(s: &mut State) {
    scene_mic(s);
    s.prefs.mic = Some("demo-interface".into());
    s.sidebar.set_width(360.0);
}

/// Microphone with the one chosen unplugged: never a quiet switch to another.
pub fn scene_mic_missing(s: &mut State) {
    scene_mic(s);
    s.prefs.mic = Some("demo-gone".into());
}

/// Microphone that macOS was told not to allow.
pub fn scene_mic_permission(s: &mut State) {
    scene_mic(s);
    s.mic_permission = Permission::Denied;
}

/// A take of the Mac's microphone running.
pub fn scene_mic_recording(s: &mut State) {
    scene_mic(s);
    let draft = Recording {
        title: "MacBook Pro Microphone, Nov 27 at 19:26".into(),
        source: "MacBook Pro Microphone".into(),
        mic: true,
        apps: Vec::new(),
        ..audio_draft(s)
    };
    live(s, draft, 42.0);
}

pub fn scene_detail(s: &mut State) {
    s.screen = Screen::Detail("demo-2".into());
    s.demo_position = Some(("demo-2".into(), 84.0));
}

/// A screen recording being trimmed: its start and end in, a part cut from the middle, another
/// chosen to cut, the playhead in it.
pub fn scene_trim(s: &mut State) {
    trimming(s, "demo-8", 130.0, |t| {
        t.edit.set_start(12.0);
        t.edit.set_end(181.5);
        t.edit.cut(58.0, 84.0);
        t.chosen = Some((118.0, 141.0));
    });
}

/// Marking a part to cut: where it starts marked, the pointer over where it would end.
pub fn scene_trim_marking(s: &mut State) {
    trimming(s, "demo-8", 100.0, |t| {
        t.edit.set_start(12.0);
        t.edit.set_end(181.5);
        t.edit.cut(58.0, 84.0);
        t.marking = Some(Some(100.0));
        t.over = Some(132.0);
    });
}

/// A trim with a part sped up, and the part after it chosen and slowed down: tinted, each with
/// its speed, the Speed button saying the chosen part's.
pub fn scene_trim_speed(s: &mut State) {
    trimming(s, "demo-8", 100.0, |t| {
        t.edit.set_start(12.0);
        t.edit.set_end(181.5);
        t.edit.cut(58.0, 84.0);
        t.edit.set_speed(30.0, 58.0, 4.0);
        t.edit.set_speed(120.0, 150.0, 0.5);
        t.chosen = Some((120.0, 150.0));
    });
}

/// A trim made smaller: a part cut, the picture at 720p and Low quality, the Size button and the
/// status saying so.
pub fn scene_trim_size(s: &mut State) {
    trimming(s, "demo-8", 100.0, |t| {
        t.edit.set_start(12.0);
        t.edit.set_end(181.5);
        t.edit.cut(58.0, 84.0);
        t.edit.shrink = crate::trim::Shrink { height: Some(720), quality: Some(medio_screen::Quality::Low), ..Default::default() };
    });
}

/// A trim made to fit under 25 MB, a part sped up: the picture smaller and at 30 fps.
pub fn scene_trim_under(s: &mut State) {
    trimming(s, "demo-8", 100.0, |t| {
        t.edit.set_start(12.0);
        t.edit.set_end(181.5);
        t.edit.set_speed(30.0, 58.0, 4.0);
        t.edit.shrink = crate::trim::Shrink { under: Some(25_000_000), ..Default::default() };
    });
}

/// A tall recording, of a window narrower than it's high, being trimmed: where the window is
/// wide, its facts go beside the player and the picture takes the height they'd take under it.
pub fn scene_trim_tall(s: &mut State) {
    scene_trim(s);
    tall(s);
}

/// The tall recording's page, not trimming.
pub fn scene_video_tall(s: &mut State) {
    scene_video_detail(s);
    tall(s);
}

fn tall(s: &mut State) {
    if let Some(v) = s.library.iter_mut().find(|r| r.id == "demo-8").and_then(|r| r.video.as_mut()) {
        (v.width, v.height) = (572, 1050);
    }
}

/// A sound being trimmed, by its waveform: its start in, and a part cut.
pub fn scene_trim_audio(s: &mut State) {
    trimming(s, "demo-2", 84.0, |t| {
        t.edit.set_start(6.5);
        t.edit.cut(40.0, 58.0);
    });
}

/// A song made smaller as it's trimmed: Apple Lossless written as AAC at 256 kbps, the Size
/// button and the status saying so.
pub fn scene_trim_sound_size(s: &mut State) {
    trimming(s, "demo-2", 84.0, |t| {
        t.edit.set_start(6.5);
        t.edit.shrink = crate::trim::Shrink { sound: Some(medio_screen::Sound::Aac(256)), ..Default::default() };
    });
}

/// A trim being saved as a new take: its buttons wait, and it says how far it is.
pub fn scene_trim_saving(s: &mut State) {
    scene_trim(s);
    if let Some(t) = &mut s.trim {
        t.chosen = None;
        t.saving = Some((0.42, false));
    }
}

fn trimming(s: &mut State, id: &str, at: f64, f: impl FnOnce(&mut crate::trim::Trim)) {
    s.screen = Screen::Detail(id.into());
    s.demo_position = Some((id.into(), at));
    let Some(seconds) = s.library.iter().find(|r| r.id == id).map(|r| r.seconds) else { return };
    let mut t = crate::trim::Trim::new(id, seconds);
    f(&mut t);
    s.trim = Some(t);
}

/// Takes whose files can't be had: one saved on a disk that isn't connected, one moved in Finder,
/// one Medio isn't allowed to read and one in a folder macOS keeps Medio out of. Their rows say so,
/// and in Play's place is each one's way on.
pub fn scene_library_away(s: &mut State) {
    s.screen = Screen::Library;
    use crate::library::Gone::{Blocked, Missing, Offline, Unread};
    for (id, gone) in [("demo-2", Offline), ("demo-8", Missing), ("demo-3", Unread), ("demo-4", Blocked)] {
        if let Some(r) = s.library.iter_mut().find(|r| r.id == id) {
            r.gone = Some(gone);
        }
    }
    // Kept out where macOS guards a folder, as a blocked file is.
    if let Some(r) = s.library.iter_mut().find(|r| r.id == "demo-4") {
        r.path = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join("Documents/Recordings").join(r.path.file_name().unwrap_or_default());
    }
}

/// A take's page whose file was moved in Finder: where the player would be, what's wrong, and
/// Locate or Remove.
pub fn scene_detail_away(s: &mut State) {
    scene_detail(s);
    s.demo_position = None;
    if let Some(r) = s.library.iter_mut().find(|r| r.id == "demo-2") {
        r.gone = Some(crate::library::Gone::Missing);
    }
}

/// An audio take's page after Locate picked a file its size with no tag: Medio asks.
pub fn scene_locate_unproven(s: &mut State) {
    scene_detail_away(s);
    let path = s.library.iter().find(|r| r.id == "demo-2").and_then(|r| r.path.parent().map(|d| d.join("Untitled copy.m4a")));
    if let Some(path) = path {
        s.ask_use("demo-2", path, crate::library::Stamp::demo(), false);
    }
}

/// An audio take's page after Locate picked a file Medio couldn't read: a toast says so, under
/// the panel and the facts.
pub fn scene_locate_refused(s: &mut State) {
    scene_detail_away(s);
    s.refused("demo-2", crate::library::Refused::Unread("Medio couldn’t read that file’s details. Check its permissions in Finder’s Get Info.".to_owned()));
}

/// An audio take's page after Locate picked another take's file: refused, with Choose Another….
pub fn scene_locate_other(s: &mut State) {
    scene_detail_away(s);
    let theirs = s.library.iter().find(|r| r.id == "demo-1").map(|r| r.path.clone());
    if let Some(why) = theirs.and_then(|path| s.owned_by_another("demo-2", &path)) {
        s.refused("demo-2", crate::library::Refused::Other(why));
    }
}

/// An audio take's page after Locate picked a file the user said was its, on a disk that keeps
/// no tag and can't be told apart: Medio says it can't keep it.
pub fn scene_locate_unkept(s: &mut State) {
    scene_detail_away(s);
    s.refused("demo-2", crate::library::Refused::Unkept);
}

/// A take's page whose file Medio isn't allowed to read: not called missing.
pub fn scene_detail_unread(s: &mut State) {
    scene_detail(s);
    s.demo_position = None;
    if let Some(r) = s.library.iter_mut().find(|r| r.id == "demo-2") {
        r.gone = Some(crate::library::Gone::Unread);
    }
}

/// A take's page whose file macOS doesn't let Medio open (Privacy & Security › Files & Folders).
pub fn scene_detail_blocked(s: &mut State) {
    scene_detail(s);
    s.demo_position = None;
    if let Some(r) = s.library.iter_mut().find(|r| r.id == "demo-2") {
        r.gone = Some(crate::library::Gone::Blocked);
        r.path = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join("Documents/Recordings").join(r.path.file_name().unwrap_or_default());
    }
}

/// A take's page whose disk, a share, isn't answering: Check Again leads, and says it still
/// isn't.
pub fn scene_detail_quiet(s: &mut State) {
    scene_detail(s);
    s.demo_position = None;
    quiet(s, "demo-2");
}

/// The same, where the launch found a copy of the take in the recordings folder, kept back as the
/// share isn't read yet: Use Copy, named by that folder, stands beside Check Again. Pressed, the
/// copy is checked as the take's, and plays.
pub fn scene_detail_quiet_copy(s: &mut State) {
    let copy = library(s.now).into_iter().find(|r| r.id == "demo-2");
    scene_detail_quiet(s);
    s.deferred = vec![PathBuf::from("/Volumes/Studio Share/Medio")];
    s.copies = copy.into_iter().collect();
}

/// The same, where the share answers at 4 s: the page plays, as when the 2 s look finds it.
pub fn scene_detail_quiet_answers(s: &mut State) {
    scene_detail_quiet(s);
    s.demo_later = Some((4.0, |s| {
        if let Some(i) = s.library.iter().position(|r| r.id == "demo-2") {
            let_in(s, i);
        }
    }));
}

/// Two takes on a share that isn't answering, in the Library: their rows say so, and in Play's
/// place is Check Again.
pub fn scene_library_quiet(s: &mut State) {
    s.screen = Screen::Library;
    quiet(s, "demo-2");
    quiet(s, "demo-5");
}

/// The launch showed the Library without "Studio Share", which hadn't answered: its two takes
/// say their disk isn't responding, and the Library says it's still checking the share. At 3 s
/// the share is read: its takes are back, and one the index had lost is added back.
pub fn scene_library_still_reading(s: &mut State) {
    scene_library_quiet(s);
    s.deferred = vec![PathBuf::from("/Volumes/Studio Share/Medio")];
    s.demo_later = Some((3.0, share_read));
}

/// The same with nothing else in the Library: the empty page says the share is still being
/// checked, under its words. At 3 s it's read, and what it holds is listed.
pub fn scene_library_still_reading_empty(s: &mut State) {
    s.screen = Screen::Library;
    s.library.clear();
    s.deferred = vec![PathBuf::from("/Volumes/Studio Share/Medio")];
    s.demo_later = Some((3.0, |s| {
        let folder = PathBuf::from("/Volumes/Studio Share/Medio");
        let takes: Vec<Recording> = library(s.now).into_iter().filter(|r| r.id == "demo-2" || r.id == "demo-5").map(|r| Recording { path: folder.join(r.path.file_name().unwrap_or_default()), ..r }).collect();
        let part = crate::library::Part { folder, recovered: takes.iter().map(|r| r.id.clone()).collect(), found: takes, ..Default::default() };
        s.engine.post().send(crate::engine::Msg::Answered(part));
    }));
}

/// The empty Library still checking two shares with long names, said whole in two lines under
/// its buttons, then counted over the rows, where one line can't hold them. At 3 s both are read,
/// and hold nothing: a search typed meanwhile goes with its field.
pub fn scene_library_still_reading_long(s: &mut State) {
    s.screen = Screen::Library;
    s.library.clear();
    let shares = ["/Volumes/Field Recorder Backup Drive/Medio", "/Volumes/Studio Share Archive 2026/Medio"];
    s.deferred = shares.iter().map(PathBuf::from).collect();
    s.demo_later = Some((3.0, |s| {
        for folder in ["/Volumes/Field Recorder Backup Drive/Medio", "/Volumes/Studio Share Archive 2026/Medio"] {
            let part = crate::library::Part { folder: PathBuf::from(folder), ..Default::default() };
            s.engine.post().send(crate::engine::Msg::Answered(part));
        }
    }));
}

/// "Studio Share" read, as a launch reads a folder after it showed the Library.
fn share_read(s: &mut State) {
    let folder = PathBuf::from("/Volumes/Studio Share/Medio");
    let listed = s.library.iter().filter(|r| r.path.starts_with(&folder)).map(|r| (r.path.clone(), Recording { gone: None, ..r.clone() })).collect();
    let lost = s.library.iter().find(|r| r.id == "demo-5").map(|r| Recording { id: "demo-lost".into(), title: "Rehearsal, take 3".into(), path: folder.join("Rehearsal, take 3.m4a"), created: r.created - 600, gone: None, ..r.clone() });
    let part = crate::library::Part { folder, listed, found: lost.into_iter().collect(), recovered: vec!["demo-lost".into()], ..Default::default() };
    s.engine.post().send(crate::engine::Msg::Answered(part));
}

/// The take's file on "Studio Share", whose disk isn't answering.
fn quiet(s: &mut State, id: &str) {
    if let Some(r) = s.library.iter_mut().find(|r| r.id == id) {
        let name = r.path.file_name().map(PathBuf::from).unwrap_or_default();
        (r.path, r.gone) = (PathBuf::from("/Volumes/Studio Share/Medio").join(name), Some(crate::library::Gone::Quiet));
    }
}

/// A movie's page whose disk isn't connected.
pub fn scene_video_away(s: &mut State) {
    scene_video_detail(s);
    s.demo_position = None;
    if let Some(r) = s.library.iter_mut().find(|r| r.id == "demo-8") {
        r.gone = Some(crate::library::Gone::Offline);
    }
}

pub fn scene_video_detail(s: &mut State) {
    s.screen = Screen::Detail("demo-8".into());
    s.demo_position = Some(("demo-8".into(), 41.0));
}

pub fn scene_permission(s: &mut State) {
    s.permission = Permission::Denied;
}

/// A take saved while Library shows: a notice says where it went.
pub fn scene_saved(s: &mut State) {
    // As a take lands while Library shows: no notice, its new row lights instead.
    s.screen = Screen::Library;
    let take = s.library.remove(0);
    s.saved(take);
}

/// The Record page right after a take: its card sits where the scope was.
pub fn scene_last_take(s: &mut State) {
    scene_apps(s);
    s.last_take = Some(s.library[0].id.clone());
}

/// The same card once its file has been moved in Finder: Locate in Play's place, the rest away.
pub fn scene_last_take_away(s: &mut State) {
    scene_last_take(s);
    s.library[0].gone = Some(crate::library::Gone::Missing);
}

/// Record's last-recording card whose file is where it was saved, but Medio can't read it.
pub fn scene_last_take_unread(s: &mut State) {
    scene_last_take(s);
    s.library[0].gone = Some(crate::library::Gone::Unread);
}

/// A take cut short by a capture error while Library shows: the alert stays, the row is marked.
pub fn scene_stopped(s: &mut State) {
    s.screen = Screen::Library;
    s.library[0].stopped = Some("Discord’s audio ended".into());
    let take = s.library.remove(0);
    s.saved(take);
}

/// The same, its file moved away since: the strip offers Locate…, not Show in Finder.
pub fn scene_stopped_away(s: &mut State) {
    scene_stopped(s);
    let id = s.last_take.clone();
    if let Some(r) = s.library.iter_mut().find(|r| Some(&r.id) == id.as_ref()) {
        r.gone = Some(crate::library::Gone::Missing);
    }
    s.restate_stopped();
    s.notice = None;
}

/// A take saved, but left in its stage, as Stop leaves one it can't move out (here, the disk is
/// full): its card says where, and the toast over it, raised a moment later as Stop raises it,
/// says why and offers Move Again.
pub fn scene_kept_stage(s: &mut State) {
    scene_apps(s);
    let path = s.library[0].path.clone();
    let staged = path.parent().map(|dir| dir.join(".Medio recording 4242 k3f9q2")).zip(path.file_name()).map(|(stage, name)| stage.join(name));
    let Some(staged) = staged else { return };
    s.library[0].path = staged;
    s.last_take = Some(s.library[0].id.clone());
    s.demo_later = Some((0.8, |s| {
        let (id, path) = (s.library[0].id.clone(), s.library[0].path.clone());
        s.kept_in_stage(&id, &path, &std::io::Error::from_raw_os_error(libc::ENOSPC));
    }));
}

/// The same with Entire Mac chosen, where a short window's card keeps its full form, with Move
/// Again in its row.
pub fn scene_kept_stage_mac(s: &mut State) {
    scene_kept_stage(s);
    s.mode = Mode::EntireMac;
}

/// The same, with Move Again on its way, as on a disk that copies the take out whole: the card's
/// button and the toast's say "Moving…", turning.
pub fn scene_kept_moving(s: &mut State) {
    scene_kept_stage(s);
    s.moving.push((s.library[0].id.clone(), s.clock));
}

/// The same, where Move Again fails again, as the disk is still full: the toast says so, on
/// the take's page and over the full card too.
pub fn scene_kept_stuck(s: &mut State) {
    scene_kept_stage(s);
    s.demo_stuck = Some(None);
}

/// The same, where Move Again finds the take's file gone from its temporary folder.
pub fn scene_kept_lost(s: &mut State) {
    scene_kept_stage(s);
    // Named as Medio names a take renamed before it stopped, as its toast names it.
    let named = s.library[0].path.with_file_name(format!("{}.m4a", s.library[0].title));
    s.library[0].path = named;
    s.demo_stuck = Some(Some(crate::library::Gone::Missing));
}

/// The same, where Move Again finds macOS doesn't let Medio open the take's temporary folder now:
/// its toast keeps Open System Settings, over the full card too, until it's closed or Medio can
/// open the take.
pub fn scene_kept_blocked(s: &mut State) {
    scene_kept_stage(s);
    s.demo_stuck = Some(Some(crate::library::Gone::Blocked));
}

/// The same, as access is given in System Settings: at 5 s Medio can open the take, and the
/// toast says so in place, with Move Again, since the take is still in its temporary folder.
pub fn scene_kept_blocked_let_in(s: &mut State) {
    scene_kept_blocked(s);
    s.demo_later = Some((0.8, |s| {
        let (id, path) = (s.library[0].id.clone(), s.library[0].path.clone());
        s.kept_in_stage(&id, &path, &std::io::Error::from_raw_os_error(libc::ENOSPC));
        s.demo_later = Some((5.0, |s| let_in(s, 0)));
    }));
}

/// The same, where another file was put in the take's place in its temporary folder: Move Again
/// moves that one out to the take's name, finds it isn't the take, and can't put it back.
pub fn scene_kept_displaced(s: &mut State) {
    scene_kept_lost(s);
    s.demo_displaced = true;
}

/// The take's own page, with Move Again on its way.
pub fn scene_kept_moving_detail(s: &mut State) {
    scene_kept_moving(s);
    s.screen = Screen::Detail(s.library[0].id.clone());
}

/// Launch after Medio quit while recording: the take it left, moved out and listed.
pub fn scene_recovered(s: &mut State) {
    scene_apps(s);
    let r = &s.library[0];
    let from = r.path.parent().map(|dir| dir.join(".Medio recording 4242 k3f9q2")).unwrap_or_default();
    let back = crate::library::Recovered { from, to: r.path.clone(), file: 0, seconds: Some(r.seconds), tag: None, entry: None, id: Some(r.id.clone()), unmoved: None, unsure: false, stage: None, saved: false };
    s.unfinished(&[back]);
}

/// The same, where macOS doesn't let Medio open the folder the take was moved out to: listed,
/// but found, not recovered, with the way to let Medio in.
pub fn scene_recovered_blocked(s: &mut State) {
    scene_apps(s);
    s.library[0].gone = Some(crate::library::Gone::Blocked);
    let r = &s.library[0];
    let from = r.path.parent().map(|dir| dir.join(".Medio recording 4242 k3f9q2")).unwrap_or_default();
    let back = crate::library::Recovered { from, to: r.path.clone(), file: 0, seconds: Some(r.seconds), tag: None, entry: None, id: Some(r.id.clone()), unmoved: None, unsure: false, stage: None, saved: false };
    s.unfinished(&[back]);
}

/// The same, where it's the file's own permissions that keep Medio out: its toast's Show in
/// Finder shows it for its Get Info, and leaves the toast up.
pub fn scene_recovered_unread(s: &mut State) {
    scene_apps(s);
    s.library[0].gone = Some(crate::library::Gone::Unread);
    let r = &s.library[0];
    let from = r.path.parent().map(|dir| dir.join(".Medio recording 4242 k3f9q2")).unwrap_or_default();
    let back = crate::library::Recovered { from, to: r.path.clone(), file: 0, seconds: Some(r.seconds), tag: None, entry: None, id: Some(r.id.clone()), unmoved: None, unsure: false, stage: None, saved: true };
    s.unfinished(&[back]);
}

/// The same for two listed takes macOS keeps Medio out of, one Stop had saved: found, with Open
/// System Settings first, until they can be opened or it's dismissed.
pub fn scene_recovered_blocked_several(s: &mut State) {
    scene_apps(s);
    let mut backs = Vec::new();
    for (i, saved) in [(0, false), (1, true)] {
        // Named by their titles, as a take renamed before it stopped is, so the help names them.
        let r = &mut s.library[i];
        r.gone = Some(crate::library::Gone::Blocked);
        let ext = r.path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        r.path = r.path.with_file_name(format!("{}.{ext}", r.title));
        let r = &s.library[i];
        let from = r.path.parent().map(|dir| dir.join(format!(".Medio recording 424{i} k3f9q2"))).unwrap_or_default();
        backs.push(crate::library::Recovered { from, to: r.path.clone(), file: 0, seconds: Some(r.seconds), tag: None, entry: None, id: Some(r.id.clone()), unmoved: None, unsure: false, stage: None, saved });
    }
    s.unfinished(&backs);
}

/// The same, as access is given in System Settings: at 2 s Medio can open one of them, and the
/// word on them says so of the other alone; at 4 s the other, and it says access is restored, in
/// place, and goes 4 s after.
pub fn scene_recovered_blocked_let_in(s: &mut State) {
    scene_recovered_blocked_several(s);
    s.demo_later = Some((2.0, |s| {
        let_in(s, 0);
        s.demo_later = Some((4.0, |s| let_in(s, 1)));
    }));
}

/// Medio can open the take at `i` now: said as the check every 2 s says it, by its message.
fn let_in(s: &mut State, i: usize) {
    let r = &s.library[i];
    s.engine.post().send(crate::engine::Msg::Rechecked(r.id.clone(), r.path.clone(), r.gone, None, None));
}

/// The same for one take: at 2 s Medio can open it, and the word on it says access is restored.
pub fn scene_recovered_blocked_let_in_one(s: &mut State) {
    scene_recovered_blocked(s);
    s.demo_later = Some((2.0, |s| let_in(s, 0)));
}

/// The same, where what it left may not play: named "(incomplete)", unlisted, shown in Finder.
pub fn scene_recovered_incomplete(s: &mut State) {
    scene_apps(s);
    let dir = crate::library::movies_dir();
    let to = dir.join("Screen Recording, Nov 28 at 09:14 (incomplete).mov");
    s.unfinished(&[crate::library::Recovered { from: dir.join(".Medio recording 4242 k3f9q2"), to, file: 0, seconds: None, tag: None, entry: None, id: None, unmoved: None, unsure: false, stage: None, saved: false }]);
}

/// The same, where the file its stage's record names has another number (a copy put back from a
/// backup, say), on a disk that keeps no tags: moved out, unlisted, and said as unconfirmed.
pub fn scene_recovered_unsure(s: &mut State) {
    scene_apps(s);
    let dir = crate::library::recordings_dir();
    let to = dir.join("Discord, Nov 28 at 09:14.m4a");
    s.unfinished(&[crate::library::Recovered { from: dir.join(".Medio recording 4242 k3f9q2"), to, file: 0, seconds: Some(61.0), tag: None, entry: None, id: None, unmoved: None, unsure: true, stage: None, saved: false }]);
}

/// The same, then a take that wouldn't start: its alert leads, and the recovery's waits behind it,
/// back once that's dismissed.
pub fn scene_recovered_then_failed(s: &mut State) {
    scene_recovered_incomplete(s);
    s.screen = Screen::Library;
    s.demo_later = Some((0.5, |s| {
        let f = crate::engine::Failure { words: "macOS wouldn’t start the screen recording. Try again, or quit and reopen Medio.".into(), system: None };
        s.alert_failure(crate::state::START_FAILED, &f, None);
    }));
}

/// A start that failed, its alert standing, as two shares the launch showed the Library without
/// are read in turn, each holding an incomplete recording the Library can't list: the second
/// joins the first under the alert, "Kept 2 incomplete recordings", its Show in Finder showing
/// both, never the first's lost.
pub fn scene_recovered_two_shares(s: &mut State) {
    scene_apps(s);
    s.screen = Screen::Library;
    s.deferred = vec![PathBuf::from("/Volumes/Studio Share/Medio"), PathBuf::from("/Volumes/Field Recorder/Medio")];
    s.demo_later = Some((0.5, |s| {
        let f = crate::engine::Failure { words: "macOS wouldn’t start the screen recording. Try again, or quit and reopen Medio.".into(), system: None };
        s.alert_failure(crate::state::START_FAILED, &f, None);
        s.demo_later = Some((1.5, |s| {
            share_kept(s, "/Volumes/Studio Share/Medio", "Discord, Nov 28 at 09:14 (incomplete).m4a");
            s.demo_later = Some((3.0, |s| share_kept(s, "/Volumes/Field Recorder/Medio", "Entire Mac, Nov 28 at 09:31 (incomplete).m4a")));
        }));
    }));
}

/// A share read after the launch showed the Library, with an incomplete recording it kept.
fn share_kept(s: &mut State, folder: &str, name: &str) {
    let folder = PathBuf::from(folder);
    let kept = crate::library::Recovered { from: folder.join(".Medio recording 4242 k3f9q2"), to: folder.join(name), file: 0, seconds: None, tag: None, entry: None, id: None, unmoved: None, unsure: false, stage: None, saved: false };
    let part = crate::library::Part { folder, unfinished: vec![kept], ..Default::default() };
    s.engine.post().send(crate::engine::Msg::Answered(part));
}

/// Launch with a take Stop saved but couldn't move out, still in its stage, whose file no longer
/// plays, and which couldn't be moved out again: its page says it may not play, not that it does.
pub fn scene_kept_doubtful(s: &mut State) {
    scene_apps(s);
    let r = &s.library[0];
    let Some(stage) = r.path.parent().map(|dir| dir.join(".Medio recording 4242 k3f9q2")) else { return };
    let to = stage.join(r.path.file_name().unwrap_or_default());
    let id = r.id.clone();
    s.library[0].path = to.clone();
    let kept = crate::library::Recovered { from: to.clone(), to, file: 0, seconds: None, tag: Some(id.clone()), entry: None, id: Some(id.clone()), unmoved: Some((std::io::ErrorKind::StorageFull, "No space left on device".into())), unsure: false, stage: None, saved: false };
    s.unfinished(&[kept]);
    s.screen = Screen::Detail(id);
}

/// The same with three takes left, one of which may not play.
pub fn scene_recovered_several(s: &mut State) {
    scene_apps(s);
    let dir = crate::library::recordings_dir();
    let back = |name: &str, seconds: Option<f64>| crate::library::Recovered { from: dir.join(".Medio recording 4242 k3f9q2"), to: dir.join(name), file: 0, seconds, tag: None, entry: None, id: None, unmoved: None, unsure: false, stage: None, saved: false };
    s.unfinished(&[back("Discord, Nov 28 at 09:14.m4a", Some(61.0)), back("Safari, Nov 28 at 09:20.m4a", Some(12.0)), back("Entire Mac, Nov 28 at 09:31 (incomplete).m4a", None)]);
}

/// The same with a screen take among them, in the screen recordings' own folder.
pub fn scene_recovered_two_folders(s: &mut State) {
    scene_apps(s);
    let music = crate::library::recordings_dir();
    let movies = crate::library::movies_dir();
    let back = |dir: &std::path::Path, name: &str, seconds: Option<f64>| crate::library::Recovered { from: dir.join(".Medio recording 4242 k3f9q2"), to: dir.join(name), file: 0, seconds, tag: None, entry: None, id: None, unmoved: None, unsure: false, stage: None, saved: false };
    s.unfinished(&[back(&music, "Discord, Nov 28 at 09:14.m4a", Some(61.0)), back(&movies, "Screen Recording, Nov 28 at 09:20.mov", Some(12.0))]);
}

/// File › Add Recordings from Folder… on a folder that takes a while to look through (a slow
/// share, say): said once the look has run 0.6 s.
pub fn scene_looking(s: &mut State) {
    s.screen = Screen::Library;
    s.demo_look(documents());
}

/// The Library while the launch's read of it is still going (a slow or sleeping disk): blank,
/// then, from 0.6 s, saying it's loading, never "No recordings yet".
pub fn scene_library_loading(s: &mut State) {
    s.library.clear();
    s.screen = Screen::Library;
    s.reading = Some(0.0);
}

/// The same with one take already listed, saved before the read answered: the line over it.
pub fn scene_library_loading_early(s: &mut State) {
    s.library.truncate(1);
    s.screen = Screen::Library;
    s.reading = Some(0.0);
}

/// The same, its read landing at 2 s with the rest of the Library, by its message: a search
/// typed before then finds what it reads as it lands.
pub fn scene_library_loading_lands(s: &mut State) {
    scene_library_loading_early(s);
    s.demo_later = Some((2.0, |s| {
        let recordings = library(s.now);
        s.engine.post().send(crate::engine::Msg::Library(crate::library::Loaded { recordings, ..Default::default() }));
    }));
}

/// The same look from an empty Library, where its line, once its toast is closed, goes under
/// the empty page's buttons.
pub fn scene_looking_empty(s: &mut State) {
    s.library.clear();
    scene_looking(s);
}

/// The same take as the Record page shows it.
pub fn scene_stopped_take(s: &mut State) {
    scene_apps(s);
    s.library[0].stopped = Some("Discord’s audio ended".into());
    let take = s.library.remove(0);
    s.saved(take);
}

/// Its page, with the note saying why it's short.
pub fn scene_stopped_detail(s: &mut State) {
    s.library[0].stopped = Some("Discord’s audio ended".into());
    s.screen = Screen::Detail(s.library[0].id.clone());
}

pub fn scene_trashed(s: &mut State) {
    s.screen = Screen::Library;
    let id = s.library[2].id.clone();
    s.trash(&id);
    if let Some(n) = &mut s.notice {
        n.until = f64::INFINITY;
    }
}

/// Undo asked for one take, whose file is still on its way back from the Trash, and another
/// trashed meanwhile: its Undo waits, dimmed, until the first is back.
pub fn scene_undo_waiting(s: &mut State) {
    s.screen = Screen::Library;
    let first = s.library[1].id.clone();
    s.trash(&first);
    s.restoring = s.undo.take();
    let next = s.library[2].id.clone();
    s.trash(&next);
}

fn documents() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join("Documents/Recordings")
}

/// File › Add Recordings from Folder… on a folder macOS's privacy settings keep Medio out of.
pub fn scene_look_blocked(s: &mut State) {
    s.screen = Screen::Library;
    let dir = documents();
    let e = std::io::Error::from_raw_os_error(libc::EPERM);
    s.look_failed(dir.clone(), &crate::engine::folder_read_failure(&dir, &e), true);
}

/// Two folders macOS kept Medio out of, looked in one after the other: the latest's toast shows,
/// and the first's waits, one System Settings toast per folder, to come back once it closes.
pub fn scene_look_blocked_two(s: &mut State) {
    scene_look_blocked(s);
    let desktop = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join("Desktop");
    s.found(&desktop, crate::library::Found { unreadable: 2, blocked: 2, ..Default::default() });
}

/// The same, where the folder could be listed but its files couldn't be opened.
pub fn scene_look_blocked_files(s: &mut State) {
    s.screen = Screen::Library;
    s.found(&documents(), crate::library::Found { unreadable: 2, blocked: 2, ..Default::default() });
}

/// The same, where macOS kept Medio out of two of the files and a third's permissions did.
pub fn scene_look_mixed_files(s: &mut State) {
    s.screen = Screen::Library;
    let others = vec![documents().join("Studio session.m4a")];
    s.found(&documents(), crate::library::Found { unreadable: 3, blocked: 2, others, ..Default::default() });
}

/// The same, where only the files' own permissions kept Medio out: three, the first named, and
/// cut, as its name is long.
pub fn scene_look_unread_files(s: &mut State) {
    s.screen = Screen::Library;
    let others = ["Weekly planning call, design team.m4a", "Band rehearsal.m4a", "Voice memo 12.m4a"].map(|n| documents().join(n)).to_vec();
    s.found(&documents(), crate::library::Found { unreadable: 3, others, ..Default::default() });
}

/// A look in a folder that changed as it was read (a syncing folder, say): two files gone
/// from where it listed them, and one a disk's error kept from being read. Try Again, not Get
/// Info: nothing named.
pub fn scene_look_changed_files(s: &mut State) {
    s.screen = Screen::Library;
    s.found(&documents(), crate::library::Found { unreadable: 1, went: 2, ..Default::default() });
}

pub fn scene_empty(s: &mut State) {
    s.library.clear();
    s.screen = Screen::Library;
}

/// A first take macOS wouldn't start, with nothing in the Library yet: its alert stands above
/// the empty state, and goes as it would above rows.
pub fn scene_empty_failed(s: &mut State) {
    scene_start_failed(s);
    s.library.clear();
    s.screen = Screen::Library;
}

/// Apps chosen as the source, but none picked: Record says why it can't start.
pub fn scene_blocked_apps(s: &mut State) {
    s.mode = Mode::Apps;
    s.picked.clear();
}

pub fn scene_quality(s: &mut State) {
    s.quality_open = true;
}

pub fn scene_screen(s: &mut State) {
    s.prefs.kind = Kind::Screen;
}

/// Screen, with the display picked from the menu since disconnected.
pub fn scene_display_gone(s: &mut State) {
    scene_screen(s);
    s.prefs.display = Some(99);
}

pub fn scene_screen_apps(s: &mut State) {
    scene_screen(s);
    s.mode = Mode::Apps;
    s.screen_picked = vec!["com.apple.Safari".into(), "com.google.Chrome".into()];
}

/// Safari and Chrome picked, Studio Display chosen: Safari has no window there.
pub fn scene_screen_apps_away(s: &mut State) {
    scene_screen_apps(s);
    s.prefs.display = Some(2);
}

/// Screen › Apps with a picked app away, beside the widest sidebar: the narrowest card.
pub fn scene_screen_apps_narrow(s: &mut State) {
    scene_screen_apps_away(s);
    s.sidebar.set_width(300.0);
}

/// Only Safari picked, Studio Display chosen: nothing picked is there.
pub fn scene_screen_apps_gone(s: &mut State) {
    scene_screen_apps_away(s);
    s.screen_picked = vec!["com.apple.Safari".into()];
}

/// Only Safari picked, and its last window closed since: still picked, as Start looks again.
pub fn scene_screen_apps_closed(s: &mut State) {
    scene_screen_apps(s);
    s.screen_picked = vec!["com.apple.Safari".into()];
    let safari = s.windows.iter().position(|w| w.key == "com.apple.Safari").expect("Safari in the demo windows");
    s.picked_seen = vec![s.windows.remove(safari)];
}

pub fn scene_screen_recording(s: &mut State) {
    scene_screen(s);
    let d = s.display().cloned().expect("a demo display");
    let v = s.prefs.video;
    let (width, height) = v.output_size(&d);
    let draft = Recording {
        id: "demo-live".into(),
        title: "Screen Recording, Nov 27 at 19:26".into(),
        path: crate::library::movies_dir().join("live.mp4"),
        source: "Built-in Retina Display".into(),
        mic: false,
        apps: Vec::new(),
        created: s.now,
        seconds: 0.0,
        bytes: 0,
        format: Format::Aac,
        sample_rate: 48_000.0,
        audio: None,
        video: Some(Video { codec: v.codec, width, height, fps: v.effective_fps(&d), sound: v.audio, dropped: 0, sound_gaps: 0, sounds: None }),
        wave: Vec::new(),
        silent: false,
        stopped: None,
        file: None,
        disk: None,
        may_not_play: false,
        renamed: 0,
        gone: None,
    };
    live(s, draft, 212.0);
    let (w, h) = (medio_screen::PREVIEW_WIDTH, medio_screen::PREVIEW_WIDTH * height / width.max(1));
    s.preview.set(w, h, desktop(w, h));
    s.preview_size = Some((w, h));
}

/// A stand-in for the live picture: wallpaper, a menu bar, two windows and a dock.
fn desktop(w: u32, h: u32) -> Vec<u8> {
    let (fw, fh) = (w as f32, h as f32);
    let rect = |x: f32, y: f32, rw: f32, rh: f32| move |px: f32, py: f32| px >= x * fw && px < (x + rw) * fw && py >= y * fh && py < (y + rh) * fh;
    let bar = rect(0.0, 0.0, 1.0, 0.035);
    let back = rect(0.08, 0.12, 0.52, 0.6);
    let back_title = rect(0.08, 0.12, 0.52, 0.05);
    let front = rect(0.38, 0.3, 0.5, 0.52);
    let front_title = rect(0.38, 0.3, 0.5, 0.05);
    let front_side = rect(0.38, 0.35, 0.12, 0.47);
    let dock = rect(0.3, 0.9, 0.4, 0.07);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f32, y as f32);
            let (u, v) = (px / fw, py / fh);
            let rgb: [f32; 3] = if bar(px, py) {
                [236.0, 236.0, 240.0]
            } else if front_title(px, py) {
                [226.0, 226.0, 230.0]
            } else if front_side(px, py) {
                [240.0, 240.0, 244.0]
            } else if front(px, py) {
                [252.0, 252.0, 253.0]
            } else if back_title(px, py) {
                [58.0, 60.0, 68.0]
            } else if back(px, py) {
                [34.0, 36.0, 42.0]
            } else if dock(px, py) {
                [200.0 + 20.0 * u, 205.0, 225.0]
            } else {
                [40.0 + 90.0 * u, 60.0 + 40.0 * v, 140.0 + 70.0 * (1.0 - v)]
            };
            out.extend(rgb.map(|c| c.clamp(0.0, 255.0) as u8));
            out.push(255);
        }
    }
    out
}

pub fn scene_quality_screen(s: &mut State) {
    scene_screen(s);
    s.quality_open = true;
}

/// Screen › Area, with an area kept for the main display: the editor on its picture.
pub fn scene_screen_area(s: &mut State) {
    scene_screen(s);
    s.area = true;
    s.prefs.areas.insert(1, medio_screen::Area { x: 1_150, y: 1_400, w: 5_400, h: 5_800 });
}

/// Screen › Area with its picture of the display taken: the editor draws on the display as it is.
pub fn scene_screen_area_shot(s: &mut State) {
    scene_screen_area(s);
    let Some(d) = s.display().cloned() else { return };
    let (w, h) = (1200, (1200.0 * d.frame[3] / d.frame[2]).round() as u32);
    s.area_shot.set(w, h, desktop(w, h));
    s.area_shot_of = Some((d.id, w, h));
}

/// Screen › Area's popover: the sizes are the area's.
pub fn scene_quality_area(s: &mut State) {
    scene_screen_area(s);
    s.quality_open = true;
}

/// The index on disk lacks the take, as a write that failed leaves a take saved since.
fn unlisted(s: &mut State, id: &str) {
    if let Some(on_disk) = s.on_disk.as_mut() {
        on_disk.remove(id);
    }
    s.made.push(id.to_owned());
}

/// The Library's index couldn't be written: the alert with Retry, Show in Finder and Copy Details.
pub fn scene_index_failed(s: &mut State) {
    s.screen = Screen::Library;
    // The newest take is the one the failed write left out.
    if !s.library.iter().any(|r| s.unindexed(&r.id)) && let Some(id) = s.library.first().map(|r| r.id.clone()) {
        unlisted(s, &id);
    }
    let system = format!("{}: Permission denied (os error 13)", crate::library::index_file().display());
    s.index_failed(&crate::engine::Failure { words: "Medio isn’t allowed to change its Library file".into(), system: Some(system) });
}

/// A take cut short whose save the index then failed to list: two strips, each with its own way
/// out, the take's Dismiss leaving the index's Retry.
pub fn scene_stopped_index_failed(s: &mut State) {
    scene_stopped(s);
    scene_index_failed(s);
}

/// The same on Record: the take's card says both, that it stopped and that the Library left it
/// out, with Retry, so no toast covers it.
pub fn scene_stopped_index_take(s: &mut State) {
    scene_stopped_take(s);
    // The take on the card is the one the failed write left out.
    if let Some(id) = s.last_take.clone() {
        unlisted(s, &id);
    }
    let system = format!("{}: No space left on device (os error 28)", crate::library::index_file().display());
    s.index_failed(&crate::engine::Failure { words: "The disk is full".into(), system: Some(system) });
}

/// A take that saved whole but that the index then failed to list: its card says so, with Retry,
/// slim or full, and no toast covers it.
pub fn scene_index_take(s: &mut State) {
    scene_last_take(s);
    if let Some(id) = s.last_take.clone() {
        unlisted(s, &id);
    }
    let system = format!("{}: No space left on device (os error 28)", crate::library::index_file().display());
    s.index_failed(&crate::engine::Failure { words: "The disk is full".into(), system: Some(system) });
}

/// A take found again on a disk that keeps no tags, whose new place the index then failed to
/// keep: the alert says what a quit now would cost it.
pub fn scene_index_found(s: &mut State) {
    s.screen = Screen::Library;
    let id = "demo-3".to_owned();
    // The index has it where it was before it was found again.
    if let Some(on_disk) = s.on_disk.as_mut() {
        on_disk.insert(id.clone(), PathBuf::from("/Volumes/Archive/Recordings/Interview clip.m4a"));
    }
    s.untagged.push(id);
    let system = format!("{}: No space left on device (os error 28)", crate::library::index_file().display());
    s.index_failed(&crate::engine::Failure { words: "The disk is full".into(), system: Some(system) });
}

/// The same once a quit has stopped for it: quitting again leaves it to be located again.
pub fn scene_index_found_quit(s: &mut State) {
    s.quit_anyway = true;
    scene_index_found(s);
}

/// A quit waiting for the index to reach disk: the toast says so, with Cancel Quit.
pub fn scene_quit_finishing(s: &mut State) {
    s.screen = Screen::Library;
    s.quitting = true;
    s.notice = Some(State::quit_notice("Finishing the Library update…", "Medio quits as soon as it’s written."));
}

/// A screen take macOS wouldn't start: the alert in words, with what macOS said behind Copy Details.
pub fn scene_start_failed(s: &mut State) {
    scene_screen(s);
    let f = crate::engine::Failure {
        words: "macOS wouldn’t start the screen recording. Try again, or quit and reopen Medio.".into(),
        system: Some("Starting the screen recording failed: The operation couldn’t be completed. (com.apple.ScreenCaptureKit.SCStreamErrorDomain error -3805.)".into()),
    };
    s.alert_failure(crate::state::START_FAILED, &f, None);
}

/// A start that found the one pick closed, with two displays: the alert says to open a window or
/// remove the app, not to choose another display.
pub fn scene_start_failed_closed(s: &mut State) {
    scene_screen_apps_closed(s);
    let picked = s.picked_seen.clone();
    let words = s.display_words(&picked).expect("Apps with a display");
    s.alert_failure(crate::state::START_FAILED, &crate::engine::Failure { words, system: None }, None);
    s.scope_start_failure();
}

/// A start that failed right after a take: the alert stands under the take's card.
pub fn scene_take_failed(s: &mut State) {
    scene_start_failed(s);
    s.last_take = Some(s.library[1].id.clone());
}

/// A movie several seconds in whose encoder has taken none of its sound.
pub fn scene_soundless(s: &mut State) {
    scene_screen_recording(s);
    if let Rec::Recording(session) = &mut s.rec {
        session.sounds = (0, 412);
    }
}

/// The onboarding movie, its sound skipped in places.
fn gappy(s: &mut State) -> String {
    let r = &mut s.library[1];
    if let Some(v) = &mut r.video {
        v.sound_gaps = 37;
        v.sounds = Some(9050);
    }
    r.id.clone()
}

/// The Record page's card for a movie whose sound skipped: its Sound gaps badge.
pub fn scene_gaps_take(s: &mut State) {
    scene_screen(s);
    let id = gappy(s);
    s.last_take = Some(id);
}

/// Its page: the Sound fact says it skipped.
pub fn scene_gaps_detail(s: &mut State) {
    let id = gappy(s);
    s.screen = Screen::Detail(id.clone());
    s.demo_position = Some((id, 41.0));
}

/// A movie whose encoder took none of its sound: No sound, said before Silent.
pub fn scene_no_sound_detail(s: &mut State) {
    let r = &mut s.library[1];
    r.silent = true;
    r.wave.fill(0);
    if let Some(v) = &mut r.video {
        v.sound_gaps = 9087;
        v.sounds = Some(0);
    }
    let id = r.id.clone();
    s.screen = Screen::Detail(id.clone());
    s.demo_position = Some((id, 41.0));
}
