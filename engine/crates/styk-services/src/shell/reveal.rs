//! Showing a folder in the system's file manager (`shell.openPath`). Called on a worker lane, never in the interface
//! event loop; `styk-platform` implements it.

use std::path::Path;

pub trait Reveal: Send + Sync {
    /// Opens `folder` in the file manager. An error is the platform's text.
    fn open_folder(&self, folder: &Path) -> Result<(), String>;
}

/// Records what was opened, for tests.
#[derive(Default)]
pub struct Recorded(pub std::sync::Mutex<Vec<std::path::PathBuf>>);
impl Reveal for Recorded {
    fn open_folder(&self, folder: &Path) -> Result<(), String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push(folder.to_path_buf());
        Ok(())
    }
}
