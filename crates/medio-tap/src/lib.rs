//! medio-tap records what a Mac plays, or what a microphone hears.
//!
//! It uses Core Audio process taps (macOS 14.4+): a private tap on either
//! the whole system mix (minus Medio itself) or a mixdown of chosen apps,
//! wrapped in a private aggregate device whose IO callback feeds a lock-free
//! ring. A microphone feeds the same ring from its own device's callback. A
//! writer thread drains the ring into an audio file and keeps live levels and
//! waveform peaks for the interface. No screen recording permission is
//! involved; macOS asks once for "System Audio Recording", or for the
//! microphone.

mod peaks;

pub use peaks::{PEAKS_PER_SECOND, PeakAccumulator, display_level, downsample};

use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

#[cfg(target_os = "macos")]
mod mac;

#[cfg(target_os = "macos")]
pub use mac::{
    Capture, Levels, Monitor, analyze, app_bundle, list_apps, list_inputs, mic_permission, permission,
    request_mic_permission, request_permission,
};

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

/// A device that records sound: the Mac's microphone, a headset, an audio interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputDevice {
    /// Core Audio's id for it, the same across launches and reconnects.
    pub uid: String,
    pub name: String,
    /// Its input channels. The first two are recorded; one is heard on both sides.
    pub channels: u32,
    /// The Mac's input in System Settings › Sound now.
    pub default: bool,
    /// A Bluetooth headset or AirPods: hearing its microphone puts what it plays into call
    /// quality for as long as it's heard.
    pub bluetooth: bool,
}

/// What to record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Everything the Mac plays, except Medio itself.
    EntireMac,
    /// A mixdown of these apps, by [`AppSource::key`].
    Apps(Vec<String>),
    /// An input device by [`InputDevice::uid`], or the Mac's input as the take starts.
    Microphone(Option<String>),
}

/// The file the recording is written to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// AAC in `.m4a`: small, plays everywhere.
    #[default]
    Aac,
    /// Apple Lossless in `.m4a`.
    Alac,
    /// PCM `.wav`.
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
            Format::Aac => "Small, plays everywhere",
            Format::Alac => "Apple Lossless, bit-perfect",
            Format::Wav => "Uncompressed, for editing",
        }
    }
}

/// Bits per sample in Lossless and WAV files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Depth {
    Bits16,
    #[default]
    Bits24,
    /// WAV only: the tap's own 32-bit float samples, untouched.
    Float32,
}

impl Depth {
    pub const ALL: [Depth; 3] = [Depth::Bits16, Depth::Bits24, Depth::Float32];

    pub fn bits(self) -> u32 {
        match self {
            Depth::Bits16 => 16,
            Depth::Bits24 => 24,
            Depth::Float32 => 32,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Depth::Bits16 => "16-bit",
            Depth::Bits24 => "24-bit",
            Depth::Float32 => "32-bit float",
        }
    }

    /// Whether a format can store this depth.
    pub fn fits(self, format: Format) -> bool {
        match format {
            Format::Aac => false,
            Format::Alac => self != Depth::Float32,
            Format::Wav => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channels {
    #[default]
    Stereo,
    /// Left and right mixed to one channel.
    Mono,
}

impl Channels {
    pub fn count(self) -> u32 {
        match self {
            Channels::Stereo => 2,
            Channels::Mono => 1,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Channels::Stereo => "Stereo",
            Channels::Mono => "Mono",
        }
    }
}

/// AAC bit rates offered, in kbps (stereo; mono files use half).
pub const AAC_KBPS: [u32; 4] = [128, 192, 256, 320];
/// File sample rates offered besides the rate the Mac plays at.
pub const SAMPLE_RATES: [u32; 3] = [44_100, 48_000, 96_000];
/// The AAC encoder's highest sample rate.
pub const AAC_MAX_RATE: f64 = 48_000.0;

/// How the audio file is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    pub format: Format,
    /// AAC bit rate for stereo, kbps.
    pub kbps: u32,
    /// Lossless and WAV sample depth.
    pub depth: Depth,
    /// File sample rate in Hz; `None` keeps the rate the Mac plays at.
    pub rate: Option<u32>,
    pub channels: Channels,
}

impl Default for AudioSettings {
    fn default() -> Self {
        AudioSettings { format: Format::Aac, kbps: 256, depth: Depth::Bits24, rate: None, channels: Channels::Stereo }
    }
}

impl AudioSettings {
    /// The rate the file is written at when the Mac plays at `source` Hz.
    pub fn file_rate(&self, source: f64) -> f64 {
        let rate = self.rate.map_or(source, f64::from);
        if self.format == Format::Aac { rate.min(AAC_MAX_RATE) } else { rate }
    }

    /// The sample depth written, `None` for AAC.
    pub fn file_depth(&self) -> Option<Depth> {
        match self.format {
            Format::Aac => None,
            Format::Alac if self.depth == Depth::Float32 => Some(Depth::Bits24),
            _ => Some(self.depth),
        }
    }

    /// The AAC bit rate written, bits per second: half for mono, so each
    /// channel keeps the quality the stereo figure implies.
    pub fn aac_bit_rate(&self) -> u32 {
        let kbps = self.kbps.clamp(64, 320);
        kbps * 1000 / if self.channels == Channels::Mono { 2 } else { 1 }
    }

    /// Bytes a second of recording takes, roughly (Lossless varies with the music).
    pub fn bytes_per_second(&self, source: f64) -> f64 {
        let frame = |bits: u32| self.file_rate(source) * self.channels.count() as f64 * bits as f64 / 8.0;
        match self.format {
            Format::Aac => self.aac_bit_rate() as f64 / 8.0,
            Format::Alac => frame(self.file_depth().map_or(24, Depth::bits)) * 0.55,
            Format::Wav => frame(self.file_depth().map_or(24, Depth::bits)),
        }
    }

    /// "256 kbps · 48 kHz · Stereo", "24-bit · 96 kHz · Mono".
    pub fn summary(&self, source: f64) -> String {
        let quality = match self.file_depth() {
            None => format!("{} kbps", self.aac_bit_rate() / 1000),
            Some(depth) => depth.label().to_owned(),
        };
        format!("{quality} · {} · {}", khz(self.file_rate(source)), self.channels.label())
    }
}

/// "48 kHz", "44.1 kHz".
pub fn khz(rate: f64) -> String {
    let k = rate / 1000.0;
    if (k - k.round()).abs() < 0.05 { format!("{:.0} kHz", k) } else { format!("{:.1} kHz", k) }
}

#[derive(Debug, Clone)]
pub struct CaptureOptions {
    pub target: Target,
    pub path: PathBuf,
    pub audio: AudioSettings,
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

/// Whether Medio may record system audio, or the microphone.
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
