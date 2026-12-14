//! The JNI plumbing (docs/ANDROID.md, "Loading", "Errors and panics", "Threads").
//!
//! * **Loading.** `System.loadLibrary("styk_android")` runs [`JNI_OnLoad`]: it keeps the `JavaVM`, installs the panic hook and
//!   the logger, and registers every native method of `com.stykanimate.engine.NativeBridge` by name and signature
//!   (`exports::METHODS`). A method Kotlin declares differently fails the load itself with the JVM's `NoSuchMethodError`,
//!   not a call later; the tests check the other direction (every `external` Kotlin declares is registered), on the desktop
//!   JVM (`BindingTest`) and on a device (`LibraryTest`). The load also compares the schema's hash with the one the Kotlin
//!   side was generated with (`generated/Wire.kt`'s `SCHEMA_HASH`): a Kotlin side generated from another schema fails to
//!   load instead of misreading the facts.
//! * **Errors and panics.** Every export runs its body in [`call`]: a [`Failure`] becomes a Kotlin exception and the export
//!   returns a neutral value, which Kotlin never sees because the exception is pending.
//! * **Threads.** Kotlin's threads arrive attached. A thread of the library that calls into Kotlin (the render thread, for a
//!   stage's listener) attaches itself once, as a daemon and under its own name, so that it shows as `styk-render` in a
//!   Java stack trace or an ANR report, and detaches when it ends ([`attached_env`]).

use std::cell::Cell;
use std::ffi::{c_char, c_void, CString};
use std::sync::OnceLock;

use jni::objects::{GlobalRef, JObject, JValue};
use jni::sys::{self, jint, JNI_ERR, JNI_OK, JNI_VERSION_1_6};
use jni::{JNIEnv, JavaVM};

use super::log;
use crate::failure::{self, Failure};
use crate::stage::Event;

static VM: OnceLock<JavaVM> = OnceLock::new();

pub const BRIDGE: &str = "com/stykanimate/engine/NativeBridge";
const ERROR_CLASS: &str = "com/stykanimate/engine/StykException";
const PANIC_CLASS: &str = "com/stykanimate/engine/StykPanicException";
const WIRE_CLASS: &str = "com/stykanimate/engine/generated/Wire";

/// Runs when Kotlin loads the library.
///
/// # Safety
/// Called by the JVM with its own `JavaVM`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn JNI_OnLoad(vm: JavaVM, _reserved: *mut c_void) -> jint {
    log::install();
    failure::install_hook(log::panic);
    let registered = failure::catch(|| {
        let mut env = vm.get_env().map_err(|e| Failure::Error(format!("no JNI environment: {e}")))?;
        let methods = super::exports::methods();
        env.register_native_methods(BRIDGE, &methods).map_err(|e| Failure::Error(format!("the native methods of {BRIDGE} could not be registered: {e}")))?;
        let kotlin = env
            .get_static_field(WIRE_CLASS, "SCHEMA_HASH", "J")
            .and_then(|value| value.j())
            .map_err(|e| Failure::Error(format!("{WIRE_CLASS}.SCHEMA_HASH could not be read: {e}")))?;
        let library = crate::schema::hash() as i64;
        if kotlin != library {
            let message = format!("the Kotlin side was generated from another schema ({kotlin:#x}, the library's is {library:#x}): run `cargo xtask android generate` and build both again");
            let _ = env.throw_new("java/lang/UnsatisfiedLinkError", &message);
            return Err(Failure::Error(message));
        }
        Ok(())
    });
    match registered {
        Ok(()) => {
            let _ = VM.set(vm);
            JNI_VERSION_1_6
        }
        Err(failure) => {
            // The JVM's own exception (NoSuchMethodError) stays pending and becomes the load's UnsatisfiedLinkError.
            log::panic(&format!("styk-android could not be loaded: {failure}"));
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

thread_local! {
    /// Set when this thread attached itself: it detaches when the thread ends.
    static ATTACHMENT: Attachment = const { Attachment(Cell::new(false)) };
}

struct Attachment(Cell<bool>);

impl Drop for Attachment {
    fn drop(&mut self) {
        if self.0.get()
            && let Some(vm) = VM.get()
        {
            let raw = vm.get_java_vm_pointer();
            // SAFETY: the VM outlives the process's threads; the thread attached itself and calls nothing in Java after this.
            unsafe {
                if let Some(detach) = (**raw).DetachCurrentThread {
                    detach(raw);
                }
            }
        }
    }
}

/// The calling thread's JNI environment, attaching the thread first if it is not attached: as a daemon (it never keeps the
/// process alive) and under its Rust name. `None` before the library is loaded or when the JVM refuses.
pub fn attached_env() -> Option<JNIEnv<'static>> {
    let vm = VM.get()?;
    if let Ok(env) = vm.get_env() {
        return Some(env);
    }
    let name = CString::new(std::thread::current().name().unwrap_or("styk").replace('\0', " ")).ok()?;
    let mut args = sys::JavaVMAttachArgs { version: JNI_VERSION_1_6, name: name.as_ptr() as *mut c_char, group: std::ptr::null_mut() };
    let raw = vm.get_java_vm_pointer();
    let mut env: *mut c_void = std::ptr::null_mut();
    // SAFETY: a valid VM; `args` and the name live through the call.
    let attached = unsafe { (**raw).AttachCurrentThreadAsDaemon.map(|attach| attach(raw, &mut env, (&mut args as *mut sys::JavaVMAttachArgs).cast())) };
    if attached != Some(JNI_OK) || env.is_null() {
        return None;
    }
    // Its destructor, which detaches, runs when the thread ends.
    ATTACHMENT.with(|attachment| attachment.0.set(true));
    // SAFETY: the pointer the JVM just gave for this thread.
    unsafe { JNIEnv::from_raw(env.cast()) }.ok()
}

/// A stage's or a core's listener in Kotlin (`StageListener.onStageEvent(int kind, String message)`, and a core's
/// `NativeCoreListener.onFacts(long serial, boolean playing)`), called on the render thread, which is the core's thread.
pub struct Listener(GlobalRef);

impl Listener {
    pub fn new(env: &JNIEnv, listener: &JObject) -> Result<Listener, Failure> {
        Ok(Listener(env.new_global_ref(listener).map_err(jni_error("the stage's listener"))?))
    }

    /// Calls the listener. An exception the listener throws is logged and cleared, never left pending on a thread that
    /// returns to no Kotlin frame.
    pub fn send(&self, event: &Event) {
        let Some(mut env) = attached_env() else { return };
        let (kind, message) = event.to_record();
        let Ok(text) = env.new_string(&message) else { return };
        let called = env.call_method(self.0.as_obj(), "onStageEvent", "(ILjava/lang/String;)V", &[JValue::Int(kind), JValue::Object(&text)]);
        if called.is_err() || env.exception_check().unwrap_or(false) {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
            log::warn("a stage listener threw an exception");
        }
        let _ = env.delete_local_ref(text);
    }

    /// Tells a core's listener that facts were published.
    pub fn facts(&self, serial: u64, playing: bool) {
        let Some(mut env) = attached_env() else { return };
        let called = env.call_method(self.0.as_obj(), "onFacts", "(JZ)V", &[JValue::Long(serial as i64), JValue::Bool(u8::from(playing))]);
        if called.is_err() || env.exception_check().unwrap_or(false) {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
            log::warn("a core's listener threw an exception");
        }
    }
}
