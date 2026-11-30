//! A ScreenCaptureKit stream feeding an AVAssetWriter.
//!
//! The stream delivers frames and sound on one serial dispatch queue. The
//! output object appends each to the writer as it arrives (AVAssetWriter
//! encodes in hardware off that queue) and meters the sound for the
//! interface. Stopping waits for the stream to stop, drains the queue and
//! finalizes the file.

use std::path::Path;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
use medio_tap::PeakAccumulator;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send, sel};
use objc2_av_foundation::{
    AVAsset, AVAssetWriter, AVAssetWriterInput, AVAssetWriterStatus, AVFileTypeMPEG4, AVFileTypeQuickTimeMovie,
    AVMediaTypeAudio, AVMediaTypeVideo, AVVideoAverageBitRateKey, AVVideoCodecKey,
    AVVideoCodecTypeAppleProRes422, AVVideoCodecTypeAppleProRes422HQ, AVVideoCodecTypeH264,
    AVVideoCodecTypeHEVC, AVVideoColorPrimariesKey, AVVideoColorPrimaries_ITU_R_709_2,
    AVVideoColorPropertiesKey, AVVideoCompressionPropertiesKey, AVVideoExpectedSourceFrameRateKey,
    AVVideoHeightKey, AVVideoMaxKeyFrameIntervalDurationKey, AVVideoProfileLevelH264HighAutoLevel,
    AVVideoProfileLevelKey, AVVideoScalingModeKey, AVVideoScalingModeResize, AVVideoTransferFunctionKey, AVVideoTransferFunction_ITU_R_709_2,
    AVURLAsset, AVVideoWidthKey, AVVideoYCbCrMatrixKey, AVVideoYCbCrMatrix_ITU_R_709_2,
};
use objc2_core_audio_types::{AudioBuffer, AudioBufferList, kAudioFormatFlagIsFloat, kAudioFormatLinearPCM, kAudioFormatMPEG4AAC};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGDirectDisplayID, CGDisplayBounds, CGDisplayMode, CGDisplayCopyDisplayMode, CGDisplayIsBuiltin, CGDisplayPixelsHigh, CGDisplayPixelsWide,
    CGGetActiveDisplayList, CGMainDisplayID, CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess, CGWindowListCreate,
    CGWindowListOption, kCGColorSpaceSRGB,
};
use objc2_core_media::{
    CMAudioFormatDescriptionGetStreamBasicDescription, CMBlockBuffer, CMSampleBuffer, CMTime,
    kCMSampleBufferFlag_AudioBufferList_Assure16ByteAlignment,
};
use objc2_core_video::{
    kCVImageBufferYCbCrMatrix_ITU_R_709_2, kCVPixelFormatType_32BGRA, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSMutableDictionary, NSNumber, NSObject, NSString, NSURL};
use objc2_screen_capture_kit::{
    SCCaptureResolutionType, SCContentFilter, SCFrameStatus, SCRunningApplication, SCScreenshotManager, SCShareableContent, SCStream,
    SCStreamConfiguration, SCStreamDelegate, SCStreamFrameInfoStatus, SCStreamOutput, SCStreamOutputType, SCWindow,
};

use crate::{CaptureOptions, Codec, Display, Error, Finished, Frame, NO_PICTURE_ARRIVED, NO_PICTURE_SAVED, PREVIEW_EVERY, PREVIEW_WIDTH, Result, Target, VideoSettings, WindowFrame, WindowedApp};

const AUDIO_RATE: f64 = 48_000.0;
/// How long to wait for ScreenCaptureKit and AVFoundation callbacks.
const START_TIMEOUT: Duration = Duration::from_secs(10);
const FINISH_TIMEOUT: Duration = Duration::from_secs(60);
/// How far the live clock may run behind the wall while the screen is still: frames arrive
/// late by a little, and the clock shouldn't lead the picture it has while they flow.
const HOLD_SLACK: f64 = 0.25;

pub(crate) fn key(value: Option<&'static NSString>, name: &'static str) -> Result<&'static NSString> {
    value.ok_or(Error::new("Setting up the encoder", format!("{name} is unavailable")))
}

fn describe(error: *mut NSError) -> String {
    match unsafe { error.as_ref() } {
        Some(error) => error.localizedDescription().to_string(),
        None => String::new(),
    }
}

pub(crate) fn number(value: f64) -> Retained<NSNumber> {
    NSNumber::numberWithDouble(value)
}

pub(crate) fn integer(value: i64) -> Retained<NSNumber> {
    NSNumber::numberWithLongLong(value)
}

// ---------------------------------------------------------------------------
// Displays and permission

/// Displays attached now, the main one first.
pub fn displays() -> Vec<Display> {
    let mut ids = [0 as CGDirectDisplayID; 16];
    let mut count = 0u32;
    let status = unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) };
    if status.0 != 0 {
        return Vec::new();
    }
    let main = CGMainDisplayID();
    let mut external = 0;
    let mut list: Vec<Display> = ids[..count as usize]
        .iter()
        .map(|&id| {
            let mode = CGDisplayCopyDisplayMode(id);
            let (width, height, refresh) = match mode.as_deref() {
                Some(mode) => (
                    CGDisplayMode::pixel_width(Some(mode)),
                    CGDisplayMode::pixel_height(Some(mode)),
                    CGDisplayMode::refresh_rate(Some(mode)),
                ),
                None => (CGDisplayPixelsWide(id), CGDisplayPixelsHigh(id), 0.0),
            };
            let CGRect { origin, size } = CGDisplayBounds(id);
            let name = if CGDisplayIsBuiltin(id) {
                "Built-in Display".to_owned()
            } else {
                external += 1;
                format!("Display {external} · {}×{}", size.width as u32, size.height as u32)
            };
            Display {
                id,
                name,
                width: width as u32,
                height: height as u32,
                refresh: if refresh > 1.0 { refresh } else { 60.0 },
                main: id == main,
                frame: [origin.x, origin.y, size.width, size.height],
            }
        })
        .collect();
    list.sort_by_key(|d| !d.main);
    list
}

/// Whether macOS lets Medio record the screen.
pub fn permission() -> bool {
    CGPreflightScreenCaptureAccess()
}

/// Whether this macOS draws a ring around clicks in a capture (macOS 15 and later).
pub fn click_rings() -> bool {
    static RINGS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *RINGS.get_or_init(|| unsafe { SCStreamConfiguration::new() }.respondsToSelector(sel!(setShowMouseClicks:)))
}

/// Asks macOS for screen recording. The first call shows the system prompt;
/// later ones only report. Returns whether it is granted now.
pub fn request_permission() -> bool {
    CGRequestScreenCaptureAccess()
}

// ---------------------------------------------------------------------------
// Shareable content

struct Content(Retained<SCShareableContent>);
// SCShareableContent is an immutable snapshot.
unsafe impl Send for Content {}

fn wait<T>(rx: Receiver<T>, timeout: Duration, action: &'static str) -> Result<T> {
    rx.recv_timeout(timeout).map_err(|_| Error::new(action, "macOS didn’t answer in time"))
}

fn shareable_content() -> Result<Retained<SCShareableContent>> {
    let (tx, rx) = channel::<std::result::Result<Content, String>>();
    let tx = Mutex::new(Some(tx));
    let block = RcBlock::new(move |content: *mut SCShareableContent, error: *mut NSError| {
        let Some(tx) = tx.lock().ok().and_then(|mut t| t.take()) else { return };
        let result = match unsafe { Retained::retain(content) } {
            Some(content) => Ok(Content(content)),
            None => Err(describe(error)),
        };
        let _ = tx.send(result);
    });
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            true, true, &block,
        )
    };
    match wait(rx, START_TIMEOUT, "Finding what’s on screen")? {
        Ok(content) => Ok(content.0),
        Err(message) => Err(Error::new("Finding what’s on screen", message)),
    }
}

/// Apps with an ordinary window on screen, by name, Medio left out. Asks
/// ScreenCaptureKit, so call it only once [`permission`] is granted: before
/// that, macOS would prompt.
pub fn windowed_apps() -> Result<Vec<WindowedApp>> {
    let content = shareable_content()?;
    let own = std::process::id() as i32;
    let displays: Vec<(u32, CGRect)> =
        unsafe { content.displays() }.iter().map(|d| unsafe { (d.displayID(), d.frame()) }).collect();
    let order = window_order();
    let mut apps: Vec<WindowedApp> = Vec::new();
    for (i, window) in unsafe { content.windows() }.iter().enumerate() {
        let Some(display) = home_display(&window, &displays) else { continue };
        let Some(app) = (unsafe { window.owningApplication() }) else { continue };
        let pid = unsafe { app.processID() };
        if pid == own {
            continue;
        }
        let bundle = unsafe { app.bundleIdentifier() }.to_string();
        let key = if bundle.is_empty() { format!("pid:{pid}") } else { bundle.clone() };
        let CGRect { origin, size } = unsafe { window.frame() };
        // A window the window server's list doesn't have goes behind those it does, in
        // ScreenCaptureKit's own order.
        let depth = order.get(&unsafe { window.windowID() }).copied().unwrap_or(order.len() as u32 + i as u32);
        let frame = WindowFrame { x: origin.x.round() as i32, y: origin.y.round() as i32, w: size.width.round() as i32, h: size.height.round() as i32, depth };
        if let Some(existing) = apps.iter_mut().find(|a| a.key == key) {
            existing.windows.push(display);
            existing.frames.push(frame);
            continue;
        }
        let name = unsafe { app.applicationName() }.to_string();
        apps.push(WindowedApp {
            name: if name.is_empty() { key.clone() } else { name },
            key,
            bundle_id: (!bundle.is_empty()).then_some(bundle),
            pid,
            app_path: medio_tap::app_bundle(pid),
            windows: vec![display],
            frames: vec![frame],
        });
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    Ok(apps)
}

/// Each on-screen window's place front to back, by window number: the window server lists them
/// frontmost first. ScreenCaptureKit's list promises no order.
fn window_order() -> std::collections::HashMap<u32, u32> {
    let options = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(list) = CGWindowListCreate(options, 0) else { return std::collections::HashMap::new() };
    // The array holds the window numbers themselves, not objects.
    (0..list.count()).map(|i| (unsafe { list.value_at_index(i) } as usize as u32, i as u32)).collect()
}

/// The display an ordinary window counts as on: the one holding most of it. Menus, the Dock,
/// overlays (any layer but 0), slivers under 64 pt and windows wholly off screen count nowhere.
/// The picker and the capture both use this, so a take records the apps the picker promised.
fn home_display(window: &SCWindow, displays: &[(u32, CGRect)]) -> Option<u32> {
    let frame = unsafe { window.frame() };
    if unsafe { window.windowLayer() } != 0 || frame.size.width < 64.0 || frame.size.height < 64.0 {
        return None;
    }
    displays
        .iter()
        .map(|(id, d)| (*id, overlap(&frame, d)))
        .filter(|(_, area)| *area > 0.0)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

/// The area two rectangles share, in square points.
fn overlap(a: &CGRect, b: &CGRect) -> f64 {
    let w = (a.origin.x + a.size.width).min(b.origin.x + b.size.width) - a.origin.x.max(b.origin.x);
    let h = (a.origin.y + a.size.height).min(b.origin.y + b.size.height) - a.origin.y.max(b.origin.y);
    if w > 0.0 && h > 0.0 { w * h } else { 0.0 }
}

/// The filter; the picked apps (by [`WindowedApp::key`]) it leaves out because none of their
/// windows is on the display now; and where the windows it records are, as x, y, width and
/// height in points in the desktop arrangement, for an apps target.
type Filtered = (Retained<SCContentFilter>, Vec<String>, Vec<[f64; 4]>);

fn filter(content: &SCShareableContent, target: &Target) -> Result<Filtered> {
    let wanted = match target {
        Target::Display(id) | Target::Apps { display: id, .. } => *id,
    };
    let displays = unsafe { content.displays() };
    // Only the display asked for: if it went away since, say so rather than record another.
    let display = displays
        .iter()
        .find(|d| unsafe { d.displayID() } == wanted)
        .ok_or(Error::new("Finding the display", "the display is no longer connected"))?;
    let applications = unsafe { content.applications() };
    let none = NSArray::<SCWindow>::new();
    let own = std::process::id() as i32;
    let mut gone = Vec::new();
    let mut windows = Vec::new();
    let filter = match target {
        Target::Display(_) => {
            let mine: Vec<Retained<SCRunningApplication>> =
                applications.iter().filter(|a| unsafe { a.processID() } == own).collect();
            unsafe {
                SCContentFilter::initWithDisplay_excludingApplications_exceptingWindows(
                    SCContentFilter::alloc(),
                    &display,
                    &NSArray::from_retained_slice(&mine),
                    &none,
                )
            }
        }
        Target::Apps { bundle_ids, pids, .. } => {
            // Judged on this fresh look, not the picker's last one: a window moved to another
            // display or closed since leaves its app out, by the rule the picker uses.
            let frames: Vec<(u32, CGRect)> = displays.iter().map(|d| unsafe { (d.displayID(), d.frame()) }).collect();
            let here: Vec<(i32, CGRect)> = unsafe { content.windows() }
                .iter()
                .filter(|w| home_display(w, &frames) == Some(wanted))
                .filter_map(|w| unsafe { w.owningApplication() }.map(|a| (unsafe { a.processID() }, unsafe { w.frame() })))
                .collect();
            let key = |a: &SCRunningApplication| {
                let bundle = unsafe { a.bundleIdentifier() }.to_string();
                if bundle.is_empty() { format!("pid:{}", unsafe { a.processID() }) } else { bundle }
            };
            let chosen: Vec<Retained<SCRunningApplication>> = applications
                .iter()
                .filter(|a| {
                    let pid = unsafe { a.processID() };
                    let bundle = unsafe { a.bundleIdentifier() }.to_string();
                    pid != own && here.iter().any(|h| h.0 == pid) && (pids.contains(&pid) || (!bundle.is_empty() && bundle_ids.contains(&bundle)))
                })
                .collect();
            let found: Vec<String> = chosen.iter().map(|a| key(a)).collect();
            gone = bundle_ids.iter().cloned().chain(pids.iter().map(|p| format!("pid:{p}"))).filter(|k| !found.contains(k)).collect();
            if chosen.is_empty() {
                return Err(Error::new("Finding the apps", "none of them has a window on this display now"));
            }
            let recorded: Vec<i32> = chosen.iter().map(|a| unsafe { a.processID() }).collect();
            windows = here
                .iter()
                .filter(|h| recorded.contains(&h.0))
                .map(|(_, CGRect { origin, size })| [origin.x, origin.y, size.width, size.height])
                .collect();
            unsafe {
                SCContentFilter::initWithDisplay_includingApplications_exceptingWindows(
                    SCContentFilter::alloc(),
                    &display,
                    &NSArray::from_retained_slice(&chosen),
                    &none,
                )
            }
        }
    };
    Ok((filter, gone, windows))
}

/// A picture of display `id` as it looks now, at most `widest` pixels wide, Medio's own windows
/// left out as a recording leaves them out. It asks ScreenCaptureKit, so call it only once
/// [`permission`] is granted: before that, macOS would prompt.
pub fn snapshot(id: u32, widest: u32) -> Result<Frame> {
    const ACTION: &str = "Taking a picture of the screen";
    let display = displays().into_iter().find(|d| d.id == id).ok_or(Error::new(ACTION, "the display is no longer connected"))?;
    let [_, _, points_w, points_h] = display.frame;
    if points_w <= 0.0 || points_h <= 0.0 {
        return Err(Error::new(ACTION, "the display has no size"));
    }
    let content = shareable_content()?;
    let (filter, _, _) = filter(&content, &Target::Display(id))?;
    // The display's own shape, so the area's fractions land on the picture where they land on it.
    let width = widest.min(display.width).max(2);
    let height = ((width as f64 * points_h / points_w).round() as u32).max(2);
    let config = unsafe {
        let config = SCStreamConfiguration::new();
        config.setWidth(width as usize);
        config.setHeight(height as usize);
        config.setScalesToFit(true);
        config.setCaptureResolution(SCCaptureResolutionType::Nominal);
        config.setColorSpaceName(kCGColorSpaceSRGB);
        config.setPixelFormat(kCVPixelFormatType_32BGRA);
        // The pointer is over Medio's window, drawing the area: the picture shows what's under it.
        config.setShowsCursor(false);
        config
    };
    let (tx, rx) = channel::<std::result::Result<Frame, String>>();
    let tx = Mutex::new(Some(tx));
    let block = RcBlock::new(move |sample: *mut CMSampleBuffer, error: *mut NSError| {
        let Some(tx) = tx.lock().ok().and_then(|mut t| t.take()) else { return };
        let frame = unsafe { sample.as_ref() }.and_then(|s| unsafe { s.image_buffer() }).and_then(|b| small_frame(&b, width));
        let _ = tx.send(frame.ok_or_else(|| describe(error)));
    });
    unsafe { SCScreenshotManager::captureSampleBufferWithFilter_configuration_completionHandler(&filter, &config, Some(&block)) };
    match wait(rx, START_TIMEOUT, ACTION)? {
        Ok(frame) => Ok(frame),
        Err(message) if message.is_empty() => Err(Error::new(ACTION, "macOS gave no picture")),
        Err(message) => Err(Error::new(ACTION, message)),
    }
}

/// `crop` is the part of the display to record, in its points from its top-left corner.
fn configuration(settings: &VideoSettings, width: u32, height: u32, fps: u32, crop: Option<[f64; 4]>) -> Retained<SCStreamConfiguration> {
    unsafe {
        let config = SCStreamConfiguration::new();
        config.setWidth(width as usize);
        config.setHeight(height as usize);
        if let Some([x, y, w, h]) = crop {
            config.setSourceRect(CGRect { origin: CGPoint { x, y }, size: CGSize { width: w, height: h } });
        }
        config.setMinimumFrameInterval(CMTime::new(1, fps as i32));
        config.setScalesToFit(true);
        config.setCaptureResolution(SCCaptureResolutionType::Best);
        config.setQueueDepth(8);
        config.setColorSpaceName(kCGColorSpaceSRGB);
        if settings.codec.is_prores() {
            config.setPixelFormat(kCVPixelFormatType_32BGRA);
        } else {
            // Bi-planar 4:2:0 goes to the hardware encoder without a conversion.
            config.setPixelFormat(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange);
            config.setColorMatrix(kCVImageBufferYCbCrMatrix_ITU_R_709_2);
        }
        config.setShowsCursor(settings.cursor);
        if config.respondsToSelector(sel!(setShowMouseClicks:)) {
            config.setShowMouseClicks(settings.clicks);
        }
        config.setCapturesAudio(settings.audio);
        config.setSampleRate(AUDIO_RATE as isize);
        config.setChannelCount(2);
        config.setExcludesCurrentProcessAudio(true);
        config
    }
}

// ---------------------------------------------------------------------------
// Encoder

/// The writer's settings to encode a picture as `codec` at `width` × `height` and `fps`, at
/// `bits` a second where the codec takes a rate. `resize` scales a picture of another size to it.
pub(crate) fn video_settings(
    codec: Codec,
    width: u32,
    height: u32,
    fps: u32,
    bits: Option<u64>,
    resize: bool,
) -> Result<Retained<NSDictionary<NSString, AnyObject>>> {
    let name = codec;
    let codec = match codec {
        Codec::H264 => key(unsafe { AVVideoCodecTypeH264 }, "H.264")?,
        Codec::Hevc => key(unsafe { AVVideoCodecTypeHEVC }, "HEVC")?,
        Codec::ProRes422 => key(unsafe { AVVideoCodecTypeAppleProRes422 }, "ProRes 422")?,
        Codec::ProRes422Hq => key(unsafe { AVVideoCodecTypeAppleProRes422HQ }, "ProRes 422 HQ")?,
    };
    let dict = NSMutableDictionary::<NSString, AnyObject>::new();
    dict.insert(key(unsafe { AVVideoCodecKey }, "AVVideoCodecKey")?, codec);
    dict.insert(key(unsafe { AVVideoWidthKey }, "AVVideoWidthKey")?, &*integer(width as i64));
    dict.insert(key(unsafe { AVVideoHeightKey }, "AVVideoHeightKey")?, &*integer(height as i64));
    if resize {
        // The whole picture, its shape kept: the size asked for has it.
        dict.insert(
            key(unsafe { AVVideoScalingModeKey }, "AVVideoScalingModeKey")?,
            key(unsafe { AVVideoScalingModeResize }, "AVVideoScalingModeResize")?,
        );
    }

    let color = NSMutableDictionary::<NSString, AnyObject>::new();
    color.insert(
        key(unsafe { AVVideoColorPrimariesKey }, "AVVideoColorPrimariesKey")?,
        key(unsafe { AVVideoColorPrimaries_ITU_R_709_2 }, "709 primaries")?,
    );
    color.insert(
        key(unsafe { AVVideoTransferFunctionKey }, "AVVideoTransferFunctionKey")?,
        key(unsafe { AVVideoTransferFunction_ITU_R_709_2 }, "709 transfer")?,
    );
    color.insert(
        key(unsafe { AVVideoYCbCrMatrixKey }, "AVVideoYCbCrMatrixKey")?,
        key(unsafe { AVVideoYCbCrMatrix_ITU_R_709_2 }, "709 matrix")?,
    );
    dict.insert(key(unsafe { AVVideoColorPropertiesKey }, "AVVideoColorPropertiesKey")?, &*color);

    if let Some(bits) = bits {
        let compression = NSMutableDictionary::<NSString, AnyObject>::new();
        compression.insert(key(unsafe { AVVideoAverageBitRateKey }, "AVVideoAverageBitRateKey")?, &*integer(bits as i64));
        compression.insert(
            key(unsafe { AVVideoExpectedSourceFrameRateKey }, "AVVideoExpectedSourceFrameRateKey")?,
            &*integer(fps as i64),
        );
        // A keyframe every two seconds keeps scrubbing quick.
        compression.insert(
            key(unsafe { AVVideoMaxKeyFrameIntervalDurationKey }, "AVVideoMaxKeyFrameIntervalDurationKey")?,
            &*number(2.0),
        );
        if name == Codec::H264 {
            compression.insert(
                key(unsafe { AVVideoProfileLevelKey }, "AVVideoProfileLevelKey")?,
                key(unsafe { AVVideoProfileLevelH264HighAutoLevel }, "H.264 High profile")?,
            );
        }
        dict.insert(key(unsafe { AVVideoCompressionPropertiesKey }, "AVVideoCompressionPropertiesKey")?, &*compression);
    }
    Ok(dict.into_super())
}

// AVFAudio's settings keys are strings equal to their names.
fn audio_settings(settings: &VideoSettings) -> Retained<NSDictionary<NSString, AnyObject>> {
    let dict = NSMutableDictionary::<NSString, AnyObject>::new();
    let set = |k: &str, v: &AnyObject| dict.insert(&*NSString::from_str(k), v);
    set("AVSampleRateKey", &number(AUDIO_RATE));
    set("AVNumberOfChannelsKey", &integer(2));
    if settings.codec.is_prores() {
        set("AVFormatIDKey", &integer(kAudioFormatLinearPCM as i64));
        set("AVLinearPCMBitDepthKey", &integer(24));
        set("AVLinearPCMIsFloatKey", &NSNumber::numberWithBool(false));
        set("AVLinearPCMIsBigEndianKey", &NSNumber::numberWithBool(false));
        set("AVLinearPCMIsNonInterleaved", &NSNumber::numberWithBool(false));
    } else {
        set("AVFormatIDKey", &integer(kAudioFormatMPEG4AAC as i64));
        set("AVEncoderBitRateKey", &integer(settings.audio_kbps.clamp(64, 320) as i64 * 1000));
    }
    dict.into_super()
}

struct Encoder {
    writer: Retained<AVAssetWriter>,
    video: Retained<AVAssetWriterInput>,
    audio: Option<Retained<AVAssetWriterInput>>,
    /// The first frame's time: the movie starts here.
    start: Option<CMTime>,
    /// The latest end of anything appended, in seconds of source time.
    end: f64,
    /// The end of the picture the file has: accepted frames, held while the screen is still.
    /// 0 until the writer takes a first frame. The live clock runs on it, and on the wall clock
    /// once it's begun, never on sound, so sound can't make a take with no picture look like
    /// it's recording.
    picture: f64,
    frame: f64,
}

fn encoder(path: &Path, settings: &VideoSettings, width: u32, height: u32, fps: u32) -> Result<Encoder> {
    const ACTION: &str = "Setting up the encoder";
    let url = NSURL::from_file_path(path).ok_or(Error::new(ACTION, "the file path isn’t valid"))?;
    let file_type = if settings.codec.is_prores() {
        key(unsafe { AVFileTypeQuickTimeMovie }, "QuickTime movies")?
    } else {
        key(unsafe { AVFileTypeMPEG4 }, "MPEG-4")?
    };
    // Nothing at the path is removed first: a file already there makes the writer fail, never
    // lost to it.
    let writer = unsafe { AVAssetWriter::initWithURL_fileType_error(AVAssetWriter::alloc(), &url, file_type) }
        .map_err(|e| Error::new(ACTION, e.localizedDescription().to_string()))?;
    if settings.codec.is_prores() {
        // Fragments keep a long take playable if Medio stops unexpectedly;
        // finishing writes a whole movie again.
        unsafe { writer.setMovieFragmentInterval(CMTime::new(10, 1)) };
    }

    let video_type = key(unsafe { AVMediaTypeVideo }, "video")?;
    let video_out = video_settings(settings.codec, width, height, fps, settings.video_bit_rate(width, height, fps), false)?;
    if !unsafe { writer.canApplyOutputSettings_forMediaType(Some(&video_out), video_type) } {
        return Err(Error::new(ACTION, format!("this Mac can’t encode {} at {width}×{height}", settings.codec.label())));
    }
    let video = unsafe {
        AVAssetWriterInput::initWithMediaType_outputSettings(AVAssetWriterInput::alloc(), video_type, Some(&video_out))
    };
    unsafe { video.setExpectsMediaDataInRealTime(true) };
    if !unsafe { writer.canAddInput(&video) } {
        return Err(Error::new(ACTION, "the video track couldn’t be added"));
    }
    unsafe { writer.addInput(&video) };

    let audio = if settings.audio {
        let audio_type = key(unsafe { AVMediaTypeAudio }, "audio")?;
        let audio_out = audio_settings(settings);
        if !unsafe { writer.canApplyOutputSettings_forMediaType(Some(&audio_out), audio_type) } {
            return Err(Error::new(ACTION, "the sound settings aren’t supported"));
        }
        let audio = unsafe {
            AVAssetWriterInput::initWithMediaType_outputSettings(AVAssetWriterInput::alloc(), audio_type, Some(&audio_out))
        };
        unsafe { audio.setExpectsMediaDataInRealTime(true) };
        if !unsafe { writer.canAddInput(&audio) } {
            return Err(Error::new(ACTION, "the sound track couldn’t be added"));
        }
        unsafe { writer.addInput(&audio) };
        Some(audio)
    } else {
        None
    };

    if !unsafe { writer.startWriting() } {
        let message = unsafe { writer.error() }.map(|e| e.localizedDescription().to_string()).unwrap_or_default();
        return Err(Error::new("Creating the recording file", message));
    }
    Ok(Encoder { writer, video, audio, start: None, end: 0.0, picture: 0.0, frame: 1.0 / fps.max(1) as f64 })
}

// ---------------------------------------------------------------------------
// The stream's output

#[derive(Default)]
struct Meters {
    frames: AtomicU64,
    dropped: AtomicU64,
    /// Sound buffers the file took, and those it turned away (each a gap in the soundtrack).
    sounds: AtomicU64,
    sounds_dropped: AtomicU64,
    /// Microseconds of picture written: the live clock.
    micros: AtomicU64,
    /// When the first frame went in (was accepted). ScreenCaptureKit sends frames when the display changes, and
    /// may send none while it's still, so from here the take is at least as long as the wall
    /// clock says: a still screen is a picture that holds, not a stall.
    began: Mutex<Option<Instant>>,
    flowing: AtomicBool,
    heard: AtomicBool,
    /// Loudest sample per channel since the interface last looked (f32 bits).
    peak: [AtomicU32; 2],
    peaks: Mutex<Vec<f32>>,
    error: Mutex<Option<Error>>,
    /// The latest preview frame not yet taken, and the stream time it was grabbed at.
    preview: Mutex<(Option<Frame>, f64)>,
}

impl Meters {
    /// Seconds since the first frame went in, 0 before it.
    fn held(&self) -> f64 {
        self.began.lock().ok().and_then(|b| *b).map_or(0.0, |b| b.elapsed().as_secs_f64())
    }

    fn fail(&self, error: Error) {
        if let Ok(mut slot) = self.error.lock() {
            slot.get_or_insert(error);
        }
    }
}

struct Sink {
    encoder: Mutex<Option<Encoder>>,
    meters: Arc<Meters>,
    audio: Mutex<AudioMeter>,
}

struct AudioMeter {
    accumulator: PeakAccumulator,
    interleaved: Vec<f32>,
    list: Vec<u64>,
    new_peaks: Vec<f32>,
    /// Frames of the waveform so far, silence filled in included: where the next buffer would
    /// land if the sound ran without a break.
    frames: u64,
}

impl AudioMeter {
    /// Silence up to `at` frames from the take's start, where the sound began late or a stretch
    /// of it never came: each buffer is drawn at its own time, so the waveform stays in step
    /// with the picture. A few milliseconds of jitter aren't a gap.
    fn catch_up(&mut self, at: u64) {
        const SLACK: u64 = (AUDIO_RATE / 100.0) as u64;
        if at > self.frames + SLACK {
            self.accumulator.push_silence((at - self.frames) as usize, &mut self.new_peaks);
            self.frames = at;
        }
    }
}

// Every field is behind a mutex, and the AVFoundation objects inside are
// only touched while it is held.
unsafe impl Send for Sink {}
unsafe impl Sync for Sink {}

fn seconds(time: CMTime) -> f64 {
    unsafe { time.seconds() }
}

/// How long the movie or sound file at `path` plays, as AVFoundation reads it: None where it
/// can't be played, as a file cut off before its end was written can't (an MPEG-4 movie, or an
/// AAC file, has its index written last). Reads the file, so it's never called on the main thread.
#[allow(deprecated)]
pub fn playable(path: &Path) -> Option<f64> {
    let url = NSURL::from_file_path(path)?;
    // SAFETY: no options; the asset is read only through its own properties, which wait for it.
    let asset: Retained<AVAsset> = Retained::into_super(unsafe { AVURLAsset::URLAssetWithURL_options(&url, None) });
    let (plays, length) = unsafe { (asset.isPlayable(), asset.duration()) };
    let length = seconds(length);
    (plays && length.is_finite() && length > 0.0).then_some(length)
}

fn frame_status(sample: &CMSampleBuffer) -> Option<SCFrameStatus> {
    let array = unsafe { sample.sample_attachments_array(false) }?;
    // CFArray of CFDictionary is toll-free bridged to NSArray of NSDictionary.
    let array: &NSArray<NSDictionary<NSString, AnyObject>> =
        unsafe { &*(CFRetained::as_ptr(&array).as_ptr() as *const NSArray<NSDictionary<NSString, AnyObject>>) };
    let info = array.firstObject()?;
    let status = info.objectForKey(unsafe { SCStreamFrameInfoStatus })?;
    let status = status.downcast::<NSNumber>().ok()?;
    Some(SCFrameStatus(status.integerValue()))
}

impl Sink {
    fn screen(&self, sample: &CMSampleBuffer) {
        match frame_status(sample) {
            Some(SCFrameStatus::Complete) => {}
            // Nothing on the display changed: the last frame holds, so the movie still grows.
            Some(SCFrameStatus::Idle) => return self.hold(sample),
            _ => return,
        }
        let Ok(mut guard) = self.encoder.lock() else { return };
        let Some(enc) = guard.as_mut() else { return };
        let time = unsafe { sample.presentation_time_stamp() };
        if !unsafe { enc.video.isReadyForMoreMediaData() } {
            self.meters.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        }
        // The session opens on the first frame the file can take, so the picture and the sound
        // count from a time the movie has: a frame turned away first can't shorten a held take.
        let start = *enc.start.get_or_insert_with(|| {
            unsafe { enc.writer.startSessionAtSourceTime(time) };
            self.meters.flowing.store(true, Ordering::Release);
            time
        });
        if unsafe { enc.video.appendSampleBuffer(sample) } {
            // The live picture is one the file has: a frame the writer turned away never shows.
            self.preview(sample);
            self.meters.frames.fetch_add(1, Ordering::Relaxed);
            // The wall clock holds the picture from the first frame the file has, not the first
            // offered: a take whose frames are all turned away mustn't look like it's recording.
            if enc.picture == 0.0 && let Ok(mut began) = self.meters.began.lock() {
                *began = Some(Instant::now());
            }
            enc.picture = enc.picture.max(seconds(time) + enc.frame);
            enc.end = enc.end.max(enc.picture);
            self.written(enc, start);
        } else {
            self.writer_failed(enc);
        }
    }

    /// Every PREVIEW_EVERY seconds, a small copy of the frame for the interface. It reads the
    /// buffer the encoder gets anyway: no second capture, no second recording indicator.
    fn preview(&self, sample: &CMSampleBuffer) {
        let now = seconds(unsafe { sample.presentation_time_stamp() });
        let Ok(mut slot) = self.meters.preview.lock() else { return };
        if now.is_finite() && slot.1 > 0.0 && now - slot.1 < PREVIEW_EVERY && now >= slot.1 {
            return;
        }
        slot.1 = now;
        drop(slot);
        let Some(buffer) = (unsafe { sample.image_buffer() }) else { return };
        let frame = small_frame(&buffer, PREVIEW_WIDTH);
        if let (Some(frame), Ok(mut slot)) = (frame, self.meters.preview.lock()) {
            slot.0 = Some(frame);
        }
    }

    fn sound(&self, sample: &CMSampleBuffer) {
        let Ok(mut guard) = self.encoder.lock() else { return };
        let Some(enc) = guard.as_mut() else { return };
        let Some(start) = enc.start else { return };
        let time = unsafe { sample.presentation_time_stamp() };
        if seconds(time) < seconds(start) {
            return;
        }
        let Some(audio) = &enc.audio else { return };
        // Where the buffer falls in the take, in frames from its first picture.
        let at = ((seconds(time) - seconds(start)) * AUDIO_RATE).round().max(0.0) as u64;
        if !unsafe { audio.isReadyForMoreMediaData() } {
            // A gap in the file's sound: counted, so the take can say its sound skips, and drawn
            // silent, so the waveform stays in step with what plays back.
            self.meters.sounds_dropped.fetch_add(1, Ordering::Relaxed);
            self.meter_gap(sample, at);
            return;
        }
        if unsafe { audio.appendSampleBuffer(sample) } {
            // The meters and the saved waveform show the sound the file has, not what was offered.
            self.meters.sounds.fetch_add(1, Ordering::Relaxed);
            self.meter(sample, at);
            let duration = seconds(unsafe { sample.duration() });
            if duration.is_finite() {
                enc.end = enc.end.max(seconds(time) + duration);
            }
        } else {
            self.writer_failed(enc);
        }
    }

    /// An idle frame: the picture on screen hasn't changed since the last one, which stays up
    /// until the next, so the take is as long as the clock says even when nothing moves. Only
    /// a picture the file has can hold: before the first accepted frame there's nothing to.
    fn hold(&self, sample: &CMSampleBuffer) {
        let Ok(mut guard) = self.encoder.lock() else { return };
        let Some(enc) = guard.as_mut() else { return };
        let Some(start) = enc.start else { return };
        let time = seconds(unsafe { sample.presentation_time_stamp() });
        if enc.picture > 0.0 && time.is_finite() && time > enc.picture {
            enc.picture = time;
            enc.end = enc.end.max(time);
            self.written(enc, start);
        }
    }

    /// The live clock: how much picture the file has.
    fn written(&self, enc: &Encoder, start: CMTime) {
        let written = (enc.picture - seconds(start)).max(0.0);
        self.meters.micros.store((written * 1e6) as u64, Ordering::Release);
    }

    fn writer_failed(&self, enc: &Encoder) {
        let message = unsafe { enc.writer.error() }.map(|e| e.localizedDescription().to_string()).unwrap_or_default();
        self.meters.fail(Error::new("Writing the recording", message));
    }

    /// A sound buffer the file turned away, as silence of its length at its time in the waveform.
    fn meter_gap(&self, sample: &CMSampleBuffer, at: u64) {
        let frames = unsafe { sample.num_samples() }.max(0) as usize;
        if frames == 0 {
            return;
        }
        let Ok(mut meter) = self.audio.lock() else { return };
        meter.catch_up(at);
        meter.frames += frames as u64;
        let AudioMeter { accumulator, new_peaks, .. } = &mut *meter;
        accumulator.push_silence(frames, new_peaks);
        if !new_peaks.is_empty() {
            if let Ok(mut peaks) = self.meters.peaks.lock() {
                peaks.append(new_peaks);
            }
            new_peaks.clear();
        }
    }

    /// Levels and waveform peaks from a buffer of float samples, drawn at its time `at`.
    fn meter(&self, sample: &CMSampleBuffer, at: u64) {
        let Some(format) = (unsafe { sample.format_description() }) else { return };
        let asbd = unsafe { CMAudioFormatDescriptionGetStreamBasicDescription(&format) };
        let Some(asbd) = (unsafe { asbd.as_ref() }) else { return };
        if asbd.mFormatID != kAudioFormatLinearPCM || asbd.mFormatFlags & kAudioFormatFlagIsFloat == 0 || asbd.mBitsPerChannel != 32 {
            return;
        }
        let Ok(mut meter) = self.audio.lock() else { return };
        let meter = &mut *meter;

        let mut needed = 0usize;
        unsafe {
            sample.audio_buffer_list_with_retained_block_buffer(
                &mut needed,
                ptr::null_mut(),
                0,
                None,
                None,
                kCMSampleBufferFlag_AudioBufferList_Assure16ByteAlignment,
                ptr::null_mut(),
            )
        };
        if needed == 0 {
            return;
        }
        meter.list.clear();
        meter.list.resize(needed.div_ceil(8), 0);
        let list_ptr = meter.list.as_mut_ptr() as *mut AudioBufferList;
        let mut block: *mut CMBlockBuffer = ptr::null_mut();
        let status = unsafe {
            sample.audio_buffer_list_with_retained_block_buffer(
                ptr::null_mut(),
                list_ptr,
                needed,
                None,
                None,
                kCMSampleBufferFlag_AudioBufferList_Assure16ByteAlignment,
                &mut block,
            )
        };
        // The block buffer owns the samples; release it when done.
        let _block = NonNull::new(block).map(|b| unsafe { CFRetained::from_raw(b) });
        if status != 0 {
            return;
        }
        let list = unsafe { &*list_ptr };
        let buffers: &[AudioBuffer] =
            unsafe { std::slice::from_raw_parts(list.mBuffers.as_ptr(), list.mNumberBuffers as usize) };
        let floats = |b: &AudioBuffer| -> &[f32] {
            if b.mData.is_null() {
                &[]
            } else {
                unsafe { std::slice::from_raw_parts(b.mData as *const f32, b.mDataByteSize as usize / 4) }
            }
        };
        meter.interleaved.clear();
        match buffers {
            [] => return,
            [one] => {
                let data = floats(one);
                let channels = one.mNumberChannels.max(1) as usize;
                let right = 1.min(channels - 1);
                for frame in data.chunks_exact(channels) {
                    meter.interleaved.push(frame[0]);
                    meter.interleaved.push(frame[right]);
                }
            }
            [left, right, ..] => {
                for (l, r) in floats(left).iter().zip(floats(right)) {
                    meter.interleaved.push(*l);
                    meter.interleaved.push(*r);
                }
            }
        }
        let mut peak = [0f32; 2];
        for frame in meter.interleaved.as_chunks::<2>().0 {
            peak[0] = peak[0].max(frame[0].abs());
            peak[1] = peak[1].max(frame[1].abs());
        }
        for (slot, value) in self.meters.peak.iter().zip(peak) {
            slot.fetch_max(value.min(1.0).to_bits(), Ordering::AcqRel);
        }
        if peak[0].max(peak[1]) > 1.0e-6 {
            self.meters.heard.store(true, Ordering::Release);
        }
        meter.catch_up(at);
        meter.frames += (meter.interleaved.len() / 2) as u64;
        let AudioMeter { accumulator, interleaved, new_peaks, .. } = meter;
        accumulator.push_stereo(interleaved, new_peaks);
        if !new_peaks.is_empty() {
            if let Ok(mut peaks) = self.meters.peaks.lock() {
                peaks.append(new_peaks);
            }
            new_peaks.clear();
        }
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and Output has no Drop.
    #[unsafe(super(NSObject))]
    #[name = "MedioScreenOutput"]
    #[ivars = Arc<Sink>]
    struct Output;

    unsafe impl NSObjectProtocol for Output {}

    unsafe impl SCStreamOutput for Output {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        unsafe fn did_output(
            &self,
            _stream: &SCStream,
            sample: &CMSampleBuffer,
            kind: SCStreamOutputType,
        ) {
            if !unsafe { sample.is_valid() } {
                return;
            }
            if kind == SCStreamOutputType::Screen {
                self.ivars().screen(sample);
            } else if kind == SCStreamOutputType::Audio {
                self.ivars().sound(sample);
            }
        }
    }

    unsafe impl SCStreamDelegate for Output {
        #[unsafe(method(stream:didStopWithError:))]
        unsafe fn did_stop(&self, _stream: &SCStream, error: &NSError) {
            self.ivars().meters.fail(Error::new("Recording the screen", error.localizedDescription().to_string()));
        }
    }
);

impl Output {
    fn new(sink: Arc<Sink>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(sink);
        unsafe { msg_send![super(this), init] }
    }
}

// ---------------------------------------------------------------------------
// Capture

/// Snapshot of a running screen recording.
#[derive(Debug, Clone, Copy, Default)]
pub struct Levels {
    /// Loudest sample per channel since the last call (linear, 0..1).
    pub peak: [f32; 2],
    pub seconds: f64,
    pub heard_signal: bool,
    /// The first frame has arrived.
    pub flowing: bool,
    pub frames: u64,
    pub dropped_frames: u64,
    /// Sound buffers written, and those the encoder couldn't take in time.
    pub sounds: u64,
    pub dropped_sounds: u64,
}

/// A screen recording in progress. Dropping it stops and finalizes the file.
pub struct Capture {
    stream: Retained<SCStream>,
    output: Retained<Output>,
    queue: DispatchRetained<DispatchQueue>,
    sink: Arc<Sink>,
    path: std::path::PathBuf,
    width: u32,
    height: u32,
    fps: u32,
    left_out: Vec<String>,
    finished: bool,
}

// The stream and output are thread-safe ScreenCaptureKit objects; the sink
// guards its own state.
unsafe impl Send for Capture {}

fn completion() -> (RcBlock<dyn Fn(*mut NSError)>, Receiver<String>) {
    let (tx, rx) = channel::<String>();
    let tx = Mutex::new(Some(tx));
    let block = RcBlock::new(move |error: *mut NSError| {
        if let Some(tx) = tx.lock().ok().and_then(|mut t| t.take()) {
            let _ = tx.send(describe(error));
        }
    });
    (block, rx)
}

impl Capture {
    pub fn start(options: CaptureOptions) -> Result<Capture> {
        let settings = options.settings;
        let display_id = match &options.target {
            Target::Display(id) | Target::Apps { display: id, .. } => *id,
        };
        let display = displays()
            .into_iter()
            .find(|d| d.id == display_id)
            .ok_or(Error::new("Finding the display", "it isn’t connected"))?;
        let content = shareable_content()?;
        let (filter, left_out, windows) = filter(&content, &options.target)?;
        // Apps are recorded around their windows as they are now, an area as drawn: each sized
        // like a display that big, at the display's frame rate.
        let crop = match options.target {
            Target::Apps { .. } => display.around(windows),
            Target::Display(_) => options.area.map(|a| display.area_rect(a)),
        };
        let shown = crop.map_or_else(|| display.clone(), |rect| display.part(rect));
        let (width, height) = settings.output_size(&shown);
        let fps = settings.effective_fps(&shown);
        let config = configuration(&settings, width, height, fps, crop);
        let encoder = encoder(&options.path, &settings, width, height, fps)?;

        let meters = Arc::new(Meters::default());
        let sink = Arc::new(Sink {
            encoder: Mutex::new(Some(encoder)),
            meters,
            audio: Mutex::new(AudioMeter {
                accumulator: PeakAccumulator::new(AUDIO_RATE),
                interleaved: Vec::new(),
                list: Vec::new(),
                new_peaks: Vec::new(),
                frames: 0,
            }),
        });
        let output = Output::new(sink.clone());
        let queue = DispatchQueue::new("medio.screen", DispatchQueueAttr::SERIAL);
        let stream = unsafe {
            SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                &filter,
                &config,
                Some(ProtocolObject::from_ref(&*output)),
            )
        };
        let as_output = ProtocolObject::<dyn SCStreamOutput>::from_ref(&*output);
        unsafe { stream.addStreamOutput_type_sampleHandlerQueue_error(as_output, SCStreamOutputType::Screen, Some(&queue)) }
            .map_err(|e| Error::new("Connecting to the screen", e.localizedDescription().to_string()))?;
        if settings.audio {
            unsafe { stream.addStreamOutput_type_sampleHandlerQueue_error(as_output, SCStreamOutputType::Audio, Some(&queue)) }
                .map_err(|e| Error::new("Connecting to the sound", e.localizedDescription().to_string()))?;
        }

        let mut capture = Capture {
            stream,
            output,
            queue,
            sink,
            path: options.path,
            width,
            height,
            fps,
            left_out,
            finished: false,
        };
        let (block, rx) = completion();
        unsafe { capture.stream.startCaptureWithCompletionHandler(Some(&block)) };
        let message = wait(rx, START_TIMEOUT, "Starting the screen recording")?;
        if !message.is_empty() {
            capture.cancel();
            return Err(Error::new("Starting the screen recording", message));
        }
        Ok(capture)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The encoded frame size, in pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn fps(&self) -> u32 {
        self.fps
    }

    /// Picked apps (by [`WindowedApp::key`]) that had no window on the display when the take
    /// began, so it records without them.
    pub fn left_out(&self) -> &[String] {
        &self.left_out
    }

    /// Takes the meter peaks accumulated since the last call.
    pub fn levels(&self) -> Levels {
        let m = &self.sink.meters;
        let take = |i: usize| f32::from_bits(m.peak[i].swap(0, Ordering::AcqRel));
        Levels {
            peak: [take(0), take(1)],
            seconds: (m.micros.load(Ordering::Acquire) as f64 / 1e6).max(m.held() - HOLD_SLACK).max(0.0),
            heard_signal: m.heard.load(Ordering::Acquire),
            flowing: m.flowing.load(Ordering::Acquire),
            frames: m.frames.load(Ordering::Relaxed),
            dropped_frames: m.dropped.load(Ordering::Relaxed),
            sounds: m.sounds.load(Ordering::Relaxed),
            dropped_sounds: m.sounds_dropped.load(Ordering::Relaxed),
        }
    }

    /// Appends the waveform peaks recorded after the first `from`.
    pub fn peaks_since(&self, from: usize, out: &mut Vec<f32>) {
        if let Ok(peaks) = self.sink.meters.peaks.lock()
            && from < peaks.len()
        {
            out.extend_from_slice(&peaks[from..]);
        }
    }

    /// The newest preview frame since the last call, if one came.
    pub fn take_preview(&self) -> Option<Frame> {
        self.sink.meters.preview.lock().ok().and_then(|mut slot| slot.0.take())
    }

    /// The first stream or encoder error, if recording has stopped early.
    pub fn error(&self) -> Option<Error> {
        self.sink.meters.error.lock().ok().and_then(|e| e.clone())
    }

    fn stop_stream(&self) {
        let (block, rx) = completion();
        unsafe { self.stream.stopCaptureWithCompletionHandler(Some(&block)) };
        let _ = rx.recv_timeout(START_TIMEOUT);
        // Let any sample already queued finish appending.
        self.queue.exec_sync(|| {});
        let as_output = ProtocolObject::<dyn SCStreamOutput>::from_ref(&*self.output);
        let _ = unsafe { self.stream.removeStreamOutput_type_error(as_output, SCStreamOutputType::Screen) };
    }

    fn cancel(&mut self) {
        self.finished = true;
        self.stop_stream();
        if let Some(enc) = self.sink.encoder.lock().ok().and_then(|mut e| e.take()) {
            unsafe { enc.writer.cancelWriting() };
        }
        // What's left at the path is the app's to delete: it holds the file the writer made, and
        // deletes that one only, not another put there since.
    }

    /// Stops the stream and finalizes the file.
    pub fn stop(mut self) -> Result<Finished> {
        self.finish()
    }

    fn finish(&mut self) -> Result<Finished> {
        self.finished = true;
        // Read before the stream stops: the take runs to the moment Stop was pressed.
        let held = self.sink.meters.held();
        self.stop_stream();
        let enc = self
            .sink
            .encoder
            .lock()
            .ok()
            .and_then(|mut e| e.take())
            .ok_or(Error::new("Finishing the recording", "it was already finished"))?;
        // A movie needs a picture: with none in the file, there's nothing to keep.
        let saved = self.sink.meters.frames.load(Ordering::Relaxed) > 0;
        let Some(start) = enc.start.filter(|_| saved) else {
            unsafe { enc.writer.cancelWriting() };
            // Frames that came and were all turned away are the encoder's to blame, not the display's.
            let offered = enc.start.is_some() || self.sink.meters.dropped.load(Ordering::Relaxed) > 0;
            let error = match self.error() {
                Some(e) => e,
                None if offered => Error::new("Recording the screen", NO_PICTURE_SAVED),
                None => Error::new("Recording the screen", NO_PICTURE_ARRIVED),
            };
            // The file is the app's to delete, as the one it holds (see `cancel`).
            return Err(Error { empty: true, ..error });
        };
        // A screen still at the end sent no frames for it: the last one holds to the session's
        // end, so the file is as long as the take was.
        let end = enc.end.max(seconds(start) + held);
        unsafe {
            enc.video.markAsFinished();
            if let Some(audio) = &enc.audio {
                audio.markAsFinished();
            }
            enc.writer.endSessionAtSourceTime(CMTime::with_seconds(end, 600_000));
        }
        let (tx, rx) = channel::<()>();
        let tx = Mutex::new(Some(tx));
        let block = RcBlock::new(move || {
            if let Some(tx) = tx.lock().ok().and_then(|mut t| t.take()) {
                let _ = tx.send(());
            }
        });
        unsafe { enc.writer.finishWritingWithCompletionHandler(&block) };
        wait(rx, FINISH_TIMEOUT, "Finishing the recording")?;
        if unsafe { enc.writer.status() } != AVAssetWriterStatus::Completed {
            let message = unsafe { enc.writer.error() }.map(|e| e.localizedDescription().to_string()).unwrap_or_default();
            return Err(Error::new("Finishing the recording", message));
        }
        let m = &self.sink.meters;
        let offered = enc.audio.is_some();
        if let Ok(mut meter) = self.sink.audio.lock() {
            // Sound that stopped before the picture did, or never came: the waveform runs the
            // movie's length, silent where the file is.
            if offered {
                meter.catch_up(((end - seconds(start)) * AUDIO_RATE).round().max(0.0) as u64);
            }
            let AudioMeter { accumulator, new_peaks, .. } = &mut *meter;
            accumulator.finish(new_peaks);
            if let Ok(mut peaks) = m.peaks.lock() {
                peaks.append(new_peaks);
            }
        }
        let peaks = m.peaks.lock().map(|p| p.clone()).unwrap_or_default();
        Ok(Finished {
            path: self.path.clone(),
            seconds: (end - seconds(start)).max(0.0),
            width: self.width,
            height: self.height,
            fps: self.fps,
            frames: m.frames.load(Ordering::Relaxed),
            dropped_frames: m.dropped.load(Ordering::Relaxed),
            sounds: m.sounds.load(Ordering::Relaxed),
            dropped_sounds: m.sounds_dropped.load(Ordering::Relaxed),
            peaks,
            heard_signal: m.heard.load(Ordering::Acquire),
        })
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.finish();
        }
    }
}

/// Scales a BGRA or 4:2:0 video-range frame down to at most `widest` pixels wide, averaging each
/// 2 × 2 sample so small text shimmers less.
fn small_frame(buffer: &objc2_core_video::CVPixelBuffer, widest: u32) -> Option<Frame> {
    use objc2_core_video::{
        CVPixelBufferGetBaseAddress, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRow,
        CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeight, CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth,
        CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    };
    let (w, h) = (CVPixelBufferGetWidth(buffer), CVPixelBufferGetHeight(buffer));
    if w < 2 || h < 2 {
        return None;
    }
    let step = w.div_ceil(widest.max(1) as usize).max(1);
    let (ow, oh) = (w / step, h / step);
    if ow == 0 || oh == 0 {
        return None;
    }
    if unsafe { CVPixelBufferLockBaseAddress(buffer, CVPixelBufferLockFlags::ReadOnly) } != 0 {
        return None;
    }
    let format = CVPixelBufferGetPixelFormatType(buffer);
    let mut rgba = vec![255u8; ow * oh * 4];
    // The second sample of each pair, a pixel over and down, clamped inside the frame.
    let next = |v: usize, max: usize| (v + step / 2).min(max - 1);
    let ok = if format == kCVPixelFormatType_32BGRA {
        let base = CVPixelBufferGetBaseAddress(buffer) as *const u8;
        let row = CVPixelBufferGetBytesPerRow(buffer);
        if base.is_null() {
            false
        } else {
            let px = |x: usize, y: usize, c: usize| unsafe { *base.add(y * row + x * 4 + c) } as u32;
            for oy in 0..oh {
                for ox in 0..ow {
                    let (x0, y0) = (ox * step, oy * step);
                    let (x1, y1) = (next(x0, w), next(y0, h));
                    let o = (oy * ow + ox) * 4;
                    for (dst, src) in [(0, 2), (1, 1), (2, 0)] {
                        rgba[o + dst] = ((px(x0, y0, src) + px(x1, y0, src) + px(x0, y1, src) + px(x1, y1, src) + 2) / 4) as u8;
                    }
                }
            }
            true
        }
    } else if format == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange {
        let luma = CVPixelBufferGetBaseAddressOfPlane(buffer, 0) as *const u8;
        let chroma = CVPixelBufferGetBaseAddressOfPlane(buffer, 1) as *const u8;
        let (ly, cy) = (CVPixelBufferGetBytesPerRowOfPlane(buffer, 0), CVPixelBufferGetBytesPerRowOfPlane(buffer, 1));
        if luma.is_null() || chroma.is_null() {
            false
        } else {
            let y_at = |x: usize, y: usize| unsafe { *luma.add(y * ly + x) } as f32;
            for oy in 0..oh {
                for ox in 0..ow {
                    let (x0, y0) = (ox * step, oy * step);
                    let (x1, y1) = (next(x0, w), next(y0, h));
                    let luma = (y_at(x0, y0) + y_at(x1, y0) + y_at(x0, y1) + y_at(x1, y1)) / 4.0;
                    let c = (y0 / 2) * cy + (x0 / 2) * 2;
                    let (cb, cr) = unsafe { (*chroma.add(c) as f32, *chroma.add(c + 1) as f32) };
                    // BT.709, video range.
                    let yy = (luma - 16.0) * (255.0 / 219.0);
                    let (pb, pr) = ((cb - 128.0) * (255.0 / 224.0), (cr - 128.0) * (255.0 / 224.0));
                    let o = (oy * ow + ox) * 4;
                    rgba[o] = (yy + 1.5748 * pr).round().clamp(0.0, 255.0) as u8;
                    rgba[o + 1] = (yy - 0.1873 * pb - 0.4681 * pr).round().clamp(0.0, 255.0) as u8;
                    rgba[o + 2] = (yy + 1.8556 * pb).round().clamp(0.0, 255.0) as u8;
                }
            }
            true
        }
    } else {
        false
    };
    unsafe { CVPixelBufferUnlockBaseAddress(buffer, CVPixelBufferLockFlags::ReadOnly) };
    ok.then_some(Frame { width: ow as u32, height: oh as u32, rgba })
}
