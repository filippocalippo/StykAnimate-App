//! The provider of the documents a person chooses (Android's Storage Access Framework), as the binding hands it in.
//!
//! The Kotlin half implements `styk_services::files::ContentProvider` over `ContentResolver` and `DocumentsContract`,
//! and the binding registers it once ([`register`]), before it starts a host. The files of [`crate::services`] send
//! every content address to [`Registered`], which forwards to it: so a front end builds its services in one call and
//! never wires a provider of its own. Before a provider is registered, a content address answers `Unsupported`, as on a
//! platform that has none.

use std::sync::{Arc, OnceLock};
use styk_services::files::{ContentProvider, ContentWriter, Described, FileError};

static PROVIDER: OnceLock<Arc<dyn ContentProvider>> = OnceLock::new();

/// Registers the process's provider. Once per process: a second registration is refused and changes nothing.
pub fn register(provider: Arc<dyn ContentProvider>) -> Result<(), &'static str> {
    PROVIDER.set(provider).map_err(|_| "a document provider is already registered")
}

fn provider() -> Result<&'static Arc<dyn ContentProvider>, FileError> {
    PROVIDER.get().ok_or(FileError::Unsupported)
}

/// The registered provider, or `Unsupported` for every call until one is registered.
#[derive(Clone, Copy, Debug, Default)]
pub struct Registered;

impl ContentProvider for Registered {
    fn reader(&self, address: &str) -> Result<Box<dyn std::io::Read + Send>, FileError> {
        provider()?.reader(address)
    }
    fn writer(&self, address: &str) -> Result<Box<dyn ContentWriter>, FileError> {
        provider()?.writer(address)
    }
    fn describe(&self, address: &str) -> Result<Option<Described>, FileError> {
        provider()?.describe(address)
    }
    fn keep(&self, address: &str) -> Result<(), FileError> {
        provider()?.keep(address)
    }
    fn forget(&self, address: &str) {
        if let Ok(provider) = provider() {
            provider.forget(address);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use styk_services::Cancel;
    use styk_services::files::fake::{MemoryFiles, MemoryProvider};
    use styk_services::files::{Files, Routed};
    use styk_services::worker::run_future;

    #[test]
    fn content_addresses_reach_the_registered_provider_and_none_before_it() {
        let files = Routed::new(Arc::new(MemoryFiles::default()), Arc::new(Registered));
        let unregistered = styk_services::files::FileTarget::content("content://provider/document/0", "Walk.styk");
        if PROVIDER.get().is_none() {
            assert_eq!(run_future(files.read(&unregistered, 16, &Cancel::new())), Err(FileError::Unsupported));
        }
        let provider = Arc::new(MemoryProvider::default());
        let picked = provider.document("Walk.styk", b"bytes");
        register(provider.clone()).unwrap();
        assert!(register(Arc::new(MemoryProvider::default())).is_err(), "one provider per process");
        assert_eq!(&*run_future(files.read(&picked, 16, &Cancel::new())).unwrap(), b"bytes");
        run_future(files.keep(&picked)).unwrap();
        assert!(provider.kept(&picked));
    }
}
