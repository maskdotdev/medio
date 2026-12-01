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
//! Apple Lossless or PCM), and at its own pitch at any speed. A WAV is written by Audio Toolbox,
//! as the recorder writes one: AVAssetWriter won't write a WAV of float samples, which Medio
//! records.
//!
//! A take made smaller is encoded again the same way, its picture scaled down or at less detail
//! as [`Shrink`] plans. One made to fit under a size that comes out over it is made again, at a
//! rate as much lower. A sound made smaller is written as Apple Lossless or AAC, and at a lower
//! sample rate where it's asked for.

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
    AVAssetTrack, AVAssetWriter, AVAssetWriterInput, AVAssetWriterStatus, AVAudioTimePitchAlgorithmSpectral,
    AVFileType, AVFileTypeMPEG4, AVFileTypeQuickTimeMovie, AVFileTypeWAVE, AVMediaTypeAudio, AVMediaTypeVideo,
    AVMutableComposition, AVMutableVideoComposition, AVURLAsset, AVVideoColorPrimaries_ITU_R_709_2,
    AVVideoTransferFunction_ITU_R_709_2, AVVideoYCbCrMatrix_ITU_R_709_2,
};
use objc2_audio_toolbox::{
    ExtAudioFileCreateWithURL, ExtAudioFileDispose, ExtAudioFileRef, ExtAudioFileSetProperty, ExtAudioFileWrite,
    kAudioFileWAVEType, kExtAudioFileProperty_ClientDataFormat,
};
use objc2_core_audio_types::{
    AudioBuffer, AudioBufferList, AudioStreamBasicDescription, kAudioFormatAppleLossless, kAudioFormatFlagIsFloat,
    kAudioFormatFlagIsPacked, kAudioFormatFlagIsSignedInteger, kAudioFormatFlagsNativeFloatPacked,
    kAudioFormatLinearPCM, kAudioFormatMPEG4AAC,
};
use objc2_core_foundation::{CFRetained, CFString, CFURL};
use objc2_core_media::{
    CMAudioFormatDescriptionGetStreamBasicDescription, CMFormatDescription, CMTime, CMTimeRange,
    kCMPersistentTrackID_Invalid,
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
/// says. `progress` hears how far it is, from 0 to 1, as it goes. Reads and writes whole files,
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
    let composition = unsafe { AVMutableComposition::composition() };
    let mut at = 0i64;
    for part in parts {
        let (start, end) = (ticks(part.start), ticks(part.end));
        let range = CMTimeRange { start: time(start), duration: time(end - start) };
        // SAFETY: an asset from a file URL, and a composition nothing has started reading.
        unsafe { composition.insertTimeRange_ofAsset_atTime_error(range, &asset, time(at)) }
            .map_err(|e| Error::new(ACTION, e.localizedDescription().to_string()))?;
        let mut length = end - start;
        if part.retimed() {
            let scaled = ((length as f64) / part.rate).round().max(1.0) as i64;
            // SAFETY: the range just inserted, in the composition's own time.
            unsafe { composition.scaleTimeRange_toDuration(CMTimeRange { start: time(at), duration: time(length) }, time(scaled)) };
            length = scaled;
        }
        at += length;
    }
    let copied = !parts.iter().any(Part::retimed) && how.shrink.is_none();
    let (mut asked, mut refits) = (how, 0);
    let plan = loop {
        let made = if copied {
            copy(&composition, &dest, kind, &mut progress).map(|()| None)
        } else if wave {
            wav(&asset, &composition, to, at, &mut progress).map(|()| None)
        } else {
            encode(&asset, &composition, &dest, kind, at, asked, &mut progress)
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

/// One kind of media being read from the composition and written to the new file.
struct Lane {
    output: Retained<AVAssetReaderOutput>,
    input: Retained<AVAssetWriterInput>,
    /// How far into the new file it has written, in seconds.
    reached: f64,
    done: bool,
}

/// Reads the composition, its parts at their speeds, and encodes it into `dest` the way
/// `source` is encoded, or smaller as `how` says, and says how its picture was encoded. `ticks`
/// is how long the composition plays.
#[allow(deprecated)]
fn encode(
    source: &AVAsset,
    composition: &AVMutableComposition,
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
        let input = unsafe { AVAssetWriterInput::initWithMediaType_outputSettings(AVAssetWriterInput::alloc(), video_type, Some(&out)) };
        lanes.push(lane(&reader, &writer, Retained::into_super(output), input, "picture")?);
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
        let output = sound_output(&sounds, rate, channels as u32)?;
        let out = sound_settings(&format, rate, channels, unsafe { track.estimatedDataRate() }, to);
        if !unsafe { writer.canApplyOutputSettings_forMediaType(Some(&out), audio_type) } {
            return Err(Error::new(ACTION, "the sound’s format can’t be written again"));
        }
        let input = unsafe { AVAssetWriterInput::initWithMediaType_outputSettings(AVAssetWriterInput::alloc(), audio_type, Some(&out)) };
        lanes.push(lane(&reader, &writer, Retained::into_super(output), input, "sound")?);
    }

    if lanes.is_empty() {
        return Err(Error::new(ACTION, "it has no picture or sound to keep"));
    }
    // Keeping the pitch at another speed rings on a little past the end: the file ends where the
    // parts do.
    let whole = CMTimeRange { start: time(0), duration: time(ticks) };
    unsafe { reader.setTimeRange(whole) };
    if !unsafe { reader.startReading() } {
        return Err(Error::new(ACTION, said(unsafe { reader.error() }).unwrap_or_else(|| "macOS can’t read it".into())));
    }
    if !unsafe { writer.startWriting() } {
        unsafe { reader.cancelReading() };
        return Err(Error::new(ACTION, said(unsafe { writer.error() }).unwrap_or_else(|| "macOS can’t write it".into())));
    }
    unsafe { writer.startSessionAtSourceTime(time(0)) };

    let stop = |why: &str| {
        unsafe {
            reader.cancelReading();
            writer.cancelWriting();
        }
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
                let Some(sample) = (unsafe { lane.output.copyNextSampleBuffer() }) else {
                    if unsafe { reader.status() } == AVAssetReaderStatus::Failed {
                        return Err(stop("macOS couldn’t read it"));
                    }
                    unsafe { lane.input.markAsFinished() };
                    lane.done = true;
                    break;
                };
                let (at, lasts) = unsafe { (sample.presentation_time_stamp(), sample.duration()) };
                // Silence the pitch keeping rings on with past the end, in a file with no edit
                // list to end it.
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

/// Adds a reader output and a writer input that pass one kind of media between them.
fn lane(
    reader: &AVAssetReader,
    writer: &AVAssetWriter,
    output: Retained<AVAssetReaderOutput>,
    input: Retained<AVAssetWriterInput>,
    what: &str,
) -> Result<Lane> {
    unsafe { input.setExpectsMediaDataInRealTime(false) };
    if !unsafe { reader.canAddOutput(&output) } {
        return Err(Error::new(ACTION, format!("the {what} can’t be read")));
    }
    if !unsafe { writer.canAddInput(&input) } {
        return Err(Error::new(ACTION, format!("the {what} can’t be written")));
    }
    unsafe {
        reader.addOutput(&output);
        writer.addInput(&input);
    }
    Ok(Lane { output, input, reached: 0.0, done: false })
}

/// Reads the composition's sound, its parts at their speeds, into a WAV at `to` in the PCM
/// `source` has. Audio Toolbox writes it, as the recorder does: AVAssetWriter won't write a WAV
/// of float samples. `ticks` is how long the composition plays.
#[allow(deprecated)]
fn wav(source: &AVAsset, composition: &AVMutableComposition, to: &Path, ticks: i64, progress: &mut impl FnMut(f32)) -> Result<()> {
    let audio_type = key(unsafe { AVMediaTypeAudio }, "audio")?;
    let sounds = tracks(&*unsafe { composition.tracksWithMediaType(audio_type) });
    let track = unsafe { source.tracksWithMediaType(audio_type) }
        .firstObject()
        .filter(|_| !sounds.is_empty())
        .ok_or(Error::new(ACTION, "it has no sound to keep"))?;
    let format = stream(&track).ok_or(Error::new(ACTION, "the sound’s format can’t be read"))?;
    let (rate, channels) = (own_rate(&format), format.mChannelsPerFrame.clamp(1, 2));
    let reader = unsafe { AVAssetReader::assetReaderWithAsset_error(composition) }
        .map_err(|e| Error::new(ACTION, e.localizedDescription().to_string()))?;
    let output = sound_output(&sounds, rate, channels)?;
    if !unsafe { reader.canAddOutput(&output) } {
        return Err(Error::new(ACTION, "the sound can’t be read"));
    }
    unsafe { reader.addOutput(&output) };
    let mut file = Wav::create(to, &format, rate, channels)?;
    unsafe { reader.setTimeRange(CMTimeRange { start: time(0), duration: time(ticks) }) };
    if !unsafe { reader.startReading() } {
        return Err(Error::new(ACTION, said(unsafe { reader.error() }).unwrap_or_else(|| "macOS can’t read it".into())));
    }
    // The frames the parts play for: keeping the pitch at another speed rings on a little past
    // them, and the file ends where they do.
    let whole = (ticks as f64 / TICKS as f64 * rate).round() as usize;
    let (mut written, mut told, mut samples) = (0usize, -1.0f32, Vec::<f32>::new());
    while written < whole {
        let Some(sample) = (unsafe { output.copyNextSampleBuffer() }) else {
            if unsafe { reader.status() } == AVAssetReaderStatus::Failed {
                return Err(Error::new(ACTION, said(unsafe { reader.error() }).unwrap_or_else(|| "macOS couldn’t read it".into())));
            }
            break;
        };
        let Some(data) = (unsafe { sample.data_buffer() }) else { continue };
        // Interleaved float, as the output was asked for.
        let frame = 4 * channels as usize;
        let frames = (unsafe { data.data_length() } / frame).min(whole - written);
        if frames == 0 {
            continue;
        }
        samples.resize(frames * channels as usize, 0.0);
        if unsafe { data.copy_data_bytes(0, frames * frame, NonNull::from(samples.as_mut_slice()).cast()) } != 0 {
            unsafe { reader.cancelReading() };
            return Err(Error::new(ACTION, "macOS couldn’t read the sound"));
        }
        if let Err(e) = file.write(&mut samples, channels) {
            unsafe { reader.cancelReading() };
            return Err(e);
        }
        written += frames;
        let now = written as f32 / whole.max(1) as f32;
        if now > told + 0.002 {
            told = now;
            progress(now);
        }
    }
    // What rings on past the end is left unread.
    unsafe { reader.cancelReading() };
    file.close()
}

/// Reads the composition's `sounds` as interleaved float at `rate`, mixed to `channels`, each
/// part at its speed and its own pitch.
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
    unsafe {
        // Spectral keeps the pitch at every speed a part can have; it's the one meant for this.
        output.setAudioTimePitchAlgorithm(key(AVAudioTimePitchAlgorithmSpectral, "Spectral")?);
        output.setAlwaysCopiesSampleData(false);
    }
    Ok(output)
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
            let sample = (n as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.25;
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
