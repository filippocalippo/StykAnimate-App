//! Video export on the operating system, behind the [`styk_services::video`] traits. See `docs/native/video-export.md`.
//!
//! Windows: the bundled FFmpeg sidecar and the Video for Windows helper.
//! - [`args`]: FFmpeg's command lines, ported from today's service and held to a fixture generated from it.
//! - [`ffmpeg`], [`vfw`]: the services.
//! - [`session`], [`process`]: one export running in an encoder process; cancellation that ends the process.
//! - [`probe`]: the capability probes, the only clock in the export path.
//!
//! Every platform that exports video (Windows, Android; `crate::android::video` is the phone's service):
//! - [`staging`]: the destination probes, the staging directory and the commit.
//! - [`yuv`]: RGBA frames into the 4:2:0 layouts a hardware encoder takes.

#[cfg(windows)]
pub mod args;
#[cfg(windows)]
pub mod ffmpeg;
#[cfg(windows)]
mod json;
#[cfg(windows)]
pub mod pixels;
#[cfg(windows)]
mod probe;
#[cfg(windows)]
pub mod process;
#[cfg(windows)]
mod session;
pub mod staging;
#[cfg(windows)]
pub mod vfw;
pub mod yuv;

#[cfg(windows)]
pub use ffmpeg::FfmpegVideoService;
#[doc(hidden)]
#[cfg(windows)]
pub use session::ReaderGate;
#[cfg(windows)]
pub use vfw::{VfwCodec, VfwVideoService};
