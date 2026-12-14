//! What this phone's encoders can do, asked at run time and never assumed.
//!
//! On Android 16 (API 36) and later the codec store answers: every encoder of a media type, hardware or software, its
//! sizes, alignment, frame rates, bitrates and bitrate modes, and whether an exact size and rate is supported. Before
//! that the NDK has no codec list: the encoder for the type is created and configured at a few sizes, and what
//! configures is what is offered. Either way the colour formats an encoder takes from a buffer are found by configuring
//! it (the NDK lists none): NV12 first, then I420; an encoder that takes neither is not offered, with the reason.

use std::ffi::{c_char, c_int, c_void, CStr};

use ndk_sys as sys;
use styk_services::video::{BitrateModes, CodecLimits};

use super::media::{self, key, optional_fn, Codec, Format};
use crate::video::yuv::Layout;

/// The kind of a codec in the store (`AMediaCodecType`).
const HARDWARE_ACCELERATED: i32 = 2;

#[repr(C)]
#[derive(Default)]
struct IntRange {
    lower: i32,
    upper: i32,
}

type Info = *const c_void;

optional_fn!(AMediaCodecStore_findNextEncoderForFormat: fn(*const sys::AMediaFormat, *mut Info) -> sys::media_status_t);
optional_fn!(AMediaCodecStore_getCodecInfo: fn(*const c_char, *mut Info) -> sys::media_status_t);
optional_fn!(AMediaCodecInfo_getCanonicalName: fn(Info) -> *const c_char);
optional_fn!(AMediaCodecInfo_getMediaCodecInfoType: fn(Info) -> i32);
optional_fn!(AMediaCodecInfo_getVideoCapabilities: fn(Info, *mut *const c_void) -> sys::media_status_t);
optional_fn!(AMediaCodecInfo_getEncoderCapabilities: fn(Info, *mut *const c_void) -> sys::media_status_t);
optional_fn!(ACodecVideoCapabilities_getSupportedWidths: fn(*const c_void, *mut IntRange) -> sys::media_status_t);
optional_fn!(ACodecVideoCapabilities_getSupportedHeights: fn(*const c_void, *mut IntRange) -> sys::media_status_t);
optional_fn!(ACodecVideoCapabilities_getWidthAlignment: fn(*const c_void) -> i32);
optional_fn!(ACodecVideoCapabilities_getHeightAlignment: fn(*const c_void) -> i32);
optional_fn!(ACodecVideoCapabilities_getSupportedFrameRates: fn(*const c_void, *mut IntRange) -> sys::media_status_t);
optional_fn!(ACodecVideoCapabilities_getBitrateRange: fn(*const c_void, *mut IntRange) -> sys::media_status_t);
optional_fn!(ACodecVideoCapabilities_isSizeSupported: fn(*const c_void, i32, i32) -> i32);
optional_fn!(ACodecVideoCapabilities_areSizeAndRateSupported: fn(*const c_void, i32, i32, f64) -> i32);
optional_fn!(ACodecEncoderCapabilities_isBitrateModeSupported: fn(*const c_void, i32) -> i32);

unsafe extern "C" {
    fn __system_property_get(name: *const c_char, value: *mut c_char) -> c_int;
}

/// A system property (`ro.build.version.sdk`), or empty.
pub fn property(name: &CStr) -> String {
    let mut value = [0 as c_char; 92];
    // SAFETY: the buffer is PROP_VALUE_MAX (92) bytes, as the call requires.
    let length = unsafe { __system_property_get(name.as_ptr(), value.as_mut_ptr()) };
    if length <= 0 {
        return String::new();
    }
    // SAFETY: NUL-terminated by the call.
    unsafe { CStr::from_ptr(value.as_ptr()) }.to_string_lossy().into_owned()
}

/// The phone's API level and model, for the capabilities' version line and reports.
pub fn device() -> String {
    format!("Android API {} ({}, {})", property(c"ro.build.version.sdk"), property(c"ro.product.model"), property(c"ro.soc.model"))
}

/// One encoder this phone has for a media type, and what it takes.
#[derive(Clone, Debug)]
pub struct Found {
    pub limits: CodecLimits,
    /// Where the limits came from: the codec store, or configuring the encoder.
    pub from_store: bool,
}

/// Whether the codec store (Android 16 and later) is there.
pub fn store() -> bool {
    AMediaCodecStore_findNextEncoderForFormat().is_some() && ACodecVideoCapabilities_getSupportedWidths().is_some()
}

/// Every encoder the store lists for `media_type`, with its limits, hardware first.
fn listed(media_type: &str) -> Vec<CodecLimits> {
    let Some(next) = AMediaCodecStore_findNextEncoderForFormat() else { return Vec::new() };
    let mut format = Format::new();
    format.set_str(key::MIME, media_type);
    let mut found = Vec::new();
    let mut info: Info = std::ptr::null();
    // SAFETY: the store's iteration contract: start from null, pass the last value back, stop at a refusal.
    while unsafe { next(format.as_ptr(), &mut info) } == sys::media_status_t::AMEDIA_OK && !info.is_null() {
        if let Some(limits) = unsafe { limits_of(info) } {
            found.push(limits);
        }
        if found.len() > 32 {
            break;
        }
    }
    found.sort_by_key(|limits| !limits.hardware);
    found
}

/// The limits the store gives for `info`.
///
/// # Safety
/// `info` is a codec info of the store (owned by the framework, never freed).
unsafe fn limits_of(info: Info) -> Option<CodecLimits> {
    unsafe {
        let name = AMediaCodecInfo_getCanonicalName()?(info);
        if name.is_null() {
            return None;
        }
        let name = CStr::from_ptr(name).to_string_lossy().into_owned();
        let hardware = AMediaCodecInfo_getMediaCodecInfoType().is_some_and(|kind| kind(info) == HARDWARE_ACCELERATED);
        let mut video: *const c_void = std::ptr::null();
        if AMediaCodecInfo_getVideoCapabilities()?(info, &mut video) != sys::media_status_t::AMEDIA_OK || video.is_null() {
            return None;
        }
        let range = |get: Option<unsafe extern "C" fn(*const c_void, *mut IntRange) -> sys::media_status_t>| {
            let mut range = IntRange::default();
            get.filter(|get| get(video, &mut range) == sys::media_status_t::AMEDIA_OK).map(|_| (range.lower, range.upper))
        };
        let widths = range(ACodecVideoCapabilities_getSupportedWidths())?;
        let heights = range(ACodecVideoCapabilities_getSupportedHeights())?;
        let rates = range(ACodecVideoCapabilities_getSupportedFrameRates()).unwrap_or((1, 1000));
        let bitrates = range(ACodecVideoCapabilities_getBitrateRange()).unwrap_or((1, i32::MAX));
        let align = |get: Option<unsafe extern "C" fn(*const c_void) -> i32>| get.map_or(2, |get| get(video).max(1) as u32);
        let (wa, ha) = (align(ACodecVideoCapabilities_getWidthAlignment()), align(ACodecVideoCapabilities_getHeightAlignment()));
        let mut modes = BitrateModes::default();
        let mut encoder: *const c_void = std::ptr::null();
        if let (Some(get), Some(supported)) = (AMediaCodecInfo_getEncoderCapabilities(), ACodecEncoderCapabilities_isBitrateModeSupported())
            && get(info, &mut encoder) == sys::media_status_t::AMEDIA_OK
            && !encoder.is_null()
        {
            modes = BitrateModes { variable: supported(encoder, media::BITRATE_MODE_VBR) != 0, constant: supported(encoder, media::BITRATE_MODE_CBR) != 0, quality: supported(encoder, media::BITRATE_MODE_CQ) != 0 };
        }
        // The largest size in both directions is not always supported (an area limit): then the largest common size
        // that is, in either orientation, bounds the pixels.
        let max_pixels = ACodecVideoCapabilities_isSizeSupported().and_then(|supported| {
            if supported(video, widths.1, heights.1) != 0 {
                return None;
            }
            [(7680, 4320), (3840, 2160), (2560, 1440), (1920, 1080), (1280, 720), (640, 360)]
                .into_iter()
                .find(|&(w, h)| supported(video, w, h) != 0 || supported(video, h, w) != 0)
                .map(|(w, h)| w as u64 * h as u64)
        });
        Some(CodecLimits {
            encoder: name,
            hardware,
            widths: (widths.0.max(1) as u32, widths.1.max(1) as u32),
            heights: (heights.0.max(1) as u32, heights.1.max(1) as u32),
            alignment: (wa.max(2), ha.max(2)),
            max_pixels,
            frame_rates: (rates.0.max(1) as f64, rates.1.max(1) as f64),
            bitrates: (bitrates.0.max(1) as u64, bitrates.1.max(1) as u64),
            bitrate_modes: modes,
            color_formats: Vec::new(),
        })
    }
}

/// Whether the encoder named `name` takes `width` by `height` at `fps` exactly, where the store can say (Android 16 and
/// later); `None` otherwise (configuring it decides).
pub fn takes(name: &str, width: u32, height: u32, fps: f64) -> Option<bool> {
    let (get, video_of, check) = (AMediaCodecStore_getCodecInfo()?, AMediaCodecInfo_getVideoCapabilities()?, ACodecVideoCapabilities_areSizeAndRateSupported()?);
    let name = std::ffi::CString::new(name).ok()?;
    let mut info: Info = std::ptr::null();
    let mut video: *const c_void = std::ptr::null();
    // SAFETY: the store's documented calls with valid out-pointers; infos are owned by the framework.
    unsafe {
        if get(name.as_ptr(), &mut info) != sys::media_status_t::AMEDIA_OK || info.is_null() || video_of(info, &mut video) != sys::media_status_t::AMEDIA_OK || video.is_null() {
            return None;
        }
        Some(check(video, width as i32, height as i32, fps) != 0)
    }
}

/// A video format for configuring `media_type` at `width` by `height`.
pub fn video_format(media_type: &str, width: u32, height: u32, color_format: i32, fps: f64, bitrate: u64, mode: Option<i32>) -> Format {
    let mut format = Format::new();
    format.set_str(key::MIME, media_type);
    format.set_i32(key::WIDTH, width as i32);
    format.set_i32(key::HEIGHT, height as i32);
    format.set_i32(key::COLOR_FORMAT, color_format);
    format.set_i32(key::BIT_RATE, bitrate.min(i32::MAX as u64) as i32);
    if let Some(mode) = mode {
        format.set_i32(key::BITRATE_MODE, mode);
    }
    // An integral rate as an integer: some encoders read only that.
    if fps.fract() == 0.0 { format.set_i32(key::FRAME_RATE, fps as i32) } else { format.set_f32(key::FRAME_RATE, fps as f32) }
    format.set_i32(key::I_FRAME_INTERVAL, 2);
    format
}

/// On API 26–27 the NDK can choose a codec by MIME but cannot return its name. In
/// that case the probe records the MIME itself as the identity. Reopen through
/// the same selector for each probe and the real session: "video/avc" is not
/// the name of a component. Never substitute a different vendor for a named codec.
pub(super) fn open_video(encoder: &str, media_type: &str) -> Option<Codec> {
    if encoder == media_type { Codec::encoder_for(media_type) } else { Codec::by_name(encoder) }
}

/// The colour formats `encoder` takes from a buffer, by configuring it: NV12, then I420. Each try is a new codec (a
/// codec that refused a configuration may be left unusable). A buffer given in a format the encoder configured with is
/// read in that layout, whatever its input format reports back (some report the flexible format they map it from).
fn color_formats(encoder: &str, media_type: &str, limits: &CodecLimits) -> Vec<i32> {
    let (width, height) = (320u32.clamp(limits.widths.0, limits.widths.1), 240u32.clamp(limits.heights.0, limits.heights.1));
    let (width, height, _) = styk_services::video::aligned_dimensions(width, height, limits.alignment);
    [Layout::SEMI_PLANAR, Layout::PLANAR]
        .into_iter()
        .filter(|&color| {
            let Some(mut codec) = open_video(encoder, media_type) else { return false };
            let format = video_format(media_type, width, height, color, 30.0, 1_000_000, None);
            codec.configure_encoder(&format).is_ok()
        })
        .collect()
}

/// The encoder this phone uses for `media_type` and what it takes, or why there is none.
pub fn find(media_type: &str) -> Result<Found, String> {
    let from_store = store();
    let candidates = if from_store { listed(media_type) } else { probed(media_type).into_iter().collect() };
    if candidates.is_empty() {
        return Err(format!("no encoder for {media_type}"));
    }
    let mut refused = Vec::new();
    for mut limits in candidates {
        limits.color_formats = color_formats(&limits.encoder, media_type, &limits);
        if limits.color_formats.is_empty() {
            refused.push(limits.encoder);
            continue;
        }
        return Ok(Found { limits, from_store });
    }
    Err(format!("the encoders for {media_type} ({}) take no colour format this app writes", refused.join(", ")))
}

/// Without the store: the type's encoder, and the largest of a few sizes it configures at.
fn probed(media_type: &str) -> Option<CodecLimits> {
    let name = Codec::encoder_for(media_type)?.name().unwrap_or_else(|| media_type.to_string());
    let configures = |width: u32, height: u32| {
        [Layout::SEMI_PLANAR, Layout::PLANAR].into_iter().any(|color| {
            open_video(&name, media_type).is_some_and(|mut codec| {
                codec.configure_encoder(&video_format(media_type, width, height, color, 30.0, 4_000_000, None)).is_ok()
            })
        })
    };
    let (width, height) = [(3840, 2160), (1920, 1080), (1280, 720), (640, 480)].into_iter().find(|&(w, h)| configures(w, h))?;
    Some(CodecLimits {
        encoder: name,
        hardware: false,
        widths: (2, width.max(height)),
        heights: (2, width.max(height)),
        alignment: (2, 2),
        max_pixels: Some(width as u64 * height as u64),
        frame_rates: (1.0, 1000.0),
        bitrates: (1, 200_000_000),
        // Not known without the store: the encoder keeps its own default mode.
        bitrate_modes: BitrateModes::default(),
        color_formats: Vec::new(),
    })
}

/// Whether this phone has an encoder for an audio `media_type`.
pub fn audio(media_type: &str) -> bool {
    Codec::encoder_for(media_type).is_some()
}
