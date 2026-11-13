//! The services this crate implements only on Windows so far, on every other target: the same names and constructors, each
//! call answering that the service is not available here through what its trait already says (`FileError::Unsupported`,
//! `RecoveryError::Unavailable`). Nothing panics and nothing pretends to have done the work, so a front end on another target
//! starts and shows the refusal; the platform's own implementation replaces each module as it lands (Android first).

/// Document files: reading, replacing and the directory calls of `styk_services::files::Files`.
pub mod files {
    use std::sync::Arc;
    use styk_services::Cancel;
    use styk_services::files::{FileError, FileFuture, FileTarget, Files};

    /// The documents a person opens and saves. Here every call answers [`FileError::Unsupported`].
    #[derive(Clone, Copy, Debug, Default)]
    pub struct LocalFiles;

    impl Files for LocalFiles {
        fn read<'a>(&'a self, _: &'a FileTarget, _: usize, _: &'a Cancel) -> FileFuture<'a, Arc<[u8]>> {
            Box::pin(async { Err(FileError::Unsupported) })
        }

        fn replace<'a>(&'a self, _: &'a FileTarget, _: &'a [u8], _: &'a Cancel) -> FileFuture<'a, ()> {
            Box::pin(async { Err(FileError::Unsupported) })
        }
    }

    #[cfg(feature = "devtools")]
    impl styk_services::files::StreamFiles for LocalFiles {
        fn replace_stream<'a>(&'a self, _: &'a FileTarget, _: styk_services::files::StreamBody<'a>, _: &'a Cancel) -> FileFuture<'a, ()> {
            Box::pin(async { Err(FileError::Unsupported) })
        }
    }
}

/// Settings and the other small preference stores (`styk_services::storage::Storage`).
pub mod storage {
    use std::path::PathBuf;
    use styk_services::Spawner;
    use styk_services::files::{FileError, FileFuture};
    use styk_services::storage::{Storage, Update};

    /// A preference store in a folder. Here none can be opened: [`LocalStorage::new`] answers [`FileError::Unsupported`], and the
    /// host then keeps settings for the run only, as it does when it is given no store.
    #[derive(Debug)]
    pub struct LocalStorage(());

    impl LocalStorage {
        pub fn new(_directory: impl Into<PathBuf>, _spawner: &dyn Spawner) -> Result<Self, FileError> {
            Err(FileError::Unsupported)
        }
    }

    impl Storage for LocalStorage {
        fn load<'a>(&'a self, _: &'a str, _: usize) -> FileFuture<'a, Option<std::sync::Arc<[u8]>>> {
            Box::pin(async { Err(FileError::Unsupported) })
        }

        fn update<'a>(&'a self, _: &'a str, _: usize, _: Update, _: &'a styk_services::Cancel) -> FileFuture<'a, ()> {
            Box::pin(async { Err(FileError::Unsupported) })
        }
    }
}

/// Recovery copies of open projects (`styk_services::recovery::Recovery`).
pub mod recovery {
    use std::path::PathBuf;
    use std::sync::Arc;
    use styk_services::Cancel;
    use styk_services::recovery::{Record, Recovery, RecoveryCopy, RecoveryError, RecoveryFuture};

    const WHY: &str = "recovery copies are not available on this platform yet";

    /// The recovery folder of a data folder. Here every call answers [`RecoveryError::Unavailable`], which the documents host
    /// reports as recovery being off rather than as a lost copy.
    #[derive(Debug)]
    pub struct LocalRecovery {
        _directory: PathBuf,
    }

    impl LocalRecovery {
        pub fn new(directory: impl Into<PathBuf>) -> Self {
            Self { _directory: directory.into() }
        }
    }

    impl Recovery for LocalRecovery {
        fn list<'a>(&'a self, _: &'a Cancel) -> RecoveryFuture<'a, Vec<Record>> {
            Box::pin(async { Err(RecoveryError::Unavailable(WHY.into())) })
        }

        fn create<'a>(&'a self, _: &'a Cancel) -> RecoveryFuture<'a, Arc<dyn RecoveryCopy>> {
            Box::pin(async { Err(RecoveryError::Unavailable(WHY.into())) })
        }

        fn claim<'a>(&'a self, _: &'a Record, _: &'a Cancel) -> RecoveryFuture<'a, Arc<dyn RecoveryCopy>> {
            Box::pin(async { Err(RecoveryError::Unavailable(WHY.into())) })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use styk_services::Cancel;
    use styk_services::files::{FileError, FileTarget, Files};
    use styk_services::recovery::{Recovery, RecoveryError};

    fn ready<T>(future: impl std::future::Future<Output = T>) -> T {
        let mut future = std::pin::pin!(future);
        let waker = std::task::Waker::noop();
        match future.as_mut().poll(&mut std::task::Context::from_waker(waker)) {
            std::task::Poll::Ready(value) => value,
            std::task::Poll::Pending => panic!("an unavailable service answers at once"),
        }
    }

    #[test]
    fn every_unavailable_service_says_so_at_once() {
        let cancel = Cancel::new();
        let target = FileTarget::new("a.styk");
        assert_eq!(ready(files::LocalFiles.read(&target, 1, &cancel)).unwrap_err(), FileError::Unsupported);
        assert_eq!(ready(files::LocalFiles.replace(&target, b"x", &cancel)).unwrap_err(), FileError::Unsupported);
        assert!(ready(files::LocalFiles.list(&target, 1, &cancel)).is_err(), "the directory calls keep their refusals");
        assert!(matches!(storage::LocalStorage::new("settings", &crate::spawn::ThreadSpawner), Err(FileError::Unsupported)));
        let recovery = recovery::LocalRecovery::new("recovery");
        assert!(matches!(ready(recovery.list(&cancel)), Err(RecoveryError::Unavailable(_))));
        assert!(matches!(ready(recovery.create(&cancel)), Err(RecoveryError::Unavailable(_))));
    }
}
