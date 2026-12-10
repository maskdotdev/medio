//! What Medio remembers between launches: what to record, and how.

use medio_screen::{Area, VideoSettings};
use std::collections::BTreeMap;
use medio_tap::AudioSettings;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// What the Record page captures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// What the Mac plays, into an audio file.
    #[default]
    Audio,
    /// What a display shows, with the sound, into a movie.
    Screen,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub kind: Kind,
    pub audio: AudioSettings,
    pub video: VideoSettings,
    /// The display screen recordings show; the main display when it's gone.
    pub display: Option<u32>,
    /// The microphone Audio › Microphone records, by its Core Audio id; None follows the Mac's
    /// input in System Settings › Sound.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mic: Option<String>,
    /// The part of each display Screen › Area records, by display, once it's been changed.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub areas: BTreeMap<u32, Area>,
    /// Where new audio takes and new screen recordings go; None is ~/Music/Medio and ~/Movies/Medio.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_folder: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen_folder: Option<PathBuf>,
    /// The chord that starts and stops recording from any app, as `Shortcut` parses it;
    /// empty for none.
    pub shortcut: String,
    /// Every folder takes have been saved in besides the default two, the folders above too
    /// (either can change), looked in at launch for takes the Library lost (say, a folder
    /// changed while the index couldn't be written).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub saved_in: Vec<PathBuf>,
}

/// ⌥⌘R where nothing better is known. A global shortcut is a key's position, not its letter.
pub const SHORTCUT: &str = "alt+cmd+r";

/// ⌥⌘ and whichever key types R on this Mac's keyboard layout (on Dvorak, QWERTY's O), so the
/// default reads as ⌥⌘R wherever it's shown. Asked once, on the UI thread, at the first load.
pub fn default_shortcut() -> String {
    static FOUND: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FOUND
        .get_or_init(|| {
            ('a'..='z')
                .filter_map(|c| format!("alt+cmd+{c}").parse::<rune::Shortcut>().ok())
                .find(|chord| chord.keycaps().last().is_some_and(|key| key == "R"))
                .map_or_else(|| SHORTCUT.to_owned(), |chord| chord.to_string())
        })
        .clone()
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs {
            kind: Kind::default(),
            audio: AudioSettings::default(),
            video: VideoSettings::default(),
            display: None,
            mic: None,
            areas: BTreeMap::new(),
            audio_folder: None,
            screen_folder: None,
            shortcut: default_shortcut(),
            saved_in: Vec::new(),
        }
    }
}

impl Prefs {
    /// Remembers a folder takes are in, unless it's a default one, which Medio always looks in.
    /// The folder chosen now is remembered too: a later choice replaces it.
    pub fn saved_in(&mut self, dir: &std::path::Path) {
        let known = [crate::library::recordings_dir(), crate::library::movies_dir()];
        if !known.iter().chain(&self.saved_in).any(|d| d == dir) {
            self.saved_in.push(dir.to_owned());
        }
    }

    /// Every folder Medio looks in for its takes at launch.
    pub fn folders(&self) -> Vec<PathBuf> {
        let mut all = vec![self.folder(Kind::Audio), self.folder(Kind::Screen), crate::library::recordings_dir(), crate::library::movies_dir()];
        all.extend(self.saved_in.iter().cloned());
        all
    }

    /// Where new takes of `kind` go.
    pub fn folder(&self, kind: Kind) -> PathBuf {
        match kind {
            Kind::Audio => self.audio_folder.clone().unwrap_or_else(crate::library::recordings_dir),
            Kind::Screen => self.screen_folder.clone().unwrap_or_else(crate::library::movies_dir),
        }
    }

    /// The recording shortcut, when there is one.
    pub fn shortcut(&self) -> Option<rune::Shortcut> {
        self.shortcut.parse().ok()
    }
}

/// Reads the saved preferences, or the defaults.
pub fn load() -> Prefs {
    std::fs::read(crate::library::prefs_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Writes them atomically. Runs off the UI thread.
pub fn save(prefs: &Prefs) -> std::io::Result<()> {
    let path = crate::library::prefs_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_vec_pretty(prefs).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefs_round_trip_and_tolerate_missing_fields() {
        let mut p = Prefs { kind: Kind::Screen, display: Some(7), mic: Some("BuiltInMicrophoneDevice".into()), ..Prefs::default() };
        p.audio.kbps = 320;
        p.video.fps = 30;
        p.areas.insert(7, Area { x: 100, y: 200, w: 5_000, h: 4_000 });
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Prefs>(&json).unwrap(), p);
        let old = serde_json::from_str::<Prefs>(r#"{"kind":"screen"}"#).unwrap();
        assert_eq!(old.audio, AudioSettings::default());
        assert_eq!(old.shortcut, default_shortcut());
        assert_eq!(old.audio_folder, None);
        assert_eq!(old.mic, None);
        assert!(old.areas.is_empty());
    }
}
