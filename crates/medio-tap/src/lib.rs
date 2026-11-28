//! medio-tap records what a Mac plays.
//!
//! It uses Core Audio process taps (macOS 14.4+): a private tap on either
//! the whole system mix (minus Medio itself) or a mixdown of chosen apps,
//! wrapped in a private aggregate device whose IO callback feeds a lock-free
//! ring. A writer thread drains the ring into an audio file and keeps live
//! levels and waveform peaks for the interface. No screen recording
//! permission is involved; macOS asks once for "System Audio Recording".

mod peaks;

pub use peaks::{PEAKS_PER_SECOND, PeakAccumulator, display_level, downsample};

use std::fmt;
use std::path::PathBuf;

#[cfg(target_os = "macos")]
mod mac;

#[cfg(target_os = "macos")]
pub use mac::{Capture, Levels, analyze, list_apps, permission, request_permission};

/// An app that has registered with the audio system.
///
/// Helper processes (browser renderers, WebKit's GPU process) are folded
/// into the app responsible for them, so "Safari" covers every tab.
#[derive(Debug, Clone, PartialEq)]
pub struct AppSource {
    /// Stable identity across launches: bundle id when there is one,
    /// otherwise the executable path.
    pub key: String,
    pub name: String,
    pub bundle_id: Option<String>,
    /// The `.app` bundle, for its icon.
    pub app_path: Option<PathBuf>,
    pub pids: Vec<i32>,
    /// Something in the app is producing sound right now.
    pub playing: bool,
}

/// What to record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Everything the Mac plays, except Medio itself.
    EntireMac,
    /// A mixdown of these apps, by [`AppSource::key`].
    Apps(Vec<String>),
}

/// The file the recording is written to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Format {
    /// AAC 256 kbps in `.m4a`: small, plays everywhere.
    #[default]
    Aac,
    /// Apple Lossless (24-bit) in `.m4a`.
    Alac,
    /// 24-bit PCM `.wav`.
    Wav,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Aac, Format::Alac, Format::Wav];

    pub fn extension(self) -> &'static str {
        match self {
            Format::Aac | Format::Alac => "m4a",
            Format::Wav => "wav",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Aac => "AAC",
            Format::Alac => "Lossless",
            Format::Wav => "WAV",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Format::Aac => "256 kbps · smallest",
            Format::Alac => "Apple Lossless · 24-bit",
            Format::Wav => "PCM · 24-bit",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CaptureOptions {
    pub target: Target,
    pub path: PathBuf,
    pub format: Format,
}

/// A recording that has been finalized on disk.
#[derive(Debug, Clone)]
pub struct Finished {
    pub path: PathBuf,
    pub seconds: f64,
    pub sample_rate: f64,
    /// One peak per 1/[`PEAKS_PER_SECOND`] s.
    pub peaks: Vec<f32>,
    /// False when every sample was silent: usually a missing permission
    /// or a source that never played.
    pub heard_signal: bool,
    pub dropped_frames: u64,
}

/// Whether Medio may record system audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    Granted,
    Denied,
    /// Not decided yet; macOS asks on the first recording.
    Undetermined,
    /// The private preflight API is unavailable on this system.
    Unknown,
}

/// A Core Audio call that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub action: &'static str,
    pub status: i32,
}

impl Error {
    pub fn new(action: &'static str, status: i32) -> Self {
        Self { action, status }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let code = self.status.to_be_bytes();
        if code.iter().all(|b| b.is_ascii_graphic() || *b == b' ') {
            let code = String::from_utf8_lossy(&code);
            write!(f, "{} failed ('{code}')", self.action)
        } else {
            write!(f, "{} failed ({})", self.action, self.status)
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_print_four_char_codes() {
        assert_eq!(
            Error::new("Creating the tap", 0x6e6f7065).to_string(),
            "Creating the tap failed ('nope')"
        );
        assert_eq!(Error::new("Starting", -50).to_string(), "Starting failed (-50)");
    }
}
