//! The operating-system side of the native app.
//!
//! One module per concern, each with an implementation per target (Windows today; macOS, Linux and the browser as the
//! platforms land). Code here may call the OS and use OS crates; it is the only place that may. It implements the
//! traits of `styk-services` and holds the few window-level helpers that are not services (showing a window without
//! activating it, capturing its pixels for a screenshot) and the choice of how an unattended run stays off the desktop
//! ([`unattended`]).
//!
//! It must never depend on the engine, the core or a toolkit: windows reach it as `raw-window-handle` handles.

pub mod environment;
pub mod font_smoothing;
// Audio decoding and the WASAPI output run the bundled FFmpeg and the Windows device; Windows only in this phase (decision N8).
#[cfg(windows)]
pub mod audio;
pub mod input;
pub mod spawn;
// Video export: the bundled FFmpeg and the Windows codec helper on Windows; the staging and the colour conversion the
// Android service (`android::video`) shares, also built into the desktop's unit tests.
#[cfg(any(windows, target_os = "android", test))]
pub mod video;
pub mod unattended;
pub mod window;
pub mod fonts;
pub mod diagnostics;
// Android's services through the NDK; its plain-Rust parts are also built into the desktop's unit tests.
#[cfg(any(target_os = "android", test))]
pub mod android;

pub mod screenshot;

// Platform-owned compile-time capability: tools may compose the native video
// service without embedding target predicates or importing unavailable services.
// Both forms accept items or an expression; unsupported targets keep their
// existing explicit "unavailable" path, not an unimplemented OS backend.
#[cfg(windows)]
#[macro_export]
macro_rules! video_tools {
    ({ $($available:tt)* } { $($unavailable:tt)* }) => { $($available)* };
}

#[cfg(not(windows))]
#[macro_export]
macro_rules! video_tools {
    ({ $($available:tt)* } { $($unavailable:tt)* }) => { $($unavailable)* };
}

pub mod clock;
// The OS generator through ring, on every target.
pub mod random;
#[cfg(windows)]
pub mod windows;
#[cfg(all(windows, feature = "dev-control"))]
mod control_windows;
#[cfg(all(windows, feature = "dev-control"))]
pub use control_windows::LocalControl;
#[cfg(all(not(windows), feature = "dev-control"))]
mod control_unavailable;
#[cfg(all(not(windows), feature = "dev-control"))]
pub use control_unavailable::LocalControl;
#[cfg(windows)]
pub mod files;
#[cfg(windows)]
pub mod storage;
#[cfg(windows)]
pub mod recovery;
// Elsewhere the same names answer that they are not available yet (`unavailable`), until each target has its own.
#[cfg(not(windows))]
mod unavailable;
#[cfg(not(windows))]
pub use unavailable::{files, recovery, storage};
pub mod memory;
pub mod images;

pub mod shell;
pub mod shell_check;

#[cfg(windows)]
#[macro_export]
macro_rules! shell_window_settings {
    ($settings:expr) => { $settings.platform_specific.undecorated_shadow = true; };
}
#[cfg(not(windows))]
#[macro_export]
macro_rules! shell_window_settings { ($settings:expr) => {}; }

#[cfg(windows)]
pub mod dialogs;
#[cfg(all(windows, feature = "devtools"))]
pub mod automation_input;

use std::path::Path;
use std::sync::Arc;

/// This platform's services for the host (`styk_host::Options::services`): one constructor per target, so a front end
/// never names a platform's service. The settings (`settings/`), the palettes (`palettes/`) and the recovery copies are
/// kept under `user_data`; without it none of them is attached and what they would keep lives for the run.
pub fn services(user_data: Option<&Path>) -> Result<styk_services::Services, String> {
    let spawner: Arc<dyn styk_services::Spawner> = Arc::new(spawn::ThreadSpawner);
    let store = |folder: &str| match user_data {
        Some(dir) => match storage::LocalStorage::new(dir.join(folder), spawner.as_ref()) {
            Ok(storage) => Ok(Some(Arc::new(storage) as Arc<dyn styk_services::storage::Storage>)),
            // A target without a preference store yet: kept for the run, as without a data folder.
            Err(styk_services::files::FileError::Unsupported) => Ok(None),
            Err(error) => Err(format!("{folder} storage: {error}")),
        },
        None => Ok(None),
    };
    let (settings, palettes) = (store("settings")?, store("palettes")?);
    let recovery = user_data.map(|dir| Arc::new(recovery::LocalRecovery::new(dir)) as Arc<dyn styk_services::recovery::Recovery>);
    let mut services = styk_services::Services {
        spawner: spawner.clone(),
        clock: Arc::new(clock::SystemClock::new()),
        wall_clock: Arc::new(clock::SystemWallClock::default()),
        random: Arc::new(random::PlatformRandom),
        files: Arc::new(files::LocalFiles),
        images: Arc::new(images::LocalImages),
        reveal: Arc::new(shell::LocalReveal),
        settings,
        palettes,
        recovery,
        audio: None,
        audio_decoder: None,
        video: None,
        // The installed fonts of the desktop's folders (scanned on first use); Android's system fonts are not read yet.
        fonts: (!cfg!(target_os = "android")).then(|| Arc::new(fonts::SystemFonts::new()) as Arc<dyn styk_services::fonts::FontService>),
        text_environment: Some(Arc::new(font_smoothing::NativeTextEnvironment)),
        memory: memory::machine_memory(),
    };
    media(&mut services);
    Ok(services)
}

/// Sound and video through the bundled FFmpeg and the Windows device (decision N8).
#[cfg(windows)]
fn media(services: &mut styk_services::Services) {
    services.audio = Some(styk_services::services::AudioServices {
        open: Box::new(|| audio::WasapiOutput::new().map(|output| Box::new(output) as Box<dyn styk_services::audio::AudioOutput>).map_err(|error| error.to_string())),
        clock: Arc::new(audio::QpcClock::new()),
    });
    services.audio_decoder = Some(Arc::new(audio::FfmpegAudioDecoder::native()));
    services.video = Some(Arc::new(video::FfmpegVideoService::new(encoder())));
}

/// Elsewhere there is no sound output, decoder or video encoder yet: playback is silent and video export says so.
#[cfg(not(windows))]
fn media(_: &mut styk_services::Services) {}

/// The bundled encoder: `STYK_FFMPEG`, else beside the program or in a development checkout's `build/video-encoder`,
/// else `ffmpeg` on the path. No install or copy.
#[cfg(windows)]
fn encoder() -> std::path::PathBuf {
    std::env::var_os("STYK_FFMPEG").map(std::path::PathBuf::from).or_else(|| {
        let exe = std::env::current_exe().ok()?;
        exe.ancestors().skip(1).flat_map(|dir| [dir.join("ffmpeg.exe"), dir.join("video-encoder/ffmpeg.exe"), dir.join("build/video-encoder/ffmpeg.exe")]).find(|path| path.is_file())
    }).unwrap_or_else(|| std::path::PathBuf::from("ffmpeg.exe"))
}
