//! Cuts a movie or sound file down to the parts of it to keep, and plays any of them faster or
//! slower.
//!
//! A take whose parts all keep their speed is copied, nothing encoded again: AVFoundation copies
//! the samples those parts are made of into a new file, in order. A part that begins between two
//! keyframes takes the samples back to the keyframe before it, with an edit list that starts it
//! where it was cut, so it plays from there and nothing kept is lost.
//!
//! A part at another speed can't be copied, so a take with one is read and encoded again, whole:
//! the picture in the codec, size and frame rate it has, the sound in its own format (AAC,
//! Apple Lossless or PCM), and at its own pitch at any speed. The sound is read a part at a time,
//! as [`Sounds`] tells: a part at its own speed sample for sample, and one at another speed played
//! at it by Audio Toolbox's time-pitch unit, not AVFoundation's, which drops moments of sound. A
//! WAV is written by Audio Toolbox, as the recorder writes one: AVAssetWriter won't write a WAV of
//! float samples, which Medio records.
//!
//! Sound written again crosses from one part to the next over 10 ms where they meet, so a cut
//! through loud sound doesn't click. A WAV of more than one part is written again for that, sample
//! for sample everywhere but there. A copy can't cross them: its sound is cut where they meet.
//!
//! A take made smaller is encoded again the same way, its picture scaled down or at less detail
//! as [`Shrink`] plans. One made to fit under a size that comes out over it is made again, at a
//! rate as much lower. A sound made smaller is written as Apple Lossless or AAC, and at a lower
//! sample rate where it's asked for.

use std::ffi::c_void;
use std::mem::size_of;
use std::path::Path;
use std::ptr::{self, NonNull};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::AllocAnyThread;
use objc2_av_foundation::{
    AVAsset, AVAssetExportPresetPassthrough, AVAssetExportSession, AVAssetExportSessionStatus, AVAssetReader,
    AVAssetReaderAudioMixOutput, AVAssetReaderOutput, AVAssetReaderStatus, AVAssetReaderVideoCompositionOutput,
    AVAssetTrack, AVAssetWriter, AVAssetWriterInput, AVAssetWriterStatus, AVFileType, AVFileTypeMPEG4, AVFileTypeQuickTimeMovie, AVFileTypeWAVE, AVMediaTypeAudio, AVMediaTypeVideo,
    AVMutableComposition, AVMutableVideoComposition, AVURLAsset, AVVideoColorPrimaries_ITU_R_709_2,
    AVVideoTransferFunction_ITU_R_709_2, AVVideoYCbCrMatrix_ITU_R_709_2,
};
use objc2_audio_toolbox::{
    AURenderCallbackStruct, AudioComponentDescription, AudioComponentFindNext, AudioComponentInstanceDispose,
    AudioComponentInstanceNew, AudioUnit, AudioUnitGetProperty, AudioUnitInitialize, AudioUnitRender,
    AudioUnitRenderActionFlags, AudioUnitSetParameter, AudioUnitSetProperty, AudioUnitUninitialize, ExtAudioFileCreateWithURL,
    ExtAudioFileDispose, ExtAudioFileRef, ExtAudioFileSetProperty, ExtAudioFileWrite, kAudioFileWAVEType,
    kAudioUnitManufacturer_Apple, kAudioUnitProperty_Latency, kAudioUnitProperty_MaximumFramesPerSlice,
    kAudioUnitProperty_SetRenderCallback, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Global, kAudioUnitScope_Input,
    kAudioUnitScope_Output, kAudioUnitSubType_NewTimePitch, kAudioUnitType_FormatConverter, kExtAudioFileProperty_ClientDataFormat,
    kNewTimePitchParam_Rate,
};
use objc2_core_audio_types::{
    AudioBuffer, AudioBufferList, AudioChannelLayout, AudioStreamBasicDescription, AudioTimeStamp, AudioTimeStampFlags,
    kAudioChannelLayoutTag_Mono, kAudioChannelLayoutTag_Stereo, kAudioFormatAppleLossless, kAudioFormatFlagIsFloat,
    kAudioFormatFlagIsNonInterleaved, kAudioFormatFlagIsPacked, kAudioFormatFlagIsSignedInteger, kAudioFormatFlagsNativeFloatPacked,
    kAudioFormatLinearPCM, kAudioFormatMPEG4AAC,
};
use objc2_core_foundation::{CFRetained, CFString, CFURL};
use objc2_core_media::{
    CMAudioFormatDescriptionCreate, CMAudioFormatDescriptionGetStreamBasicDescription, CMAudioSampleBufferCreateReadyWithPacketDescriptions,
    CMBlockBuffer, CMFormatDescription, CMSampleBuffer, CMTime, CMTimeRange, kCMBlockBufferAssureMemoryNowFlag, kCMPersistentTrackID_Invalid,
};
use objc2_core_video::{kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_32BGRA, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSMutableDictionary, NSNumber, NSString, NSURL};

use crate::mac::{integer, key, number, video_settings};
use crate::{Codec, Error, Made, Part, Picture, Plan, Reencode, Result, Sound};

const ACTION: &str = "Cutting the take";

/// A tick that falls on every frame at 24, 25, 30, 50, 60, 90 and 120 fps, and on every sample
/// at 44.1, 48 and 96 kHz: a cut made at a frame or a sample is made there exactly.
const TICKS: i32 = 14_112_000;

/// How long a copy or an encode may go without moving on before it's given up: either moves on
/// all the time.
const STALLED: Duration = Duration::from_secs(60);

/// The frame rate a picture is encoded at when neither the take nor its file says.
const FALLBACK_FPS: u32 = 60;

/// How many times a take made to fit under a size is made again when it comes out over it.
const REFITS: u32 = 2;

/// Writes the `parts` of `from` (in order and apart) into a new file at `to`, one after the
/// other, each at its speed, and says how long it plays. Its kind is read off `to`'s extension
/// (`mov`, `mp4`, `m4a` or `wav`), and a file already at `to` is an error, never written over.
/// A take with a part at another speed, or made smaller, is encoded again, its picture as `how`
/// says, and a WAV of more than one part is written again, to cross its parts where they meet.
/// `progress` hears how far it is, from 0 to 1, as it goes. Reads and writes whole files,
/// so it's never called on the main thread.
#[allow(deprecated)]
pub fn cut(from: &Path, to: &Path, parts: &[Part], how: Reencode, mut progress: impl FnMut(f32)) -> Result<Made> {
    let kind = file_type(to).ok_or(Error::new(ACTION, "Medio can’t save that kind of file"))?;
    let usable = |p: &Part| {
        p.start.is_finite() && p.end.is_finite() && p.start >= 0.0 && p.end > p.start
            && (Part::SLOWEST..=Part::FASTEST).contains(&p.rate)
    };
    if parts.is_empty() || !parts.iter().all(usable) {
        return Err(Error::new(ACTION, "there’s nothing to keep"));
    }
    if to.exists() {
        return Err(Error::new(ACTION, "a file is already where it was to go"));
    }
    let wave = to.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav"));
    if wave && !how.shrink.is_none() {
        return Err(Error::new(ACTION, "a WAV keeps every sample: a sound made smaller is saved as .m4a"));
    }
    let (source, dest) = (url(from)?, url(to)?);
    // SAFETY: no options; the asset is read only through AVFoundation's own calls, which wait for it.
    let asset: Retained<AVAsset> = Retained::into_super(unsafe { AVURLAsset::URLAssetWithURL_options(&source, None) });
    let mut spans = Vec::with_capacity(parts.len());
    let mut at = 0i64;
    for part in parts {
        let span = Span::new(ticks(part.start), ticks(part.end), part.rate, at);
        at += span.len;
        spans.push(span);
    }
    let composition = compose(&asset, &spans)?;
    // A WAV of more than one part is written again, to cross the parts where they meet: it's
    // sample for sample everywhere else.
    let copied = !parts.iter().any(Part::retimed) && how.shrink.is_none() && !(wave && parts.len() > 1);
    let (mut asked, mut refits) = (how, 0);
    let plan = loop {
        let made = if copied {
            copy(&composition, &dest, kind, &mut progress).map(|()| None)
        } else if wave {
            wav(&asset, &spans, to, &mut progress).map(|()| None)
        } else {
            encode(&asset, &composition, &spans, &dest, kind, at, asked, &mut progress)
        };
        let plan = match made {
            Ok(plan) => plan,
            Err(e) => {
                // Nothing was at `to` before, so whatever is there now is this cut's, unfinished.
                let _ = std::fs::remove_file(to);
                return Err(e);
            }
        };
        let (Some(limit), Some(over)) = (how.shrink.under, std::fs::metadata(to).ok().map(|m| m.len())) else { break plan };
        if over <= limit {
            break plan;
        }
        let _ = std::fs::remove_file(to);
        if refits == REFITS {
            return Err(Error::new(ACTION, format!("it came out at {}, over the {} it was to fit under", megabytes(over), megabytes(limit))));
        }
        // As much under as the last one was over, and a little more.
        let room = asked.shrink.under.unwrap_or(limit) as f64 * limit as f64 / over as f64 * 0.97;
        asked.shrink.under = Some(room as u64);
        refits += 1;
    };
    progress(1.0);
    let seconds = crate::playable(to).ok_or(Error::new(ACTION, "the new file doesn’t play"))?;
    Ok(Made { seconds, plan })
}

/// A part of the take, in ticks: where it is in the take, and where it plays in the new file and
/// for how long, at its speed.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Span {
    from: i64,
    to: i64,
    rate: f64,
    at: i64,
    len: i64,
}

impl Span {
    fn new(from: i64, to: i64, rate: f64, at: i64) -> Self {
        let mut span = Span { from, to, rate, at, len: to - from };
        if span.retimed() {
            span.len = ((span.len as f64) / rate).round().max(1.0) as i64;
        }
        span
    }

    /// Whether it plays at another speed, as [`Part::retimed`] says.
    fn retimed(&self) -> bool {
        Part { start: 0.0, end: 1.0, rate: self.rate }.retimed()
    }

    /// How fast it plays: 1 at its own speed.
    fn speed(&self) -> f64 {
        if self.retimed() { self.rate } else { 1.0 }
    }
}

/// A composition of `asset`'s `spans`, each where it plays and at its speed.
#[allow(deprecated)]
fn compose(asset: &AVAsset, spans: &[Span]) -> Result<Retained<AVMutableComposition>> {
    let composition = unsafe { AVMutableComposition::composition() };
    for span in spans {
        let range = CMTimeRange { start: time(span.from), duration: time(span.to - span.from) };
        // SAFETY: an asset from a file URL, and a composition nothing has started reading.
        unsafe { composition.insertTimeRange_ofAsset_atTime_error(range, asset, time(span.at)) }
            .map_err(|e| Error::new(ACTION, e.localizedDescription().to_string()))?;
        if span.retimed() {
            let inserted = CMTimeRange { start: time(span.at), duration: time(span.to - span.from) };
            // SAFETY: the range just inserted, in the composition's own time.
            unsafe { composition.scaleTimeRange_toDuration(inserted, time(span.len)) };
        }
    }
    Ok(composition)
}

/// A size in megabytes, as Finder counts them: to a tenth under 10.
fn megabytes(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb < 10.0 && (mb * 10.0).round() % 10.0 != 0.0 { format!("{mb:.1} MB") } else { format!("{} MB", mb.round()) }
}

/// Copies the composition's samples into `dest` as they are.
fn copy(composition: &AVMutableComposition, dest: &NSURL, kind: &AVFileType, progress: &mut impl FnMut(f32)) -> Result<()> {
    let preset = unsafe { AVAssetExportPresetPassthrough };
    let session = unsafe { AVAssetExportSession::exportSessionWithAsset_presetName(composition, preset) }
        .ok_or(Error::new(ACTION, "macOS can’t copy this file’s kind of picture or sound"))?;
    unsafe {
        session.setOutputURL(Some(dest));
        session.setOutputFileType(Some(kind));
    }
    let (tx, rx) = channel::<()>();
    let block = once(tx);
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
                    return Err(Error::new(ACTION, "macOS stopped copying it"));
                }
            }
        }
    }
    match unsafe { session.status() } {
        AVAssetExportSessionStatus::Completed => Ok(()),
        _ => Err(Error::new(ACTION, said(unsafe { session.error() }).unwrap_or_else(|| "macOS couldn’t copy it".into()))),
    }
}

/// One kind of media being read and written to the new file.
struct Lane<'a> {
    feed: Feed<'a>,
    input: Retained<AVAssetWriterInput>,
    /// How far into the new file it has written, in seconds.
    reached: f64,
    done: bool,
}

/// Where a lane's media comes from.
enum Feed<'a> {
    /// The picture, read from the whole composition.
    Picture(Retained<AVAssetReaderOutput>),
    /// The sound, a part at a time.
    Sound(Box<Sounds<'a>>),
}

/// Reads the composition of `spans`, its parts at their speeds, and encodes it into `dest` the
/// way `source` is encoded, or smaller as `how` says, and says how its picture was encoded.
/// `ticks` is how long the composition plays.
#[allow(deprecated, clippy::too_many_arguments)]
fn encode(
    source: &AVAsset,
    composition: &AVMutableComposition,
    spans: &[Span],
    dest: &NSURL,
    kind: &AVFileType,
    ticks: i64,
    how: Reencode,
    progress: &mut impl FnMut(f32),
) -> Result<Option<Plan>> {
    let reader = unsafe { AVAssetReader::assetReaderWithAsset_error(composition) }
        .map_err(|e| Error::new(ACTION, e.localizedDescription().to_string()))?;
    let writer = unsafe { AVAssetWriter::initWithURL_fileType_error(AVAssetWriter::alloc(), dest, kind) }
        .map_err(|e| Error::new(ACTION, e.localizedDescription().to_string()))?;
    let mut lanes = Vec::new();
    let length = ticks as f64 / TICKS as f64;

    let audio_type = key(unsafe { AVMediaTypeAudio }, "audio")?;
    let sounds = tracks(&*unsafe { composition.tracksWithMediaType(audio_type) });
    let heard = unsafe { source.tracksWithMediaType(audio_type) }.firstObject().filter(|_| !sounds.is_empty());
    let heard = match heard {
        Some(track) => Some((stream(&track).ok_or(Error::new(ACTION, "the sound’s format can’t be read"))?, track)),
        None => None,
    };

    let video_type = key(unsafe { AVMediaTypeVideo }, "video")?;
    let pictures = tracks(&*unsafe { composition.tracksWithMediaType(video_type) });
    let mut planned = None;
    if let (Some(track), false) = (unsafe { source.tracksWithMediaType(video_type) }.firstObject(), pictures.is_empty()) {
        let size = unsafe { track.naturalSize() };
        let (width, height) = (size.width.round().max(2.0) as u32, size.height.round().max(2.0) as u32);
        let fps = how.fps.filter(|&f| (1..=240).contains(&f)).unwrap_or_else(|| frame_rate(&track));
        let picture = Picture { width, height, fps, codec: codec(&track), rate: unsafe { track.estimatedDataRate() } as f64 };
        let channels = heard.as_ref().map(|(f, _)| f.mChannelsPerFrame.clamp(1, 2));
        let plan = how.shrink.plan(picture, how.quality, length, channels).ok_or_else(|| {
            let limit = how.shrink.under.map_or_else(String::new, |b| format!(" under {}", megabytes(b)));
            Error::new(ACTION, format!("it plays too long to fit{limit} at any size Medio makes"))
        })?;
        // Frames when the take has them, but never more than fps a second, whatever the parts'
        // speeds: a part played faster shows fewer of its frames.
        let shape = unsafe { AVMutableVideoComposition::videoCompositionWithPropertiesOfAsset(composition) };
        unsafe {
            shape.setFrameDuration(CMTime::new(1, plan.fps as i32));
            shape.setSourceTrackIDForFrameTiming(kCMPersistentTrackID_Invalid);
            shape.setRenderSize(size);
            shape.setColorPrimaries(AVVideoColorPrimaries_ITU_R_709_2);
            shape.setColorTransferFunction(AVVideoTransferFunction_ITU_R_709_2);
            shape.setColorYCbCrMatrix(AVVideoYCbCrMatrix_ITU_R_709_2);
        }
        // The pixels the recorder hands its encoder for that codec.
        let pixels = if plan.codec.is_prores() { kCVPixelFormatType_32BGRA } else { kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange };
        let format = NSMutableDictionary::<NSString, AnyObject>::new();
        // SAFETY: a CFString is an NSString (toll-free bridged).
        let format_key = unsafe { &*(kCVPixelBufferPixelFormatTypeKey as *const CFString as *const NSString) };
        format.insert(format_key, &*integer(pixels as i64));
        let output = unsafe {
            AVAssetReaderVideoCompositionOutput::assetReaderVideoCompositionOutputWithVideoTracks_videoSettings(&pictures, Some(&format))
        };
        unsafe {
            output.setVideoComposition(Some(&shape));
            output.setAlwaysCopiesSampleData(false);
        }
        // The writer scales the whole picture down, where it's made smaller.
        let resize = (plan.width, plan.height) != (width, height);
        let out = video_settings(plan.codec, plan.width, plan.height, plan.fps, plan.video, resize)?;
        if !unsafe { writer.canApplyOutputSettings_forMediaType(Some(&out), video_type) } {
            return Err(Error::new(ACTION, format!("this Mac can’t encode {} at {}×{}", plan.codec.label(), plan.width, plan.height)));
        }
        if !unsafe { reader.canAddOutput(&output) } {
            return Err(Error::new(ACTION, "the picture can’t be read"));
        }
        unsafe { reader.addOutput(&output) };
        let input = unsafe { AVAssetWriterInput::initWithMediaType_outputSettings(AVAssetWriterInput::alloc(), video_type, Some(&out)) };
        lanes.push(lane(&writer, Feed::Picture(Retained::into_super(output)), input, "picture")?);
        planned = Some(plan);
    }

    if let Some((format, track)) = heard {
        // Medio's takes are stereo or mono; anything wider is mixed down to stereo.
        let channels = format.mChannelsPerFrame.clamp(1, 2) as i64;
        // A movie's sound is as its picture's plan says; a sound's own, as Size says.
        let to = match (planned, how.shrink.sound) {
            (Some(plan), _) => plan.sound.map(Written::Aac),
            (None, Some(Sound::Aac(kbps))) => Some(Written::Aac(kbps as u64 * 1000 / if channels == 1 { 2 } else { 1 })),
            (None, Some(Sound::Lossless)) => Some(Written::Lossless),
            (None, None) => None,
        };
        let top = how.shrink.rate.filter(|_| planned.is_none()).map_or(f64::INFINITY, f64::from);
        // At most the rate asked for, and AAC's highest; the sound is read at the rate it's
        // written.
        let rate = own_rate(&format).min(top);
        let rate = if matches!(to, Some(Written::Aac(_))) { rate.min(48_000.0) } else { rate };
        let out = sound_settings(&format, rate, channels, unsafe { track.estimatedDataRate() }, to);
        if !unsafe { writer.canApplyOutputSettings_forMediaType(Some(&out), audio_type) } {
            return Err(Error::new(ACTION, "the sound’s format can’t be written again"));
        }
        let input = unsafe { AVAssetWriterInput::initWithMediaType_outputSettings(AVAssetWriterInput::alloc(), audio_type, Some(&out)) };
        let sound = Sounds::new(source, spans, rate, channels as u32);
        lanes.push(lane(&writer, Feed::Sound(Box::new(sound)), input, "sound")?);
    }

    if lanes.is_empty() {
        return Err(Error::new(ACTION, "it has no picture or sound to keep"));
    }
    // The reader reads the picture; the sound reads itself, a part at a time.
    let pictured = lanes.iter().any(|l| matches!(l.feed, Feed::Picture(_)));
    if pictured {
        unsafe { reader.setTimeRange(CMTimeRange { start: time(0), duration: time(ticks) }) };
        if !unsafe { reader.startReading() } {
            return Err(Error::new(ACTION, said(unsafe { reader.error() }).unwrap_or_else(|| "macOS can’t read it".into())));
        }
    }
    let halt = || unsafe {
        if pictured {
            reader.cancelReading();
        }
        writer.cancelWriting();
    };
    if !unsafe { writer.startWriting() } {
        halt();
        return Err(Error::new(ACTION, said(unsafe { writer.error() }).unwrap_or_else(|| "macOS can’t write it".into())));
    }
    unsafe { writer.startSessionAtSourceTime(time(0)) };

    let stop = |why: &str| {
        halt();
        let message = said(unsafe { writer.error() }).or_else(|| said(unsafe { reader.error() }));
        Error::new(ACTION, message.unwrap_or_else(|| why.into()))
    };
    let (mut told, mut moved) = (-1.0f32, Instant::now());
    while lanes.iter().any(|l| !l.done) {
        let mut busy = false;
        for lane in lanes.iter_mut().filter(|l| !l.done) {
            // The writer says when it has enough of one kind and wants the other, to interleave.
            while unsafe { lane.input.isReadyForMoreMediaData() } {
                busy = true;
                let next = match &mut lane.feed {
                    Feed::Picture(output) => unsafe { output.copyNextSampleBuffer() },
                    Feed::Sound(sound) => sound.buffer().inspect_err(|_| halt())?,
                };
                let Some(sample) = next else {
                    if pictured && unsafe { reader.status() } == AVAssetReaderStatus::Failed {
                        return Err(stop("macOS couldn’t read it"));
                    }
                    unsafe { lane.input.markAsFinished() };
                    lane.done = true;
                    break;
                };
                let (at, lasts) = unsafe { (sample.presentation_time_stamp(), sample.duration()) };
                // Nothing past the end, in a file with no edit list to end it.
                if seconds(at) >= length - 1e-4 {
                    continue;
                }
                if !unsafe { lane.input.appendSampleBuffer(&sample) } {
                    return Err(stop("macOS couldn’t encode it"));
                }
                let end = seconds(at) + seconds(lasts).max(0.0);
                if end.is_finite() {
                    lane.reached = lane.reached.max(end);
                }
            }
        }
        if unsafe { writer.status() } == AVAssetWriterStatus::Failed {
            return Err(stop("macOS couldn’t write it"));
        }
        let now = lanes.iter().map(|l| if l.done { length } else { l.reached }).fold(f64::INFINITY, f64::min);
        let now = (now / length.max(1e-3)).clamp(0.0, 1.0) as f32;
        if now > told + 0.002 {
            told = now;
            progress(now);
        }
        if busy {
            moved = Instant::now();
        } else if moved.elapsed() > STALLED {
            return Err(stop("macOS stopped encoding it"));
        } else {
            // Both kinds wait on the encoder: it frees room in a moment.
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    unsafe { writer.endSessionAtSourceTime(time(ticks)) };
    let (tx, rx) = channel::<()>();
    let block = once(tx);
    unsafe { writer.finishWritingWithCompletionHandler(&block) };
    wait(&rx)?;
    match unsafe { writer.status() } {
        AVAssetWriterStatus::Completed => Ok(planned),
        _ => Err(Error::new(ACTION, said(unsafe { writer.error() }).unwrap_or_else(|| "macOS couldn’t finish the file".into()))),
    }
}

/// A lane that writes what `feed` gives to the new file through `input`.
fn lane<'a>(writer: &AVAssetWriter, feed: Feed<'a>, input: Retained<AVAssetWriterInput>, what: &str) -> Result<Lane<'a>> {
    unsafe { input.setExpectsMediaDataInRealTime(false) };
    if !unsafe { writer.canAddInput(&input) } {
        return Err(Error::new(ACTION, format!("the {what} can’t be written")));
    }
    unsafe { writer.addInput(&input) };
    Ok(Lane { feed, input, reached: 0.0, done: false })
}

/// Reads the sound of `source`'s `spans`, each at its speed, into a WAV at `to` in the PCM
/// `source` has. Audio Toolbox writes it, as the recorder does: AVAssetWriter won't write a WAV
/// of float samples.
#[allow(deprecated)]
fn wav(source: &AVAsset, spans: &[Span], to: &Path, progress: &mut impl FnMut(f32)) -> Result<()> {
    let audio_type = key(unsafe { AVMediaTypeAudio }, "audio")?;
    let track = unsafe { source.tracksWithMediaType(audio_type) }.firstObject().ok_or(Error::new(ACTION, "it has no sound to keep"))?;
    let format = stream(&track).ok_or(Error::new(ACTION, "the sound’s format can’t be read"))?;
    let (rate, channels) = (own_rate(&format), format.mChannelsPerFrame.clamp(1, 2));
    let mut sound = Sounds::new(source, spans, rate, channels);
    let mut file = Wav::create(to, &format, rate, channels)?;
    let mut told = -1.0f32;
    while let Some((at, mut samples)) = sound.next()? {
        file.write(&mut samples, channels)?;
        let now = (at + (samples.len() / channels as usize) as i64) as f32 / sound.whole.max(1) as f32;
        if now > told + 0.002 {
            told = now;
            progress(now);
        }
    }
    drop(sound);
    file.close()
}

/// How much more of the take a part at another speed is read with, past its end, in ticks of the
/// new file: its last moments are played at its speed along with what came after them.
const MARGIN: i64 = TICKS as i64 / 4;

/// How long two parts' sound crosses each side of where they meet, in ticks: 5 ms, 10 ms in all.
const CROSSING: i64 = TICKS as i64 / 200;

/// The most frames in a buffer the sound makes.
const SLICE: usize = 4096;

/// The sound of a take's parts, read a part at a time: interleaved float at `rate` in `channels`,
/// each part at its speed and its own pitch, in the order they play, with nothing missing.
///
/// AVFoundation can play a composition's parts at their speeds itself, but its time-pitch drops
/// 20 to 150 ms of sound now and then, at random: where one part gives way to another, and
/// where a movie's sound is read from between its picture. It also runs the parts at their own
/// speed through it, which changes them a little. So each part is read on its own, from a
/// composition of just it. A part at its own speed is given as it's read, sample for sample. One
/// at another speed is played at it by Audio Toolbox's time-pitch unit, which pulls the part
/// through itself, as fast as it can, so nothing is ever late to it. Where a part comes up short,
/// silence fills in for it.
///
/// Where one part meets the next, each is read [`CROSSING`] on into the other's time, and the one
/// fades out as the other fades in, along half a cosine, so the two always add up to one and the
/// cut doesn't click. Parts that follow on in the take, at its own speed, meet as they are.
struct Sounds<'a> {
    source: &'a AVAsset,
    spans: &'a [Span],
    /// How many frames each side of where a part meets the one before it the two cross: none
    /// before the first part, or after the last.
    halves: Vec<i64>,
    /// The next part to read.
    next: usize,
    /// The part being read.
    reading: Option<Reading>,
    /// The sound read and not yet given, interleaved, from frame `base` of the new file.
    mix: Vec<f32>,
    base: i64,
    /// The frame of the new file before which no part will add to the mix again.
    settled: i64,
    /// The frame the parts end at.
    whole: i64,
    /// The format of the buffers it makes.
    format: Option<CFRetained<CMFormatDescription>>,
    /// How long the take plays, in ticks.
    end: i64,
    rate: f64,
    channels: u32,
}

/// Where a part's sound plays in the new file, in frames: from `head` before `first`, where it
/// begins, to `tail` past `last`, where it ends. It fades in over twice `head` frames around
/// `first` and out over twice `tail` around `last`, crossing the parts beside it there.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fades {
    first: i64,
    last: i64,
    head: i64,
    tail: i64,
}

impl Fades {
    /// The first frame it plays in.
    fn from(&self) -> i64 {
        self.first - self.head
    }

    /// The frame it plays up to.
    fn to(&self) -> i64 {
        self.last + self.tail
    }

    /// The frames it plays in alone, at full: from the first, up to the second.
    fn alone(&self) -> (i64, i64) {
        (self.first + self.head, self.last - self.tail)
    }

    /// How loud it is at frame `f`, one it doesn't play in alone.
    fn gain(&self, f: i64) -> f32 {
        let rise = |x: f64| ((1.0 - (std::f64::consts::PI * x).cos()) / 2.0) as f32;
        if f < self.first + self.head {
            rise(((f - self.from()) as f64 + 0.5) / (2 * self.head) as f64)
        } else {
            rise(((self.to() - f) as f64 - 0.5) / (2 * self.tail) as f64)
        }
    }
}

/// A part being read.
struct Reading {
    reader: Retained<AVAssetReader>,
    played: Played,
    /// Where it plays in the new file.
    fades: Fades,
    /// The frame of the take the part starts at.
    start: i64,
    speed: f64,
    rate: f64,
    channels: usize,
    /// The frame of the new file it plays next, at another speed, once that's known.
    at: Option<i64>,
}

/// How a part's sound is played.
enum Played {
    /// As it's read.
    Straight(Retained<AVAssetReaderAudioMixOutput>),
    /// At another speed.
    Stretched(Stretch),
}

impl Reading {
    /// The part's next sound, interleaved, and the frame of the new file it starts at, or none
    /// once it has played all it will.
    fn next(&mut self) -> Result<Option<(i64, Vec<f32>)>> {
        let lost = || Error::new(ACTION, said(unsafe { self.reader.error() }).unwrap_or_else(|| "macOS couldn’t read the sound".into()));
        let got = match &mut self.played {
            Played::Straight(output) => match unsafe { output.copyNextSampleBuffer() } {
                // As far from the part's start as it is in the take.
                Some(sample) => {
                    let mut samples = Vec::new();
                    if !copy_samples(&sample, self.channels, &mut samples) {
                        return Err(lost());
                    }
                    let at = (seconds(unsafe { sample.presentation_time_stamp() }) * self.rate).round() as i64;
                    Some((self.fades.first + at - self.start, samples))
                }
                None => None,
            },
            Played::Stretched(stretch) => {
                let frames = self.at.map_or(SLICE as i64, |at| (self.fades.to() - at).min(SLICE as i64));
                if frames <= 0 {
                    None
                } else {
                    let samples = stretch.play(frames as usize)?;
                    // Its first frame plays as far from the part's start as it was read from, at its speed.
                    let (first, start, rate, speed) = (self.fades.first, self.start as f64, self.rate, self.speed);
                    let at = self.at.or_else(|| stretch.pull.begun.map(|b| first + ((b * rate - start) / speed).round() as i64));
                    self.at = at.map(|at| at + frames);
                    at.map(|at| (at, samples))
                }
            }
        };
        if unsafe { self.reader.status() } == AVAssetReaderStatus::Failed {
            return Err(lost());
        }
        Ok(got)
    }
}

impl<'a> Sounds<'a> {
    #[allow(deprecated)]
    fn new(source: &'a AVAsset, spans: &'a [Span], rate: f64, channels: u32) -> Self {
        let end = ticks(seconds(unsafe { source.duration() }));
        let frame = |ticks: i64| (ticks as f64 / TICKS as f64 * rate).round() as i64;
        let mut halves = vec![0; spans.len() + 1];
        for (k, pair) in spans.windows(2).enumerate() {
            let (a, b) = (&pair[0], &pair[1]);
            if a.to == b.from && !a.retimed() && !b.retimed() {
                continue;
            }
            // No more than half of either part, or than the take has past the one and before
            // the other, at its speed.
            let long = |s: &Span| frame(s.at + s.len) - frame(s.at);
            let (past, before) = (frame(((end - a.to).max(0) as f64 / a.speed()) as i64), frame((b.from as f64 / b.speed()) as i64));
            halves[k + 1] = frame(CROSSING).min(long(a) / 2).min(long(b) / 2).min(past).min(before).max(0);
        }
        let whole = frame(spans.iter().map(|s| s.at + s.len).max().unwrap_or(0));
        Sounds { source, spans, halves, next: 0, reading: None, mix: Vec::new(), base: 0, settled: 0, whole, format: None, end, rate, channels }
    }

    /// The frame of the new file that `ticks` into it falls on.
    fn frame(&self, ticks: i64) -> i64 {
        (ticks as f64 / TICKS as f64 * self.rate).round() as i64
    }

    /// Where the `k`th part plays in the new file.
    fn fades(&self, k: usize) -> Fades {
        let span = &self.spans[k];
        Fades { first: self.frame(span.at), last: self.frame(span.at + span.len), head: self.halves[k], tail: self.halves[k + 1] }
    }

    /// The next run of sound, interleaved, and the frame of the new file it starts at, or none
    /// once the parts end: each run from where the last ended, from the first frame to the last,
    /// silent where no part plays.
    fn next(&mut self) -> Result<Option<(i64, Vec<f32>)>> {
        let width = self.channels as usize;
        loop {
            let ready = self.settled.min(self.whole) - self.base;
            if ready >= SLICE as i64 || (ready > 0 && self.settled >= self.whole) {
                let frames = ready.min(SLICE as i64);
                let count = frames as usize * width;
                if self.mix.len() < count {
                    self.mix.resize(count, 0.0);
                }
                let rest = self.mix.split_off(count);
                let at = self.base;
                self.base += frames;
                return Ok(Some((at, std::mem::replace(&mut self.mix, rest))));
            }
            if self.base >= self.whole {
                return Ok(None);
            }
            let Some(reading) = &mut self.reading else {
                if self.next == self.spans.len() {
                    self.settled = self.whole;
                    continue;
                }
                let k = self.next;
                self.next += 1;
                self.reading = self.open(k)?;
                if self.reading.is_none() {
                    // A part with no sound is silent.
                    self.settled = self.settled.max(self.fades(k).alone().1);
                }
                continue;
            };
            let fades = reading.fades;
            match reading.next()? {
                Some((at, samples)) if at < fades.to() => self.add(at, &samples, fades),
                _ => {
                    self.finish();
                    self.settled = self.settled.max(fades.alone().1);
                }
            }
        }
    }

    /// Adds `samples`, interleaved, from frame `at` of the new file, to the mix, as loud as the
    /// `fades` of the part they're from say: only those in the frames it plays in, and none of
    /// those already given.
    fn add(&mut self, at: i64, samples: &[f32], fades: Fades) {
        let width = self.channels as usize;
        let end = at + (samples.len() / width) as i64;
        let (from, to) = (at.max(fades.from()).max(self.base), end.min(fades.to()));
        let alone = fades.alone();
        if to > from {
            let room = (to - self.base) as usize * width;
            if self.mix.len() < room {
                self.mix.resize(room, 0.0);
            }
            let mut f = from;
            while f < to {
                let (s, m) = ((f - at) as usize * width, (f - self.base) as usize * width);
                if f >= alone.0 && f < alone.1 {
                    // Alone, as it is, sample for sample.
                    let until = to.min(alone.1);
                    let n = (until - f) as usize * width;
                    self.mix[m..m + n].copy_from_slice(&samples[s..s + n]);
                    f = until;
                } else {
                    let gain = fades.gain(f);
                    for (mixed, sample) in self.mix[m..m + width].iter_mut().zip(&samples[s..s + width]) {
                        *mixed += gain * sample;
                    }
                    f += 1;
                }
            }
        }
        // The part plays on from where these end, and the next comes in where it plays alone to.
        self.settled = self.settled.max(end.min(alone.1));
    }

    /// Starts reading the `k`th part, unless it has no sound.
    #[allow(deprecated)]
    fn open(&self, k: usize) -> Result<Option<Reading>> {
        let (span, fades) = (&self.spans[k], self.fades(k));
        let speed = span.speed();
        // The ticks of the take that `frames` of the new file play, at the part's speed.
        let take = |frames: i64| (frames as f64 / self.rate * TICKS as f64 * speed).round() as i64;
        let past = if span.retimed() { take(fades.tail).max((MARGIN as f64 * speed) as i64) } else { take(fades.tail) };
        let (from, to) = ((span.from - take(fades.head)).max(0), (span.to + past).min(self.end.max(span.to)));
        // At its own speed, where it is in the take.
        let read = Span::new(from, to, 1.0, from);
        let composition = compose(self.source, &[read])?;
        let audio_type = key(unsafe { AVMediaTypeAudio }, "audio")?;
        let sounds = tracks(&*unsafe { composition.tracksWithMediaType(audio_type) });
        if sounds.is_empty() {
            return Ok(None);
        }
        let reader = unsafe { AVAssetReader::assetReaderWithAsset_error(&composition) }
            .map_err(|e| Error::new(ACTION, e.localizedDescription().to_string()))?;
        let output = sound_output(&sounds, self.rate, self.channels)?;
        if !unsafe { reader.canAddOutput(&output) } {
            return Err(Error::new(ACTION, "the sound can’t be read"));
        }
        unsafe { reader.addOutput(&output) };
        let played = if span.retimed() { Played::Stretched(Stretch::new(output, self.rate, speed, self.channels)?) } else { Played::Straight(output) };
        unsafe { reader.setTimeRange(CMTimeRange { start: time(read.at), duration: time(read.len) }) };
        if !unsafe { reader.startReading() } {
            return Err(Error::new(ACTION, said(unsafe { reader.error() }).unwrap_or_else(|| "macOS can’t read the sound".into())));
        }
        let (start, rate, channels) = (self.frame(span.from), self.rate, self.channels as usize);
        Ok(Some(Reading { reader, played, fades, start, speed, rate, channels, at: None }))
    }

    /// Stops reading the part being read.
    fn finish(&mut self) {
        if let Some(reading) = self.reading.take() {
            unsafe { reading.reader.cancelReading() };
        }
    }

    /// The next run of sound in a buffer, or none once the parts end.
    fn buffer(&mut self) -> Result<Option<Retained<CMSampleBuffer>>> {
        let Some((at, samples)) = self.next()? else { return Ok(None) };
        if self.format.is_none() {
            self.format = Some(float_format(self.rate, self.channels)?);
        }
        let format = self.format.as_ref().ok_or(Error::new(ACTION, "the sound’s format can’t be read"))?;
        let bytes = samples.len() * 4;
        let lost = || Error::new(ACTION, "macOS couldn’t make room for the sound");
        let mut block: *mut CMBlockBuffer = ptr::null_mut();
        let status = unsafe {
            CMBlockBuffer::create_with_memory_block(
                None, ptr::null_mut(), bytes, None, ptr::null(), 0, bytes, kCMBlockBufferAssureMemoryNowFlag, NonNull::from(&mut block),
            )
        };
        // SAFETY: made just now, with a retain this takes over.
        let block = NonNull::new(block).filter(|_| status == 0).map(|b| unsafe { CFRetained::from_raw(b) }).ok_or_else(lost)?;
        if unsafe { CMBlockBuffer::replace_data_bytes(NonNull::from(samples.as_slice()).cast(), &block, 0, bytes) } != 0 {
            return Err(lost());
        }
        let (frames, at) = ((samples.len() / self.channels as usize) as isize, unsafe { CMTime::new(at, self.rate.round() as i32) });
        let mut sample: *mut CMSampleBuffer = ptr::null_mut();
        let status = unsafe {
            CMAudioSampleBufferCreateReadyWithPacketDescriptions(None, &block, format, frames, at, ptr::null(), NonNull::from(&mut sample))
        };
        // SAFETY: as the block.
        (status == 0).then(|| unsafe { Retained::from_raw(sample) }).flatten().ok_or_else(lost).map(Some)
    }
}

impl Drop for Sounds<'_> {
    fn drop(&mut self) {
        self.finish();
    }
}

/// The format of the sound [`Sounds`] gives: interleaved float at `rate`, mono or stereo.
fn float_format(rate: f64, channels: u32) -> Result<CFRetained<CMFormatDescription>> {
    let bytes = 4 * channels;
    let stream = AudioStreamBasicDescription {
        mSampleRate: rate,
        mFormatID: kAudioFormatLinearPCM,
        mFormatFlags: kAudioFormatFlagsNativeFloatPacked,
        mBytesPerPacket: bytes,
        mFramesPerPacket: 1,
        mBytesPerFrame: bytes,
        mChannelsPerFrame: channels,
        mBitsPerChannel: 32,
        mReserved: 0,
    };
    // SAFETY: plain data, all of it valid zeroed.
    let mut layout: AudioChannelLayout = unsafe { std::mem::zeroed() };
    layout.mChannelLayoutTag = if channels == 1 { kAudioChannelLayoutTag_Mono } else { kAudioChannelLayoutTag_Stereo };
    let mut format: *const CMFormatDescription = ptr::null();
    let status = unsafe {
        CMAudioFormatDescriptionCreate(
            None, NonNull::from(&stream), size_of::<AudioChannelLayout>(), &layout, 0, ptr::null(), None, NonNull::from(&mut format),
        )
    };
    // SAFETY: made just now, with a retain this takes over.
    NonNull::new(format.cast_mut())
        .filter(|_| status == 0)
        .map(|f| unsafe { CFRetained::from_raw(f) })
        .ok_or(Error::new(ACTION, "macOS couldn’t describe the sound"))
}

/// Copies `sample`'s sound, interleaved float in `channels`, into `into`, and says whether it
/// could.
fn copy_samples(sample: &CMSampleBuffer, channels: usize, into: &mut Vec<f32>) -> bool {
    into.clear();
    let Some(data) = (unsafe { sample.data_buffer() }) else { return true };
    let width = 4 * channels;
    let bytes = unsafe { data.data_length() } / width * width;
    into.resize(bytes / 4, 0.0);
    if bytes > 0 && unsafe { data.copy_data_bytes(0, bytes, NonNull::from(into.as_mut_slice()).cast()) } != 0 {
        into.clear();
        return false;
    }
    true
}

/// Reads the composition's `sounds` as interleaved float at `rate`, mixed to `channels`.
fn sound_output(sounds: &NSArray<AVAssetTrack>, rate: f64, channels: u32) -> Result<Retained<AVAssetReaderAudioMixOutput>> {
    let pcm = settings(|set| {
        set("AVFormatIDKey", &integer(kAudioFormatLinearPCM as i64));
        set("AVSampleRateKey", &number(rate));
        set("AVNumberOfChannelsKey", &integer(channels as i64));
        set("AVLinearPCMBitDepthKey", &integer(32));
        set("AVLinearPCMIsFloatKey", &NSNumber::numberWithBool(true));
        set("AVLinearPCMIsBigEndianKey", &NSNumber::numberWithBool(false));
        set("AVLinearPCMIsNonInterleaved", &NSNumber::numberWithBool(false));
    });
    let output = unsafe { AVAssetReaderAudioMixOutput::assetReaderAudioMixOutputWithAudioTracks_audioSettings(sounds, Some(&pcm)) };
    unsafe { output.setAlwaysCopiesSampleData(false) };
    Ok(output)
}

/// Audio Toolbox's time-pitch unit, playing what it pulls from a reader at another speed, at its
/// own pitch.
struct Stretch {
    unit: AudioUnit,
    /// What it pulls from: boxed, so the unit finds it where it was put.
    pull: Box<Pull>,
    /// How many of the frames it plays next are its own delay, to skip.
    skip: usize,
    /// The unit's next sample time.
    time: f64,
    /// A slice of what it plays, a run of frames to a channel.
    planes: Vec<f32>,
    /// What it has played and not yet given, interleaved.
    played: Vec<f32>,
    channels: usize,
}

/// A slice of sound a run of frames to a channel, as the unit plays it, for one or two channels.
#[repr(C)]
struct Planes {
    count: u32,
    buffers: [AudioBuffer; 2],
}

/// What a reader reads, as the time-pitch unit pulls it.
struct Pull {
    output: Retained<AVAssetReaderAudioMixOutput>,
    /// The last buffer read, interleaved, and how many of its frames have been pulled.
    read: Vec<f32>,
    pulled: usize,
    channels: usize,
    /// Where in the take, in seconds, the first sound it read was.
    begun: Option<f64>,
    /// Whether the reader has given all it will.
    ended: bool,
}

impl Stretch {
    /// The unit, playing what `output` reads at `rate` and in `channels`, `speed` times as fast.
    fn new(output: Retained<AVAssetReaderAudioMixOutput>, rate: f64, speed: f64, channels: u32) -> Result<Self> {
        let failed = |what: &str, status: i32| Error::new(ACTION, format!("macOS couldn’t {what} (error {status})"));
        let check = |what: &str, status: i32| if status == 0 { Ok(()) } else { Err(failed(what, status)) };
        let mut description = AudioComponentDescription {
            componentType: kAudioUnitType_FormatConverter,
            componentSubType: kAudioUnitSubType_NewTimePitch,
            componentManufacturer: kAudioUnitManufacturer_Apple,
            componentFlags: 0,
            componentFlagsMask: 0,
        };
        let component = unsafe { AudioComponentFindNext(ptr::null_mut(), NonNull::from(&mut description)) };
        if component.is_null() {
            return Err(Error::new(ACTION, "macOS can’t play sound at another speed"));
        }
        let mut unit: AudioUnit = ptr::null_mut();
        check("play sound at another speed", unsafe { AudioComponentInstanceNew(component, NonNull::from(&mut unit)) })?;
        let channels = channels.clamp(1, 2) as usize;
        let pull = Box::new(Pull { output, read: Vec::new(), pulled: 0, channels, begun: None, ended: false });
        let mut stretch = Stretch { unit, pull, skip: 0, time: 0.0, planes: vec![0.0; SLICE * channels], played: Vec::new(), channels };
        // From here, dropping it disposes of the unit.
        let format = AudioStreamBasicDescription {
            mSampleRate: rate,
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagsNativeFloatPacked | kAudioFormatFlagIsNonInterleaved,
            mBytesPerPacket: 4,
            mFramesPerPacket: 1,
            mBytesPerFrame: 4,
            mChannelsPerFrame: channels as u32,
            mBitsPerChannel: 32,
            mReserved: 0,
        };
        let set = |id: u32, scope: u32, data: *const c_void, size: usize| unsafe { AudioUnitSetProperty(unit, id, scope, 0, data, size as u32) };
        let size = size_of::<AudioStreamBasicDescription>();
        for scope in [kAudioUnitScope_Input, kAudioUnitScope_Output] {
            check("play this sound at another speed", set(kAudioUnitProperty_StreamFormat, scope, ptr::from_ref(&format).cast(), size))?;
        }
        let most = SLICE as u32;
        check("play sound at another speed", set(kAudioUnitProperty_MaximumFramesPerSlice, kAudioUnitScope_Global, ptr::from_ref(&most).cast(), 4))?;
        let pull: *mut Pull = &mut *stretch.pull;
        let callback = AURenderCallbackStruct { inputProc: Some(pull_sound), inputProcRefCon: pull.cast() };
        let size = size_of::<AURenderCallbackStruct>();
        check("play sound at another speed", set(kAudioUnitProperty_SetRenderCallback, kAudioUnitScope_Input, ptr::from_ref(&callback).cast(), size))?;
        check("play sound at another speed", unsafe { AudioUnitInitialize(unit) })?;
        let status = unsafe { AudioUnitSetParameter(unit, kNewTimePitchParam_Rate, kAudioUnitScope_Global, 0, speed as f32, 0) };
        check("play sound at that speed", status)?;
        // Its delay, which depends on the speed.
        let (mut latency, mut size) = (0.0f64, size_of::<f64>() as u32);
        let status = unsafe {
            AudioUnitGetProperty(unit, kAudioUnitProperty_Latency, kAudioUnitScope_Global, 0, NonNull::from(&mut latency).cast(), NonNull::from(&mut size))
        };
        if status == 0 && latency.is_finite() {
            stretch.skip = (latency * rate).round().max(0.0) as usize;
        }
        Ok(stretch)
    }

    /// The next `frames` it plays, interleaved.
    fn play(&mut self, frames: usize) -> Result<Vec<f32>> {
        let channels = self.channels;
        while self.played.len() < frames * channels {
            let empty = AudioBuffer { mNumberChannels: 1, mDataByteSize: 0, mData: ptr::null_mut() };
            let mut planes = Planes { count: channels as u32, buffers: [empty; 2] };
            for (c, plane) in self.planes.as_chunks_mut::<SLICE>().0.iter_mut().enumerate() {
                planes.buffers[c] = AudioBuffer { mNumberChannels: 1, mDataByteSize: (SLICE * 4) as u32, mData: plane.as_mut_ptr().cast() };
            }
            // SAFETY: plain data, all of it valid zeroed.
            let mut stamp: AudioTimeStamp = unsafe { std::mem::zeroed() };
            stamp.mSampleTime = self.time;
            stamp.mFlags = AudioTimeStampFlags::SampleTimeValid;
            let mut flags = AudioUnitRenderActionFlags::empty();
            // SAFETY: a list of `channels` buffers of SLICE frames, laid out as an AudioBufferList.
            let status = unsafe { AudioUnitRender(self.unit, &mut flags, NonNull::from(&mut stamp), 0, SLICE as u32, NonNull::from(&mut planes).cast()) };
            if status != 0 {
                return Err(Error::new(ACTION, format!("macOS couldn’t play the sound at another speed (error {status})")));
            }
            self.time += SLICE as f64;
            // The unit may have played into buffers of its own.
            let mut heard: [&[f32]; 2] = [&[], &[]];
            for (c, buffer) in planes.buffers.iter().take(channels).enumerate() {
                let len = (buffer.mDataByteSize as usize / 4).min(SLICE);
                if !buffer.mData.is_null() {
                    // SAFETY: the unit's buffer, as long as it says, until it plays again.
                    heard[c] = unsafe { std::slice::from_raw_parts(buffer.mData.cast::<f32>(), len) };
                }
            }
            let skip = self.skip.min(SLICE);
            self.skip -= skip;
            for i in skip..SLICE {
                for plane in &heard[..channels] {
                    self.played.push(plane.get(i).copied().unwrap_or(0.0));
                }
            }
        }
        let rest = self.played.split_off(frames * channels);
        Ok(std::mem::replace(&mut self.played, rest))
    }
}

impl Drop for Stretch {
    fn drop(&mut self) {
        unsafe {
            AudioUnitUninitialize(self.unit);
            AudioComponentInstanceDispose(self.unit);
        }
    }
}

impl Pull {
    /// Reads the next buffer, and says whether there was one.
    fn more(&mut self) -> bool {
        while !self.ended {
            let Some(sample) = (unsafe { self.output.copyNextSampleBuffer() }) else {
                self.ended = true;
                break;
            };
            self.pulled = 0;
            if !copy_samples(&sample, self.channels, &mut self.read) {
                self.ended = true;
                break;
            }
            if self.read.is_empty() {
                continue;
            }
            if self.begun.is_none() {
                self.begun = Some(seconds(unsafe { sample.presentation_time_stamp() }));
            }
            return true;
        }
        false
    }
}

/// Gives the time-pitch unit the frames it asks for: what the reader reads, then silence.
unsafe extern "C-unwind" fn pull_sound(
    pull: NonNull<c_void>,
    _: NonNull<AudioUnitRenderActionFlags>,
    _: NonNull<AudioTimeStamp>,
    _: u32,
    frames: u32,
    data: *mut AudioBufferList,
) -> i32 {
    // SAFETY: the Pull the unit was given, which outlives it, and the unit's own list of buffers.
    let pull = unsafe { pull.cast::<Pull>().as_mut() };
    let Some(list) = (unsafe { data.as_mut() }) else { return -50 };
    let count = list.mNumberBuffers as usize;
    let buffers = unsafe { std::slice::from_raw_parts_mut(ptr::addr_of_mut!(list.mBuffers).cast::<AudioBuffer>(), count) };
    let mut planes: Vec<&mut [f32]> = buffers
        .iter_mut()
        .filter(|b| !b.mData.is_null())
        .map(|b| unsafe { std::slice::from_raw_parts_mut(b.mData.cast::<f32>(), b.mDataByteSize as usize / 4) })
        .collect();
    let (frames, channels) = (frames as usize, pull.channels);
    let mut done = 0;
    while done < frames {
        let left = (pull.read.len() / channels).saturating_sub(pull.pulled);
        if left == 0 {
            if pull.more() {
                continue;
            }
            break;
        }
        let n = left.min(frames - done);
        for (c, plane) in planes.iter_mut().enumerate() {
            let c = c.min(channels - 1);
            for i in 0..n {
                if let (Some(to), Some(from)) = (plane.get_mut(done + i), pull.read.get((pull.pulled + i) * channels + c)) {
                    *to = *from;
                }
            }
        }
        pull.pulled += n;
        done += n;
    }
    for plane in &mut planes {
        for to in plane.iter_mut().take(frames).skip(done) {
            *to = 0.0;
        }
    }
    0
}

/// A WAV file Audio Toolbox writes, fed interleaved float.
struct Wav(ExtAudioFileRef);

impl Wav {
    /// A new file at `path`, never over one already there, holding the PCM `format` has at `rate`
    /// with `channels`.
    fn create(path: &Path, format: &AudioStreamBasicDescription, rate: f64, channels: u32) -> Result<Self> {
        let (bits, float) = pcm_depth(format);
        let bytes = bits / 8 * channels;
        let kind = if float { kAudioFormatFlagIsFloat } else { kAudioFormatFlagIsSignedInteger };
        let mut held = AudioStreamBasicDescription {
            mSampleRate: rate,
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kind | kAudioFormatFlagIsPacked,
            mBytesPerPacket: bytes,
            mFramesPerPacket: 1,
            mBytesPerFrame: bytes,
            mChannelsPerFrame: channels,
            mBitsPerChannel: bits,
            mReserved: 0,
        };
        let url = url(path)?;
        // SAFETY: NSURL and CFURL are toll-free bridged.
        let url = unsafe { &*(&*url as *const NSURL as *const CFURL) };
        let mut file: ExtAudioFileRef = ptr::null_mut();
        // No EraseFile: a file already at `path` makes this fail, never lost to it.
        let status = unsafe {
            ExtAudioFileCreateWithURL(url, kAudioFileWAVEType, NonNull::from(&mut held), ptr::null(), 0, NonNull::from(&mut file))
        };
        if status != 0 || file.is_null() {
            return Err(Error::new(ACTION, format!("macOS couldn’t make the WAV file (error {status})")));
        }
        let wav = Wav(file);
        let bytes = 4 * channels;
        let mut fed = AudioStreamBasicDescription {
            mSampleRate: rate,
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagsNativeFloatPacked,
            mBytesPerPacket: bytes,
            mFramesPerPacket: 1,
            mBytesPerFrame: bytes,
            mChannelsPerFrame: channels,
            mBitsPerChannel: 32,
            mReserved: 0,
        };
        let size = size_of::<AudioStreamBasicDescription>() as u32;
        let status = unsafe { ExtAudioFileSetProperty(wav.0, kExtAudioFileProperty_ClientDataFormat, size, NonNull::from(&mut fed).cast()) };
        if status != 0 {
            return Err(Error::new(ACTION, format!("macOS can’t write this sound as WAV (error {status})")));
        }
        Ok(wav)
    }

    /// Writes interleaved float, `channels` to a frame.
    fn write(&mut self, samples: &mut [f32], channels: u32) -> Result<()> {
        let frames = samples.len() / channels as usize;
        if frames == 0 {
            return Ok(());
        }
        let mut list = AudioBufferList {
            mNumberBuffers: 1,
            mBuffers: [AudioBuffer { mNumberChannels: channels, mDataByteSize: (frames * 4 * channels as usize) as u32, mData: samples.as_mut_ptr().cast() }],
        };
        match unsafe { ExtAudioFileWrite(self.0, frames as u32, NonNull::from(&mut list)) } {
            0 => Ok(()),
            status => Err(Error::new(ACTION, format!("macOS couldn’t write the WAV file (error {status})"))),
        }
    }

    /// Finishes the file: its header says how long it is only once this is done.
    fn close(mut self) -> Result<()> {
        let file = std::mem::replace(&mut self.0, ptr::null_mut());
        match unsafe { ExtAudioFileDispose(file) } {
            0 => Ok(()),
            status => Err(Error::new(ACTION, format!("macOS couldn’t finish the WAV file (error {status})"))),
        }
    }
}

impl Drop for Wav {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { ExtAudioFileDispose(self.0) };
        }
    }
}

/// How a sound made smaller is written.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Written {
    /// AAC at this many bits a second.
    Aac(u64),
    /// Apple Lossless, at the depth the sound has.
    Lossless,
}

/// The settings to write sound as `format` is written: AAC at about its bit rate, Apple Lossless
/// at its depth, PCM at its depth, so lossless stays lossless. Or as `to` says, where it's made
/// smaller.
fn sound_settings(
    format: &AudioStreamBasicDescription,
    rate: f64,
    channels: i64,
    data_rate: f32,
    to: Option<Written>,
) -> Retained<NSDictionary<NSString, AnyObject>> {
    settings(|set| {
        set("AVSampleRateKey", &number(rate));
        set("AVNumberOfChannelsKey", &integer(channels));
        match to {
            Some(Written::Aac(bits)) => {
                set("AVFormatIDKey", &integer(kAudioFormatMPEG4AAC as i64));
                set("AVEncoderBitRateKey", &integer(bits as i64));
                return;
            }
            Some(Written::Lossless) => {
                set("AVFormatIDKey", &integer(kAudioFormatAppleLossless as i64));
                set("AVEncoderBitDepthHintKey", &integer(lossless_depth(format)));
                return;
            }
            None => {}
        }
        match format.mFormatID {
            f if f == kAudioFormatLinearPCM => {
                let (bits, float) = pcm_depth(format);
                set("AVFormatIDKey", &integer(kAudioFormatLinearPCM as i64));
                set("AVLinearPCMBitDepthKey", &integer(bits as i64));
                set("AVLinearPCMIsFloatKey", &NSNumber::numberWithBool(float));
                set("AVLinearPCMIsBigEndianKey", &NSNumber::numberWithBool(false));
                set("AVLinearPCMIsNonInterleaved", &NSNumber::numberWithBool(false));
            }
            f if f == kAudioFormatAppleLossless => {
                set("AVFormatIDKey", &integer(kAudioFormatAppleLossless as i64));
                set("AVEncoderBitDepthHintKey", &integer(lossless_depth(format)));
            }
            _ => {
                set("AVFormatIDKey", &integer(kAudioFormatMPEG4AAC as i64));
                set("AVEncoderBitRateKey", &integer(aac_bit_rate(data_rate, channels)));
            }
        }
    })
}

/// The depth PCM keeps a sound in `format` at, and whether it's float: its own, where it's PCM
/// at a depth Medio writes, and 24 bits otherwise.
fn pcm_depth(format: &AudioStreamBasicDescription) -> (u32, bool) {
    let bits = match format.mBitsPerChannel {
        b @ (16 | 24 | 32) if format.mFormatID == kAudioFormatLinearPCM => b,
        _ => 24,
    };
    (bits, bits == 32 && format.mFormatFlags & kAudioFormatFlagIsFloat != 0)
}

/// The sample rate a sound in `format` is at, or 48 kHz where its file doesn't say.
fn own_rate(format: &AudioStreamBasicDescription) -> f64 {
    if format.mSampleRate.is_finite() && format.mSampleRate >= 8_000.0 { format.mSampleRate } else { 48_000.0 }
}

/// The depth Apple Lossless keeps a sound in `format` at: its own, as PCM or Apple Lossless has
/// it, a float's at 24 bits, which Apple Lossless can't hold and which keeps every detail heard.
fn lossless_depth(format: &AudioStreamBasicDescription) -> i64 {
    match format.mFormatID {
        f if f == kAudioFormatLinearPCM && format.mFormatFlags & kAudioFormatFlagIsFloat != 0 => 24,
        f if f == kAudioFormatLinearPCM => match format.mBitsPerChannel {
            b @ (16 | 24 | 32) => b as i64,
            _ => 24,
        },
        // Apple Lossless names the depth of what it was made from in its flags.
        f if f == kAudioFormatAppleLossless => match format.mFormatFlags {
            1 => 16,
            2 => 20,
            4 => 32,
            _ => 24,
        },
        _ => 24,
    }
}

/// The AAC bit rate Medio offers that `data_rate`, the bits a second a track spends, was likely
/// encoded at: the encoder spends a little under it, and far under it on silence, so it's the
/// least offered rate at or above, and never under 128 kbps for stereo.
fn aac_bit_rate(data_rate: f32, channels: i64) -> i64 {
    // A channel's share: Medio's stereo rates, and half of each for mono.
    const SHARES: [i64; 5] = [64_000, 80_000, 96_000, 128_000, 160_000];
    let share = if data_rate.is_finite() && data_rate > 0.0 { data_rate as f64 / channels as f64 } else { 0.0 };
    let share = SHARES.iter().copied().find(|&s| s as f64 >= 0.95 * share).unwrap_or(160_000);
    share * channels
}

/// The codec a picture track is encoded with, by its four-letter code.
fn codec(track: &AVAssetTrack) -> Codec {
    match description(track).map(|d| unsafe { d.media_sub_type() }).unwrap_or(0).to_be_bytes() {
        [b'h', b'v', b'c', b'1'] | [b'h', b'e', b'v', b'1'] => Codec::Hevc,
        // ProRes 422 HQ, and 4444 kept as close as Medio encodes.
        [b'a', b'p', b'c', b'h'] | [b'a', b'p', b'4', _] => Codec::ProRes422Hq,
        [b'a', b'p', b'c', _] => Codec::ProRes422,
        _ => Codec::H264,
    }
}

/// The frame rate a picture track was made at, as near as its file says: the nearest common
/// rate to its quickest frame.
fn frame_rate(track: &AVAssetTrack) -> u32 {
    const RATES: [u32; 8] = [24, 25, 30, 48, 50, 60, 90, 120];
    let least = seconds(unsafe { track.minFrameDuration() });
    let fps = if least.is_finite() && least > 0.0 { 1.0 / least } else { (unsafe { track.nominalFrameRate() }) as f64 };
    if !(fps.is_finite() && fps > 0.0) {
        return FALLBACK_FPS;
    }
    RATES.iter().copied().min_by(|a, b| (*a as f64 - fps).abs().total_cmp(&(*b as f64 - fps).abs())).unwrap_or(FALLBACK_FPS)
}

/// How a sound track's samples are laid out.
fn stream(track: &AVAssetTrack) -> Option<AudioStreamBasicDescription> {
    let format = description(track)?;
    let asbd = unsafe { CMAudioFormatDescriptionGetStreamBasicDescription(&format) };
    unsafe { asbd.as_ref() }.copied()
}

/// A track's first format description.
#[allow(deprecated)]
fn description(track: &AVAssetTrack) -> Option<CFRetained<CMFormatDescription>> {
    let first: Retained<AnyObject> = unsafe { track.formatDescriptions() }.firstObject()?;
    let raw = NonNull::new(Retained::as_ptr(&first) as *mut CMFormatDescription)?;
    // SAFETY: a track's format descriptions are CMFormatDescriptions; this keeps one of its own.
    Some(unsafe { CFRetained::retain(raw) })
}

/// A composition's tracks, as the asset tracks a reader output takes.
fn tracks<T: objc2::Message>(list: &NSArray<T>) -> Retained<NSArray<AVAssetTrack>> {
    // SAFETY: called on lists of composition tracks, which are asset tracks.
    let all: Vec<Retained<AVAssetTrack>> = list.to_vec().into_iter().map(|t| unsafe { Retained::cast_unchecked(t) }).collect();
    NSArray::from_retained_slice(&all)
}

/// A settings dictionary filled in by `fill`, keyed by AVFAudio's names, which are their strings.
fn settings(fill: impl FnOnce(&dyn Fn(&str, &AnyObject))) -> Retained<NSDictionary<NSString, AnyObject>> {
    let dict = NSMutableDictionary::<NSString, AnyObject>::new();
    fill(&|k: &str, v: &AnyObject| {
        dict.insert(&*NSString::from_str(k), v);
    });
    dict.into_super()
}

/// A completion block that says it's done once, on `tx`.
fn once(tx: std::sync::mpsc::Sender<()>) -> RcBlock<dyn Fn()> {
    let tx = Mutex::new(Some(tx));
    RcBlock::new(move || {
        if let Some(tx) = tx.lock().ok().and_then(|mut t| t.take()) {
            let _ = tx.send(());
        }
    })
}

fn wait(rx: &Receiver<()>) -> Result<()> {
    match rx.recv_timeout(STALLED) {
        Ok(()) | Err(RecvTimeoutError::Disconnected) => Ok(()),
        Err(RecvTimeoutError::Timeout) => Err(Error::new(ACTION, "macOS didn’t finish the file")),
    }
}

fn said(error: Option<Retained<NSError>>) -> Option<String> {
    error.map(|e| e.localizedDescription().to_string())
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

fn seconds(time: CMTime) -> f64 {
    unsafe { time.seconds() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A WAV of 32-bit float stereo at 48 kHz, as Medio records one: `seconds` of a quiet tone.
    fn float_wav(path: &Path, seconds: f64) {
        let frames = (seconds * 48_000.0) as u32;
        let data = frames * 8;
        let mut file = Vec::new();
        for bytes in [&b"RIFF"[..], &(36 + data).to_le_bytes(), b"WAVE", b"fmt ", &16u32.to_le_bytes()] {
            file.extend(bytes);
        }
        // IEEE float, 2 channels, 48 kHz, 8 bytes a frame, 32 bits.
        for bytes in [&3u16.to_le_bytes()[..], &2u16.to_le_bytes(), &48_000u32.to_le_bytes(), &384_000u32.to_le_bytes(), &8u16.to_le_bytes(), &32u16.to_le_bytes()] {
            file.extend(bytes);
        }
        file.extend(b"data");
        file.extend(data.to_le_bytes());
        for n in 0..frames {
            let sample = ((n as f64 * 440.0 / 48_000.0).fract() * std::f64::consts::TAU).sin() as f32 * 0.25;
            file.extend(sample.to_le_bytes());
            file.extend(sample.to_le_bytes());
        }
        std::fs::write(path, file).unwrap();
    }

    /// A WAV's format tag and bits a sample, and how many bytes of samples it holds.
    fn wav_format(file: &[u8]) -> (u16, u16, u32) {
        let (mut at, mut format, mut data) = (12, (0, 0), 0);
        while at + 8 <= file.len() {
            let size = u32::from_le_bytes(file[at + 4..at + 8].try_into().unwrap());
            match &file[at..at + 4] {
                b"fmt " => format = (u16::from_le_bytes([file[at + 8], file[at + 9]]), u16::from_le_bytes([file[at + 22], file[at + 23]])),
                b"data" => data = size,
                _ => {}
            }
            at += 8 + size as usize + (size & 1) as usize;
        }
        (format.0, format.1, data)
    }

    /// A WAV's float samples, interleaved.
    fn wav_samples(file: &[u8]) -> Vec<f32> {
        let mut at = 12;
        while at + 8 <= file.len() {
            let size = u32::from_le_bytes(file[at + 4..at + 8].try_into().unwrap()) as usize;
            if &file[at..at + 4] == b"data" {
                return file[at + 8..at + 8 + size].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
            }
            at += 8 + size + (size & 1);
        }
        Vec::new()
    }

    #[test]
    fn parts_at_other_speeds_drop_nothing_and_leave_the_rest_as_it_was() {
        let dir = std::env::temp_dir().join(format!("medio-cut-speeds-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to, again) = (dir.join("take.wav"), dir.join("cut.wav"), dir.join("again.wav"));
        float_wav(&from, 4.0);
        // Half a second, a second, a quarter, two seconds.
        let parts = [
            Part { start: 0.0, end: 1.0, rate: 2.0 },
            Part { start: 1.0, end: 2.0, rate: 1.0 },
            Part { start: 2.0, end: 3.0, rate: 4.0 },
            Part { start: 3.0, end: 4.0, rate: 0.5 },
        ];
        let made = cut(&from, &to, &parts, Reencode::default(), |_| {});
        let again_made = cut(&from, &again, &parts, Reencode::default(), |_| {});
        let files = (std::fs::read(&from), std::fs::read(&to), std::fs::read(&again));
        let _ = std::fs::remove_dir_all(&dir);
        made.unwrap();
        again_made.unwrap();
        let (source, file) = (wav_samples(&files.0.unwrap()), files.1.unwrap());
        let cut = wav_samples(&file);
        assert_eq!(cut.len(), 180_000 * 2, "3.75 s of stereo frames");
        // The part at its own speed is the take's own samples, every one, but the 5 ms each end
        // it crosses its neighbours in.
        assert!(cut[24_240 * 2..71_760 * 2] == source[48_240 * 2..95_760 * 2], "the part at its own speed changed");
        // The tone plays throughout: no 10 ms of it goes quiet, at any speed or where they meet.
        for (n, block) in cut.chunks(480 * 2).enumerate() {
            let peak = block.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.1, "quiet at {:.2} s: {peak}", n as f64 * 0.01);
        }
        // And it comes out the same every time.
        assert!(file == files.2.unwrap(), "two cuts of the same parts differ");
    }

    /// The most a channel of `samples`, interleaved stereo, moves from one frame to the next.
    fn steepest(samples: &[f32]) -> f32 {
        samples.windows(3).step_by(2).map(|w| (w[2] - w[0]).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn parts_cross_where_they_meet_so_a_cut_never_clicks() {
        let dir = std::env::temp_dir().join(format!("medio-cut-cross-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let from = dir.join("take.wav");
        float_wav(&from, 4.0);
        // From the tone at its highest, frame 48,027, to it at its lowest, frame 120,082: cut
        // straight, it would leap half its range at once.
        let (peak, trough) = (48_027.0 / 48_000.0, 120_082.0 / 48_000.0);
        let cuts = [
            ("cut.wav", vec![Part { start: 0.0, end: peak, rate: 1.0 }, Part { start: trough, end: 3.5, rate: 1.0 }]),
            ("faster.wav", vec![Part { start: 0.0, end: peak, rate: 1.0 }, Part { start: trough, end: 3.5, rate: 2.0 }]),
            ("on.wav", vec![Part { start: 0.0, end: 1.0, rate: 1.0 }, Part { start: 1.0, end: 2.0, rate: 1.0 }]),
        ];
        let made: Vec<_> = cuts.iter().map(|(name, parts)| cut(&from, &dir.join(name), parts, Reencode::default(), |_| {})).collect();
        let files: Vec<_> = cuts.iter().map(|(name, _)| std::fs::read(dir.join(name))).collect();
        let source = std::fs::read(&from).map(|f| wav_samples(&f));
        let _ = std::fs::remove_dir_all(&dir);
        for m in made {
            m.unwrap();
        }
        let source = source.unwrap();
        let [cut, faster, on] = [0, 1, 2].map(|k| wav_samples(files[k].as_ref().unwrap()));
        // A tone this loud moves at most 0.0144 a frame by itself.
        assert!(steepest(&source) < 0.0145);
        assert_eq!(cut.len(), (48_027 + 47_918) * 2);
        assert!(steepest(&cut) < 0.02, "it leaps {} where the parts meet", steepest(&cut));
        // Either side of the 10 ms they cross in, each is the take's own samples.
        assert!(cut[..47_787 * 2] == source[..47_787 * 2], "the first part changed");
        assert!(cut[48_267 * 2..] == source[120_322 * 2..168_000 * 2], "the second part changed");
        assert_eq!(faster.len(), (48_027 + 23_959) * 2);
        assert!(faster[..47_787 * 2] == source[..47_787 * 2], "the first part changed");
        assert!(steepest(&faster[47_000 * 2..49_000 * 2]) < 0.03, "it leaps {} into the faster part", steepest(&faster[47_000 * 2..49_000 * 2]));
        // Parts that follow on in the take meet as they were, crossing nothing.
        assert!(on == source[..96_000 * 2], "parts that follow on changed");
    }

    #[test]
    fn a_float_wav_with_a_part_at_another_speed_stays_float() {
        let dir = std::env::temp_dir().join(format!("medio-cut-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("take.wav"), dir.join("cut.wav"));
        let _ = std::fs::remove_file(&to);
        float_wav(&from, 2.0);
        let parts = [Part { start: 0.0, end: 1.0, rate: 1.0 }, Part { start: 1.0, end: 2.0, rate: 2.0 }];
        let made = cut(&from, &to, &parts, Reencode::default(), |_| {});
        let file = std::fs::read(&to);
        let _ = std::fs::remove_dir_all(&dir);
        let made = made.unwrap();
        assert!((made.seconds - 1.5).abs() < 0.001, "{}", made.seconds);
        // Still float, and a second and a half of it exactly: 72,000 stereo frames.
        assert_eq!(wav_format(&file.unwrap()), (3, 32, 72_000 * 8));
    }
}
