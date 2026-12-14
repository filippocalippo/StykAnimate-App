//! Android's implementations of the platform services (`docs/ANDROID.md`, "Platform services").
//!
//! Everything here reaches the system through the NDK's C libraries (`ndk-sys`), never through Java. What needs the
//! Android framework's Java API (audio focus, a configuration change) has a Kotlin half in `android/styk` that the binding
//! connects.
//!
//! The parts that do not call the system are plain Rust and are also compiled into the desktop's unit tests, so they are
//! tested on every build; the parts that call the NDK exist on Android only. **A module added here that calls the NDK is
//! declared under `#[cfg(target_os = "android")]`**, or the desktop's tests stop compiling.

pub mod audio;
mod priming;
// The provider of the documents a person chooses, as the binding registers it (agent A: files).
pub mod content;
pub mod environment;
pub mod fonts;

/// A function of a system library that may not exist on this version of Android (one newer than the minimum, API 26,
/// which the library must not link directly or it would not load on older phones).
#[cfg(target_os = "android")]
pub(crate) fn system_symbol(library: &std::ffi::CStr, name: &std::ffi::CStr) -> Option<std::ptr::NonNull<std::ffi::c_void>> {
    use std::ffi::{c_char, c_int, c_void};
    #[link(name = "dl")]
    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }
    const RTLD_NOW: c_int = 2;
    // SAFETY: both strings are NUL-terminated. The libraries asked for are the system's own, already loaded and never
    // unloaded, so the handle and the function stay valid for the process.
    let handle = unsafe { dlopen(library.as_ptr(), RTLD_NOW) };
    if handle.is_null() {
        return None;
    }
    std::ptr::NonNull::new(unsafe { dlsym(handle, name.as_ptr()) })
}

/// Adds Android's services to the defaults `crate::services` builds: the sound output and its clock, the decoder of
/// compressed recordings, the system's fonts and the text environment. The binding sends the configuration, and each
/// change of it, to [`environment::AndroidTextEnvironment::shared`].
#[cfg(target_os = "android")]
pub fn install(services: &mut styk_services::Services) {
    use std::sync::Arc;
    services.audio = Some(styk_services::services::AudioServices {
        open: Box::new(|| audio::AaudioOutput::new().map(|output| Box::new(output) as Box<dyn styk_services::audio::AudioOutput>).map_err(|error| error.to_string())),
        clock: Arc::new(audio::MonotonicClock),
    });
    services.audio_decoder = Some(Arc::new(audio::MediaDecoder::new()));
    services.fonts = Some(Arc::new(fonts::AndroidFonts::new()));
    services.text_environment = Some(environment::AndroidTextEnvironment::shared());
    services.video = Some(Arc::new(video::MediaCodecVideoService::new()));
}

/// Video export through the NDK's media codecs and muxer (MP4 with H.264 and AAC, WebM with VP9 or VP8).
#[cfg(target_os = "android")]
pub mod video;
