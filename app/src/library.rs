//! The recordings Medio has made: audio in ~/Music/Medio, an index with
//! titles and waveforms in ~/Library/Application Support/Medio.

use medio_tap::Format;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Bars kept per recording for list and detail waveforms.
pub const WAVE_POINTS: usize = 720;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recording {
    pub id: String,
    pub title: String,
    pub path: PathBuf,
    /// "Entire Mac", "Safari", "Safari + Music".
    pub source: String,
    /// App bundles recorded, for their icons. Empty for the whole Mac.
    #[serde(default)]
    pub apps: Vec<PathBuf>,
    /// Unix seconds.
    pub created: i64,
    pub seconds: f64,
    pub bytes: u64,
    pub format: FormatTag,
    pub sample_rate: f64,
    /// Display heights 0..=255 on a decibel scale, at most [`WAVE_POINTS`].
    #[serde(default)]
    pub wave: Vec<u8>,
    /// Nothing but silence reached the file.
    #[serde(default)]
    pub silent: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FormatTag {
    Aac,
    Alac,
    Wav,
}

impl From<Format> for FormatTag {
    fn from(f: Format) -> Self {
        match f {
            Format::Aac => FormatTag::Aac,
            Format::Alac => FormatTag::Alac,
            Format::Wav => FormatTag::Wav,
        }
    }
}

impl From<FormatTag> for Format {
    fn from(f: FormatTag) -> Self {
        match f {
            FormatTag::Aac => Format::Aac,
            FormatTag::Alac => Format::Alac,
            FormatTag::Wav => Format::Wav,
        }
    }
}

impl Recording {
    pub fn format(&self) -> Format {
        self.format.into()
    }

    /// The waveform as 0..1 heights.
    pub fn levels(&self) -> Vec<f32> {
        self.wave.iter().map(|&v| v as f32 / 255.0).collect()
    }
}

/// Quantizes linear peaks to display heights, max-pooled to [`WAVE_POINTS`].
pub fn wave_from_peaks(peaks: &[f32]) -> Vec<u8> {
    medio_tap::downsample(peaks, WAVE_POINTS)
        .into_iter()
        .map(|p| (medio_tap::display_level(p) * 255.0).round() as u8)
        .collect()
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/tmp"), PathBuf::from)
}

/// Where new recordings are saved.
pub fn recordings_dir() -> PathBuf {
    home().join("Music").join("Medio")
}

fn index_path() -> PathBuf {
    home().join("Library").join("Application Support").join("Medio").join("library.json")
}

#[derive(Serialize, Deserialize)]
struct Index {
    version: u32,
    recordings: Vec<Recording>,
}

/// Reads the index, newest first, dropping recordings whose file is gone.
/// Runs off the UI thread.
pub fn load() -> Vec<Recording> {
    let Ok(bytes) = std::fs::read(index_path()) else { return Vec::new() };
    let Ok(index) = serde_json::from_slice::<Index>(&bytes) else { return Vec::new() };
    let mut recordings: Vec<Recording> = index.recordings.into_iter().filter(|r| r.path.exists()).collect();
    recordings.sort_by_key(|r| std::cmp::Reverse(r.created));
    recordings
}

/// Writes the index atomically. Runs off the UI thread.
pub fn save(recordings: &[Recording]) -> std::io::Result<()> {
    let path = index_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let index = Index { version: 1, recordings: recordings.to_vec() };
    let json = serde_json::to_vec_pretty(&index).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(tmp, path)
}

/// A file name that doesn't exist yet in `dir`.
pub fn fresh_path(dir: &Path, stem: &str, extension: &str) -> PathBuf {
    let clean: String = stem.chars().map(|c| if matches!(c, '/' | ':' | '\0') { '-' } else { c }).collect();
    let mut path = dir.join(format!("{clean}.{extension}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{clean} {n}.{extension}"));
        n += 1;
    }
    path
}

/// Moves a recording's file to the Trash, where Finder's Put Back works.
#[cfg(target_os = "macos")]
pub fn trash(path: &Path) -> Result<(), String> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|e| e.localizedDescription().to_string())
}

#[cfg(not(target_os = "macos"))]
pub fn trash(path: &Path) -> Result<(), String> {
    std::fs::remove_file(path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waves_are_bounded_and_logarithmic() {
        let peaks: Vec<f32> = (0..5000).map(|i| if i % 2 == 0 { 0.5 } else { 0.01 }).collect();
        let wave = wave_from_peaks(&peaks);
        assert_eq!(wave.len(), WAVE_POINTS);
        assert!(wave.iter().all(|&v| v > 200));
        assert!(wave_from_peaks(&[]).is_empty());
    }

    #[test]
    fn fresh_paths_skip_existing_files() {
        let dir = std::env::temp_dir().join(format!("medio-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = fresh_path(&dir, "Safari: tab/1", "m4a");
        assert_eq!(first.file_name().unwrap(), "Safari- tab-1.m4a");
        std::fs::write(&first, b"x").unwrap();
        assert_eq!(fresh_path(&dir, "Safari: tab/1", "m4a").file_name().unwrap(), "Safari- tab-1 2.m4a");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
