//! Sound on Android: the output on AAudio and the decoder of compressed recordings on the NDK's media extractor and codec,
//! behind the `styk_services::audio` traits (`docs/native/audio.md`, `docs/ANDROID.md`, "Sound").
//!
//! - [`endpoint`]: the stream driver's device side over an AAudio stream (frame counters, timestamps, a disconnected
//!   stream replaced). Plain Rust.
//! - `aaudio` (Android): the AAudio stream itself, [`AaudioOutput`] (the device thread) and [`MonotonicClock`].
//! - [`resample`], [`pipeline`]: decoded sound to the 48 kHz stereo 16-bit WAV the core reads. Plain Rust.
//! - `media` (Android): [`MediaDecoder`], the extractor and codec feeding the pipeline.

pub mod endpoint;
pub mod pipeline;
pub mod resample;

#[cfg(target_os = "android")]
mod aaudio;
#[cfg(target_os = "android")]
mod media;

#[cfg(target_os = "android")]
pub use aaudio::{AaudioOutput, AaudioStream, MonotonicClock, Opened};
#[cfg(target_os = "android")]
pub use media::MediaDecoder;
