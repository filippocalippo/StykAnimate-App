//! The Android library of StykAnimate: what Kotlin loads (`libstyk_android.so`) and the engine's stage on an Android
//! `Surface`. The contract is `docs/ANDROID.md`.
//!
//! Two kinds of module live here, and a later task replaces only the second:
//!
//! * **Kept**: how the library is loaded, drawn and fails. [`failure`] (errors and panics as Kotlin exceptions),
//!   [`registry`] (the objects Kotlin holds, by number), [`stage`] (the render thread, the surface lifecycle, Vulkan,
//!   GLES and the CPU, a lost device), the JNI binding (`binding`, the `jni` feature) and what exists on Android alone
//!   (`android`: the window made from a `Surface`, logcat).
//! * **The proof, replaced when the application core is bound**: [`document`] (a project file opened with
//!   `styk-engine`, its frames prepared on the engine's threads), [`painter`] (a document's frame drawn by `styk-render`,
//!   or by `styk-raster` on the CPU) and [`parity`] (the CPU rasterizer's picture of what the stage drew, by the app's
//!   parity rule). The JNI functions that expose them are listed apart in `binding/exports.rs`.
//!
//! Off Android the crate is its plain-Rust parts, and their tests run on the desktop like every other crate's; with the
//! `jni` feature it is also the binding, built for the desktop JVM so that Kotlin's tests call it without a device.

pub mod app;
pub mod document;
pub mod failure;
pub mod painter;
pub mod parity;
pub mod registry;
pub mod schema;
pub mod stage;
pub mod wire;

#[cfg(feature = "jni")]
mod binding;

#[cfg(target_os = "android")]
mod android;

#[cfg(all(target_os = "android", not(feature = "jni")))]
compile_error!("the Android library is the JNI binding: build it with `npm run android:engine`, which enables the `jni` feature");
