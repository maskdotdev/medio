//! Core Audio process taps, the capture device around them, input devices, and the file writer.

use std::collections::HashMap;
use std::ffi::{CStr, OsString, c_void};
use std::mem::{MaybeUninit, size_of};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2_audio_toolbox::{
    AudioConverterRef, AudioConverterSetProperty, ExtAudioFileCreateWithURL,
    ExtAudioFileDispose, ExtAudioFileGetProperty, ExtAudioFileOpenURL, ExtAudioFileRead,
    ExtAudioFileRef, ExtAudioFileSetProperty, ExtAudioFileWrite, kAudioConverterEncodeBitRate,
    kAudioFileM4AType, kAudioFileWAVEType, kExtAudioFileProperty_AudioConverter,
    kExtAudioFileProperty_ClientDataFormat, kExtAudioFileProperty_ConverterConfig,
    kExtAudioFileProperty_FileDataFormat, kExtAudioFileProperty_FileLengthFrames,
};
use objc2_core_audio::{
    AudioDeviceCreateIOProcID, AudioDeviceDestroyIOProcID, AudioDeviceIOProcID, AudioDeviceStart,
    AudioDeviceStop, AudioHardwareCreateAggregateDevice, AudioHardwareCreateProcessTap,
    AudioHardwareDestroyAggregateDevice, AudioHardwareDestroyProcessTap, AudioObjectGetPropertyData,
    AudioObjectGetPropertyDataSize, AudioObjectID, AudioObjectPropertyAddress,
    AudioObjectSetPropertyData, CATapDescription, CATapMuteBehavior,
    kAudioAggregateDeviceIsPrivateKey, kAudioAggregateDeviceIsStackedKey,
    kAudioAggregateDeviceNameKey, kAudioAggregateDeviceSubDeviceListKey,
    kAudioAggregateDeviceTapAutoStartKey, kAudioAggregateDeviceTapListKey,
    kAudioAggregateDeviceUIDKey, kAudioDevicePropertyDeviceIsAlive, kAudioDevicePropertyDeviceUID,
    kAudioDevicePropertyIsHidden, kAudioDevicePropertyNominalSampleRate, kAudioDevicePropertyStreams,
    kAudioDevicePropertyTransportType, kAudioDeviceTransportTypeBluetooth, kAudioDeviceTransportTypeBluetoothLE,
    kAudioHardwareBadDeviceError, kAudioHardwarePropertyDefaultInputDevice, kAudioHardwarePropertyDevices,
    kAudioHardwarePropertyProcessObjectList, kAudioObjectPropertyElementMain, kAudioObjectPropertyName,
    kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyScopeInput, kAudioObjectSystemObject,
    kAudioProcessPropertyIsRunningOutput, kAudioProcessPropertyPID, kAudioStreamPropertyVirtualFormat,
    kAudioSubTapDriftCompensationKey, kAudioSubTapUIDKey, kAudioTapPropertyDescription,
    kAudioTapPropertyFormat, kAudioTapPropertyUID,
};
use objc2_core_audio_types::{
    AudioBuffer, AudioBufferList, AudioStreamBasicDescription, AudioTimeStamp,
    kAppleLosslessFormatFlag_16BitSourceData, kAppleLosslessFormatFlag_24BitSourceData,
    kAudioFormatAppleLossless,
    kAudioFormatFlagIsFloat, kAudioFormatFlagIsPacked, kAudioFormatFlagIsSignedInteger,
    kAudioFormatFlagsNativeFloatPacked, kAudioFormatLinearPCM, kAudioFormatMPEG4AAC,
};
use objc2_core_foundation::{CFDictionary, CFRetained, CFString, CFURL};
use objc2_foundation::{NSArray, NSBundle, NSMutableDictionary, NSNumber, NSString, NSURL, NSUUID};

use crate::{
    AppSource, AudioSettings, CaptureOptions, Depth, Error, Finished, Format, InputDevice, PeakAccumulator,
    Permission, Result, Target,
};

const SYSTEM: AudioObjectID = kAudioObjectSystemObject as AudioObjectID;
/// Seconds of audio the ring holds if the writer stalls (disk hiccup).
const RING_SECONDS: f64 = 4.0;
/// How often a running capture re-resolves its apps, so a browser tab that
/// starts a new helper process mid-recording is still heard, or looks for its
/// microphone, which may have been unplugged.
const FOLLOW_EVERY: Duration = Duration::from_millis(1500);
/// The start of the id of every device Medio makes around a tap, which no
/// microphone list shows.
const OWN_DEVICE: &str = "medio-recorder-";

fn check(status: i32, action: &'static str) -> Result<()> {
    if status == 0 { Ok(()) } else { Err(Error::new(action, status)) }
}

fn address(selector: u32) -> AudioObjectPropertyAddress {
    scoped(selector, kAudioObjectPropertyScopeGlobal)
}

fn scoped(selector: u32, scope: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress { mSelector: selector, mScope: scope, mElement: kAudioObjectPropertyElementMain }
}

/// Reads a fixed-size property.
///
/// # Safety
/// `T` must be the property's documented type.
unsafe fn get<T: Copy>(object: AudioObjectID, selector: u32, action: &'static str) -> Result<T> {
    unsafe { get_in(object, address(selector), action) }
}

/// Reads a fixed-size property in a scope (an input device's streams, say).
///
/// # Safety
/// `T` must be the property's documented type.
unsafe fn get_in<T: Copy>(object: AudioObjectID, mut addr: AudioObjectPropertyAddress, action: &'static str) -> Result<T> {
    let mut size = size_of::<T>() as u32;
    let mut value = MaybeUninit::<T>::zeroed();
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(&mut addr),
            0,
            ptr::null(),
            NonNull::from(&mut size),
            NonNull::new_unchecked(value.as_mut_ptr().cast()),
        )
    };
    check(status, action)?;
    Ok(unsafe { value.assume_init() })
}

/// Reads an array property.
///
/// # Safety
/// `T` must be the property's documented element type.
unsafe fn get_list<T: Copy>(object: AudioObjectID, selector: u32, action: &'static str) -> Result<Vec<T>> {
    unsafe { get_list_in(object, address(selector), action) }
}

/// Reads an array property in a scope.
///
/// # Safety
/// `T` must be the property's documented element type.
unsafe fn get_list_in<T: Copy>(
    object: AudioObjectID,
    mut addr: AudioObjectPropertyAddress,
    action: &'static str,
) -> Result<Vec<T>> {
    let mut size = 0u32;
    check(
        unsafe {
            AudioObjectGetPropertyDataSize(object, NonNull::from(&mut addr), 0, ptr::null(), NonNull::from(&mut size))
        },
        action,
    )?;
    let capacity = size as usize / size_of::<T>();
    let mut items: Vec<T> = Vec::with_capacity(capacity);
    if capacity == 0 {
        return Ok(items);
    }
    check(
        unsafe {
            AudioObjectGetPropertyData(
                object,
                NonNull::from(&mut addr),
                0,
                ptr::null(),
                NonNull::from(&mut size),
                NonNull::new_unchecked(items.as_mut_ptr().cast()),
            )
        },
        action,
    )?;
    unsafe { items.set_len((size as usize / size_of::<T>()).min(capacity)) };
    Ok(items)
}

/// Reads a CFString property (returned +1, released here).
fn get_string(object: AudioObjectID, selector: u32, action: &'static str) -> Result<String> {
    let raw: *const CFString = unsafe { get(object, selector, action)? };
    Ok(match NonNull::new(raw as *mut CFString) {
        Some(raw) => unsafe { CFRetained::from_raw(raw) }.to_string(),
        None => String::new(),
    })
}

fn ns_key(key: &CStr) -> Retained<NSString> {
    NSString::from_str(key.to_str().unwrap_or_default())
}

// ---------------------------------------------------------------------------
// Sources

#[derive(Debug, Clone)]
struct Process {
    object: AudioObjectID,
    pid: i32,
    playing: bool,
}

#[derive(Debug, Clone)]
struct Owner {
    key: String,
    name: String,
    bundle_id: Option<String>,
    app_path: Option<PathBuf>,
    responsible: i32,
}

fn processes() -> Result<Vec<Process>> {
    let objects: Vec<AudioObjectID> =
        unsafe { get_list(SYSTEM, kAudioHardwarePropertyProcessObjectList, "Listing audio apps")? };
    Ok(objects
        .into_iter()
        .filter_map(|object| {
            let pid: i32 = unsafe { get(object, kAudioProcessPropertyPID, "Reading a process id") }.ok()?;
            let playing = unsafe { get::<u32>(object, kAudioProcessPropertyIsRunningOutput, "Reading playback") }
                .map(|v| v != 0)
                .unwrap_or(false);
            Some(Process { object, pid, playing })
        })
        .collect())
}

/// The process macOS holds responsible for `pid`: Safari for WebKit's GPU
/// process, Chrome for its renderers. Falls back to `pid` itself.
fn responsible_pid(pid: i32) -> i32 {
    type Responsible = unsafe extern "C" fn(libc::pid_t) -> libc::pid_t;
    static FUNCTION: OnceLock<Option<Responsible>> = OnceLock::new();
    let function = FUNCTION.get_or_init(|| {
        let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"responsibility_get_pid_responsible_for_pid".as_ptr()) };
        (!symbol.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, Responsible>(symbol) })
    });
    match function {
        Some(function) => match unsafe { function(pid) } {
            responsible if responsible > 0 => responsible,
            _ => pid,
        },
        None => pid,
    }
}

fn pid_path(pid: i32) -> Option<PathBuf> {
    let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let length = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    if length <= 0 {
        return None;
    }
    buffer.truncate(length as usize);
    Some(PathBuf::from(OsString::from_vec(buffer)))
}

/// `/Applications/Google Chrome.app/Contents/.../Helper.app/...` → the Chrome bundle.
fn outermost_app(path: &Path) -> Option<PathBuf> {
    let mut prefix = PathBuf::new();
    for component in path.components() {
        prefix.push(component);
        if prefix.extension().is_some_and(|ext| ext == "app") {
            return Some(prefix);
        }
    }
    None
}

/// The `.app` bundle a process runs from, helpers folded into their app.
pub fn app_bundle(pid: i32) -> Option<PathBuf> {
    outermost_app(&pid_path(pid)?)
}

fn bundle_identifier(app: &Path) -> Option<String> {
    let bundle = NSBundle::bundleWithPath(&NSString::from_str(app.to_str()?))?;
    bundle.bundleIdentifier().map(|id| id.to_string())
}

fn owner_of(pid: i32) -> Option<Owner> {
    static CACHE: OnceLock<Mutex<HashMap<i32, Option<Owner>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(owner) = cache.lock().ok()?.get(&pid) {
        return owner.clone();
    }
    let responsible = responsible_pid(pid);
    let owner = pid_path(responsible).or_else(|| pid_path(pid)).map(|path| match outermost_app(&path) {
        Some(app) => {
            let bundle_id = bundle_identifier(&app);
            let name = app.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            Owner {
                key: bundle_id.clone().unwrap_or_else(|| app.display().to_string()),
                name,
                bundle_id,
                app_path: Some(app),
                responsible,
            }
        }
        None => Owner {
            key: path.display().to_string(),
            name: path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            bundle_id: None,
            app_path: None,
            responsible,
        },
    });
    if let Ok(mut cache) = cache.lock() {
        cache.insert(pid, owner.clone());
    }
    owner
}

fn is_own(process: &Process, owner: Option<&Owner>) -> bool {
    let own = std::process::id() as i32;
    process.pid == own || owner.is_some_and(|o| o.responsible == own)
}

/// Daemons with no app bundle and macOS's own background agents (Control
/// Center, loginwindow, Siri) are only worth listing while they play.
/// Safari and the other system apps live outside `/System/Library`.
fn is_background(owner: &Owner) -> bool {
    owner.app_path.as_deref().is_none_or(|path| path.starts_with("/System/Library/"))
}

/// Apps known to the audio system, grouped and sorted by name.
///
/// Background daemons and system agents are listed only while they are
/// playing. Medio itself is never listed.
pub fn list_apps() -> Result<Vec<AppSource>> {
    let mut apps: Vec<AppSource> = Vec::new();
    for process in processes()? {
        let Some(owner) = owner_of(process.pid) else { continue };
        if is_own(&process, Some(&owner)) || (!process.playing && is_background(&owner)) {
            continue;
        }
        match apps.iter_mut().find(|app| app.key == owner.key) {
            Some(app) => {
                app.pids.push(process.pid);
                app.playing |= process.playing;
            }
            None => apps.push(AppSource {
                key: owner.key,
                name: owner.name,
                bundle_id: owner.bundle_id,
                app_path: owner.app_path,
                pids: vec![process.pid],
                playing: process.playing,
            }),
        }
    }
    apps.sort_by_key(|app| app.name.to_lowercase());
    Ok(apps)
}

/// Process objects the tap includes (apps) or excludes (entire Mac).
fn tap_objects(target: &Target) -> Result<Vec<AudioObjectID>> {
    let mut objects: Vec<AudioObjectID> = processes()?
        .into_iter()
        .filter(|process| {
            let owner = owner_of(process.pid);
            match target {
                Target::EntireMac => is_own(process, owner.as_ref()),
                Target::Apps(keys) => {
                    !is_own(process, owner.as_ref()) && owner.is_some_and(|o| keys.contains(&o.key))
                }
                Target::Microphone(_) => false,
            }
        })
        .map(|process| process.object)
        .collect();
    objects.sort_unstable();
    Ok(objects)
}

// ---------------------------------------------------------------------------
// Permission

fn tcc_symbol(name: &CStr) -> *mut c_void {
    static HANDLE: OnceLock<usize> = OnceLock::new();
    let handle = *HANDLE.get_or_init(|| unsafe {
        libc::dlopen(c"/System/Library/PrivateFrameworks/TCC.framework/Versions/A/TCC".as_ptr(), libc::RTLD_NOW)
            as usize
    });
    if handle == 0 { ptr::null_mut() } else { unsafe { libc::dlsym(handle as *mut c_void, name.as_ptr()) } }
}

const AUDIO_CAPTURE: &str = "kTCCServiceAudioCapture";
const MICROPHONE: &str = "kTCCServiceMicrophone";

/// Whether macOS lets Medio record system audio (System Settings → Privacy
/// & Security → Screen & System Audio Recording). A denied tap records
/// silence instead of failing, so this is checked up front.
pub fn permission() -> Permission {
    preflight(AUDIO_CAPTURE)
}

/// Shows the system prompt (once; later calls report the stored answer).
/// `done` runs on an arbitrary thread. Returns false when the private API
/// is unavailable, in which case the first recording prompts instead.
pub fn request_permission(done: impl FnOnce(bool) + Send + 'static) -> bool {
    request(AUDIO_CAPTURE, done)
}

/// Whether macOS lets Medio hear the microphone (System Settings → Privacy &
/// Security → Microphone). A denied microphone records silence instead of
/// failing, as a denied tap does.
pub fn mic_permission() -> Permission {
    preflight(MICROPHONE)
}

/// Asks for the microphone as [`request_permission`] asks for system audio.
pub fn request_mic_permission(done: impl FnOnce(bool) + Send + 'static) -> bool {
    request(MICROPHONE, done)
}

fn preflight(service: &'static str) -> Permission {
    type Preflight = unsafe extern "C" fn(*const CFString, *const c_void) -> libc::c_long;
    let symbol = tcc_symbol(c"TCCAccessPreflight");
    if symbol.is_null() {
        return Permission::Unknown;
    }
    let preflight = unsafe { std::mem::transmute::<*mut c_void, Preflight>(symbol) };
    let service = CFString::from_static_str(service);
    match unsafe { preflight(CFRetained::as_ptr(&service).as_ptr(), ptr::null()) } {
        0 => Permission::Granted,
        1 => Permission::Denied,
        _ => Permission::Undetermined,
    }
}

fn request(service: &'static str, done: impl FnOnce(bool) + Send + 'static) -> bool {
    type Request = unsafe extern "C" fn(*const CFString, *const c_void, *const block2::Block<dyn Fn(Bool)>);
    let symbol = tcc_symbol(c"TCCAccessRequest");
    if symbol.is_null() {
        return false;
    }
    let request = unsafe { std::mem::transmute::<*mut c_void, Request>(symbol) };
    let done = Mutex::new(Some(done));
    let block = block2::RcBlock::new(move |granted: Bool| {
        if let Some(done) = done.lock().ok().and_then(|mut d| d.take()) {
            done(granted.as_bool());
        }
    });
    let service = CFString::from_static_str(service);
    unsafe { request(CFRetained::as_ptr(&service).as_ptr(), ptr::null(), &*block) };
    true
}

// ---------------------------------------------------------------------------
// Inputs

/// The Mac's input devices, in the order Core Audio has them: those with at
/// least one input channel, not hidden, and not a device Medio made itself.
pub fn list_inputs() -> Result<Vec<InputDevice>> {
    let devices: Vec<AudioObjectID> =
        unsafe { get_list(SYSTEM, kAudioHardwarePropertyDevices, "Listing microphones")? };
    let default = default_input();
    Ok(devices
        .into_iter()
        .filter_map(|device| {
            let uid = get_string(device, kAudioDevicePropertyDeviceUID, "Reading a microphone").ok()?;
            let hidden = unsafe { get::<u32>(device, kAudioDevicePropertyIsHidden, "Reading a microphone") }
                .is_ok_and(|h| h != 0);
            if uid.is_empty() || uid.starts_with(OWN_DEVICE) || hidden {
                return None;
            }
            let channels = input_streams(device).ok()?.iter().map(|(_, format)| format.mChannelsPerFrame).sum();
            if channels == 0 {
                return None;
            }
            let name = get_string(device, kAudioObjectPropertyName, "Reading a microphone").unwrap_or_default();
            let name = if name.is_empty() { uid.clone() } else { name };
            let transport = unsafe { get::<u32>(device, kAudioDevicePropertyTransportType, "Reading a microphone") };
            let bluetooth = transport
                .is_ok_and(|t| t == kAudioDeviceTransportTypeBluetooth || t == kAudioDeviceTransportTypeBluetoothLE);
            Some(InputDevice { uid, name, channels, default: Some(device) == default, bluetooth })
        })
        .collect())
}

/// The Mac's input in System Settings › Sound, if it has one.
fn default_input() -> Option<AudioObjectID> {
    unsafe { get::<AudioObjectID>(SYSTEM, kAudioHardwarePropertyDefaultInputDevice, "Finding the microphone") }
        .ok()
        .filter(|&device| device != 0)
}

/// A device's input streams and the format each hands its IO callback.
fn input_streams(device: AudioObjectID) -> Result<Vec<(AudioObjectID, AudioStreamBasicDescription)>> {
    let streams: Vec<AudioObjectID> = unsafe {
        get_list_in(device, scoped(kAudioDevicePropertyStreams, kAudioObjectPropertyScopeInput), "Reading a microphone")?
    };
    streams
        .into_iter()
        .map(|stream| {
            let format = unsafe { get(stream, kAudioStreamPropertyVirtualFormat, "Reading the microphone format")? };
            Ok((stream, format))
        })
        .collect()
}

/// The device a microphone target records: the one with `uid`, or the Mac's input now.
fn find_input(uid: Option<&str>) -> Result<AudioObjectID> {
    let missing = || Error::new("Finding the microphone", kAudioHardwareBadDeviceError);
    let Some(uid) = uid else { return default_input().ok_or_else(missing) };
    let devices: Vec<AudioObjectID> =
        unsafe { get_list(SYSTEM, kAudioHardwarePropertyDevices, "Listing microphones")? };
    devices
        .into_iter()
        .find(|&device| get_string(device, kAudioDevicePropertyDeviceUID, "Reading a microphone").is_ok_and(|u| u == uid))
        .ok_or_else(missing)
}

/// Whether a device is still connected.
fn alive(device: AudioObjectID) -> bool {
    unsafe { get::<u32>(device, kAudioDevicePropertyDeviceIsAlive, "Reading the microphone") }.is_ok_and(|a| a != 0)
}

// ---------------------------------------------------------------------------
// Files

fn client_format(sample_rate: f64, channels: u32) -> AudioStreamBasicDescription {
    AudioStreamBasicDescription {
        mSampleRate: sample_rate,
        mFormatID: kAudioFormatLinearPCM,
        mFormatFlags: kAudioFormatFlagsNativeFloatPacked,
        mBytesPerPacket: 4 * channels,
        mFramesPerPacket: 1,
        mBytesPerFrame: 4 * channels,
        mChannelsPerFrame: channels,
        mBitsPerChannel: 32,
        mReserved: 0,
    }
}

fn file_url(path: &Path) -> Result<Retained<NSURL>> {
    NSURL::from_file_path(path).ok_or(Error::new("Opening the file", -43))
}

fn as_cf_url(url: &NSURL) -> &CFURL {
    // NSURL and CFURL are toll-free bridged.
    unsafe { &*(url as *const NSURL as *const CFURL) }
}

struct FileWriter {
    file: ExtAudioFileRef,
    /// 1 when stereo is mixed down before it is written.
    channels: u32,
    mono: Vec<f32>,
}

// The file handle is only ever used by one thread at a time.
unsafe impl Send for FileWriter {}

impl FileWriter {
    /// A file for `settings`, fed stereo float at `source_rate`. ExtAudioFile
    /// resamples when the file's rate differs.
    fn create(path: &Path, settings: &AudioSettings, source_rate: f64) -> Result<Self> {
        let channels = settings.channels.count();
        let rate = settings.file_rate(source_rate);
        let (file_type, mut file_format) = match settings.format {
            Format::Aac => (
                kAudioFileM4AType,
                AudioStreamBasicDescription {
                    mSampleRate: rate,
                    mFormatID: kAudioFormatMPEG4AAC,
                    mChannelsPerFrame: channels,
                    ..zeroed_format()
                },
            ),
            Format::Alac => (
                kAudioFileM4AType,
                AudioStreamBasicDescription {
                    mSampleRate: rate,
                    mFormatID: kAudioFormatAppleLossless,
                    mFormatFlags: match settings.file_depth() {
                        Some(Depth::Bits16) => kAppleLosslessFormatFlag_16BitSourceData,
                        _ => kAppleLosslessFormatFlag_24BitSourceData,
                    },
                    mFramesPerPacket: 4096,
                    mChannelsPerFrame: channels,
                    ..zeroed_format()
                },
            ),
            Format::Wav => {
                let depth = settings.file_depth().unwrap_or_default();
                let bytes = depth.bits() / 8;
                let flags = if depth == Depth::Float32 {
                    kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked
                } else {
                    kAudioFormatFlagIsSignedInteger | kAudioFormatFlagIsPacked
                };
                (
                    kAudioFileWAVEType,
                    AudioStreamBasicDescription {
                        mSampleRate: rate,
                        mFormatID: kAudioFormatLinearPCM,
                        mFormatFlags: flags,
                        mBytesPerPacket: bytes * channels,
                        mFramesPerPacket: 1,
                        mBytesPerFrame: bytes * channels,
                        mChannelsPerFrame: channels,
                        mBitsPerChannel: depth.bits(),
                        mReserved: 0,
                    },
                )
            }
        };
        let url = file_url(path)?;
        let mut file: ExtAudioFileRef = ptr::null_mut();
        check(
            unsafe {
                ExtAudioFileCreateWithURL(
                    as_cf_url(&url),
                    file_type,
                    NonNull::from(&mut file_format),
                    ptr::null(),
                    // No EraseFile: a file already at the path makes this fail, never lost to it.
                    0,
                    NonNull::from(&mut file),
                )
            },
            "Creating the recording file",
        )?;
        let writer = Self { file, channels, mono: Vec::new() };
        let mut client = client_format(source_rate, channels);
        check(
            unsafe {
                ExtAudioFileSetProperty(
                    writer.file,
                    kExtAudioFileProperty_ClientDataFormat,
                    size_of::<AudioStreamBasicDescription>() as u32,
                    NonNull::from(&mut client).cast(),
                )
            },
            "Setting up the encoder",
        )?;
        if settings.format == Format::Aac {
            // Best effort: the encoder's default bit rate is acceptable.
            writer.set_bit_rate(settings.aac_bit_rate());
        }
        Ok(writer)
    }

    fn set_bit_rate(&self, bit_rate: u32) {
        unsafe {
            let mut converter: AudioConverterRef = ptr::null_mut();
            let mut size = size_of::<AudioConverterRef>() as u32;
            let status = ExtAudioFileGetProperty(
                self.file,
                kExtAudioFileProperty_AudioConverter,
                NonNull::from(&mut size),
                NonNull::from(&mut converter).cast(),
            );
            if status != 0 || converter.is_null() {
                return;
            }
            let rate = bit_rate;
            if AudioConverterSetProperty(converter, kAudioConverterEncodeBitRate, 4, NonNull::from(&rate).cast()) != 0 {
                return;
            }
            // A null config tells ExtAudioFile to re-read the converter's settings.
            let mut config: *const c_void = ptr::null();
            ExtAudioFileSetProperty(
                self.file,
                kExtAudioFileProperty_ConverterConfig,
                size_of::<*const c_void>() as u32,
                NonNull::from(&mut config).cast(),
            );
        }
    }

    /// Writes interleaved stereo, mixed to mono first when the file is mono.
    fn write(&mut self, interleaved: &mut [f32]) -> Result<()> {
        let frames = interleaved.len() / 2;
        if frames == 0 {
            return Ok(());
        }
        let data: &mut [f32] = if self.channels == 1 {
            self.mono.clear();
            self.mono.extend(interleaved.as_chunks::<2>().0.iter().map(|f| (f[0] + f[1]) * 0.5));
            &mut self.mono
        } else {
            interleaved
        };
        let mut list = AudioBufferList {
            mNumberBuffers: 1,
            mBuffers: [AudioBuffer {
                mNumberChannels: self.channels,
                mDataByteSize: (frames * 4 * self.channels as usize) as u32,
                mData: data.as_mut_ptr().cast(),
            }],
        };
        check(
            unsafe { ExtAudioFileWrite(self.file, frames as u32, NonNull::from(&mut list)) },
            "Writing audio",
        )
    }

    fn close(mut self) -> Result<()> {
        let file = std::mem::replace(&mut self.file, ptr::null_mut());
        check(unsafe { ExtAudioFileDispose(file) }, "Finishing the file")
    }
}

impl Drop for FileWriter {
    fn drop(&mut self) {
        if !self.file.is_null() {
            unsafe { ExtAudioFileDispose(self.file) };
        }
    }
}

fn zeroed_format() -> AudioStreamBasicDescription {
    AudioStreamBasicDescription {
        mSampleRate: 0.0,
        mFormatID: 0,
        mFormatFlags: 0,
        mBytesPerPacket: 0,
        mFramesPerPacket: 0,
        mBytesPerFrame: 0,
        mChannelsPerFrame: 0,
        mBitsPerChannel: 0,
        mReserved: 0,
    }
}

/// Reads an audio file's length and waveform peaks (for files whose
/// metadata was lost or that were dropped into the library).
pub fn analyze(path: &Path) -> Result<(f64, Vec<f32>)> {
    let url = file_url(path)?;
    let mut file: ExtAudioFileRef = ptr::null_mut();
    check(unsafe { ExtAudioFileOpenURL(as_cf_url(&url), NonNull::from(&mut file)) }, "Opening the file")?;
    let reader = FileWriter { file, channels: 2, mono: Vec::new() }; // disposes on drop
    let mut source = zeroed_format();
    let mut size = size_of::<AudioStreamBasicDescription>() as u32;
    check(
        unsafe {
            ExtAudioFileGetProperty(
                reader.file,
                kExtAudioFileProperty_FileDataFormat,
                NonNull::from(&mut size),
                NonNull::from(&mut source).cast(),
            )
        },
        "Reading the file format",
    )?;
    let sample_rate = if source.mSampleRate > 0.0 { source.mSampleRate } else { 48_000.0 };
    let mut client = client_format(sample_rate, 2);
    check(
        unsafe {
            ExtAudioFileSetProperty(
                reader.file,
                kExtAudioFileProperty_ClientDataFormat,
                size_of::<AudioStreamBasicDescription>() as u32,
                NonNull::from(&mut client).cast(),
            )
        },
        "Setting up the decoder",
    )?;
    let mut length: i64 = 0;
    let mut size = size_of::<i64>() as u32;
    unsafe {
        ExtAudioFileGetProperty(
            reader.file,
            kExtAudioFileProperty_FileLengthFrames,
            NonNull::from(&mut size),
            NonNull::from(&mut length).cast(),
        )
    };
    let mut peaks = Vec::new();
    let mut accumulator = PeakAccumulator::new(sample_rate);
    let mut buffer = vec![0f32; 8192 * 2];
    let mut total: u64 = 0;
    loop {
        let mut frames: u32 = 8192;
        let mut list = AudioBufferList {
            mNumberBuffers: 1,
            mBuffers: [AudioBuffer {
                mNumberChannels: 2,
                mDataByteSize: (buffer.len() * 4) as u32,
                mData: buffer.as_mut_ptr().cast(),
            }],
        };
        check(
            unsafe { ExtAudioFileRead(reader.file, NonNull::from(&mut frames), NonNull::from(&mut list)) },
            "Reading audio",
        )?;
        if frames == 0 {
            break;
        }
        total += frames as u64;
        accumulator.push_stereo(&buffer[..frames as usize * 2], &mut peaks);
    }
    accumulator.finish(&mut peaks);
    let frames = if length > 0 { length as u64 } else { total };
    Ok((frames as f64 / sample_rate, peaks))
}

// ---------------------------------------------------------------------------
// Capture

/// What the IO callback owns. Lives in a Box whose pointer is the IOProc's
/// client data; freed only after the IOProc is destroyed.
struct Feed {
    producer: rtrb::Producer<f32>,
    meters: Arc<Meters>,
}

#[derive(Default)]
struct Meters {
    callbacks: AtomicU64,
    dropped: AtomicU64,
    frames: AtomicU64,
    /// Loudest sample per channel since the interface last looked (f32 bits;
    /// non-negative floats order like their bits).
    peak: [AtomicU32; 2],
    heard: AtomicBool,
    peaks: Mutex<Vec<f32>>,
    error: Mutex<Option<Error>>,
}

unsafe extern "C-unwind" fn io_proc(
    _device: AudioObjectID,
    _now: NonNull<AudioTimeStamp>,
    input: NonNull<AudioBufferList>,
    _input_time: NonNull<AudioTimeStamp>,
    _output: NonNull<AudioBufferList>,
    _output_time: NonNull<AudioTimeStamp>,
    client: *mut c_void,
) -> i32 {
    // Real-time thread: no locks, no allocation.
    let feed = unsafe { &mut *(client as *mut Feed) };
    feed.meters.callbacks.fetch_add(1, Ordering::Relaxed);
    let list = unsafe { input.as_ref() };
    let buffers: &[AudioBuffer] =
        unsafe { std::slice::from_raw_parts(list.mBuffers.as_ptr(), list.mNumberBuffers as usize) };
    let samples = |buffer: &AudioBuffer| -> &[f32] {
        if buffer.mData.is_null() {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(buffer.mData as *const f32, buffer.mDataByteSize as usize / 4) }
        }
    };
    // The first two channels, wherever they are: in one interleaved buffer (a tap, most
    // microphones and interfaces) or a buffer each. A device's only channel is heard on both sides.
    let channel = |mut n: usize| -> Option<(&[f32], usize, usize)> {
        for buffer in buffers {
            let channels = buffer.mNumberChannels as usize;
            if n < channels {
                return Some((samples(buffer), n, channels));
            }
            n -= channels;
        }
        None
    };
    let Some(left) = channel(0) else { return 0 };
    let right = channel(1).unwrap_or(left);
    let frames = (left.0.len() / left.2).min(right.0.len() / right.2);
    push(feed, frames, |frame, side| {
        let (data, at, stride) = if side == 0 { left } else { right };
        data[frame * stride + at]
    });
    0
}

fn push(feed: &mut Feed, frames: usize, sample: impl Fn(usize, usize) -> f32) {
    let wanted = frames * 2;
    if wanted == 0 {
        return;
    }
    match feed.producer.write_chunk_uninit(wanted) {
        Ok(chunk) => {
            chunk.fill_from_iter((0..wanted).map(|i| sample(i / 2, i % 2)));
        }
        Err(_) => {
            feed.meters.dropped.fetch_add(frames as u64, Ordering::Relaxed);
        }
    }
}

/// HAL objects, torn down in reverse order of creation.
#[derive(Default)]
struct Hal {
    tap: AudioObjectID,
    device: AudioObjectID,
    /// The device is the one Medio made around its tap, gone with it: a microphone is only let go.
    aggregate: bool,
    proc_id: AudioDeviceIOProcID,
    running: bool,
    feed: *mut Feed,
}

impl Hal {
    fn shutdown(&mut self) {
        unsafe {
            if self.running {
                AudioDeviceStop(self.device, self.proc_id);
                self.running = false;
            }
            if self.proc_id.is_some() {
                AudioDeviceDestroyIOProcID(self.device, self.proc_id);
                self.proc_id = None;
            }
            if self.device != 0 && self.aggregate {
                AudioHardwareDestroyAggregateDevice(self.device);
            }
            self.device = 0;
            if self.tap != 0 {
                AudioHardwareDestroyProcessTap(self.tap);
                self.tap = 0;
            }
            if !self.feed.is_null() {
                drop(Box::from_raw(self.feed));
                self.feed = ptr::null_mut();
            }
        }
    }
}

impl Drop for Hal {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn describe(target: &Target, objects: &[AudioObjectID], uuid: Option<&str>) -> Retained<CATapDescription> {
    let numbers: Vec<Retained<NSNumber>> = objects.iter().map(|&o| NSNumber::numberWithUnsignedInt(o)).collect();
    let processes = NSArray::from_retained_slice(&numbers);
    unsafe {
        let description = match target {
            Target::EntireMac => {
                CATapDescription::initStereoGlobalTapButExcludeProcesses(CATapDescription::alloc(), &processes)
            }
            Target::Apps(_) | Target::Microphone(_) => {
                CATapDescription::initStereoMixdownOfProcesses(CATapDescription::alloc(), &processes)
            }
        };
        description.setName(&NSString::from_str("Medio"));
        description.setPrivate(true);
        description.setMuteBehavior(CATapMuteBehavior::Unmuted);
        if let Some(uuid) = uuid.and_then(|u| NSUUID::initWithUUIDString(NSUUID::alloc(), &NSString::from_str(u))) {
            description.setUUID(&uuid);
        }
        description
    }
}

fn create_device(tap_uid: &str) -> Result<AudioObjectID> {
    let tap = NSMutableDictionary::<NSString, AnyObject>::new();
    tap.insert(&*ns_key(kAudioSubTapUIDKey), &*NSString::from_str(tap_uid));
    tap.insert(&*ns_key(kAudioSubTapDriftCompensationKey), &*NSNumber::numberWithBool(true));
    let taps = NSArray::from_retained_slice(&[tap]);
    let no_devices = NSArray::<AnyObject>::new();
    let uid = NSString::from_str(&format!("{OWN_DEVICE}{}", NSUUID::UUID().UUIDString()));

    // Tap only, no output sub-device: opening a Bluetooth headset as a
    // sub-device would drop it into call quality.
    let description = NSMutableDictionary::<NSString, AnyObject>::new();
    description.insert(&*ns_key(kAudioAggregateDeviceNameKey), &*NSString::from_str("Medio Recorder"));
    description.insert(&*ns_key(kAudioAggregateDeviceUIDKey), &*uid);
    description.insert(&*ns_key(kAudioAggregateDeviceIsPrivateKey), &*NSNumber::numberWithBool(true));
    description.insert(&*ns_key(kAudioAggregateDeviceIsStackedKey), &*NSNumber::numberWithBool(false));
    description.insert(&*ns_key(kAudioAggregateDeviceTapAutoStartKey), &*NSNumber::numberWithBool(true));
    description.insert(&*ns_key(kAudioAggregateDeviceSubDeviceListKey), &*no_devices);
    description.insert(&*ns_key(kAudioAggregateDeviceTapListKey), &*taps);

    // NSDictionary and CFDictionary are toll-free bridged.
    let cf = unsafe { &*(Retained::as_ptr(&description) as *const CFDictionary) };
    let mut device: AudioObjectID = 0;
    check(
        unsafe { AudioHardwareCreateAggregateDevice(cf, NonNull::from(&mut device)) },
        "Creating the recording device",
    )?;
    Ok(device)
}

/// Snapshot of a running capture.
#[derive(Debug, Clone, Copy, Default)]
pub struct Levels {
    /// Loudest sample per channel since the last call (linear, 0..1).
    pub peak: [f32; 2],
    pub seconds: f64,
    pub heard_signal: bool,
    /// The device has delivered at least one buffer.
    pub flowing: bool,
    pub dropped_frames: u64,
}

/// A recording in progress. Dropping it stops and finalizes the file.
pub struct Capture {
    hal: Hal,
    meters: Arc<Meters>,
    stop: Arc<AtomicBool>,
    writer: Option<JoinHandle<Result<()>>>,
    sample_rate: f64,
    file_rate: f64,
    path: PathBuf,
    started: Instant,
}

// The HAL ids are plain integers; the feed pointer is touched only by the
// IO thread and by `Hal::shutdown` after the IOProc is gone.
unsafe impl Send for Capture {}

/// Whether the IO callback can read a format: 32-bit float, which taps and
/// nearly every input device hand it.
fn is_float(format: &AudioStreamBasicDescription) -> bool {
    format.mFormatID == kAudioFormatLinearPCM
        && format.mBitsPerChannel == 32
        && format.mFormatFlags & kAudioFormatFlagIsFloat != 0
}

/// Makes the tap for an entire-Mac or apps target and the device around it, returning the
/// rate it delivers at and what keeps it pointed at its apps.
fn open_tap(hal: &mut Hal, target: &Target) -> Result<(f64, Watch)> {
    let objects = tap_objects(target)?;
    let description = describe(target, &objects, None);
    check(unsafe { AudioHardwareCreateProcessTap(Some(&description), &mut hal.tap) }, "Creating the audio tap")?;
    let tap_uid = get_string(hal.tap, kAudioTapPropertyUID, "Reading the tap")?;
    let format: AudioStreamBasicDescription = unsafe { get(hal.tap, kAudioTapPropertyFormat, "Reading the tap format")? };
    if !is_float(&format) {
        return Err(Error::new("Reading the tap format", -50));
    }
    let sample_rate = if format.mSampleRate > 0.0 { format.mSampleRate } else { 48_000.0 };
    hal.device = create_device(&tap_uid)?;
    hal.aggregate = true;
    let follow = Follow { target: target.clone(), tap: hal.tap, uuid: tap_uid, objects };
    Ok((sample_rate, Watch::Tap(follow)))
}

/// Finds a microphone target's device, returning the rate it delivers at.
fn open_input(hal: &mut Hal, uid: Option<&str>) -> Result<(f64, Watch)> {
    let device = find_input(uid)?;
    let streams = input_streams(device)?;
    let Some((_, first)) = streams.first() else {
        return Err(Error::new("Finding the microphone", kAudioHardwareBadDeviceError));
    };
    if !streams.iter().all(|(_, format)| is_float(format)) {
        return Err(Error::new("Reading the microphone format", -50));
    }
    let nominal = unsafe { get::<f64>(device, kAudioDevicePropertyNominalSampleRate, "Reading the microphone format") };
    let sample_rate = match first.mSampleRate {
        rate if rate > 0.0 => rate,
        _ => nominal.ok().filter(|&rate| rate > 0.0).unwrap_or(48_000.0),
    };
    hal.device = device;
    Ok((sample_rate, Watch::Device(device)))
}

impl Capture {
    pub fn start(options: CaptureOptions) -> Result<Capture> {
        let mut hal = Hal::default();
        let (sample_rate, watch) = match &options.target {
            Target::Microphone(uid) => open_input(&mut hal, uid.as_deref())?,
            target => open_tap(&mut hal, target)?,
        };

        let file = FileWriter::create(&options.path, &options.audio, sample_rate)?;
        let file_rate = options.audio.file_rate(sample_rate);
        let (producer, consumer) = rtrb::RingBuffer::new((sample_rate * 2.0 * RING_SECONDS) as usize);
        let meters = Arc::new(Meters::default());
        hal.feed = Box::into_raw(Box::new(Feed { producer, meters: meters.clone() }));
        check(
            unsafe {
                AudioDeviceCreateIOProcID(hal.device, Some(io_proc), hal.feed.cast(), NonNull::from(&mut hal.proc_id))
            },
            "Connecting to the recording device",
        )?;

        let stop = Arc::new(AtomicBool::new(false));
        let writer = {
            let (meters, stop) = (meters.clone(), stop.clone());
            std::thread::Builder::new()
                .name("medio-writer".into())
                .spawn(move || write_loop(consumer, file, sample_rate, &meters, &stop, watch))
                .map_err(|_| Error::new("Starting the writer", -1))?
        };
        let mut capture = Capture {
            hal,
            meters,
            stop,
            writer: Some(writer),
            sample_rate,
            file_rate,
            path: options.path,
            started: Instant::now(),
        };
        check(unsafe { AudioDeviceStart(capture.hal.device, capture.hal.proc_id) }, "Starting the recording")?;
        capture.hal.running = true;
        capture.started = Instant::now();
        Ok(capture)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The rate the Mac plays at, which the tap delivers, or the microphone's.
    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    /// The rate the file is written at.
    pub fn file_rate(&self) -> f64 {
        self.file_rate
    }

    /// Wall-clock time since the device started.
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// Takes the meter peaks accumulated since the last call.
    pub fn levels(&self) -> Levels {
        let take = |i: usize| f32::from_bits(self.meters.peak[i].swap(0, Ordering::AcqRel));
        Levels {
            peak: [take(0), take(1)],
            seconds: self.meters.frames.load(Ordering::Acquire) as f64 / self.sample_rate,
            heard_signal: self.meters.heard.load(Ordering::Acquire),
            flowing: self.meters.callbacks.load(Ordering::Acquire) > 0,
            dropped_frames: self.meters.dropped.load(Ordering::Acquire),
        }
    }

    /// Appends the waveform peaks recorded after the first `from`.
    pub fn peaks_since(&self, from: usize, out: &mut Vec<f32>) {
        if let Ok(peaks) = self.meters.peaks.lock()
            && from < peaks.len() {
                out.extend_from_slice(&peaks[from..]);
            }
    }

    /// The first write or encode error, if the writer has stopped early.
    pub fn error(&self) -> Option<Error> {
        self.meters.error.lock().ok().and_then(|e| e.clone())
    }

    /// Stops the device, drains what is buffered and finalizes the file.
    pub fn stop(mut self) -> Result<Finished> {
        self.finish()
    }

    fn finish(&mut self) -> Result<Finished> {
        self.hal.shutdown();
        self.stop.store(true, Ordering::Release);
        let result = match self.writer.take() {
            Some(writer) => writer.join().unwrap_or(Err(Error::new("Finishing the file", -1))),
            None => Ok(()),
        };
        result?;
        let frames = self.meters.frames.load(Ordering::Acquire);
        Ok(Finished {
            path: self.path.clone(),
            seconds: frames as f64 / self.sample_rate,
            sample_rate: self.file_rate,
            peaks: self.meters.peaks.lock().map(|p| p.clone()).unwrap_or_default(),
            heard_signal: self.meters.heard.load(Ordering::Acquire),
            dropped_frames: self.meters.dropped.load(Ordering::Acquire),
        })
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        if self.writer.is_some() {
            let _ = self.finish();
        }
    }
}

/// A microphone heard without recording it, for its levels before a take: nothing is written.
/// macOS shows its microphone indicator while one runs. Dropping it lets the device go.
pub struct Monitor {
    hal: Hal,
    meters: Arc<Meters>,
    stop: Arc<AtomicBool>,
    reader: Option<JoinHandle<()>>,
    sample_rate: f64,
}

// As for `Capture`: the feed pointer is touched only by the IO thread and by `Hal::shutdown`.
unsafe impl Send for Monitor {}

impl Monitor {
    /// Starts hearing the input with `uid`, or the Mac's input now.
    pub fn start(uid: Option<&str>) -> Result<Monitor> {
        let mut hal = Hal::default();
        let (sample_rate, _) = open_input(&mut hal, uid)?;
        let device = hal.device;
        // A second's room: nothing waits on a disk here.
        let (producer, consumer) = rtrb::RingBuffer::new((sample_rate * 2.0) as usize);
        let meters = Arc::new(Meters::default());
        hal.feed = Box::into_raw(Box::new(Feed { producer, meters: meters.clone() }));
        check(
            unsafe {
                AudioDeviceCreateIOProcID(hal.device, Some(io_proc), hal.feed.cast(), NonNull::from(&mut hal.proc_id))
            },
            "Connecting to the microphone",
        )?;
        let stop = Arc::new(AtomicBool::new(false));
        let reader = {
            let (meters, stop) = (meters.clone(), stop.clone());
            std::thread::Builder::new()
                .name("medio-listen".into())
                .spawn(move || listen_loop(consumer, sample_rate, &meters, &stop, device))
                .map_err(|_| Error::new("Starting the meter", -1))?
        };
        let mut monitor = Monitor { hal, meters, stop, reader: Some(reader), sample_rate };
        check(unsafe { AudioDeviceStart(monitor.hal.device, monitor.hal.proc_id) }, "Hearing the microphone")?;
        monitor.hal.running = true;
        Ok(monitor)
    }

    /// The meter peaks since the last call, and how much has been heard.
    pub fn levels(&self) -> Levels {
        let take = |i: usize| f32::from_bits(self.meters.peak[i].swap(0, Ordering::AcqRel));
        Levels {
            peak: [take(0), take(1)],
            seconds: self.meters.frames.load(Ordering::Acquire) as f64 / self.sample_rate,
            heard_signal: self.meters.heard.load(Ordering::Acquire),
            flowing: self.meters.callbacks.load(Ordering::Acquire) > 0,
            dropped_frames: self.meters.dropped.load(Ordering::Acquire),
        }
    }

    /// Moves the waveform peaks heard since the last call onto `out`, one per
    /// 1/[`PEAKS_PER_SECOND`](crate::PEAKS_PER_SECOND) s: none are kept, however long it runs.
    pub fn take_peaks(&self, out: &mut Vec<f32>) {
        if let Ok(mut peaks) = self.meters.peaks.lock() {
            out.append(&mut peaks);
        }
    }

    /// Why it stopped hearing the microphone: unplugged, usually.
    pub fn error(&self) -> Option<Error> {
        self.meters.error.lock().ok().and_then(|e| e.clone())
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.hal.shutdown();
        self.stop.store(true, Ordering::Release);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// [`write_loop`] without a file: measures what the microphone hears until stopped or unplugged.
fn listen_loop(mut consumer: rtrb::Consumer<f32>, sample_rate: f64, meters: &Meters, stop: &AtomicBool, device: AudioObjectID) {
    let mut scratch: Vec<f32> = Vec::new();
    let mut accumulator = PeakAccumulator::new(sample_rate);
    let mut new_peaks = Vec::new();
    let mut last_look = Instant::now();
    while !stop.load(Ordering::Acquire) {
        let available = consumer.slots() & !1;
        if available > 0 {
            let chunk = consumer.read_chunk(available).expect("slots were counted");
            let (first, second) = chunk.as_slices();
            scratch.clear();
            scratch.extend_from_slice(first);
            scratch.extend_from_slice(second);
            chunk.commit_all();
            measure(&scratch, meters, &mut accumulator, &mut new_peaks);
            meters.frames.fetch_add((scratch.len() / 2) as u64, Ordering::AcqRel);
        }
        if last_look.elapsed() >= FOLLOW_EVERY {
            if !alive(device) {
                if let Ok(mut slot) = meters.error.lock() {
                    slot.get_or_insert(Error::new("Hearing the microphone", kAudioHardwareBadDeviceError));
                }
                return;
            }
            last_look = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(8));
    }
}

/// What the writer looks after as it runs.
enum Watch {
    Tap(Follow),
    /// A microphone, which may be unplugged mid-take: its callbacks just stop.
    Device(AudioObjectID),
}

/// Keeps an app tap pointed at the app's current processes.
struct Follow {
    target: Target,
    tap: AudioObjectID,
    uuid: String,
    objects: Vec<AudioObjectID>,
}

impl Follow {
    fn refresh(&mut self) {
        let Ok(objects) = tap_objects(&self.target) else { return };
        if objects == self.objects {
            return;
        }
        let description = describe(&self.target, &objects, Some(&self.uuid));
        let pointer: *const CATapDescription = Retained::as_ptr(&description);
        let mut addr = address(kAudioTapPropertyDescription);
        let status = unsafe {
            AudioObjectSetPropertyData(
                self.tap,
                NonNull::from(&mut addr),
                0,
                ptr::null(),
                size_of::<*const CATapDescription>() as u32,
                NonNull::from(&pointer).cast(),
            )
        };
        if status == 0 {
            self.objects = objects;
        }
    }
}

/// Takes in a stretch of interleaved stereo for the interface: each channel's loudest sample for
/// the meters, whether anything was heard, and the waveform's peaks.
fn measure(samples: &[f32], meters: &Meters, accumulator: &mut PeakAccumulator, new_peaks: &mut Vec<f32>) {
    let mut peak = [0f32; 2];
    for frame in samples.as_chunks::<2>().0 {
        peak[0] = peak[0].max(frame[0].abs());
        peak[1] = peak[1].max(frame[1].abs());
    }
    for (slot, value) in meters.peak.iter().zip(peak) {
        slot.fetch_max(value.min(1.0).to_bits(), Ordering::AcqRel);
    }
    if peak[0].max(peak[1]) > 1.0e-6 {
        meters.heard.store(true, Ordering::Release);
    }
    accumulator.push_stereo(samples, new_peaks);
    if !new_peaks.is_empty() {
        if let Ok(mut peaks) = meters.peaks.lock() {
            peaks.append(new_peaks);
        }
        new_peaks.clear();
    }
}

fn write_loop(
    mut consumer: rtrb::Consumer<f32>,
    mut file: FileWriter,
    sample_rate: f64,
    meters: &Meters,
    stop: &AtomicBool,
    mut watch: Watch,
) -> Result<()> {
    const CHUNK: usize = 8192 * 2;
    let mut scratch: Vec<f32> = Vec::with_capacity(CHUNK);
    let mut accumulator = PeakAccumulator::new(sample_rate);
    let mut new_peaks = Vec::new();
    let mut last_follow = Instant::now();
    let fail = |error: Error| {
        if let Ok(mut slot) = meters.error.lock() {
            slot.get_or_insert(error.clone());
        }
        error
    };
    loop {
        let available = consumer.slots() & !1;
        if available > 0 {
            let chunk = consumer.read_chunk(available.min(CHUNK)).expect("slots were counted");
            let (first, second) = chunk.as_slices();
            scratch.clear();
            scratch.extend_from_slice(first);
            scratch.extend_from_slice(second);
            chunk.commit_all();

            measure(&scratch, meters, &mut accumulator, &mut new_peaks);
            file.write(&mut scratch).map_err(fail)?;
            meters.frames.fetch_add((scratch.len() / 2) as u64, Ordering::AcqRel);
            continue;
        }
        if stop.load(Ordering::Acquire) {
            break;
        }
        if last_follow.elapsed() >= FOLLOW_EVERY {
            match &mut watch {
                Watch::Tap(follow) => follow.refresh(),
                Watch::Device(device) => {
                    if !alive(*device) {
                        // What came before is kept: the file is finished as Stop would.
                        fail(Error::new("Hearing the microphone", kAudioHardwareBadDeviceError));
                        break;
                    }
                }
            }
            last_follow = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    accumulator.finish(&mut new_peaks);
    if let Ok(mut peaks) = meters.peaks.lock() {
        peaks.append(&mut new_peaks);
    }
    file.close().map_err(fail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_fold_into_the_outermost_app() {
        let path = Path::new(
            "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Helpers/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper",
        );
        assert_eq!(outermost_app(path), Some(PathBuf::from("/Applications/Google Chrome.app")));
        assert_eq!(outermost_app(Path::new("/usr/sbin/coreaudiod")), None);
    }

    #[test]
    fn listing_apps_works_without_permission() {
        // Enumerating process objects needs no TCC grant.
        let apps = list_apps().expect("list apps");
        assert!(apps.iter().all(|app| !app.name.is_empty()));
    }

    #[test]
    fn listing_inputs_works_without_permission() {
        // Listing devices needs no microphone grant; a Mac without one lists none.
        let inputs = list_inputs().expect("list inputs");
        assert!(inputs.iter().all(|input| !input.uid.starts_with(OWN_DEVICE) && input.channels > 0));
        assert!(inputs.iter().filter(|input| input.default).count() <= 1);
    }

    #[test]
    fn analyze_reads_a_generated_file() {
        use crate::Channels;
        let dir = std::env::temp_dir().join(format!("medio-tap-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut cases = Vec::new();
        for format in Format::ALL {
            for depth in Depth::ALL.into_iter().filter(|d| format == Format::Aac || d.fits(format)) {
                for channels in [Channels::Stereo, Channels::Mono] {
                    for rate in [None, Some(44_100), Some(96_000)] {
                        cases.push(AudioSettings { format, kbps: 192, depth, rate, channels });
                    }
                }
            }
        }
        for (i, settings) in cases.iter().enumerate() {
            let path = dir.join(format!("tone-{i}.{}", settings.format.extension()));
            let mut writer = FileWriter::create(&path, settings, 48_000.0).expect("create");
            // The file the writer makes as it starts is the one it finishes: the app holds it
            // from the start, and knows the take's file by it.
            let made = std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&path).expect("made at create"));
            let mut samples: Vec<f32> = (0..48_000)
                .flat_map(|i| {
                    let s = (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5;
                    [s, s]
                })
                .collect();
            writer.write(&mut samples).expect("write");
            writer.close().expect("close");
            assert_eq!(std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&path).unwrap()), made, "{settings:?}: the file was replaced as it finished");
            let (seconds, peaks) = analyze(&path).expect("analyze");
            assert!((seconds - 1.0).abs() < 0.05, "{settings:?}: {seconds}");
            let loudest = peaks.iter().copied().fold(0.0, f32::max);
            assert!((loudest - 0.5).abs() < 0.05, "{settings:?}: {loudest}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
