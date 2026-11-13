//! What exists on Android alone: the window made from a Kotlin `Surface` (`window`) and logcat (`log`). The JNI binding that
//! uses them is `crate::binding`.

pub(crate) mod log;
pub(crate) mod window;
