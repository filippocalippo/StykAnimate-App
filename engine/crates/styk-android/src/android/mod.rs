//! What exists on Android alone: the JNI plumbing (`glue`: loading, threads, exceptions), the window made from a Kotlin
//! `Surface` (`window`), logcat (`log`) and the functions Kotlin calls (`exports`, registered by `JNI_OnLoad`).

mod exports;
mod glue;
mod log;
mod window;
