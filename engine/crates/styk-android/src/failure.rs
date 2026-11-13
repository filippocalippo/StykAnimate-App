//! What crosses the boundary when something goes wrong (docs/ANDROID.md, "Errors and panics").
//!
//! An error the engine reports becomes [`Failure::Error`], thrown in Kotlin as `StykException` with the engine's message. A
//! panic becomes [`Failure::Panic`], thrown as `StykPanicException` with the panic's message and where it happened: the
//! binding runs every call from Kotlin, and every thread of its own, inside [`catch`], because a panic that unwinds out of a
//! JNI function or a thread's first frame ends the process with nothing reported. The object a panic happened in is marked
//! failed: later calls on it answer the same failure, and the app opens a new one (the WebAssembly side's rule for an engine
//! thread that traps, `docs/engine/threading.md`, in the same spirit: report it, never pretend it did not happen, never let one
//! failure take the whole engine down).
//!
//! What no handler can catch, here as anywhere in Rust: a panic while a panic unwinds (in a destructor), running out of
//! memory (`handle_alloc_error` aborts), a stack overflow and a build with `panic = "abort"` (the `android` profile unwinds).
//! Those end the process; the panic hook has logged a panic's message and backtrace to the platform log before that.

use std::any::Any;
use std::cell::RefCell;
use std::panic::AssertUnwindSafe;
use std::sync::Once;

/// Why a call failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The engine or the binding refused (a file it cannot read, a closed object, a bad argument).
    Error(String),
    /// A panic: a bug. The object it happened in stops; its message names where.
    Panic(String),
}

impl Failure {
    pub fn error(message: impl Into<String>) -> Failure {
        Failure::Error(message.into())
    }

    pub fn message(&self) -> &str {
        match self {
            Failure::Error(message) | Failure::Panic(message) => message,
        }
    }

    pub fn is_panic(&self) -> bool {
        matches!(self, Failure::Panic(_))
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Error(message) => f.write_str(message),
            Failure::Panic(message) => write!(f, "panic: {message}"),
        }
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Failure {
        Failure::Error(message)
    }
}

impl From<&str> for Failure {
    fn from(message: &str) -> Failure {
        Failure::Error(message.to_string())
    }
}

thread_local! {
    /// Where the last panic on this thread happened, set by the hook and read by [`catch`].
    static LAST_LOCATION: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Runs `work`; a panic inside it becomes [`Failure::Panic`] with its message and location instead of unwinding further.
pub fn catch<T>(work: impl FnOnce() -> Result<T, Failure>) -> Result<T, Failure> {
    match std::panic::catch_unwind(AssertUnwindSafe(work)) {
        Ok(result) => result,
        Err(payload) => Err(Failure::Panic(describe(&*payload))),
    }
}

/// A panic's payload as text, with the location the hook recorded on this thread.
pub fn describe(payload: &(dyn Any + Send)) -> String {
    let text = payload_text(payload);
    match LAST_LOCATION.with(|last| last.borrow_mut().take()) {
        Some(location) => format!("{text} (at {location})"),
        None => text,
    }
}

fn payload_text(payload: &(dyn Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "a panic without a message".to_string()
    }
}

static HOOK: Once = Once::new();

/// Installs the process's panic hook once: every panic is written to `log` (on Android, logcat) with its thread, location and
/// backtrace, before it unwinds, so that even one no handler catches leaves its reason behind; and its location is kept for
/// [`catch`]. Later calls do nothing.
pub fn install_hook(log: fn(&str)) {
    HOOK.call_once(|| {
        std::panic::set_hook(Box::new(move |info| {
            let location = info.location().map(|at| format!("{}:{}:{}", at.file(), at.line(), at.column())).unwrap_or_else(|| "an unknown place".into());
            let thread = std::thread::current();
            let name = thread.name().unwrap_or("unnamed").to_string();
            let backtrace = std::backtrace::Backtrace::force_capture();
            log(&format!("panic on thread '{name}': {} at {location}\n{backtrace}", payload_text(info.payload())));
            LAST_LOCATION.with(|last| *last.borrow_mut() = Some(location));
        }));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static LOGGED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn record(line: &str) {
        eprintln!("{line}");
        LOGGED.lock().unwrap().push(line.to_string());
    }

    #[test]
    fn an_error_passes_through_and_a_panic_becomes_a_failure_with_its_message_and_place() {
        install_hook(record);
        assert_eq!(catch(|| Ok::<_, Failure>(7)), Ok(7));
        assert_eq!(catch(|| Err::<(), _>(Failure::error("no such file"))), Err(Failure::Error("no such file".into())));
        let caught = catch(|| -> Result<(), Failure> { panic!("the engine stopped: {}", 42) });
        let Err(Failure::Panic(message)) = caught else { panic!("not a panic: {caught:?}") };
        assert!(message.starts_with("the engine stopped: 42 (at "), "{message}");
        assert!(message.contains("failure.rs"), "the location names the file: {message}");
        assert!(LOGGED.lock().unwrap().iter().any(|line| line.contains("the engine stopped: 42") && line.contains("panic on thread")), "the hook logged it");
    }

    #[test]
    fn a_panic_with_a_payload_that_is_not_text_is_still_reported() {
        install_hook(record);
        let caught = catch(|| -> Result<(), Failure> { std::panic::panic_any(5u8) });
        assert!(matches!(&caught, Err(Failure::Panic(message)) if message.starts_with("a panic without a message")), "{caught:?}");
        assert!(caught.unwrap_err().is_panic());
    }

    #[test]
    fn a_failure_reads_as_its_message() {
        assert_eq!(Failure::error("closed").to_string(), "closed");
        assert_eq!(Failure::Panic("index out of range".into()).to_string(), "panic: index out of range");
        assert_eq!(Failure::from("x").message(), "x");
    }
}
