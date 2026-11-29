//! Cuts a movie or sound file down to the parts of it to keep, without encoding anything again:
//! AVFoundation copies the samples those parts are made of into a new file, in order. A part
//! that begins between two keyframes takes the samples back to the keyframe before it, with an
//! edit list that starts it where it was cut, so it plays from there and nothing kept is lost.

use std::path::Path;
use std::sync::Mutex;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_av_foundation::{
    AVAsset, AVAssetExportPresetPassthrough, AVAssetExportSession, AVAssetExportSessionStatus, AVFileType,
    AVFileTypeMPEG4, AVFileTypeQuickTimeMovie, AVFileTypeWAVE, AVMutableComposition, AVURLAsset,
};
use objc2_core_media::{CMTime, CMTimeRange};
use objc2_foundation::NSURL;

use crate::{Error, Result};

const ACTION: &str = "Cutting the take";

/// A tick that falls on every frame at 24, 25, 30, 50, 60, 90 and 120 fps, and on every sample
/// at 44.1, 48 and 96 kHz: a cut made at a frame or a sample is made there exactly.
const TICKS: i32 = 14_112_000;

/// How long a copy may go without moving on before it's given up: the copy moves on all the
/// time, a whole take in seconds.
const STALLED: Duration = Duration::from_secs(60);

/// Writes the parts of `from` that `keep` names (each a start and an end, in seconds, in order and
/// apart) into a new file at `to`, one after the other, and says how long it plays. Its kind is
/// read off `to`'s extension (`mov`, `mp4`, `m4a` or `wav`), and a file already at `to` is an
/// error, never written over. `progress` hears how far it is, from 0 to 1, as it goes. Reads and
/// writes whole files, so it's never called on the main thread.
#[allow(deprecated)]
pub fn cut(from: &Path, to: &Path, keep: &[(f64, f64)], mut progress: impl FnMut(f32)) -> Result<f64> {
    let kind = file_type(to).ok_or(Error::new(ACTION, "Medio can’t save that kind of file"))?;
    if keep.is_empty() || keep.iter().any(|&(a, b)| !(a.is_finite() && b.is_finite() && a >= 0.0 && b > a)) {
        return Err(Error::new(ACTION, "there’s nothing to keep"));
    }
    if to.exists() {
        return Err(Error::new(ACTION, "a file is already where it was to go"));
    }
    let (source, dest) = (url(from)?, url(to)?);
    // SAFETY: no options; the asset is read only through AVFoundation's own calls, which wait for it.
    let asset: Retained<AVAsset> = Retained::into_super(unsafe { AVURLAsset::URLAssetWithURL_options(&source, None) });
    let composition = unsafe { AVMutableComposition::composition() };
    let mut at = 0i64;
    for &(start, end) in keep {
        let (start, end) = (ticks(start), ticks(end));
        let range = CMTimeRange { start: time(start), duration: time(end - start) };
        // SAFETY: an asset from a file URL, and a composition no export has started on.
        unsafe { composition.insertTimeRange_ofAsset_atTime_error(range, &asset, time(at)) }
            .map_err(|e| Error::new(ACTION, e.localizedDescription().to_string()))?;
        at += end - start;
    }
    let preset = unsafe { AVAssetExportPresetPassthrough };
    let session = unsafe { AVAssetExportSession::exportSessionWithAsset_presetName(&composition, preset) }
        .ok_or(Error::new(ACTION, "macOS can’t copy this file’s kind of picture or sound"))?;
    unsafe {
        session.setOutputURL(Some(&dest));
        session.setOutputFileType(Some(kind));
    }
    let (tx, rx) = channel::<()>();
    let tx = Mutex::new(Some(tx));
    let block = RcBlock::new(move || {
        if let Some(tx) = tx.lock().ok().and_then(|mut t| t.take()) {
            let _ = tx.send(());
        }
    });
    unsafe { session.exportAsynchronouslyWithCompletionHandler(&block) };
    let (mut last, mut moved) = (-1.0f32, Instant::now());
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                let now = unsafe { session.progress() };
                if now > last {
                    (last, moved) = (now, Instant::now());
                    progress(now.clamp(0.0, 1.0));
                } else if moved.elapsed() > STALLED {
                    unsafe { session.cancelExport() };
                    let _ = rx.recv_timeout(Duration::from_secs(5));
                    let _ = std::fs::remove_file(to);
                    return Err(Error::new(ACTION, "macOS stopped copying it"));
                }
            }
        }
    }
    match unsafe { session.status() } {
        AVAssetExportSessionStatus::Completed => {}
        _ => {
            let message = unsafe { session.error() }.map(|e| e.localizedDescription().to_string()).unwrap_or_else(|| "macOS couldn’t copy it".into());
            let _ = std::fs::remove_file(to);
            return Err(Error::new(ACTION, message));
        }
    }
    progress(1.0);
    crate::playable(to).ok_or(Error::new(ACTION, "the new file doesn’t play"))
}

/// The kind of file `path` names, by its extension: those Medio saves.
fn file_type(path: &Path) -> Option<&'static AVFileType> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    unsafe {
        match ext.as_str() {
            "mov" => AVFileTypeQuickTimeMovie,
            "mp4" => AVFileTypeMPEG4,
            "m4a" => AVFileTypeMPEG4,
            "wav" => AVFileTypeWAVE,
            _ => None,
        }
    }
}

fn url(path: &Path) -> Result<Retained<NSURL>> {
    NSURL::from_file_path(path).ok_or(Error::new(ACTION, "the file path isn’t valid"))
}

fn ticks(seconds: f64) -> i64 {
    (seconds * TICKS as f64).round() as i64
}

fn time(ticks: i64) -> CMTime {
    unsafe { CMTime::new(ticks, TICKS) }
}
