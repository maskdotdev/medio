//! medio-screen records what a Mac's screen shows, with the sound it plays.
//!
//! ScreenCaptureKit (macOS 14+) captures one display, either everything on
//! it except Medio or only the windows of chosen apps, along with the audio
//! those apps play. AVAssetWriter encodes the frames and sound into an `.mp4`
//! (H.264, HEVC) or `.mov` (ProRes) as they arrive. Live levels and waveform
//! peaks come from the captured audio, as in `medio-tap`.
//!
//! macOS asks once for "Screen & System Audio Recording".

use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

#[cfg(target_os = "macos")]
mod cut;
#[cfg(target_os = "macos")]
mod mac;

#[cfg(target_os = "macos")]
pub use cut::cut;
#[cfg(target_os = "macos")]
pub use mac::{Capture, Levels, click_rings, displays, permission, playable, request_permission, snapshot, windowed_apps};

/// A part of a take to keep when it's cut, and how fast it plays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    /// Where it starts and ends in the take, in seconds.
    pub start: f64,
    pub end: f64,
    /// How fast it plays: 1 as it was recorded, 2 in half the time, 0.5 in twice the time.
    pub rate: f64,
}

impl Part {
    /// The slowest and fastest a part plays.
    pub const SLOWEST: f64 = 0.25;
    pub const FASTEST: f64 = 16.0;

    /// The part from `start` to `end`, at the speed it was recorded.
    pub fn new(start: f64, end: f64) -> Part {
        Part { start, end, rate: 1.0 }
    }

    /// How long it plays, at its speed.
    pub fn length(&self) -> f64 {
        (self.end - self.start) / self.rate
    }

    /// Whether it plays at another speed than it was recorded at: a take with such a part is
    /// encoded again when it's cut, where one without is copied.
    pub fn retimed(&self) -> bool {
        (self.rate - 1.0).abs() > 1e-6
    }
}

/// How a take's picture is encoded again, when a part of it plays at another speed or it's made
/// smaller. Its codec and size are its file's unless `shrink` changes them; these are what its
/// file doesn't say for certain.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Reencode {
    /// The frame rate it was recorded at, where it's known: a screen's frames come unevenly, so
    /// the file only suggests it.
    pub fps: Option<u32>,
    /// The quality to encode it at, as a recording is.
    pub quality: Quality,
    /// How to make it smaller: anything but none encodes it again, whatever the parts' speeds.
    pub shrink: Shrink,
}

/// What [`cut`] made: how long it plays, and how its picture was encoded, where it was encoded
/// again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Made {
    pub seconds: f64,
    pub plan: Option<Plan>,
}

/// Making a take smaller as it's cut: each None keeps the take's own. A movie is made smaller by
/// its picture, a sound by its format and sample rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Shrink {
    /// The tallest the picture may be, in pixels: a taller one is scaled down, its shape kept.
    pub height: Option<u32>,
    /// How much detail the picture keeps.
    pub quality: Option<Quality>,
    /// The most the file may take, in bytes: the picture's size, frame rate and bit rate, and the
    /// sound's, are chosen to fit, in place of `height` and `quality`.
    pub under: Option<u64>,
    /// The format a sound is written in. A movie's sound is as its picture's plan says.
    pub sound: Option<Sound>,
    /// The highest sample rate a sound is written at, in Hz: one recorded faster is resampled.
    pub rate: Option<u32>,
}

/// The format a sound is written in again, made smaller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    /// Apple Lossless: every sample as it was, at its depth (a float's at 24 bits, past what can
    /// be heard), in about half the room of WAV.
    Lossless,
    /// AAC at this many kbps for stereo, and half that for mono, as Medio records it.
    Aac(u32),
}

/// A take's picture as its file has it, for [`Shrink::plan`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub codec: Codec,
    /// The bits a second its file spends on it, where that's known; 0 where it isn't.
    pub rate: f64,
}

/// How a take's picture, and its sound, are encoded again: what [`Shrink::plan`] chooses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plan {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub codec: Codec,
    /// The picture's bits a second; None for ProRes, whose size sets them.
    pub video: Option<u64>,
    /// The sound's bits a second, as AAC; None keeps it as it is.
    pub sound: Option<u64>,
}

impl Plan {
    /// About the most `seconds` of it take, in bytes, its sound at `sound_rate` bits a second
    /// where the plan keeps it as it is. None for ProRes, whose rate the plan doesn't say.
    pub fn bytes(&self, seconds: f64, sound_rate: f64) -> Option<f64> {
        let video = self.video? as f64;
        Some((video + self.sound.map_or(sound_rate, |s| s as f64)) * seconds.max(0.0) / 8.0)
    }
}

/// The heights a picture made to fit under a size may be scaled to, after its own.
const UNDER_HEIGHTS: [u32; 5] = [1440, 1080, 720, 540, 360];
/// Bits a pixel a frame, as H.264: enough for a screen's text and edges to stay clear, which a
/// picture made to fit gets where any size does; and the least it's made with at its smallest.
const FAIR_BITS: f64 = 0.05;
const LEAST_BITS: f64 = 0.015;
/// The share of a size to fit under that the picture and sound are given: the rest is for the
/// file's own bookkeeping and an encoder that runs a little over.
const UNDER_MARGIN: f64 = 0.92;

impl Shrink {
    /// The heights offered to scale a picture down to.
    pub const HEIGHTS: [u32; 3] = [1080, 720, 480];
    /// The qualities offered to encode a picture at.
    pub const QUALITIES: [Quality; 3] = [Quality::High, Quality::Medium, Quality::Low];
    /// The sizes offered to fit under, in bytes.
    pub const UNDER: [u64; 3] = [50_000_000, 25_000_000, 10_000_000];
    /// The AAC bit rates offered to write a sound at, in kbps for stereo, highest first: those
    /// Medio records at.
    pub const AAC_KBPS: [u32; 4] = [320, 256, 192, 128];
    /// The sample rate a sound recorded faster is offered at: past what anyone hears, and AAC's
    /// highest.
    pub const RATE: u32 = 48_000;

    pub fn is_none(&self) -> bool {
        *self == Shrink::default()
    }

    /// How a take's picture `from`, playing `seconds` once cut, is encoded again: at `quality`
    /// where this doesn't say, with its sound's `channels` where it has sound. Smaller never
    /// spends more bits than the take did. None where it can't fit under the size asked for.
    pub fn plan(&self, from: Picture, quality: Quality, seconds: f64, channels: Option<u32>) -> Option<Plan> {
        let (w, h) = (from.width.max(2) as f64, from.height.max(2) as f64);
        let at = move |tallest: u32| {
            let scale = if h > tallest as f64 { tallest as f64 / h } else { 1.0 };
            let even = |v: f64| ((v * scale / 2.0).round() as u32).max(1) * 2;
            (even(w), even(h))
        };
        let cap = |bits: u64| if !self.is_none() && from.rate > 0.0 { bits.min(from.rate as u64) } else { bits };
        let Some(bytes) = self.under else {
            let (width, height) = at(self.height.unwrap_or(u32::MAX));
            // ProRes is for editing, and only smaller as it's made smaller: made smaller in any way,
            // it's H.264, at High unless asked for less, and its sound (PCM, as Medio records it
            // with ProRes) is AAC, at the most Medio records.
            let to_h264 = !self.is_none() && from.codec.is_prores();
            let codec = if to_h264 { Codec::H264 } else { from.codec };
            let quality = self.quality.unwrap_or(if to_h264 { Quality::High } else { quality });
            let settings = VideoSettings { codec, quality, ..VideoSettings::default() };
            let video = settings.video_bit_rate(width, height, from.fps).map(cap);
            let sound = channels.filter(|_| to_h264).map(|c| 160_000 * c.clamp(1, 2) as u64);
            return Some(Plan { width, height, fps: from.fps, codec, video, sound });
        };
        if !(seconds.is_finite() && seconds > 0.0 && bytes > 0) {
            return None;
        }
        // A file made to share: H.264, which everything plays, at no more than 30 frames a second.
        let fps = from.fps.clamp(1, 30);
        let budget = bytes as f64 * 8.0 * UNDER_MARGIN / seconds;
        let sound = channels.map(|c| if budget >= 2_000_000.0 { 64_000 } else { 48_000 } * c.clamp(1, 2) as u64);
        let video = budget - sound.unwrap_or(0) as f64;
        let enough = |(w, h): (u32, u32), bits: f64| video >= w as f64 * h as f64 * fps as f64 * bits;
        // The tallest picture that gets fair bits, else the least size, where it gets the least.
        let sizes = std::iter::once(from.height).chain(UNDER_HEIGHTS.into_iter().filter(|&t| t < from.height)).map(at);
        let (width, height) = sizes.clone().find(|&s| enough(s, FAIR_BITS)).or_else(|| sizes.clone().next_back().filter(|&s| enough(s, LEAST_BITS)))?;
        // Never more than High would give it: the rest of the size isn't needed.
        let high = VideoSettings { codec: Codec::H264, quality: Quality::High, ..VideoSettings::default() }.video_bit_rate(width, height, fps).unwrap_or(u64::MAX);
        Some(Plan { width, height, fps, codec: Codec::H264, video: Some(cap((video as u64).min(high))), sound })
    }
}

/// A display that can be recorded.
#[derive(Debug, Clone, PartialEq)]
pub struct Display {
    pub id: u32,
    pub name: String,
    /// Native pixels (a Retina display's backing size).
    pub width: u32,
    pub height: u32,
    /// Refresh rate in Hz; 60 when the display doesn't say.
    pub refresh: f64,
    pub main: bool,
    /// Where it sits in the desktop arrangement, in points: x and y from the main display's
    /// top-left corner, then width and height.
    pub frame: [f64; 4],
}

impl Display {
    /// The part of the display `area` covers, as a display its size: its pixels and points, for
    /// sizing a take of it.
    pub fn area(&self, area: Area) -> Display {
        self.part(self.area_rect(area))
    }

    /// The part of the display `rect` covers, in its points from its top-left corner, as a
    /// display that size.
    pub fn part(&self, [x, y, w, h]: [f64; 4]) -> Display {
        // Even, as the encoders need: the size a part shows is the size a take of it gets.
        let even = |v: f64| ((v / 2.0).round() as u32).max(1) * 2;
        let (across, down) = (self.width as f64 / self.frame[2].max(1.0), self.height as f64 / self.frame[3].max(1.0));
        Display { width: even(w * across), height: even(h * down), frame: [self.frame[0] + x, self.frame[1] + y, w, h], ..self.clone() }
    }

    /// The smallest part of the display holding every window in `frames` (each x, y, width and
    /// height in points in the desktop arrangement), in its points from its top-left corner,
    /// whole points, and cut to the display. `None` when none of them is on it.
    pub fn around(&self, frames: impl IntoIterator<Item = [f64; 4]>) -> Option<[f64; 4]> {
        let [dx, dy, dw, dh] = self.frame;
        let mut held: Option<[f64; 4]> = None;
        for [x, y, w, h] in frames {
            let (left, top) = ((x - dx).max(0.0), (y - dy).max(0.0));
            let (right, bottom) = ((x + w - dx).min(dw), (y + h - dy).min(dh));
            if right <= left || bottom <= top {
                continue;
            }
            held = Some(match held {
                Some([l, t, r, b]) => [l.min(left), t.min(top), r.max(right), b.max(bottom)],
                None => [left, top, right, bottom],
            });
        }
        // Outward to whole points, so a fraction of a window isn't cut.
        held.map(|[l, t, r, b]| {
            let (l, t) = (l.floor(), t.floor());
            [l, t, r.ceil().min(dw) - l, b.ceil().min(dh) - t]
        })
    }

    /// `area` in the display's own points, from its top-left corner, as x, y, width and height:
    /// what ScreenCaptureKit crops the picture to.
    pub fn area_rect(&self, area: Area) -> [f64; 4] {
        let [x, y, w, h] = area.fractions();
        [x * self.frame[2], y * self.frame[3], w * self.frame[2], h * self.frame[3]]
    }
}

/// A part of a display to record rather than all of it: its left, top, width and height in
/// ten-thousandths of the display's width and height, so it keeps its place on the screen when
/// the display's resolution changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Area {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Area {
    /// The whole display's width or height.
    pub const WHOLE: u32 = 10_000;
    /// The least an area spans each way: 5% of the display.
    pub const LEAST: u32 = 500;
    /// Where an area starts on a display that hasn't had one: its middle, 60% each way.
    pub const MIDDLE: Area = Area { x: 2_000, y: 2_000, w: 6_000, h: 6_000 };

    /// Left, top, width and height as fractions of the display.
    pub fn fractions(self) -> [f64; 4] {
        let f = |v: u32| v as f64 / Area::WHOLE as f64;
        [f(self.x), f(self.y), f(self.w), f(self.h)]
    }

    /// The area between two edges each way, as fractions of the display in any order: kept on
    /// the display and at least [`Area::LEAST`] across, grown from `left`'s and `top`'s side
    /// where they're the edges held still.
    pub fn spanning(left: f64, top: f64, right: f64, bottom: f64, hold_left: bool, hold_top: bool) -> Area {
        let whole = Area::WHOLE as f64;
        let least = Area::LEAST as f64 / whole;
        let span = |a: f64, b: f64, hold_a: bool| {
            let (lo, hi) = (a.min(b).clamp(0.0, 1.0), a.max(b).clamp(0.0, 1.0));
            if hi - lo >= least {
                (lo, hi)
            } else if hold_a == (a <= b) {
                // The held edge is the low one: grow up from it, unless that leaves the display.
                let lo = lo.min(1.0 - least);
                (lo, lo + least)
            } else {
                let hi = hi.max(least);
                (hi - least, hi)
            }
        };
        let (x0, x1) = span(left, right, hold_left);
        let (y0, y1) = span(top, bottom, hold_top);
        let unit = |v: f64| (v * whole).round() as u32;
        Area { x: unit(x0), y: unit(y0), w: unit(x1) - unit(x0), h: unit(y1) - unit(y0) }
    }

    /// The same size, moved by `dx` and `dy` (fractions of the display), kept on it.
    pub fn moved(self, dx: f64, dy: f64) -> Area {
        let whole = Area::WHOLE as f64;
        let shift = |at: u32, span: u32, by: f64| ((at as f64 + by * whole).round().max(0.0) as u32).min(Area::WHOLE - span);
        Area { x: shift(self.x, self.w, dx), y: shift(self.y, self.h, dy), ..self }
    }
}

/// A small picture of what a running capture records, for a live preview: straight-alpha sRGB
/// RGBA8, rows top first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The widest a preview frame gets, in pixels.
pub const PREVIEW_WIDTH: u32 = 720;
/// Seconds of recording between preview frames.
pub const PREVIEW_EVERY: f64 = 0.5;

/// An app with a window on screen, which an app-only recording can show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowedApp {
    /// The bundle identifier, or `pid:N` for an app without one.
    pub key: String,
    pub name: String,
    pub bundle_id: Option<String>,
    pub pid: i32,
    /// The `.app` bundle, for its icon.
    pub app_path: Option<PathBuf>,
    /// The display each of its ordinary windows is mostly on, one entry a window.
    pub windows: Vec<u32>,
    /// Where those windows are, in the same order, for a picture of the display.
    pub frames: Vec<WindowFrame>,
}

/// Where a window sits: its frame in points in the desktop arrangement, as [`Display::frame`],
/// rounded, and how far back it is among every app's windows on screen, 0 the frontmost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowFrame {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub depth: u32,
}

impl WindowedApp {
    /// How many of its windows are mostly on `display`.
    pub fn on(&self, display: u32) -> usize {
        self.windows.iter().filter(|&&d| d == display).count()
    }
}

/// What to record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Everything on the display except Medio's own windows and sound.
    Display(u32),
    /// Only these apps' windows on the display, and only their sound.
    Apps {
        display: u32,
        /// Bundle identifiers.
        bundle_ids: Vec<String>,
        /// Process ids, for apps without a bundle identifier.
        pids: Vec<i32>,
    },
}

/// The video codec, which also picks the container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    /// H.264 in `.mp4`: plays on anything.
    H264,
    /// HEVC (H.265) in `.mp4`: the same picture in about 60% of the space.
    #[default]
    Hevc,
    /// Apple ProRes 422 in `.mov`, with 24-bit PCM sound: for editing.
    ProRes422,
    /// Apple ProRes 422 HQ in `.mov`, with 24-bit PCM sound.
    ProRes422Hq,
}

impl Codec {
    pub const ALL: [Codec; 4] = [Codec::H264, Codec::Hevc, Codec::ProRes422, Codec::ProRes422Hq];

    pub fn extension(self) -> &'static str {
        if self.is_prores() { "mov" } else { "mp4" }
    }

    pub fn is_prores(self) -> bool {
        matches!(self, Codec::ProRes422 | Codec::ProRes422Hq)
    }

    pub fn label(self) -> &'static str {
        match self {
            Codec::H264 => "H.264",
            Codec::Hevc => "HEVC",
            Codec::ProRes422 => "ProRes 422",
            Codec::ProRes422Hq => "ProRes 422 HQ",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Codec::H264 => "Plays anywhere",
            Codec::Hevc => "Smaller files, same picture",
            Codec::ProRes422 => "For editing · large files",
            Codec::ProRes422Hq => "Highest quality · very large",
        }
    }
}

/// The largest size the video is scaled to fit. The aspect ratio is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Resolution {
    /// Every pixel the display has (Retina).
    #[default]
    Native,
    P2160,
    P1440,
    P1080,
    P720,
}

impl Resolution {
    pub const ALL: [Resolution; 5] =
        [Resolution::Native, Resolution::P2160, Resolution::P1440, Resolution::P1080, Resolution::P720];

    /// The tallest the video may be, in pixels.
    pub fn max_height(self) -> Option<u32> {
        match self {
            Resolution::Native => None,
            Resolution::P2160 => Some(2160),
            Resolution::P1440 => Some(1440),
            Resolution::P1080 => Some(1080),
            Resolution::P720 => Some(720),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Resolution::Native => "Native",
            Resolution::P2160 => "4K",
            Resolution::P1440 => "1440p",
            Resolution::P1080 => "1080p",
            Resolution::P720 => "720p",
        }
    }
}

/// How much detail the encoder keeps. Ignored by ProRes, which is fixed-quality.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    Low,
    Medium,
    #[default]
    High,
    Max,
}

impl Quality {
    pub const ALL: [Quality; 4] = [Quality::Low, Quality::Medium, Quality::High, Quality::Max];

    pub fn label(self) -> &'static str {
        match self {
            Quality::Low => "Low",
            Quality::Medium => "Medium",
            Quality::High => "High",
            Quality::Max => "Maximum",
        }
    }

    /// Encoded bits per pixel per frame for H.264. Screen content is mostly
    /// flat, so these sit well under camera rates.
    fn bits_per_pixel(self) -> f64 {
        match self {
            Quality::Low => 0.035,
            Quality::Medium => 0.07,
            Quality::High => 0.14,
            Quality::Max => 0.28,
        }
    }
}

/// Frame rates offered; a display's refresh rate caps what is useful.
pub const FRAME_RATES: [u32; 4] = [24, 30, 60, 120];

/// How a screen recording is captured and encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoSettings {
    pub codec: Codec,
    pub resolution: Resolution,
    pub fps: u32,
    pub quality: Quality,
    pub cursor: bool,
    /// Draws a ring where the pointer clicks (macOS 15+; ignored before).
    pub clicks: bool,
    /// Records what the captured apps play.
    pub audio: bool,
    /// AAC bit rate for H.264 and HEVC; ProRes keeps 24-bit PCM.
    pub audio_kbps: u32,
}

impl Default for VideoSettings {
    fn default() -> Self {
        VideoSettings {
            codec: Codec::Hevc,
            resolution: Resolution::Native,
            fps: 60,
            quality: Quality::High,
            cursor: true,
            clicks: false,
            audio: true,
            audio_kbps: 256,
        }
    }
}

impl VideoSettings {
    /// The encoded frame size for a display, scaled down to the resolution's
    /// height with the aspect ratio kept, and rounded to even numbers (the
    /// 4:2:0 encoders need them).
    pub fn output_size(&self, display: &Display) -> (u32, u32) {
        let (w, h) = (display.width.max(2) as f64, display.height.max(2) as f64);
        let scale = match self.resolution.max_height() {
            Some(max) if h > max as f64 => max as f64 / h,
            _ => 1.0,
        };
        let even = |v: f64| ((v * scale / 2.0).round() as u32).max(1) * 2;
        (even(w), even(h))
    }

    /// The frame rate actually asked for: no faster than the display draws.
    pub fn effective_fps(&self, display: &Display) -> u32 {
        let refresh = if display.refresh > 1.0 { display.refresh.round() as u32 } else { 60 };
        self.fps.clamp(1, refresh.max(24))
    }

    /// The average video bit rate in bits a second, or `None` for ProRes.
    pub fn video_bit_rate(&self, width: u32, height: u32, fps: u32) -> Option<u64> {
        if self.codec.is_prores() {
            return None;
        }
        let efficiency = if self.codec == Codec::Hevc { 0.6 } else { 1.0 };
        // Higher frame rates need fewer bits per frame: consecutive frames share more.
        let motion = (30.0 / fps.max(1) as f64).sqrt().clamp(0.5, 1.2);
        let rate = width as f64 * height as f64 * fps as f64 * self.quality.bits_per_pixel() * efficiency * motion;
        Some((rate as u64).clamp(1_000_000, 400_000_000))
    }

    /// Whether [`Self::bytes_per_second`] is a ceiling rather than a typical
    /// figure: H.264 and HEVC spend far less on a still screen.
    pub fn estimate_is_ceiling(&self) -> bool {
        !self.codec.is_prores()
    }

    /// A rough size a second of recording takes on disk, for estimates.
    pub fn bytes_per_second(&self, display: &Display) -> f64 {
        let (w, h) = self.output_size(display);
        let fps = self.effective_fps(display);
        let video = match self.video_bit_rate(w, h, fps) {
            Some(bits) => bits as f64,
            // Measured on screen content: ProRes 422 spends about 1.6 bits a
            // pixel a frame, HQ about half again.
            None => {
                let per_pixel = if self.codec == Codec::ProRes422Hq { 2.4 } else { 1.6 };
                w as f64 * h as f64 * fps as f64 * per_pixel
            }
        };
        let audio = if !self.audio {
            0.0
        } else if self.codec.is_prores() {
            48_000.0 * 2.0 * 24.0
        } else {
            self.audio_kbps as f64 * 1000.0
        };
        (video + audio) / 8.0
    }
}

#[derive(Debug, Clone)]
pub struct CaptureOptions {
    pub target: Target,
    pub path: PathBuf,
    pub settings: VideoSettings,
    /// Only this part of the display, or all of it.
    pub area: Option<Area>,
}

/// A screen recording that has been finalized on disk.
#[derive(Debug, Clone)]
pub struct Finished {
    pub path: PathBuf,
    pub seconds: f64,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Frames written; still screens send fewer than the frame rate.
    pub frames: u64,
    /// Frames the encoder couldn't take in time.
    pub dropped_frames: u64,
    /// Sound buffers the file took: none, with a sound track asked for, is a movie with no sound.
    pub sounds: u64,
    /// Sound buffers the encoder couldn't take in time: each a gap in the soundtrack.
    pub dropped_sounds: u64,
    /// One peak per 1/[`medio_tap::PEAKS_PER_SECOND`] s of the recorded sound.
    pub peaks: Vec<f32>,
    pub heard_signal: bool,
}

/// A take that ended with no picture in its file because the display sent none.
pub const NO_PICTURE_ARRIVED: &str = "no picture arrived from the display";

/// A take that ended with no picture in its file because the encoder took none of the frames sent.
pub const NO_PICTURE_SAVED: &str = "the encoder took none of the frames the display sent";

/// A ScreenCaptureKit or AVFoundation call that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub action: &'static str,
    pub message: String,
    /// The take ended with no picture, so nothing in its file is worth keeping: the writer was
    /// cancelled, and the file is the app's to delete, as the one it holds.
    pub empty: bool,
}

impl Error {
    pub fn new(action: &'static str, message: impl Into<String>) -> Self {
        Self { action, message: message.into(), empty: false }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.message.is_empty() {
            write!(f, "{} failed", self.action)
        } else {
            write!(f, "{} failed: {}", self.action, self.message)
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    /// A 3:14 take of a Retina display at 60 fps, as HEVC at about 17 Mbps.
    fn take() -> Picture {
        Picture { width: 3024, height: 1964, fps: 60, codec: Codec::Hevc, rate: 17_000_000.0 }
    }

    #[test]
    fn nothing_to_shrink_keeps_the_picture() {
        let plan = Shrink::default().plan(take(), Quality::High, 194.0, Some(2)).unwrap();
        assert_eq!((plan.width, plan.height, plan.fps, plan.codec, plan.sound), (3024, 1964, 60, Codec::Hevc, None));
        // Its own rate, uncapped: a part at another speed is encoded as recordings are.
        assert_eq!(plan.video, VideoSettings { codec: Codec::Hevc, ..Default::default() }.video_bit_rate(3024, 1964, 60));
    }

    #[test]
    fn a_height_scales_down_keeping_the_shape() {
        let plan = Shrink { height: Some(720), ..Default::default() }.plan(take(), Quality::High, 194.0, Some(2)).unwrap();
        assert_eq!(plan.height, 720);
        assert_eq!(plan.width % 2, 0);
        assert!((plan.width as f64 / 720.0 - 3024.0 / 1964.0).abs() < 0.01);
        assert_eq!((plan.fps, plan.codec), (60, Codec::Hevc));
        // Never scaled up.
        let plan = Shrink { height: Some(1080), ..Default::default() }.plan(Picture { width: 1280, height: 720, ..take() }, Quality::High, 10.0, None).unwrap();
        assert_eq!((plan.width, plan.height), (1280, 720));
    }

    #[test]
    fn smaller_never_spends_more_than_the_take() {
        let thin = Picture { rate: 900_000.0, ..take() };
        let plan = Shrink { quality: Some(Quality::High), ..Default::default() }.plan(thin, Quality::High, 194.0, None).unwrap();
        assert_eq!(plan.video, Some(900_000));
        // ProRes takes a quality as H.264.
        let prores = Picture { codec: Codec::ProRes422, ..take() };
        let plan = Shrink { quality: Some(Quality::Low), ..Default::default() }.plan(prores, Quality::High, 194.0, None).unwrap();
        assert_eq!(plan.codec, Codec::H264);
        assert!(plan.video.is_some());
        assert_eq!(plan.sound, None);
        let plan = Shrink { quality: Some(Quality::Low), ..Default::default() }.plan(prores, Quality::High, 194.0, Some(2)).unwrap();
        assert_eq!(plan.sound, Some(320_000));
        // Only a smaller size, it's H.264 at High; not made smaller, it stays ProRes, whose size
        // sets its rate.
        let plan = Shrink { height: Some(720), ..Default::default() }.plan(prores, Quality::Low, 194.0, None).unwrap();
        assert_eq!(plan.codec, Codec::H264);
        let high = VideoSettings { codec: Codec::H264, ..Default::default() }.video_bit_rate(plan.width, 720, 60);
        assert_eq!(plan.video, high.map(|b| b.min(17_000_000)));
        let plan = Shrink::default().plan(prores, Quality::Low, 194.0, None).unwrap();
        assert_eq!((plan.codec, plan.video), (Codec::ProRes422, None));
    }

    #[test]
    fn under_a_size_fits_with_room_to_spare() {
        for under in Shrink::UNDER {
            let plan = Shrink { under: Some(under), ..Default::default() }.plan(take(), Quality::High, 194.0, Some(2)).unwrap();
            assert_eq!(plan.codec, Codec::H264);
            assert!(plan.fps <= 30);
            let bytes = plan.bytes(194.0, 0.0).unwrap();
            assert!(bytes <= under as f64 * UNDER_MARGIN + 1.0, "{under}: {bytes}");
            assert!(plan.sound.is_some());
        }
        // Smaller sizes, smaller pictures.
        let height = |under| Shrink { under: Some(under), ..Default::default() }.plan(take(), Quality::High, 194.0, Some(2)).unwrap().height;
        assert!(height(50_000_000) >= height(25_000_000) && height(25_000_000) >= height(10_000_000));
        assert_eq!(height(10_000_000), 360);
        // A short clip keeps its size, at no more than High's rate.
        let plan = Shrink { under: Some(50_000_000), ..Default::default() }.plan(take(), Quality::High, 10.0, Some(2)).unwrap();
        assert_eq!(plan.height, 1964);
        assert!(plan.video.unwrap() <= VideoSettings { codec: Codec::H264, ..Default::default() }.video_bit_rate(3024, 1964, 30).unwrap());
    }

    #[test]
    fn too_long_to_fit_says_so() {
        assert_eq!(Shrink { under: Some(10_000_000), ..Default::default() }.plan(take(), Quality::High, 3600.0, Some(2)), None);
        assert_eq!(Shrink { under: Some(10_000_000), ..Default::default() }.plan(take(), Quality::High, 0.0, Some(2)), None);
    }

    fn retina() -> Display {
        Display { id: 1, name: "Built-in".into(), width: 3024, height: 1964, refresh: 120.0, main: true, frame: [0.0, 0.0, 1512.0, 982.0] }
    }

    #[test]
    fn sizes_keep_the_aspect_and_stay_even() {
        let mut s = VideoSettings::default();
        assert_eq!(s.output_size(&retina()), (3024, 1964));
        s.resolution = Resolution::P1080;
        let (w, h) = s.output_size(&retina());
        assert_eq!(h, 1080);
        assert_eq!(w % 2, 0);
        assert!((w as f64 / h as f64 - 3024.0 / 1964.0).abs() < 0.01);
        // Never scaled up.
        s.resolution = Resolution::P2160;
        assert_eq!(s.output_size(&retina()), (3024, 1964));
    }

    #[test]
    fn frame_rate_follows_the_display() {
        let mut s = VideoSettings { fps: 120, ..Default::default() };
        let mut d = retina();
        assert_eq!(s.effective_fps(&d), 120);
        d.refresh = 60.0;
        assert_eq!(s.effective_fps(&d), 60);
        d.refresh = 0.0; // unknown
        assert_eq!(s.effective_fps(&d), 60);
        s.fps = 24;
        assert_eq!(s.effective_fps(&d), 24);
    }

    #[test]
    fn bit_rates_rise_with_quality_and_hevc_is_smaller() {
        let d = retina();
        let at = |codec, quality| {
            let s = VideoSettings { codec, quality, ..Default::default() };
            let (w, h) = s.output_size(&d);
            s.video_bit_rate(w, h, 60).unwrap()
        };
        assert!(at(Codec::H264, Quality::Low) < at(Codec::H264, Quality::Medium));
        assert!(at(Codec::H264, Quality::High) < at(Codec::H264, Quality::Max));
        assert!(at(Codec::Hevc, Quality::High) < at(Codec::H264, Quality::High));
        let prores = VideoSettings { codec: Codec::ProRes422, ..Default::default() };
        assert_eq!(prores.video_bit_rate(1920, 1080, 30), None);
        assert!(prores.bytes_per_second(&d) > VideoSettings::default().bytes_per_second(&d));
    }

    #[test]
    fn prores_estimate_matches_a_measured_take() {
        // 3 s of ProRes 422 at 3024×1964, 60 fps measured 211 MB.
        let s = VideoSettings { codec: Codec::ProRes422, audio: false, ..Default::default() };
        let measured = 211.0e6 / 3.0;
        let estimate = s.bytes_per_second(&retina());
        assert!((estimate / measured - 1.0).abs() < 0.1, "{estimate} vs {measured}");
    }

    #[test]
    fn settings_round_trip_through_json() {
        let s = VideoSettings { codec: Codec::ProRes422Hq, fps: 30, cursor: false, ..Default::default() };
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"prores422hq\""));
        assert_eq!(serde_json::from_str::<VideoSettings>(&json).unwrap(), s);
        // Fields added later fall back to their defaults.
        assert_eq!(serde_json::from_str::<VideoSettings>("{}").unwrap(), VideoSettings::default());
    }

    #[test]
    fn an_area_is_its_share_of_the_display() {
        let d = retina();
        let a = d.area(Area::MIDDLE);
        assert_eq!((a.width, a.height), (1814, 1178));
        let near = |got: [f64; 4], want: [f64; 4]| got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-9);
        assert!(near(a.frame, [302.4, 196.4, 907.2, 589.2]), "{:?}", a.frame);
        assert!(near(d.area_rect(Area::MIDDLE), [302.4, 196.4, 907.2, 589.2]));
        // Sized like a display that big: no bigger than the resolution allows.
        let s = VideoSettings { resolution: Resolution::P720, ..Default::default() };
        assert_eq!(s.output_size(&a).1, 720);
        assert_eq!(VideoSettings::default().output_size(&a), (1814, 1178));
    }

    #[test]
    fn windows_are_recorded_at_their_own_size() {
        let d = retina();
        // Two windows, one partly off the bottom of the display, and one on another display.
        let frames = [[100.4, 50.0, 600.0, 400.0], [500.0, 700.0, 300.0, 400.0], [2000.0, 0.0, 800.0, 600.0]];
        let rect = d.around(frames).expect("windows on the display");
        assert_eq!(rect, [100.0, 50.0, 700.0, 932.0]);
        let part = d.part(rect);
        assert_eq!((part.width, part.height), (1400, 1864));
        assert_eq!(part.frame, [100.0, 50.0, 700.0, 932.0]);
        assert_eq!(d.around([[2000.0, 0.0, 800.0, 600.0]]), None);
        // A window on a display right of the main one: points from that display's corner.
        let right = Display { frame: [1512.0, -458.0, 2560.0, 1440.0], width: 5120, height: 2880, ..retina() };
        assert_eq!(right.around([[1600.0, -400.0, 1000.0, 800.0]]), Some([88.0, 58.0, 1000.0, 800.0]));
    }

    #[test]
    fn areas_stay_on_the_display_and_big_enough() {
        // Drawn backwards: the same area.
        assert_eq!(Area::spanning(0.8, 0.8, 0.2, 0.2, true, true), Area::MIDDLE);
        // Past the edges: cut to the display.
        assert_eq!(Area::spanning(-0.5, -0.5, 1.5, 1.5, true, true), Area { x: 0, y: 0, w: 10_000, h: 10_000 });
        // Too small: grown away from the edge held still.
        assert_eq!(Area::spanning(0.5, 0.5, 0.51, 0.5, true, true), Area { x: 5_000, y: 5_000, w: 500, h: 500 });
        assert_eq!(Area::spanning(0.5, 0.5, 0.51, 0.5, false, false), Area { x: 4_600, y: 4_500, w: 500, h: 500 });
        // ...and kept on the display while it grows.
        assert_eq!(Area::spanning(0.99, 0.99, 1.0, 1.0, true, true), Area { x: 9_500, y: 9_500, w: 500, h: 500 });
        // Moving keeps the size and the display.
        assert_eq!(Area::MIDDLE.moved(0.1, -0.1), Area { x: 3_000, y: 1_000, ..Area::MIDDLE });
        assert_eq!(Area::MIDDLE.moved(1.0, -1.0), Area { x: 4_000, y: 0, ..Area::MIDDLE });
    }

    #[test]
    fn containers_follow_the_codec() {
        assert_eq!(Codec::Hevc.extension(), "mp4");
        assert_eq!(Codec::ProRes422Hq.extension(), "mov");
    }
}
