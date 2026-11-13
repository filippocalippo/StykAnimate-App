//! The JNI plumbing (docs/ANDROID.md, "Loading", "Errors and panics", "Threads").
//!
//! * **Loading.** `System.loadLibrary("styk_android")` runs [`JNI_OnLoad`]: it keeps the `JavaVM`, installs the panic hook and
//!   the logger, and registers every native method of `com.stykanimate.engine.NativeBridge` by name and signature
//!   (`exports::METHODS`). A method Kotlin declares differently fails the load itself with the JVM's `NoSuchMethodError`,
//!   not a call later; the instrumented test checks the other direction (every `external` Kotlin declares is registered).
//! * **Errors and panics.** Every export runs its body in [`call`]: a [`Failure`] becomes a Kotlin exception and the export
//!   returns a neutral value, which Kotlin never sees because the exception is pending.
//! * **Threads.** Kotlin's threads arrive attached. The render thread attaches itself once, as a daemon, the first time it
//!   calls a stage's listener, and is detached when it ends ([`Listener`]).

use std::ffi::c_void;
use std::sync::OnceLock;

use jni::objects::{GlobalRef, JValue};
use jni::sys::{jint, JNI_ERR, JNI_VERSION_1_6};
use jni::{JNIEnv, JavaVM};

use crate::failure::{self, Failure};
use crate::stage::Event;

static VM: OnceLock<JavaVM> = OnceLock::new();

pub const BRIDGE: &str = "com/stykanimate/engine/NativeBridge";
const ERROR_CLASS: &str = "com/stykanimate/engine/StykException";
const PANIC_CLASS: &str = "com/stykanimate/engine/StykPanicException";

/// Runs when Kotlin loads the library.
///
/// # Safety
/// Called by the JVM with its own `JavaVM`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn JNI_OnLoad(vm: JavaVM, _reserved: *mut c_void) -> jint {
    super::log::install();
    failure::install_hook(super::log::panic);
    let registered = failure::catch(|| {
        let mut env = vm.get_env().map_err(|e| Failure::Error(format!("no JNI environment: {e}")))?;
        let methods = super::exports::methods();
        env.register_native_methods(BRIDGE, &methods).map_err(|e| Failure::Error(format!("the native methods of {BRIDGE} could not be registered: {e}")))?;
        Ok(())
    });
    match registered {
        Ok(()) => {
            let _ = VM.set(vm);
            JNI_VERSION_1_6
        }
        Err(failure) => {
            // The JVM's own exception (NoSuchMethodError) stays pending and becomes the load's UnsatisfiedLinkError.
            super::log::panic(&format!("styk-android could not be loaded: {failure}"));
            JNI_ERR
        }
    }
}

/// Runs an export's body: its value, or after a failure a pending Kotlin exception and `fallback`.
pub fn call<'local, T>(env: &mut JNIEnv<'local>, fallback: T, body: impl FnOnce(&mut JNIEnv<'local>) -> Result<T, Failure>) -> T {
    match failure::catch(|| body(env)) {
        Ok(value) => value,
        Err(failure) => {
            throw(env, &failure);
            fallback
        }
    }
}

/// Throws `failure` in Kotlin, unless an exception is pending already (a JNI call inside the export threw one: that one is
/// the more precise).
pub fn throw(env: &mut JNIEnv, failure: &Failure) {
    if env.exception_check().unwrap_or(true) {
        return;
    }
    let class = if failure.is_panic() { PANIC_CLASS } else { ERROR_CLASS };
    if env.throw_new(class, failure.message()).is_err() && !env.exception_check().unwrap_or(true) {
        let _ = env.throw_new("java/lang/RuntimeException", failure.message());
    }
}

/// A JNI error as a failure (the pending exception, if any, is what Kotlin sees).
pub fn jni_error(what: &str) -> impl Fn(jni::errors::Error) -> Failure + '_ {
    move |error| Failure::Error(format!("{what}: {error}"))
}

/// A stage's listener in Kotlin (`StageListener.onStageEvent(int kind, String message)`), called on the render thread.
pub struct Listener(GlobalRef);

impl Listener {
    pub fn new(env: &JNIEnv, listener: &jni::objects::JObject) -> Result<Listener, Failure> {
        Ok(Listener(env.new_global_ref(listener).map_err(jni_error("the stage's listener"))?))
    }

    /// Calls the listener. The thread is attached once, as a daemon, and detached when it ends; an exception the listener
    /// throws is logged and cleared, never left pending on a thread that returns to no Kotlin frame.
    pub fn send(&self, event: &Event) {
        let Some(vm) = VM.get() else { return };
        let Ok(mut env) = vm.attach_current_thread_as_daemon() else { return };
        let (kind, message) = event.to_record();
        let Ok(text) = env.new_string(&message) else { return };
        let called = env.call_method(self.0.as_obj(), "onStageEvent", "(ILjava/lang/String;)V", &[JValue::Int(kind), JValue::Object(&text)]);
        if called.is_err() || env.exception_check().unwrap_or(false) {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
            super::log::write(5, "a stage listener threw an exception");
        }
        let _ = env.delete_local_ref(text);
    }
}
