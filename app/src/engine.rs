//! Work that must stay off the UI thread: starting and finalizing captures,
//! watching which apps play and which displays and windows there are, and
//! reading and writing the library index and preferences.
//! Workers post a [`Msg`] and wake the window.

use crate::library::{self, Recording};
use crate::prefs::{self, Kind, Prefs};
use medio_screen::{Display, VideoSettings, WindowedApp};
use medio_tap::{AppSource, AudioSettings, InputDevice, Permission};
use rune::{TrayEvent, Waker};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// How long after a look at an away take's file ends the next begins.
const AWAY_EVERY: Duration = Duration::from_secs(2);

/// How long a look at an away take's file goes on before its disk is said not to be responding.
const QUIET_AFTER: Duration = Duration::from_secs(3);

/// How many away takes in one folder are looked at at once: a share that stops answering holds
/// no more threads than this.
const AWAY_AT_ONCE: usize = 4;

/// How long Play, Copy and Show in Finder wait on a take's disk before saying it isn't answering.
const CHECK_WAIT: Duration = Duration::from_millis(300);

/// A check waited on: whether it still is, and what it found once it has.
type Told = Arc<(std::sync::Mutex<(bool, Option<Result<library::Seen, library::Gone>>)>, std::sync::Condvar)>;

/// Takes whose file a check is looking at now ([`Engine::check`]): one look at a time each.
type Checking = Arc<std::sync::Mutex<std::collections::HashSet<String>>>;

/// A capture that is running: system audio, or a screen and its sound.
pub enum Live {
    Audio(Box<medio_tap::Capture>),
    Screen(Box<medio_screen::Capture>),
}

/// What the scope and meters draw, from either kind of capture.
pub struct LiveLevels {
    pub peak: [f32; 2],
    pub seconds: f64,
    pub heard: bool,
    pub flowing: bool,
    /// A screen capture's frames written and frames the encoder dropped; 0 for audio.
    pub frames: u64,
    pub dropped: u64,
    /// A screen capture's sound buffers the encoder took and turned away; 0 for audio.
    pub sounds: u64,
    pub dropped_sounds: u64,
}

impl Live {
    /// The newest picture of a screen capture since the last call; audio has none.
    pub fn take_preview(&self) -> Option<medio_screen::Frame> {
        match self {
            Live::Audio(_) => None,
            Live::Screen(c) => c.take_preview(),
        }
    }

    pub fn levels(&self) -> LiveLevels {
        match self {
            Live::Audio(c) => {
                let l = c.levels();
                LiveLevels { peak: l.peak, seconds: l.seconds, heard: l.heard_signal, flowing: l.flowing, frames: 0, dropped: 0, sounds: 0, dropped_sounds: 0 }
            }
            Live::Screen(c) => {
                let l = c.levels();
                LiveLevels { peak: l.peak, seconds: l.seconds, heard: l.heard_signal, flowing: l.flowing, frames: l.frames, dropped: l.dropped_frames, sounds: l.sounds, dropped_sounds: l.dropped_sounds }
            }
        }
    }

    pub fn peaks_since(&self, from: usize, out: &mut Vec<f32>) {
        match self {
            Live::Audio(c) => c.peaks_since(from, out),
            Live::Screen(c) => c.peaks_since(from, out),
        }
    }

    /// Why the capture stopped on its own, as a clause: "macOS stopped sending the sound".
    pub fn error(&self) -> Option<Failure> {
        match self {
            Live::Audio(c) => c.error().map(|e| tap_failure(&e, Stage::Live)),
            Live::Screen(c) => c.error().map(|e| screen_failure(&e, Stage::Live)),
        }
    }

    /// The rate the sound is written at.
    pub fn sample_rate(&self) -> f64 {
        match self {
            Live::Audio(c) => c.file_rate(),
            Live::Screen(_) => 48_000.0,
        }
    }

    /// Finalizes the file, moves it out of its stage to the draft's path (or the next free name
    /// beside it, never over another file), and fills in the draft's library entry. Its file is the
    /// one the recorder made (`output`, held since): its place, number, disk and size are read
    /// through that handle. Where it was moved out of the stage since, it's listed there; where
    /// it was deleted, there's nothing to list. With it, why it's still in its stage, where it
    /// couldn't be moved out. Where the recorder fails, what it wrote is still moved out to its
    /// name, as it would have been saved, but as no take: the error says where it is, and whether
    /// it plays. A Screen take with no picture keeps nothing.
    pub fn finish(self, output: &mut library::Output, draft: Recording) -> Result<(Recording, Option<std::io::Error>), (Failure, Option<Kept>)> {
        // The take as it's finished, to its stage's record of where it goes where it carries no
        // tag (`Output::publish`); then as the file it is there.
        let made = |output: &mut library::Output, take: Recording| match output.publish(&draft.path, Some(&take)) {
            Some(made) => Ok((Recording { file: Some(made.file), disk: made.disk, path: made.path, bytes: made.bytes, ..take }, made.unmoved)),
            None => Err((Failure { words: "Its file was moved or deleted before Medio could add it to the Library, and Medio can’t tell where it is now.".into(), system: Some(draft.path.display().to_string()) }, None)),
        };
        let kept = |output: &mut library::Output, e: Failure| {
            // Not a take: no tag, and a name that says so where it won't play.
            output.untag();
            let plays = output.plays();
            let to = if plays { draft.path.clone() } else { library::incomplete(&draft.path) };
            (e, output.publish(&to, None).map(|m| Kept { path: m.path, plays }))
        };
        match self {
            Live::Audio(c) => {
                let done = c.stop().map_err(|e| kept(output, tap_failure(&e, Stage::Finish)))?;
                made(output, Recording {
                    seconds: done.seconds,
                    sample_rate: done.sample_rate,
                    bytes: output.bytes().unwrap_or_default(),
                    wave: library::wave_from_peaks(&done.peaks),
                    silent: !done.heard_signal,
                    ..draft.clone()
                })
            }
            Live::Screen(c) => {
                // Named for the apps the capture found at its start, where that differs from the
                // name it was opened under: the draft's path says which.
                let done = c.stop().map_err(|e| match e.empty {
                    true => {
                        output.delete();
                        (screen_failure(&e, Stage::Finish), None)
                    }
                    false => kept(output, screen_failure(&e, Stage::Finish)),
                })?;
                let video = draft.video.map(|v| library::Video { width: done.width, height: done.height, fps: done.fps, dropped: done.dropped_frames, sound_gaps: done.dropped_sounds, sounds: Some(done.sounds), ..v });
                let sound = video.is_some_and(|v| v.sound);
                made(output, Recording {
                    seconds: done.seconds,
                    bytes: output.bytes().unwrap_or_default(),
                    wave: library::wave_from_peaks(&done.peaks),
                    silent: sound && !done.heard_signal,
                    video,
                    ..draft.clone()
                })
            }
        }
    }
}

/// What a recorder that failed as it finished still wrote: where Medio kept it, and whether it
/// plays.
#[derive(Debug, Clone)]
pub struct Kept {
    pub path: PathBuf,
    pub plays: bool,
}

pub enum Msg {
    Apps(Vec<AppSource>),
    Permission(Permission),
    /// The Mac's input devices, and whether Medio may hear them.
    Inputs(Vec<InputDevice>),
    MicPermission(Permission),
    /// macOS's answer to Record asking for the microphone: a yes starts the take it was asked for.
    MicAnswered(bool),
    /// Microphone's waveform at rest has its device open (`Engine::listen`), by uid, or couldn't.
    Listening(String, Result<Box<medio_tap::Monitor>, medio_tap::Error>),
    /// Whether screen recording is allowed, and the displays there are.
    Screen(bool, Vec<Display>),
    Windows(Vec<WindowedApp>),
    Library(library::Loaded),
    /// A folder read after the Library was shown ([`library::load`]).
    Answered(library::Part),
    /// Room left on the volume holding a folder, and the size of the file read with it (a take
    /// being recorded), as read off the UI thread (`Engine::sample_room`): None where either
    /// couldn't be read.
    Room(PathBuf, Option<u64>, Option<u64>),
    /// A take has begun, with its file, held from as soon as it was made.
    Started(Live, library::Output),
    /// Why a take didn't start, and what fixes it when that's one place.
    StartFailed(Failure, Option<Fix>),
    /// A take is whole on disk; whether it carries its own entry (`library::tag`), without which
    /// only the index lists it; and why it's still in its stage, where it couldn't be moved out.
    Saved(Recording, bool, Option<std::io::Error>),
    /// A take couldn't be saved: why, and what its recorder wrote, where that was kept.
    SaveFailed(Failure, Option<Kept>),
    /// How far Trim's copy of a take is, from 0 to 1: the take trimmed.
    Trimming(String, f32),
    /// Trim's new take is whole on disk, beside the take it was trimmed from: whether it carries
    /// its own entry, why it's still in its stage where it couldn't be moved out, and whether
    /// it replaces the take, which goes to the Trash now.
    Trimmed { from: String, take: Recording, tagged: bool, unmoved: Option<std::io::Error>, replace: bool },
    /// Trim couldn't make the new take: the take trimmed, and why. Nothing was kept.
    TrimFailed(String, Failure),
    /// Move Again took a take kept in its stage out to its folder: the take as it is there,
    /// whether its tag was written, which a disk without tags can't keep, and whether it plays.
    MovedOut(Recording, bool, bool),
    /// Move Again couldn't: the take, and why.
    MoveOutFailed(String, Failure),
    /// Move Again found the take's file not in its stage as the take: the take, and why.
    MoveOutLost(String, library::Gone, Option<library::Displaced>),
    /// Rename's work on a take's file answered (`library::rename_file`): the take, its path as it
    /// was, and its new path and tag, or why its file kept its name.
    FileRenamed(String, PathBuf, Result<(PathBuf, bool), (library::Kept<std::io::Error>, Option<library::Gone>)>),
    /// A take's entry written onto its file again, as it came back: whether it's there.
    Retagged(String, bool),
    /// A take's file went to the Trash, landing at the path given.
    Trashed(String, Option<PathBuf>),
    TrashFailed(Failure),
    /// Move to Trash found the take's file not where it was saved, so nothing went: why.
    TrashRefused(String, library::Gone),
    /// Another file was put at the take's path as it went to the Trash: that file is back in its
    /// place, or, where it couldn't be, in the Trash at the path given. The take's file is where
    /// it was, if anywhere.
    TrashChanged(String, Option<library::Displaced>),
    /// A take whose file was away is back (`None`, with its file's number), or away another way:
    /// the take, the path looked at, how it was away then, and how it is now.
    Rechecked(String, PathBuf, Option<library::Gone>, Option<library::Gone>, Option<(u64, Option<String>)>),
    /// What a look at a file chosen for a take found ([`Engine::locate`]): which look it was, the
    /// take, the file, and the file as the take's, or why it isn't.
    Located(u64, String, PathBuf, Result<library::Located, library::Refused>),
    /// A take dragged out of the window whose file couldn't be read, so nothing went: the take,
    /// the path looked at, and why.
    Undragged(String, PathBuf, library::Gone),
    /// Undo brought a take's file back, to the path given: its own, or a new name beside a file
    /// that has taken its own since.
    Restored(String, library::Back),
    /// Undo couldn't bring a take's file back; whether trying again could; and where the file
    /// that moved instead was left, where Medio couldn't return it to the Trash.
    RestoreFailed(String, Failure, bool, Option<PathBuf>),
    /// Writing the Library's index failed: the index on disk is missing the latest changes.
    IndexFailed(Failure),
    /// A capture that started after its take was given up has stopped, and its file is gone.
    Discarded,
    /// Screen › Area's picture of a display (`Engine::snapshot`): the display, and the picture,
    /// or None where none could be taken.
    Shot(u32, Option<medio_screen::Frame>),
    /// The Library's index reached disk, listing each take where this says: the last take's card
    /// stops saying it's being added. A newer write may still be on its way.
    Indexed(library::Listing),
    /// An unreadable index that couldn't be moved aside at launch has been, by a write: where.
    IndexKept(PathBuf),
    /// Medio's takes found in a folder the Library didn't list them from: the folder, and them.
    /// File › Add Recordings from Folder…'s look in a folder: the takes there the Library
    /// lacked, how many Medio takes it holds in all and how many files couldn't be read; or why
    /// the folder couldn't be read through, and whether macOS's privacy settings kept Medio out.
    Found(PathBuf, Result<library::Found, (Failure, bool)>),
    /// The preferences reached disk: the folders the next launch will look in for takes, and
    /// which save they were (`Engine::prefs_current`).
    PrefsWritten(Vec<PathBuf>, u64),
    /// Writing the preferences failed: the folders written last are all the next launch knows.
    PrefsFailed(Failure, u64),
    Tray(TrayEvent),
}

/// A cloneable handle workers post through.
#[derive(Clone)]
pub struct Post {
    tx: Sender<Msg>,
    waker: Option<Waker>,
}

impl Post {
    pub fn send(&self, msg: Msg) {
        let _ = self.tx.send(msg);
        if let Some(wake) = &self.waker {
            wake();
        }
    }
}

/// [`library::check`], waited on no longer than [`CHECK_WAIT`], so a disk gone quiet (a share that
/// doesn't answer, a disk spinning up) holds whoever waits no longer than that. Past it, its disk
/// isn't responding: the look goes on, on its own thread, and what it finds once the disk responds
/// comes back as the 2 s look's would, from not responding. A look still going on isn't asked
/// again: its disk still isn't responding. Why it can't be read is also posted, where `failed`
/// says how: for a caller that can't mark the take itself. Past the wait, that goes before what
/// the look finds, so the take is marked by the time the answer comes.
fn timed_check(post: &Post, checking: &Checking, take: &Recording, failed: Option<&dyn Fn(library::Gone) -> Msg>) -> Result<library::Seen, library::Gone> {
    let said = |seen: Result<library::Seen, library::Gone>| {
        if let (Err(gone), Some(failed)) = (&seen, failed) {
            post.send(failed(*gone));
        }
        seen
    };
    let Ok(mut busy) = checking.lock() else { return said(library::check(take)) };
    if !busy.insert(take.id.clone()) {
        return said(Err(library::Gone::Quiet));
    }
    drop(busy);
    let told: Told = Arc::new((std::sync::Mutex::new((true, None)), std::sync::Condvar::new()));
    let (post, done, looked, answer) = (post.clone(), checking.clone(), take.clone(), told.clone());
    let looking = std::thread::Builder::new().name("medio-check".into()).spawn(move || {
        let seen = library::check(&looked);
        done.lock().map(|mut c| c.remove(&looked.id)).ok();
        let (lock, ready) = &*answer;
        if let Ok(mut t) = lock.lock()
            && t.0 {
                t.1 = Some(seen);
                ready.notify_one();
                return;
            }
        post.send(Msg::Rechecked(looked.id, looked.path, Some(library::Gone::Quiet), seen.as_ref().err().copied(), seen.ok().map(|s| (s.file, s.disk))));
    });
    if looking.is_err() {
        checking.lock().map(|mut c| c.remove(&take.id)).ok();
        return said(library::check(take));
    }
    let (lock, ready) = &*told;
    let Ok(t) = lock.lock() else { return said(Err(library::Gone::Quiet)) };
    let Ok((mut t, _)) = ready.wait_timeout_while(t, CHECK_WAIT, |t| t.1.is_none()) else { return said(Err(library::Gone::Quiet)) };
    // Not waited on from here: what it finds is posted, once this has said why it wasn't read,
    // still holding the answer it would go in.
    t.0 = false;
    said(t.1.take().unwrap_or(Err(library::Gone::Quiet)))
}

/// Which other take holds `path`, the file chosen for `take`, as [`Engine::locate`] tells it: why
/// the file isn't `take`'s, where one does. A take it finds away, or back, is said to be.
fn whose(post: &Post, checking: &Checking, take: &Recording, path: &std::path::Path, others: &[Recording]) -> Option<library::Refused> {
    use library::Gone;
    let others: Vec<&Recording> = others.iter().filter(|r| r.id != take.id).collect();
    let chosen = library::Chosen::read(path);
    // How each may hold it: at its path, by its number kept in the index, or by the file at its
    // path now, reached another way.
    #[derive(PartialEq)]
    enum By { Path, Kept, Now }
    let mut held: Vec<(&Recording, By)> = others.iter().filter_map(|r| match &chosen {
        Some(c) => library::kept_claim(r, c).map(|at| (*r, if at { By::Path } else { By::Kept })),
        None => (r.path == path && r.gone.is_none_or(|g| g == Gone::Quiet)).then_some((*r, By::Path)),
    }).collect();
    if let Some(c) = &chosen {
        let rest: Vec<&Recording> = others.iter().copied().filter(|r| !held.iter().any(|(h, _)| h.id == r.id)).collect();
        held.extend(reached_now(&rest, c).into_iter().map(|r| (r, By::Now)));
    }
    for (other, by) in held {
        match timed_check(post, checking, other, None) {
            Ok(seen) => {
                if other.gone.is_some() {
                    post.send(Msg::Rechecked(other.id.clone(), other.path.clone(), other.gone, None, Some((seen.file, seen.disk.clone()))));
                }
                // Its file is at its path: the one chosen, where that's its path, or it has the
                // chosen file's number there now.
                let same = chosen.as_ref().is_some_and(|c| seen.file == c.file && (by == By::Now || seen.disk.is_some() && seen.disk == c.disk));
                if by == By::Path || same {
                    return Some(library::Refused::Other(format!("That’s the file of another recording in the Library, “{}”.", other.title)));
                }
            }
            Err(Gone::Quiet) => {
                if other.gone != Some(Gone::Quiet) {
                    post.send(Msg::Rechecked(other.id.clone(), other.path.clone(), other.gone, Some(Gone::Quiet), None));
                }
                return Some(library::Refused::Unread(format!("It’s linked to “{}”, whose disk isn’t responding. Check that disk before you choose this file for another recording.", other.title)));
            }
            // Its file isn't in its place: away, as its next check would find it, and it holds
            // nothing.
            Err(gone) => {
                if other.gone != Some(gone) {
                    post.send(Msg::Rechecked(other.id.clone(), other.path.clone(), other.gone, Some(gone), None));
                }
            }
        }
    }
    None
}

/// The takes in `others` whose file at its path is `chosen`, reached another way: read only for
/// a take whose kept number is the chosen file's, or that has none, each disk's on a thread of
/// its own, side by side, for [`CHECK_WAIT`] in all. A disk slower than that holds nothing here:
/// its takes are told by their kept number alone.
fn reached_now<'a>(others: &[&'a Recording], chosen: &library::Chosen) -> Vec<&'a Recording> {
    use std::os::unix::fs::MetadataExt;
    let mut disks: Vec<(Option<String>, Vec<(usize, PathBuf)>)> = Vec::new();
    for (i, r) in others.iter().enumerate().filter(|(_, r)| r.gone.is_none() && r.file.is_none_or(|f| f == chosen.file)) {
        let disk = library::volume(&r.path);
        match disks.iter_mut().find(|(d, _)| *d == disk) {
            Some((_, on)) => on.push((i, r.path.clone())),
            None => disks.push((disk, vec![(i, r.path.clone())])),
        }
    }
    let (tx, rx) = channel();
    let count = disks.len();
    for (_, paths) in disks {
        let (tx, want) = (tx.clone(), (chosen.dev, chosen.file));
        spawn("medio-locate-disk", move || {
            let found: Vec<usize> = paths.into_iter().filter(|(_, p)| std::fs::metadata(p).is_ok_and(|m| (m.dev(), m.ino()) == want)).map(|(i, _)| i).collect();
            let _ = tx.send(found);
        });
    }
    let until = Instant::now() + CHECK_WAIT;
    let mut found = Vec::new();
    for _ in 0..count {
        match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(on) => found.extend(on),
            Err(_) => break,
        }
    }
    found.into_iter().map(|i| others[i]).collect()
}

/// Where the index writer says how a write it was waited on went.
type Ack = Sender<Result<(), Failure>>;

pub struct Engine {
    post: Post,
    rx: Receiver<Msg>,
    saver: Option<Sender<(Vec<Recording>, Vec<String>, Option<Ack>, bool)>>,
    /// Takes removed from the Library while their file was away: each write keeps them out.
    pub removed: Vec<String>,
    /// Whether this launch has taken in the index it read (`load_library`). Until it has, a
    /// write would put only what it has over what the index lists: none goes (`held`), and the
    /// Library is written once it's read, with what was there.
    pub loaded: bool,
    /// A write asked for before the index was read, to go once it is.
    pub held: bool,
    /// Index writes sent and not yet on disk.
    unwritten: Arc<AtomicUsize>,
    /// The last write failed, and none since has landed: the index on disk is behind the Library.
    stale: Arc<AtomicBool>,
    prefs_saver: Option<Sender<(Prefs, u64, Option<Ack>)>>,
    /// The preferences' saves sent so far: each write's answer names the last it wrote.
    prefs_sent: u64,
    /// Set while the Record page lists windows for an app-only screen recording.
    pub want_windows: Arc<AtomicBool>,
    /// Whether nothing needs the apps' list soon: the window hidden and no take under way. The
    /// watch looks every 5 s then, rather than 1.5 s, and at once as it ends ([`Engine::set_quiet`]).
    quiet: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
    /// The takes whose files aren't where they were saved, looked for again every 2 s, so one
    /// whose disk is connected again comes back by itself. Its condvar wakes the watch, which
    /// sleeps while there are none ([`Engine::set_away`]).
    away: Arc<(std::sync::Mutex<Vec<Recording>>, std::sync::Condvar)>,
    /// Takes whose file a check is looking at now ([`Engine::check`]): one look at a time each.
    checking: Checking,
    /// The looks at files chosen for takes ([`Engine::locate`]) numbered so far.
    looks: Arc<AtomicU64>,
    /// Each take's look under way, by its number: one before it, for the same take, is put by and
    /// marks nothing. Another take's goes on.
    wanted: Arc<std::sync::Mutex<std::collections::HashMap<String, u64>>>,
    /// Folders asked whether they're there ([`Engine::folder_answers`]) that hadn't answered in
    /// time: not asked again while that look goes on.
    asking: Arc<std::sync::Mutex<std::collections::HashSet<PathBuf>>>,
    /// Takes Stop or Move Again moved out carrying no tag, or Rename renamed carrying none, whose
    /// stages stay with the record of where each went until a write of the index lists them
    /// there (`library::Handoff`).
    handoffs: Arc<std::sync::Mutex<Vec<library::Handoff>>>,
    /// Where the room left on a volume, and a take's size, are read: a thread for each folder, so
    /// a disk slow to answer holds up its own reads alone, and a take's on another disk is never
    /// queued behind one.
    room: std::collections::HashMap<PathBuf, Sender<Option<std::fs::File>>>,
    /// Where Screen › Area's pictures of a display are asked for (`Engine::snapshot`): a thread
    /// of their own, started with the first.
    shots: Option<Sender<(u32, u32)>>,
    /// Scenes and `--demo`: nothing is written, so the index and the preferences on disk stay
    /// this Mac's own whatever a scripted take does.
    demo: bool,
}

impl Engine {
    pub fn new(demo: bool) -> Self {
        let (tx, rx) = channel();
        Engine {
            post: Post { tx, waker: None },
            rx,
            saver: None,
            unwritten: Arc::new(AtomicUsize::new(0)),
            stale: Arc::new(AtomicBool::new(false)),
            prefs_saver: None,
            prefs_sent: 0,
            want_windows: Arc::new(AtomicBool::new(false)),
            quiet: Arc::default(),
            away: Arc::default(),
            checking: Arc::default(),
            looks: Arc::default(),
            wanted: Arc::default(),
            asking: Arc::default(),
            handoffs: Arc::new(std::sync::Mutex::new(Vec::new())),
            room: std::collections::HashMap::new(),
            shots: None,
            removed: Vec::new(),
            loaded: false,
            held: false,
            demo,
        }
    }

    pub fn set_waker(&mut self, waker: Waker) {
        self.post.waker = Some(waker);
    }

    pub fn post(&self) -> Post {
        self.post.clone()
    }

    pub fn drain(&self) -> Vec<Msg> {
        self.rx.try_iter().collect()
    }

    /// Whether nothing needs the apps' list soon ([`Engine::quiet`]): said every poll, woken only
    /// as it changes.
    pub fn set_quiet(&self, quiet: bool) {
        let (lock, woken) = &*self.quiet;
        if let Ok(mut q) = lock.lock() && *q != quiet {
            *q = quiet;
            woken.notify_all();
        }
    }

    /// The takes whose files aren't where they were saved, for the away watch to look for.
    pub fn set_away(&self, takes: Vec<Recording>) {
        let (lock, woken) = &*self.away;
        if let Ok(mut away) = lock.lock() {
            *away = takes;
            woken.notify_all();
        }
    }

    /// Every 1.5 s (5 s while quiet): lists apps, microphones and displays, checks the three
    /// permissions and, while asked, the windows on screen. Posts only changes.
    pub fn watch_apps(&self) {
        let post = self.post();
        let (want_windows, quiet) = (self.want_windows.clone(), self.quiet.clone());
        spawn("medio-apps", move || {
            let (mut apps, mut permission, mut screen, mut windows) = (None, None, None, None);
            let (mut inputs, mut mic) = (None, None);
            loop {
                if let Ok(now) = medio_tap::list_apps()
                    && apps.as_ref() != Some(&now) {
                        apps = Some(now.clone());
                        post.send(Msg::Apps(now));
                    }
                let now = medio_tap::permission();
                if permission != Some(now) {
                    permission = Some(now);
                    post.send(Msg::Permission(now));
                }
                if let Ok(now) = medio_tap::list_inputs()
                    && inputs.as_ref() != Some(&now) {
                        inputs = Some(now.clone());
                        post.send(Msg::Inputs(now));
                    }
                let now = medio_tap::mic_permission();
                if mic != Some(now) {
                    mic = Some(now);
                    post.send(Msg::MicPermission(now));
                }
                let allowed = medio_screen::permission();
                let now = (allowed, medio_screen::displays());
                if screen.as_ref() != Some(&now) {
                    screen = Some(now.clone());
                    post.send(Msg::Screen(now.0, now.1));
                }
                // Listing windows before the grant would make macOS prompt.
                if allowed && want_windows.load(Ordering::Acquire)
                    && let Ok(now) = medio_screen::windowed_apps()
                    && windows.as_ref() != Some(&now) {
                        windows = Some(now.clone());
                        post.send(Msg::Windows(now));
                    }
                // Nothing needs it soon: the next look in 5 s, or as soon as something does. The
                // lock is let go before any wait: the UI thread says how quiet it is every poll.
                let (lock, woken) = &*quiet;
                if lock.lock().is_ok_and(|q| *q) {
                    if let Ok(q) = lock.lock() {
                        drop(woken.wait_timeout_while(q, Duration::from_secs(5), |q| *q));
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(1500));
                }
            }
        });
        // Away takes are checked off this thread, each on one of its own, no more than four at a
        // time in a folder: a disk slow to answer never holds up the apps' list, the takes on
        // another disk, or the rest of its own folder. Each look says what it finds as it finds
        // it, and its take's next begins 2 s after it ends. Only a look going on past 3 s says its
        // take's disk isn't responding, with Check Again on its page, until it answers; what it
        // finds then is said, even where it's as before (still not allowed, say). A take Play or
        // Check Again is looking at already isn't looked at again.
        let (post, away, checking) = (self.post(), self.away.clone(), self.checking.clone());
        spawn("medio-away", move || {
            use std::collections::HashMap;
            /// A look at an away take's file: its folder, when it began, when it ended (None while
            /// it goes on), and whether it was said to be slow.
            struct Look {
                dir: PathBuf,
                began: Instant,
                ended: Option<Instant>,
                said: bool,
            }
            // By take and path: a take found elsewhere meanwhile is looked at there as well.
            let looks: Arc<std::sync::Mutex<HashMap<(String, PathBuf), Look>>> = Arc::default();
            loop {
                std::thread::sleep(Duration::from_millis(250));
                let takes = {
                    let (lock, woken) = &*away;
                    let list = lock.lock().unwrap_or_else(|e| e.into_inner());
                    // No take away and no look going on: it waits for one to go away, not on a
                    // clock. The UI thread takes only this lock, never the looks'.
                    let list = if list.is_empty() && looks.lock().is_ok_and(|l| l.is_empty()) {
                        woken.wait_while(list, |a| a.is_empty()).unwrap_or_else(|e| e.into_inner())
                    } else {
                        list
                    };
                    list.clone()
                };
                let Ok(mut all) = looks.lock() else { return };
                // Slow: said holding the looks, so what the look finds comes after.
                for ((id, path), look) in all.iter_mut() {
                    if look.ended.is_some() || look.said || look.began.elapsed() < QUIET_AFTER {
                        continue;
                    }
                    look.said = true;
                    if let Some(take) = takes.iter().find(|t| &t.id == id && &t.path == path)
                        && take.gone != Some(library::Gone::Quiet) {
                            post.send(Msg::Rechecked(id.clone(), path.clone(), take.gone, Some(library::Gone::Quiet), None));
                        }
                }
                all.retain(|(id, path), look| look.ended.is_none() || takes.iter().any(|t| &t.id == id && &t.path == path));
                for take in takes {
                    let key = (take.id.clone(), take.path.clone());
                    if all.get(&key).is_some_and(|l| l.ended.is_none_or(|at| at.elapsed() < AWAY_EVERY)) {
                        continue;
                    }
                    let dir = take.path.parent().map(PathBuf::from).unwrap_or_default();
                    if all.values().filter(|l| l.ended.is_none() && l.dir == dir).count() >= AWAY_AT_ONCE {
                        continue;
                    }
                    if !checking.lock().is_ok_and(|mut c| c.insert(take.id.clone())) {
                        continue;
                    }
                    all.insert(key.clone(), Look { dir, began: Instant::now(), ended: None, said: false });
                    let (post, looks, checking) = (post.clone(), looks.clone(), checking.clone());
                    spawn("medio-away-take", move || {
                        // Its number and disk as the check read them, from the file it checked.
                        let seen = library::check(&take);
                        checking.lock().map(|mut c| c.remove(&take.id)).ok();
                        let now = seen.as_ref().err().copied();
                        let Ok(mut all) = looks.lock() else { return };
                        let said = all.get_mut(&key).is_some_and(|l| {
                            l.ended = Some(Instant::now());
                            l.said
                        });
                        if now != take.gone || said {
                            let was = if said { Some(library::Gone::Quiet) } else { take.gone };
                            post.send(Msg::Rechecked(take.id, take.path, was, now, seen.ok().map(|s| (s.file, s.disk))));
                        }
                    });
                }
            }
        });
    }

    /// [`library::check`], waited on no longer than [`CHECK_WAIT`] ([`timed_check`]), so a disk
    /// gone quiet holds the window no longer than that.
    pub fn check(&self, take: &Recording) -> Result<library::Seen, library::Gone> {
        if self.demo {
            return library::check(take);
        }
        timed_check(&self.post, &self.checking, take, None)
    }

    /// [`check`](Self::check), for a drag out of the window, which can't mark the take itself: why
    /// its file can't be read is posted, as [`Msg::Undragged`].
    pub fn drag_check(&self, take: &Recording) -> Result<library::Seen, library::Gone> {
        if self.demo {
            return library::check(take);
        }
        let undragged = |gone| Msg::Undragged(take.id.clone(), take.path.clone(), gone);
        timed_check(&self.post, &self.checking, take, Some(&undragged))
    }

    /// Checks a file the user chose as `take`'s (by Locate, or by Use This File, as it was when
    /// chosen: `stamp`), off the UI thread, so a disk slow to respond holds up nothing else: not
    /// Stop, the clock or the rest of the Library. Whether another take holds the file is told
    /// first by what the index keeps, its path or its number on its disk, then by reading only
    /// those takes' files, each waited on as Play waits ([`CHECK_WAIT`]); then by the files at
    /// the other takes' paths that may be it by another way (a folder's alias, a share mounted
    /// twice), read a disk at a time, side by side, as long as that. A take found away as it
    /// looks is said to be, as its next check would, and holds nothing: its file may be the one
    /// chosen. One whose disk doesn't respond in time holds the file: nothing says it's gone.
    /// What it finds comes back as [`Msg::Located`], under the look's number: a look put by since
    /// ([`Engine::drop_locate`], or another file chosen for the same take) marks nothing on disk.
    /// Looks for different takes go on side by side.
    pub fn locate(&self, take: Recording, path: PathBuf, others: Vec<Recording>, stamp: Option<library::Stamp>) -> u64 {
        let look = self.looks.fetch_add(1, Ordering::AcqRel) + 1;
        // The demo's files aren't on disk: its State answers, by the look's number.
        if self.demo {
            return look;
        }
        if let Ok(mut all) = self.wanted.lock() {
            all.insert(take.id.clone(), look);
        }
        let (post, all, checking) = (self.post(), self.wanted.clone(), self.checking.clone());
        spawn("medio-locate", move || {
            let id = take.id.clone();
            let wanted = || all.lock().is_ok_and(|a| a.get(&id) == Some(&look));
            let found = match whose(&post, &checking, &take, &path, &others) {
                Some(why) => Err(why),
                None => match &stamp {
                    Some(stamp) => library::approved_if(&take, &path, stamp, &wanted).map(|(r, tagged)| library::Located::Found(r, tagged)),
                    None => library::located_if(&take, &path, &wanted),
                },
            };
            if let Ok(mut a) = all.lock() && a.get(&id) == Some(&look) {
                a.remove(&id);
            }
            post.send(Msg::Located(look, take.id, path, found));
        });
        look
    }

    /// Puts by the look at a file chosen for take `id`: what it finds marks nothing on disk.
    /// Another take's goes on.
    pub fn drop_locate(&self, id: &str) {
        if let Ok(mut all) = self.wanted.lock() {
            all.remove(id);
        }
    }

    /// Whether `dir` is a folder there now, asked off the UI thread and waited on as Play waits
    /// ([`CHECK_WAIT`]): where a file picker opens, so a share gone quiet holds up neither Stop
    /// nor the clock before the picker is shown. Past the wait, or while an earlier look at it
    /// still hasn't answered, it's taken as not there, and the picker opens somewhere else.
    pub fn folder_answers(&self, dir: &std::path::Path) -> bool {
        if self.demo {
            return dir.is_dir();
        }
        let Ok(mut asking) = self.asking.lock() else { return false };
        if !asking.insert(dir.to_owned()) {
            return false;
        }
        drop(asking);
        let (said, answer) = channel();
        let (looked, asking) = (dir.to_owned(), self.asking.clone());
        spawn("medio-folder", move || {
            let there = looked.is_dir();
            asking.lock().map(|mut a| a.remove(&looked)).ok();
            let _ = said.send(there);
        });
        answer.recv_timeout(CHECK_WAIT).unwrap_or(false)
    }

    /// Reads the index, and finds again any take in `folders` it lost: the Library once every
    /// folder is read or 1 s has gone by, then each folder read after that ([`library::load`]).
    pub fn load_library(&self, folders: Vec<PathBuf>) {
        let post = self.post();
        spawn("medio-load", move || library::load(&folders, |loaded| post.send(Msg::Library(loaded)), |part| post.send(Msg::Answered(part))));
    }

    /// Writes the index on one thread, skipping to the newest when writes queue up. Before the
    /// index is read, it waits for it (`held`).
    pub fn save_library(&mut self, recordings: &[Recording]) {
        if !self.loaded && !self.demo {
            self.held = true;
            return;
        }
        self.send_library(recordings.to_vec(), None);
    }

    /// Writes the index through the same thread and waits for it, so an older write still
    /// under way can't land after this one. Only for the very end, when the app is going
    /// whatever happens: everywhere else waits for `Indexed` and keeps the window live. Before
    /// the index is read, over what it lists (`library::save_over`).
    pub fn flush_library(&mut self, recordings: &[Recording]) -> Result<(), Failure> {
        let (ack, done) = channel();
        self.held = false;
        self.send_library(recordings.to_vec(), Some(ack));
        done.recv_timeout(Duration::from_secs(10)).unwrap_or_else(|_| Err(Failure { words: "Writing the Library’s index took too long.".into(), system: None }))
    }

    /// Whether an index write is still on its way to disk, or waits for the index to be read: a
    /// quit waits for it.
    pub fn writing(&self) -> bool {
        self.held || self.unwritten.load(Ordering::Acquire) > 0
    }

    /// Whether the last write failed with nothing written since: a quit tries again first.
    pub fn stale(&self) -> bool {
        self.stale.load(Ordering::Acquire)
    }

    fn send_library(&mut self, recordings: Vec<Recording>, ack: Option<Ack>) {
        if self.demo {
            if let Some(ack) = ack {
                let _ = ack.send(Ok(()));
            }
            return;
        }
        let (removed, over) = (self.removed.clone(), !self.loaded);
        let post = self.post();
        let (unwritten, stale, handoffs) = (self.unwritten.clone(), self.stale.clone(), self.handoffs.clone());
        let saver = self.saver.get_or_insert_with(|| {
            let (tx, rx) = channel::<(Vec<Recording>, Vec<String>, Option<Ack>, bool)>();
            spawn("medio-save", move || {
                while let Ok((mut latest, mut removed, ack, mut over)) = rx.recv() {
                    let mut acks: Vec<Ack> = ack.into_iter().collect();
                    let mut count = 1;
                    while let Ok((newer, gone, ack, unread)) = rx.try_recv() {
                        (latest, removed, over) = (newer, gone, unread);
                        acks.extend(ack);
                        count += 1;
                    }
                    let save = if over { library::save_over } else { library::save };
                    let done = save(&latest, &removed).map_err(|e| index_failure(&e));
                    if let Ok(Some(kept)) = &done {
                        post.send(Msg::IndexKept(kept.clone()));
                    }
                    let done = done.map(|_| ());
                    // The takes it lists, or keeps out, that Stop, Move Again or Rename handed off:
                    // their stages go once the write is said, on a thread of their own, so a disk
                    // slow to answer as they go holds up no save and no quit. One a quit leaves
                    // goes at the next launch, which reads an index that lists its take.
                    let listed: Vec<library::Handoff> = match done.is_ok() {
                        true => {
                            let mut kept = handoffs.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            let (listed, rest) = std::mem::take(&mut *kept).into_iter().partition(|h| h.listed(&latest, &removed));
                            *kept = rest;
                            listed
                        }
                        false => Vec::new(),
                    };
                    // Marked before the count drops, so "nothing on its way" also says how the
                    // last one went.
                    stale.store(done.is_err(), Ordering::Release);
                    unwritten.fetch_sub(count, Ordering::AcqRel);
                    match &done {
                        Ok(()) => post.send(Msg::Indexed(library::listing(&latest))),
                        // Every failure says so, waited on or not: otherwise a take looks saved
                        // and is gone from the Library at the next launch.
                        Err(e) => {
                            eprintln!("medio: saving the library failed: {}", e.system.as_deref().unwrap_or(&e.words));
                            post.send(Msg::IndexFailed(e.clone()));
                        }
                    }
                    for ack in acks {
                        let _ = ack.send(done.clone());
                    }
                    if !listed.is_empty() {
                        spawn("medio-retire", move || listed.into_iter().for_each(library::Handoff::retire));
                    }
                }
            });
            tx
        });
        self.unwritten.fetch_add(1, Ordering::AcqRel);
        if saver.send((recordings, removed, ack, over)).is_err() {
            self.unwritten.fetch_sub(1, Ordering::AcqRel);
        }
    }

    /// Writes the preferences the same way.
    pub fn save_prefs(&mut self, p: &Prefs) {
        self.send_prefs(p.clone(), None);
    }

    /// Writes the preferences through the same thread and waits for it, at the very end: the
    /// folders takes were saved in must outlive a quit that comes a moment after the take. How
    /// it went: a failure, or no answer in 5 s, leaves the folders written last.
    pub fn flush_prefs(&mut self, p: &Prefs) -> Result<(), Failure> {
        let (ack, done) = channel();
        self.send_prefs(p.clone(), Some(ack));
        done.recv_timeout(Duration::from_secs(5)).unwrap_or_else(|_| Err(Failure { words: "Writing them took too long.".into(), system: None }))
    }

    /// Whether a write's answer is about the preferences as they are now, not a save that more
    /// changes came after: only that one says they're saved, or not.
    pub fn prefs_current(&self, rev: u64) -> bool {
        rev == self.prefs_sent
    }

    fn send_prefs(&mut self, p: Prefs, ack: Option<Ack>) {
        if self.demo {
            if let Some(ack) = ack {
                let _ = ack.send(Ok(()));
            }
            return;
        }
        let post = self.post();
        self.prefs_sent += 1;
        let rev = self.prefs_sent;
        let saver = self.prefs_saver.get_or_insert_with(|| {
            let (tx, rx) = channel::<(Prefs, u64, Option<Ack>)>();
            spawn("medio-prefs", move || {
                while let Ok((mut latest, mut rev, ack)) = rx.recv() {
                    let mut acks: Vec<_> = ack.into_iter().collect();
                    while let Ok((newer, newer_rev, ack)) = rx.try_recv() {
                        (latest, rev) = (newer, newer_rev);
                        acks.extend(ack);
                    }
                    let done = prefs::save(&latest).map_err(|e| {
                        eprintln!("medio: saving preferences failed: {e}");
                        Failure { words: reason(&e), system: Some(format!("{}: {e}", library::prefs_path().display())) }
                    });
                    match &done {
                        Ok(()) => post.send(Msg::PrefsWritten(latest.folders(), rev)),
                        Err(f) => post.send(Msg::PrefsFailed(f.clone(), rev)),
                    }
                    for ack in acks {
                        let _ = ack.send(done.clone());
                    }
                }
            });
            tx
        });
        let _ = saver.send((p, rev, ack));
    }

    /// Starts a take of the Mac's sound into a stage beside `draft`'s path. Its file carries the
    /// draft's entry from the start (`Output::mark`), so a take Medio couldn't finish is listed
    /// when the next launch moves it out.
    pub fn start_audio(&self, target: medio_tap::Target, draft: Recording, audio: AudioSettings) {
        let post = self.post();
        spawn("medio-start", move || {
            let path = draft.path.clone();
            let stage = match make_stage(&draft) {
                Ok(stage) => stage,
                Err(e) => return post.send(Msg::StartFailed(e, Some(Fix::Folder(Kind::Audio)))),
            };
            let staged = stage.file(&path);
            match medio_tap::Capture::start(medio_tap::CaptureOptions { target, path: staged.clone(), audio }) {
                Ok(capture) => match stage.hold(&staged) {
                    Ok(output) => {
                        output.mark(&draft);
                        post.send(Msg::Started(Live::Audio(Box::new(capture)), output))
                    }
                    Err((stage, e)) => {
                        drop(capture);
                        stage.discard(&staged);
                        post.send(Msg::StartFailed(unheld(&staged, &e), None));
                    }
                },
                Err(e) => {
                    stage.discard(&staged);
                    post.send(Msg::StartFailed(tap_failure(&e, Stage::Start), None));
                }
            }
        });
    }

    /// [`Engine::start_audio`] for the screen: all of its display, or only `area` of it.
    /// Opens a microphone to hear it at rest, off the UI thread, where a Bluetooth or USB device
    /// can take a while to start: what comes of it is [`Msg::Listening`].
    pub fn listen(&self, uid: String) {
        let post = self.post();
        spawn("medio-listen-open", move || {
            let monitor = medio_tap::Monitor::start(Some(&uid)).map(Box::new);
            post.send(Msg::Listening(uid, monitor));
        });
    }

    /// Lets a microphone heard at rest go, off the UI thread, which stopping it can hold up.
    pub fn unlisten(&self, monitor: Box<medio_tap::Monitor>) {
        spawn("medio-listen-close", move || drop(monitor));
    }

    pub fn start_screen(&self, target: medio_screen::Target, draft: Recording, settings: VideoSettings, area: Option<medio_screen::Area>) {
        let post = self.post();
        spawn("medio-start", move || {
            let path = draft.path.clone();
            let stage = match make_stage(&draft) {
                Ok(stage) => stage,
                Err(e) => return post.send(Msg::StartFailed(e, Some(Fix::Folder(Kind::Screen)))),
            };
            let staged = stage.file(&path);
            match medio_screen::Capture::start(medio_screen::CaptureOptions { target, path: staged.clone(), settings, area }) {
                Ok(capture) => match stage.hold(&staged) {
                    Ok(output) => {
                        output.mark(&draft);
                        post.send(Msg::Started(Live::Screen(Box::new(capture)), output))
                    }
                    Err((stage, e)) => {
                        drop(capture);
                        stage.discard(&staged);
                        post.send(Msg::StartFailed(unheld(&staged, &e), None));
                    }
                },
                Err(e) => {
                    stage.discard(&staged);
                    // The capture's own look found the display gone, or none of the apps on it.
                    // The windows as they are now come first, so what the alert says of the picks
                    // and where focus goes are read from this look, not from the last poll's.
                    let fix = matches!(e.action, "Finding the display" | "Finding the apps").then_some(Fix::Display);
                    if fix.is_some() && let Ok(now) = medio_screen::windowed_apps() {
                        post.send(Msg::Windows(now));
                    }
                    post.send(Msg::StartFailed(screen_failure(&e, Stage::Start), fix))
                }
            }
        });
    }

    /// Finalizes the file and builds its library entry.
    pub fn stop(&self, live: Live, output: library::Output, draft: Recording) {
        let (post, handoffs) = (self.post(), self.handoffs.clone());
        spawn("medio-stop", move || {
            let mut output = output;
            match live.finish(&mut output, draft) {
                Ok((take, unmoved)) => {
                    // The file carries its own entry, so it's found again should the index miss
                    // it: written through the handle held since it was made. Where it can't,
                    // its stage stays with the record of where it went, until an index lists it.
                    let tagged = output.tag(&take);
                    if !tagged && let Some(handoff) = output.hand_off(&take) {
                        handoffs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(handoff);
                    }
                    post.send(Msg::Saved(take, tagged, unmoved))
                }
                Err((e, kept)) => post.send(Msg::SaveFailed(e, kept)),
            }
        });
    }

    /// Trim: the parts of `from` that `keep` names, each at its speed, into a new take beside
    /// it, `draft` (`medio_screen::cut`: copied as they are where every part keeps its speed,
    /// encoded again as `how` says where one doesn't). Written in a stage of its own and moved out
    /// to its name as a recording is: never over another file, and tagged with its entry. How far
    /// it is goes to the page as it goes; `replace` comes back with the take.
    pub fn trim(&self, from: Recording, draft: Recording, keep: Vec<medio_screen::Part>, how: medio_screen::Reencode, replace: bool) {
        let (post, handoffs) = (self.post(), self.handoffs.clone());
        spawn("medio-trim", move || {
            let id = from.id.clone();
            let failed = |e: Failure| Msg::TrimFailed(id.clone(), e);
            let stage = match make_stage(&draft) {
                Ok(stage) => stage,
                Err(e) => return post.send(failed(e)),
            };
            let staged = stage.file(&draft.path);
            let mut told = -1.0f32;
            let tell = |p: f32| {
                if p - told >= 0.02 || (p >= 1.0 && told < 1.0) {
                    told = p;
                    post.send(Msg::Trimming(id.clone(), p));
                }
            };
            let made = match medio_screen::cut(&from.path, &staged, &keep, how, tell) {
                Ok(made) => made,
                Err(e) => {
                    stage.discard(&staged);
                    let words = if !how.shrink.is_none() {
                        "Medio couldn’t make a smaller file of the parts kept. Choose another size, or check that the disk has room, then try again."
                    } else if keep.iter().any(medio_screen::Part::retimed) {
                        "Medio couldn’t make a new file with the parts kept at their speeds. Check that the disk has room, then try again."
                    } else {
                        "Medio couldn’t copy the parts kept into a new file. Check that the disk has room, then try again."
                    };
                    return post.send(failed(Failure { words: words.into(), system: Some(e.to_string()) }));
                }
            };
            let mut output = match stage.hold(&staged) {
                Ok(output) => output,
                Err((stage, e)) => {
                    stage.discard(&staged);
                    return post.send(failed(Failure { words: "Medio couldn’t open the new file it made. Try again.".into(), ..unheld(&staged, &e) }));
                }
            };
            output.mark(&draft);
            let mut take = Recording { seconds: made.seconds, bytes: output.bytes().unwrap_or_default(), ..draft.clone() };
            // Encoded again, it's what the encoder made it: smaller, or in another codec.
            if let Some(plan) = &made.plan {
                take.encoded(plan);
            }
            let Some(made) = output.publish(&draft.path, Some(&take)) else {
                return post.send(failed(Failure { words: "Its new file was moved or deleted before Medio could add it to the Library.".into(), system: Some(draft.path.display().to_string()) }));
            };
            let take = Recording { file: Some(made.file), disk: made.disk, path: made.path, bytes: made.bytes, ..take };
            let tagged = output.tag(&take);
            if !tagged && let Some(handoff) = output.hand_off(&take) {
                handoffs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(handoff);
            }
            post.send(Msg::Trimmed { from: id.clone(), take, tagged, unmoved: made.unmoved, replace })
        });
    }

    /// Move Again: takes a take kept in its stage out to its folder (`library::move_out`).
    pub fn move_out(&self, take: Recording) {
        let (post, handoffs) = (self.post(), self.handoffs.clone());
        spawn("medio-move", move || match library::move_out(&take) {
            // Checked where it is now, here off the UI thread: one that didn't play when it was
            // checked stays said so until it does. What the take is known by until an index
            // lists it (its tag, or the record of where it went) says it may not play from the
            // move on, and only a check that finds it plays, written there, says otherwise: where
            // that can't be written, a launch before an index lists it says it may not play,
            // never that it plays unchecked. Carrying no tag, its stage stays with the record of
            // where it went, until an index lists it there.
            Ok((moved, tagged, handoff)) => {
                let plays = medio_screen::playable(&moved.path).is_some();
                let moved = Recording { may_not_play: !plays, ..moved };
                if plays {
                    match &handoff {
                        Some(handoff) => {
                            handoff.note(&moved);
                        }
                        None if tagged => {
                            library::tag(&moved);
                        }
                        None => {}
                    }
                }
                if let Some(handoff) = handoff {
                    handoffs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(handoff);
                }
                post.send(Msg::MovedOut(moved, tagged, plays))
            }
            Err(library::Unmoved::Lost(gone, displaced)) => post.send(Msg::MoveOutLost(take.id, gone, displaced)),
            Err(library::Unmoved::Stuck(e)) => {
                let dir = library::meant_path(&take.path).and_then(|p| p.parent().map(std::path::Path::to_path_buf)).unwrap_or_default();
                post.send(Msg::MoveOutFailed(take.id, Failure { words: unmoved_words(&dir, &e), system: Some(format!("{}: {e}", dir.display())) }))
            }
        });
    }

    /// Writes a take's entry onto its file again (`library::tag`), off the main thread, as it
    /// comes back: its disk may be slow to answer.
    pub fn retag(&self, take: Recording) {
        let post = self.post();
        spawn("medio-tag", move || {
            let tagged = library::tag(&take);
            post.send(Msg::Retagged(take.id, tagged));
        });
    }

    /// Lets go of a capture that started after its take was given up (a quit while it started).
    /// Stopping it can wait on the system, so it's done off the main thread; its file holds
    /// nothing and goes with it, from its stage, where no other file is. Says so when it's done,
    /// so a quit can go on.
    pub fn discard(&self, live: Live, output: library::Output) {
        let post = self.post();
        spawn("medio-discard", move || {
            drop(live);
            output.discard();
            post.send(Msg::Discarded);
        });
    }

    /// Lets go of a capture no take is waiting for, off the main thread, and of its file.
    pub fn release(&self, live: Live, output: library::Output) {
        spawn("medio-release", move || {
            drop(live);
            output.discard();
        });
    }

    /// Moves a take's file to the Trash, if the file at its path is still the take: one moved,
    /// or replaced by another in Finder, is left alone, and so is one put there as it went.
    pub fn trash(&self, take: Recording) {
        let post = self.post();
        spawn("medio-trash", move || match library::trash_take(&take) {
            Ok(landed) => post.send(Msg::Trashed(take.id, landed)),
            Err(library::Kept::Gone(gone)) => post.send(Msg::TrashRefused(take.id, gone)),
            Err(library::Kept::Failed(e)) => post.send(Msg::TrashFailed(trash_failure(&take.path, e))),
            Err(library::Kept::Changed(stray)) => post.send(Msg::TrashChanged(take.id, stray)),
        });
    }

    /// Rename: the take's own file given its new title, in `dir` with extension `ext`, or the
    /// next free name beside it (`library::rename_file`), off the main thread, as its disk may be
    /// slow to answer.
    pub fn rename(&self, take: Recording, dir: PathBuf, ext: String) {
        let (post, handoffs) = (self.post(), self.handoffs.clone());
        // Moved out carrying no tag, and listed by no index yet: the record of where it went
        // follows it to the new name, reserved here, before the write sent with the rename (which
        // lists the old name) can retire it. The lock is held for that alone, never for a disk's
        // work, so a share gone quiet as one take is renamed holds up no other take's save.
        let handed = handoffs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter_mut().find(|h| h.id == take.id).map(library::Handoff::reserve);
        spawn("medio-rename", move || {
            // Its new name is found free here too, as its disk may be slow to answer: never
            // over another file, and one that takes the name meanwhile pushes it to the next.
            let to = library::fresh_path(&dir, &take.title, &ext);
            let done = library::rename_file(&take, &to, handed.as_deref());
            // Done: the handoff waits for a write that lists the new name, as does the one a
            // take carrying no tag of its own was given for the rename.
            let mut kept = handoffs.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if handed.is_some() && let Some(h) = kept.iter_mut().find(|h| h.id == take.id) {
                h.renamed(done.as_ref().ok().map(|(new, _, _)| new.as_path()));
            }
            let done = done.map(|(new, tagged, journal)| {
                kept.extend(journal);
                (new, tagged)
            });
            drop(kept);
            post.send(Msg::FileRenamed(take.id, take.path, done))
        });
    }

    /// Reads the room left on the volume holding `dir`, and `file`'s size, off the UI thread, and
    /// says what it read (`Msg::Room`): a disk slow to answer, or one gone quiet, never holds the
    /// window, or Stop, up, nor another folder's read. Scenes read nothing.
    pub fn sample_room(&mut self, dir: PathBuf, file: Option<std::fs::File>) {
        if self.demo {
            return;
        }
        let post = self.post();
        let room = self.room.entry(dir.clone()).or_insert_with(|| {
            let (tx, rx) = channel::<Option<std::fs::File>>();
            let dir = dir.clone();
            spawn("medio-room", move || {
                while let Ok(file) = rx.recv() {
                    let bytes = file.and_then(|f| f.metadata().ok()).map(|m| m.len());
                    post.send(Msg::Room(dir.clone(), library::free_space(&dir), bytes));
                }
            });
            tx
        });
        let _ = room.send(file);
    }

    /// Takes a picture of display `id`, at most `widest` pixels wide, off the UI thread, and says
    /// what it took (`Msg::Shot`). Asks made while one is being taken come to one, the newest:
    /// a slow picture never leaves a queue behind it. Scenes take none.
    pub fn snapshot(&mut self, id: u32, widest: u32) {
        if self.demo {
            return;
        }
        let post = self.post();
        let shots = self.shots.get_or_insert_with(|| {
            let (tx, rx) = channel::<(u32, u32)>();
            spawn("medio-shot", move || {
                while let Ok(mut ask) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        ask = newer;
                    }
                    post.send(Msg::Shot(ask.0, medio_screen::snapshot(ask.0, ask.1).ok()));
                }
            });
            tx
        });
        let _ = shots.send((id, widest));
    }

    /// Keeps `handoff` (a take Medio's quit finished, moved out carrying no tag) until a write of
    /// the index lists it, as Stop's are kept: where none does, its stage stays with the record
    /// of where it went, for the next launch to list it from.
    pub fn hand_off(&self, handoff: library::Handoff) {
        self.handoffs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(handoff);
    }

    /// Moves a trashed file back to where it was.
    pub fn untrash(&self, take: Recording, from: PathBuf) {
        let post = self.post();
        spawn("medio-untrash", move || match library::untrash(&take, &from) {
            Ok(back) => post.send(Msg::Restored(take.id, back)),
            Err(e) => {
                let (failure, again) = restore_failure(&from, &take.path, &e);
                let stray = e.get_ref().and_then(|e| e.downcast_ref::<library::TrashChanged>()).and_then(|c| c.0.as_ref().map(|d| d.at.clone()));
                post.send(Msg::RestoreFailed(take.id, failure, again, stray))
            }
        });
    }

    /// Looks in `dir` for takes Medio made that the Library doesn't list (by the entry each
    /// carries), off the UI thread: once through, each found checked again and tagged there too,
    /// and a look that couldn't finish says why.
    pub fn find_takes(&self, dir: PathBuf, listed: Vec<Recording>) {
        let post = self.post();
        spawn("medio-find", move || {
            let found = match library::found_in(std::slice::from_ref(&dir), &listed) {
                (mut found, None) => {
                    found.settle(&listed);
                    Ok(found)
                }
                (_, Some(e)) => Err((folder_read_failure(&dir, &e), e.raw_os_error() == Some(libc::EPERM))),
            };
            post.send(Msg::Found(dir, found))
        });
    }
}

/// The folder `draft` is saved to, made if it isn't there, and the take's stage in it, keeping the
/// draft as its record ([`library::Stage::note`]). Making the stage proves the folder can be
/// written to, so a folder that exists but is read-only (or a locked drive) is named a folder
/// problem with its fix in Settings.
fn make_stage(draft: &Recording) -> Result<library::Stage, Failure> {
    let dir = draft.path.parent().unwrap_or(std::path::Path::new("/"));
    let failed = |e: std::io::Error| Failure { words: folder_failure(dir, &e), system: Some(format!("{}: {e}", dir.display())) };
    std::fs::create_dir_all(dir).map_err(failed)?;
    let stage = library::Stage::make(dir).map_err(failed)?;
    // Before the recorder makes the file: a crash as it starts still leaves it named.
    stage.note(draft);
    Ok(stage)
}

/// Why a take is still in its stage, in a temporary folder in `dir`, as words: what kept it from
/// `dir`, and that it plays from there until the next launch moves it out.
pub fn unmoved_words(dir: &std::path::Path, e: &std::io::Error) -> String {
    format!("{} {UNMOVED_REST}", unmoved_why(dir, e))
}

/// What follows why a take was kept in its stage, in a toast: the Last Take card says where it
/// is in its own line, so it shows why alone and when Medio tries again.
pub const UNMOVED_REST: &str = "It plays from a temporary folder there. Medio tries again the next time it opens.";

/// [`UNMOVED_REST`]'s first sentence, and what takes its place for a take that may not play.
pub const PLAYS_THERE: (&str, &str) = ("It plays from a temporary folder there.", "The file is still in a temporary folder there and may not play.");

/// Why a take couldn't be moved out of its stage into `dir`, as one sentence.
pub fn unmoved_why(dir: &std::path::Path, e: &std::io::Error) -> String {
    unmoved_reason(dir, e).unwrap_or_else(|| format!("Medio couldn’t move the recording into {}.", crate::format::tilde(dir)))
}

/// The same where the error says why: a disk that's full, read-only or not there, or a folder
/// Medio isn't let into. Otherwise nothing.
pub fn unmoved_reason(dir: &std::path::Path, e: &std::io::Error) -> Option<String> {
    use std::io::ErrorKind;
    let tilde = crate::format::tilde(dir);
    Some(match e.kind() {
        ErrorKind::PermissionDenied => format!("Medio isn’t allowed to move files into {tilde}."),
        ErrorKind::ReadOnlyFilesystem => format!("{tilde} is on a disk that can’t be written to."),
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => format!("The disk holding {tilde} is full."),
        ErrorKind::NotFound => format!("{tilde} can’t be found. Its disk may not be connected."),
        _ => return None,
    })
}

/// Why a take didn't start where the file the recorder made can't be opened, to be held. What
/// macOS said is said of the folder the take was meant for: its stage's name means nothing.
fn unheld(staged: &std::path::Path, e: &std::io::Error) -> Failure {
    let dir = library::meant_path(staged).and_then(|p| p.parent().map(std::path::Path::to_path_buf)).unwrap_or_else(|| staged.to_path_buf());
    Failure { words: "Medio couldn’t open the file it was recording to. Try again.".into(), system: Some(format!("{}: {e}", dir.display())) }
}

/// Why a folder can't take a recording, as words: the folder as Finder's path bar would have it
/// from home, and the reason without the system's error number.
pub fn folder_failure(dir: &std::path::Path, e: &std::io::Error) -> String {
    use std::io::ErrorKind;
    let dir = crate::format::tilde(dir);
    match e.kind() {
        ErrorKind::PermissionDenied => format!("Medio isn’t allowed to save files in {dir}."),
        ErrorKind::ReadOnlyFilesystem => format!("{dir} is on a disk that can’t be written to."),
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => format!("The disk holding {dir} is full."),
        ErrorKind::NotFound => format!("{dir} can’t be found. Its disk may not be connected."),
        _ => {
            let why = e.to_string();
            let why = why.split(" (os error").next().unwrap_or(&why);
            let mut chars = why.chars();
            let why = chars.next().map_or(String::new(), |c| c.to_lowercase().chain(chars).collect());
            format!("Medio can’t save files in {dir}: {why}.")
        }
    }
}

/// What went wrong, as words someone can act on, and the system's own account of it, which
/// the alert keeps for its tooltip and Copy Details. Medio's own diagnosis has no system part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub words: String,
    pub system: Option<String>,
}

impl Failure {
    pub fn words(words: impl Into<String>) -> Self {
        Failure { words: words.into(), system: None }
    }
}

/// What a failed start is fixed by: the kind's folder (in Settings), or the display or the apps
/// on it (on the Record page).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fix {
    Folder(Kind),
    Display,
}

/// When a capture failed, which decides how its words read: a start or a finish is a sentence
/// with what to do; a take cut short is a clause the saved note goes on from ("…. The 4:12
/// before that is saved.").
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Start,
    Live,
    Finish,
}

/// A Core Audio failure in words. The four-character code stays in the system part.
pub fn tap_failure(e: &medio_tap::Error, stage: Stage) -> Failure {
    let a = e.action;
    let file = a.contains("file") || a.contains("writer") || a.contains("Writing");
    let words = match stage {
        Stage::Start if a == "Finding the microphone" => "That microphone isn’t connected now. Connect it, or choose another, then record.",
        Stage::Start if a.contains("microphone") => "Medio can’t record from that microphone. Choose another, then record.",
        Stage::Start if a.contains("encoder") => "This Mac couldn’t set up a file in that format. Try another format or quality.",
        Stage::Start if file => "Medio couldn’t create the recording file. Try again, or choose another folder in Settings.",
        Stage::Start => "macOS wouldn’t let Medio listen. Try again, or quit and reopen the apps you’re recording.",
        Stage::Live if file => "The sound couldn’t be written to the file",
        Stage::Live if a.contains("microphone") => "The microphone was disconnected",
        Stage::Live => "macOS stopped sending the sound",
        Stage::Finish => "The file couldn’t be finished. Check that the disk has room, then record again.",
    };
    Failure { words: words.into(), system: Some(e.to_string()) }
}

/// A ScreenCaptureKit or AVFoundation failure in words. What macOS said stays in the system part;
/// Medio's own findings (no display, no picture) need none.
pub fn screen_failure(e: &medio_screen::Error, stage: Stage) -> Failure {
    let (a, m) = (e.action, e.message.as_str());
    let ours = |words: &str| Failure::words(words);
    let late = m.contains("didn’t answer in time");
    let words = match stage {
        Stage::Start if a == "Finding the display" => return ours("That display isn’t connected now. Choose another display, then record."),
        Stage::Start if a == "Finding the apps" => return ours("None of those apps has a window on this display now. Choose others, or record the whole display."),
        Stage::Start if a == "Setting up the encoder" => "This Mac can’t encode that format at this size. Try another format or a lower quality.",
        Stage::Start if a == "Creating the recording file" => "Medio couldn’t create the movie file. Try again, or choose another folder in Settings.",
        Stage::Start if late => "macOS didn’t answer in time. Try again in a moment.",
        Stage::Start if a == "Finding what’s on screen" => "macOS didn’t say what’s on screen. Try again in a moment.",
        Stage::Start => "macOS wouldn’t start the screen recording. Try again, or quit and reopen Medio.",
        Stage::Live if a == "Writing the recording" => "The movie couldn’t be written to the file",
        Stage::Live => "macOS stopped the screen recording",
        Stage::Finish if m == medio_screen::NO_PICTURE_ARRIVED => return ours("No picture arrived from the display. Try recording it again."),
        Stage::Finish if m == medio_screen::NO_PICTURE_SAVED => return ours("No picture could be saved: the encoder couldn’t keep up. Try a lower frame rate or quality."),
        Stage::Finish if late => "macOS didn’t finish the movie in time. Try recording again.",
        Stage::Finish if a == "Recording the screen" => "macOS stopped the screen recording before any picture was saved. Try recording again.",
        Stage::Finish => "The movie couldn’t be finished. Check that the disk has room, then record again.",
    };
    Failure { words: words.into(), system: Some(e.to_string()) }
}

/// Why a take's file wouldn't go to the Trash, as a sentence with what to do.
fn trash_failure(path: &std::path::Path, system: String) -> Failure {
    let words = if path.exists() {
        "Check that its disk is connected and that you can change files in its folder, then try again."
    } else {
        "Its file isn’t where it was saved. It may have been moved, renamed or deleted in Finder."
    };
    Failure { words: words.into(), system: Some(format!("{}: {system}", path.display())) }
}

/// Why the settings couldn't be written, in Medio's words: a sentence of its own, under a title
/// that already says they weren't saved, without the system's error number.
fn reason(e: &std::io::Error) -> String {
    use std::io::ErrorKind;
    match e.kind() {
        ErrorKind::PermissionDenied => "Medio isn’t allowed to change its settings file.".to_owned(),
        ErrorKind::ReadOnlyFilesystem => "The disk holding its settings can’t be written to.".to_owned(),
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "The disk is full.".to_owned(),
        _ => {
            let why = e.to_string();
            let why = why.split(" (os error").next().unwrap_or(&why);
            let mut chars = why.chars();
            chars.next().map_or(String::new(), |c| c.to_uppercase().chain(chars).collect::<String>() + ".")
        }
    }
}

/// Why a folder chosen to add recordings from couldn't be looked in, as a sentence.
pub(crate) fn folder_read_failure(dir: &std::path::Path, e: &std::io::Error) -> Failure {
    use std::io::ErrorKind;
    let words = match e.kind() {
        ErrorKind::NotFound if dir.exists() => "Medio couldn’t finish looking through it. Check that its disk is connected, then try again.",
        ErrorKind::NotFound => "The folder isn’t there now. Reconnect its disk, then try again.",
        // macOS's privacy settings, which Finder's Get Info can't change: the switch that can.
        ErrorKind::PermissionDenied if e.raw_os_error() == Some(libc::EPERM) => return Failure { words: library::privacy_words("macOS doesn’t let Medio look in it.", dir), system: Some(format!("{}: {e}", dir.display())) },
        ErrorKind::PermissionDenied => "Medio isn’t allowed to look in it. Check its permissions in Finder’s Get Info, then try again.",
        _ => "Medio couldn’t finish looking through it. Try again, or choose another folder.",
    };
    Failure { words: words.into(), system: Some(format!("{}: {e}", dir.display())) }
}

/// Why Undo couldn't put a take's file back, as a sentence with what to do, and whether Undo
/// could still work: only while the file is in the Trash.
fn restore_failure(from: &std::path::Path, to: &std::path::Path, e: &std::io::Error) -> (Failure, bool) {
    use std::io::ErrorKind;
    let system = Some(format!("{} → {}: {e}", from.display(), to.display()));
    // A disk that isn't connected hides the Trash on it, and the folder: neither is gone, so
    // Undo stays for when it's back.
    let offline = |p: &std::path::Path| library::volume(p).filter(|disk| !std::path::Path::new("/Volumes").join(disk).exists());
    let words = if e.get_ref().is_some_and(|e| e.is::<library::NotTheTake>()) {
        return (Failure { words: "The file in the Trash with its name is a different one, so Medio leaves it there. If the recording is still in the Trash, open the Trash and choose Put Back.".into(), system }, false);
    } else if let Some(library::TrashChanged(stray)) = e.get_ref().and_then(|e| e.downcast_ref::<library::TrashChanged>()) {
        let words = match stray {
            None => "The file in the Trash changed before Medio could put the recording back, so nothing was put back. If the recording is still in the Trash, open the Trash and choose Put Back.".to_owned(),
            Some(library::Displaced { at, .. }) => format!("The file in the Trash changed before Medio could put the recording back. The file that moved is now “{}” in {}, and Medio couldn’t return it to the Trash.", crate::format::one_line(&at.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()), crate::format::one_line(&at.parent().map(crate::format::tilde).unwrap_or_default())),
        };
        return (Failure { words, system }, false);
    } else if let Some(disk) = offline(from).or_else(|| offline(to)) {
        format!("“{disk}” isn’t connected. Reconnect it, then press Undo again to put the recording back.")
    } else if !from.exists() && to.exists() && e.kind() == ErrorKind::InvalidData {
        return (Failure { words: "It’s no longer in the Trash. A file with its name is there, but Medio can’t tell whether it’s the recording, so it’s left as it is.".into(), system }, false);
    } else if !from.exists() && to.exists() {
        return (Failure { words: "It’s no longer in the Trash, and another file has its name now. That file is left as it is.".into(), system }, false);
    } else if !from.exists() {
        return (Failure { words: "It’s no longer in the Trash. The Trash may have been emptied.".into(), system }, false);
    } else if to.parent().is_some_and(|dir| !dir.exists()) {
        "Its folder can’t be found. Reconnect the recording’s disk, then try Undo again.".to_owned()
    } else if matches!(e.kind(), ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem) {
        let dir = to.parent().map(crate::format::tilde).unwrap_or_default();
        format!("Medio isn’t allowed to put files in {dir}. Open the Trash and choose Put Back instead.")
    } else {
        "Try Undo again, or open the Trash and choose Put Back.".to_owned()
    };
    (Failure { words, system }, true)
}

/// Why a take's file couldn't take its new title, as a sentence: the title is Medio's, so it
/// stands either way.
pub fn rename_failure(path: &std::path::Path, e: &std::io::Error) -> Failure {
    use std::io::ErrorKind;
    let words = match e.kind() {
        ErrorKind::NotFound => "Its file isn’t where it was saved. It may have been moved, renamed or deleted in Finder.",
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => "Medio isn’t allowed to change files in its folder, so the new title shows in Medio only.",
        ErrorKind::Unsupported => "Its disk can’t rename a file safely, so the new title shows in Medio only.",
        _ => "The new title shows in Medio only. Try renaming it again.",
    };
    Failure { words: words.into(), system: Some(format!("{}: {e}", path.display())) }
}

/// Why the Library's index couldn't be written, as a clause, with the file and the system's
/// words kept for Copy Details.
pub fn index_failure(e: &std::io::Error) -> Failure {
    use std::io::ErrorKind;
    // An unreadable index that couldn't be moved aside: nothing is written over it.
    let unkept = e.get_ref().is_some_and(|e| e.is::<library::Unkept>());
    let words = match e.kind() {
        _ if unkept => library::UNKEPT,
        ErrorKind::PermissionDenied => "Medio isn’t allowed to change its Library file",
        ErrorKind::ReadOnlyFilesystem => "The disk holding the Library file can’t be written to",
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "The disk is full",
        _ => "The Library file couldn’t be written",
    };
    Failure { words: words.into(), system: Some(format!("{}: {e}", library::index_file().display())) }
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().name(name.into()).spawn(f).expect("spawn a worker thread");
}
