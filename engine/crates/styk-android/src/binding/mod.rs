//! The JNI binding (the `jni` feature): the plumbing (`glue`: loading, threads, exceptions) and the functions Kotlin calls
//! (`exports`, registered by `JNI_OnLoad`). The Android library is this binding; on the desktop it makes the library the
//! Kotlin JVM tests load, so that the boundary is tested on every build without a device (docs/ANDROID.md, "Tests").

mod app;
#[cfg(target_os = "android")]
mod platform;
mod exports;
mod glue;

/// Where the binding writes: logcat on Android, standard error elsewhere.
mod log {
    pub fn install() {
        #[cfg(target_os = "android")]
        crate::android::log::install();
    }

    pub fn panic(text: &str) {
        #[cfg(target_os = "android")]
        crate::android::log::panic(text);
        #[cfg(not(target_os = "android"))]
        eprintln!("{text}");
    }

    pub fn warn(text: &str) {
        #[cfg(target_os = "android")]
        crate::android::log::warn(text);
        #[cfg(not(target_os = "android"))]
        eprintln!("styk-android: {text}");
    }
}
