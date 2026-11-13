//! Android's implementations of the platform services (`docs/ANDROID.md`, "Platform services").
//!
//! Everything here reaches the system through the NDK's C libraries (`ndk-sys`), never through Java. What needs the
//! Android framework's Java API (audio focus, a configuration change) has a Kotlin half in `android/styk` that the binding
//! connects.
//!
//! The parts that do not call the system are plain Rust and are also compiled into the desktop's unit tests, so they are
//! tested on every build; the parts that call the NDK exist on Android only. **A module added here that calls the NDK is
//! declared under `#[cfg(target_os = "android")]`**, or the desktop's tests stop compiling.
