//! Work that must stay off the UI thread: starting and finalizing captures,
//! watching which apps play, and reading and writing the library index.
//! Workers post a [`Msg`] and wake the window.

use crate::library::{self, Recording};
use medio_tap::{AppSource, Capture, CaptureOptions, Format, Permission, Target};
use rune::{TrayEvent, Waker};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

pub enum Msg {
    Apps(Vec<AppSource>),
    Permission(Permission),
    Library(Vec<Recording>),
    Started(Box<Capture>),
    StartFailed(String),
    Saved(Recording),
    SaveFailed(String),
    Trashed(String),
    TrashFailed(String),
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

pub struct Engine {
    post: Post,
    rx: Receiver<Msg>,
    saver: Option<Sender<Vec<Recording>>>,
}

impl Engine {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Engine { post: Post { tx, waker: None }, rx, saver: None }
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

    /// Lists apps and checks the permission every 1.5 s, posting changes.
    pub fn watch_apps(&self) {
        let post = self.post();
        spawn("medio-apps", move || {
            let (mut apps, mut permission) = (None, None);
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
                std::thread::sleep(Duration::from_millis(1500));
            }
        });
    }

    pub fn load_library(&self) {
        let post = self.post();
        spawn("medio-load", move || post.send(Msg::Library(library::load())));
    }

    /// Writes the index on one thread, skipping to the newest when writes queue up.
    pub fn save_library(&mut self, recordings: &[Recording]) {
        let saver = self.saver.get_or_insert_with(|| {
            let (tx, rx) = channel::<Vec<Recording>>();
            spawn("medio-save", move || {
                while let Ok(mut latest) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        latest = newer;
                    }
                    if let Err(e) = library::save(&latest) {
                        eprintln!("medio: saving the library failed: {e}");
                    }
                }
            });
            tx
        });
        let _ = saver.send(recordings.to_vec());
    }

    pub fn start(&self, target: Target, path: PathBuf, format: Format) {
        let post = self.post();
        spawn("medio-start", move || {
            if let Some(dir) = path.parent()
                && let Err(e) = std::fs::create_dir_all(dir) {
                    return post.send(Msg::StartFailed(format!("Couldn't create {}: {e}", dir.display())));
                }
            match Capture::start(CaptureOptions { target, path, format }) {
                Ok(capture) => post.send(Msg::Started(Box::new(capture))),
                Err(e) => post.send(Msg::StartFailed(e.to_string())),
            }
        });
    }

    /// Finalizes the file and builds its library entry.
    pub fn stop(&self, capture: Box<Capture>, draft: Recording) {
        let post = self.post();
        spawn("medio-stop", move || match capture.stop() {
            Ok(done) => {
                let bytes = std::fs::metadata(&done.path).map_or(0, |m| m.len());
                post.send(Msg::Saved(Recording {
                    path: done.path,
                    seconds: done.seconds,
                    sample_rate: done.sample_rate,
                    bytes,
                    wave: library::wave_from_peaks(&done.peaks),
                    silent: !done.heard_signal,
                    ..draft
                }));
            }
            Err(e) => post.send(Msg::SaveFailed(e.to_string())),
        });
    }

    pub fn trash(&self, id: String, path: PathBuf) {
        let post = self.post();
        spawn("medio-trash", move || match library::trash(&path) {
            Ok(()) => post.send(Msg::Trashed(id)),
            Err(e) => post.send(Msg::TrashFailed(e)),
        });
    }
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().name(name.into()).spawn(f).expect("spawn a worker thread");
}
