//! Asynchronous document file service. The core owns targets; dialogs are core effects.
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use crate::Cancel;

/// An opaque local target. Only the platform opens it; a future platform can supply its own handle.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FileTarget(PathBuf);
impl FileTarget {
    pub fn new(path: impl Into<PathBuf>) -> Self { Self(path.into()) }
    pub fn path(&self) -> &Path { &self.0 }
    pub fn name(&self) -> String { self.0.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default() }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileError {
    Cancelled, ReadOnly, Full, TooLarge, Io(String),
    /// The path does not exist (a listing or entry read; document reads keep reporting `Io`).
    NotFound,
    /// This implementation has no such call: the caller refuses visibly.
    Unsupported,
    /// Something is already at the destination of a call that never replaces.
    Exists,
}
impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{self:?}") }
}
impl std::error::Error for FileError {}
pub type FileFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, FileError>> + Send + 'a>>;

/// What a directory entry is, from its own metadata (a link is never followed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind { File, Folder, Link, Other }

/// One entry of a folder, or the entry at a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub kind: EntryKind,
    pub len: u64,
    /// Last write, nanoseconds since the Unix epoch (0 when the platform has none): compared for equality only.
    pub modified: u64,
}

fn unsupported<'a, T: Send + 'a>() -> FileFuture<'a, T> { Box::pin(async { Err(FileError::Unsupported) }) }

pub trait Files: Send + Sync {
    /// Refuse before allocating beyond `maximum`; read in bounded pieces and observe cancellation.
    fn read<'a>(&'a self, target: &'a FileTarget, maximum: usize, cancel: &'a Cancel) -> FileFuture<'a, Arc<[u8]>>;
    /// Stage beside the destination, flush, then cross `begin_commit` and atomically replace it.
    /// Every failure before that boundary preserves the destination and removes only this call's stage.
    fn replace<'a>(&'a self, target: &'a FileTarget, bytes: &'a [u8], cancel: &'a Cancel) -> FileFuture<'a, ()>;
    /// The entries of the folder `dir` (`.` and `..` excluded), each from its own metadata, links not followed.
    /// Refuses with `TooLarge` past `maximum` entries rather than truncating; `NotFound` when `dir` is missing.
    fn list<'a>(&'a self, dir: &'a FileTarget, maximum: usize, cancel: &'a Cancel) -> FileFuture<'a, Vec<DirEntry>> {
        let _ = (dir, maximum, cancel);
        unsupported()
    }
    /// The entry at `target` from its own metadata (a link is reported as `Link`), or `None` when nothing is there.
    fn entry<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, Option<DirEntry>> {
        let _ = (target, cancel);
        unsupported()
    }
    /// Creates the folder `target` (its parent must exist); `Exists` when anything is already there.
    fn create_dir_new<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> {
        let _ = (target, cancel);
        unsupported()
    }
    /// Moves `from` to `to` on one volume in one step, never replacing: `Exists` when `to` is taken (a rename that
    /// changes only the case of the same entry is allowed). Nothing changes on any failure.
    fn move_new<'a>(&'a self, from: &'a FileTarget, to: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> {
        let _ = (from, to, cancel);
        unsupported()
    }
    /// Writes `bytes` to a stage beside `target`, flushes it, then commits by linking the stage to `target`, which
    /// refuses an existing name (`Exists`). The link is the commit point: before it nothing is at `target`; the stage is
    /// removed on every path. Cancellation is observed up to `Cancel::begin_commit`, just before the link.
    fn create_new<'a>(&'a self, target: &'a FileTarget, bytes: &'a [u8], cancel: &'a Cancel) -> FileFuture<'a, ()> {
        let _ = (target, bytes, cancel);
        unsupported()
    }
    /// Sends `target` (a file or a folder with its contents) to the Recycle Bin. Never deletes permanently: where the
    /// bin cannot take it the call fails and `target` stays.
    fn recycle<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> {
        let _ = (target, cancel);
        unsupported()
    }
    /// Removes a file the caller created itself in the same operation (its rollback); never anything else.
    fn remove_own<'a>(&'a self, target: &'a FileTarget) -> FileFuture<'a, ()> {
        let _ = target;
        unsupported()
    }
}
/// Developer export producer; invoked on the file worker, never on the interface.
#[cfg(feature = "devtools")]
pub type StreamBody<'a> = Box<dyn FnOnce(&mut dyn std::io::Write) -> Result<(), FileError> + Send + 'a>;
#[cfg(feature = "devtools")]
pub trait StreamFiles: Send + Sync {
    fn replace_stream<'a>(&'a self, target: &'a FileTarget, body: StreamBody<'a>, cancel: &'a Cancel) -> FileFuture<'a, ()>;
}

/// Failure injection belongs to the service, so document tests exercise the real host workflow.
pub mod fake {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Failure { #[default] None, ReadOnly, Full, CancelBeforeCommit }
    #[derive(Default)]
    pub struct MemoryFiles { files: Mutex<HashMap<FileTarget, Arc<[u8]>>>, failure: Mutex<Failure>, tree: Mutex<Tree> }
    /// Folders, links and write stamps of the in-memory tree (files are `files`).
    #[derive(Default)]
    struct Tree { folders: std::collections::BTreeSet<std::path::PathBuf>, links: std::collections::BTreeSet<std::path::PathBuf>, stamps: HashMap<FileTarget, u64>, serial: u64, failures: Vec<(Op, std::path::PathBuf, FileError)>, bin: Vec<std::path::PathBuf> }
    /// A write call a test makes fail once, at a path.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Op { CreateDir, Move, CreateNew, Recycle, Remove }
    impl MemoryFiles {
        pub fn put(&self, target: FileTarget, bytes: Arc<[u8]>) {
            let mut tree = self.tree.lock().unwrap_or_else(|e| e.into_inner());
            tree.serial += 1;
            let stamp = tree.serial;
            tree.stamps.insert(target.clone(), stamp);
            drop(tree);
            self.files.lock().unwrap_or_else(|e| e.into_inner()).insert(target, bytes);
        }
        /// A folder (and its ancestors) of the in-memory tree.
        pub fn mkdir(&self, path: impl Into<std::path::PathBuf>) {
            let mut tree = self.tree.lock().unwrap_or_else(|e| e.into_inner());
            let mut path: std::path::PathBuf = path.into();
            loop { tree.folders.insert(path.clone()); if !path.pop() || path.as_os_str().is_empty() { break; } }
        }
        /// A link entry (a symbolic link or junction) at `path`.
        pub fn link(&self, path: impl Into<std::path::PathBuf>) { self.tree.lock().unwrap_or_else(|e| e.into_inner()).links.insert(path.into()); }
        /// The next `op` on `path` (its `from` for a move) fails with `error` and changes nothing.
        pub fn fail_at(&self, op: Op, path: impl Into<std::path::PathBuf>, error: FileError) {
            self.tree.lock().unwrap_or_else(|e| e.into_inner()).failures.push((op, path.into(), error));
        }
        /// What was sent to the Recycle Bin, in order.
        pub fn recycled(&self) -> Vec<std::path::PathBuf> { self.tree.lock().unwrap_or_else(|e| e.into_inner()).bin.clone() }
        /// Every file and folder under `root` with the files' bytes, sorted: what a test compares before and after.
        pub fn snapshot(&self, root: &std::path::Path) -> Vec<(std::path::PathBuf, Option<Arc<[u8]>>)> {
            let mut all: Vec<_> = self.files.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(t, _)| t.path().starts_with(root)).map(|(t, b)| (t.path().to_path_buf(), Some(b.clone()))).collect();
            all.extend(self.tree.lock().unwrap_or_else(|e| e.into_inner()).folders.iter().filter(|f| f.starts_with(root)).map(|f| (f.clone(), None)));
            all.sort_by(|a, b| a.0.cmp(&b.0));
            all
        }
        fn failure(&self, op: Op, path: &std::path::Path) -> Result<(), FileError> {
            let mut tree = self.tree.lock().unwrap_or_else(|e| e.into_inner());
            match tree.failures.iter().position(|(o, p, _)| *o == op && p == path) {
                Some(index) => Err(tree.failures.remove(index).2),
                None => Ok(()),
            }
        }
        fn exists(&self, path: &std::path::Path) -> bool { self.entry_at(path).is_some() }
        /// Removes a file (an external change).
        pub fn remove(&self, target: &FileTarget) { self.files.lock().unwrap_or_else(|e| e.into_inner()).remove(target); }
        fn entry_at(&self, path: &std::path::Path) -> Option<DirEntry> {
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            let tree = self.tree.lock().unwrap_or_else(|e| e.into_inner());
            if tree.links.contains(path) { return Some(DirEntry { name, kind: EntryKind::Link, len: 0, modified: 0 }); }
            if tree.folders.contains(path) { return Some(DirEntry { name, kind: EntryKind::Folder, len: 0, modified: 0 }); }
            let target = FileTarget::new(path);
            let modified = tree.stamps.get(&target).copied().unwrap_or(0);
            drop(tree);
            self.get(&target).map(|bytes| DirEntry { name, kind: EntryKind::File, len: bytes.len() as u64, modified })
        }
        pub fn get(&self, target: &FileTarget) -> Option<Arc<[u8]>> { self.files.lock().unwrap_or_else(|e| e.into_inner()).get(target).cloned() }
        pub fn fail(&self, failure: Failure) { *self.failure.lock().unwrap_or_else(|e| e.into_inner()) = failure; }
    }
    impl Files for MemoryFiles {
        fn read<'a>(&'a self, target: &'a FileTarget, maximum: usize, cancel: &'a Cancel) -> FileFuture<'a, Arc<[u8]>> {
            Box::pin(async move {
                if cancel.is_cancelled() { return Err(FileError::Cancelled); }
                let bytes = self.get(target).ok_or_else(|| FileError::Io("missing file".into()))?;
                if bytes.len() > maximum { return Err(FileError::TooLarge); }
                Ok(bytes)
            })
        }
        fn replace<'a>(&'a self, target: &'a FileTarget, bytes: &'a [u8], cancel: &'a Cancel) -> FileFuture<'a, ()> {
            Box::pin(async move {
                let failure = *self.failure.lock().unwrap_or_else(|e| e.into_inner());
                if failure == Failure::ReadOnly { return Err(FileError::ReadOnly); }
                if cancel.is_cancelled() { return Err(FileError::Cancelled); }
                let staged = Arc::from(bytes);
                // The write has staged data, but has not replaced its target. Model a failed flush
                // or a cancellation at that boundary, not a refusal before saving even started.
                match failure {
                    Failure::Full => return Err(FileError::Full),
                    Failure::CancelBeforeCommit => { cancel.cancel(); }
                    _ => {}
                }
                if !cancel.begin_commit() { return Err(FileError::Cancelled); }
                self.put(target.clone(), staged);
                Ok(())
            })
        }
        fn list<'a>(&'a self, dir: &'a FileTarget, maximum: usize, cancel: &'a Cancel) -> FileFuture<'a, Vec<DirEntry>> {
            Box::pin(async move {
                if cancel.is_cancelled() { return Err(FileError::Cancelled); }
                if self.entry_at(dir.path()).map(|entry| entry.kind) != Some(EntryKind::Folder) { return Err(FileError::NotFound); }
                let mut paths: std::collections::BTreeSet<std::path::PathBuf> = self.files.lock().unwrap_or_else(|e| e.into_inner()).keys().map(|target| target.path().to_path_buf()).collect();
                { let tree = self.tree.lock().unwrap_or_else(|e| e.into_inner()); paths.extend(tree.folders.iter().cloned()); paths.extend(tree.links.iter().cloned()); }
                let children: Vec<_> = paths.into_iter().filter(|path| path.parent() == Some(dir.path())).collect();
                if children.len() > maximum { return Err(FileError::TooLarge); }
                Ok(children.iter().filter_map(|path| self.entry_at(path)).collect())
            })
        }
        fn entry<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, Option<DirEntry>> {
            Box::pin(async move { if cancel.is_cancelled() { return Err(FileError::Cancelled); } Ok(self.entry_at(target.path())) })
        }
        fn create_dir_new<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> {
            Box::pin(async move {
                if cancel.is_cancelled() { return Err(FileError::Cancelled); }
                self.failure(Op::CreateDir, target.path())?;
                if self.exists(target.path()) { return Err(FileError::Exists); }
                if !target.path().parent().is_some_and(|parent| self.entry_at(parent).is_some_and(|e| e.kind == EntryKind::Folder)) { return Err(FileError::NotFound); }
                self.tree.lock().unwrap_or_else(|e| e.into_inner()).folders.insert(target.path().to_path_buf());
                Ok(())
            })
        }
        fn move_new<'a>(&'a self, from: &'a FileTarget, to: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> {
            Box::pin(async move {
                if cancel.is_cancelled() { return Err(FileError::Cancelled); }
                self.failure(Op::Move, from.path())?;
                let Some(entry) = self.entry_at(from.path()) else { return Err(FileError::NotFound) };
                let same = from.path().to_string_lossy().to_lowercase() == to.path().to_string_lossy().to_lowercase();
                if self.exists(to.path()) && !same { return Err(FileError::Exists); }
                if entry.kind == EntryKind::Folder {
                    let mut tree = self.tree.lock().unwrap_or_else(|e| e.into_inner());
                    let moved: Vec<_> = tree.folders.iter().filter(|f| f.starts_with(from.path())).cloned().collect();
                    for folder in moved { tree.folders.remove(&folder); tree.folders.insert(to.path().join(folder.strip_prefix(from.path()).unwrap_or(&folder))); }
                    drop(tree);
                    let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());
                    let moved: Vec<_> = files.keys().filter(|t| t.path().starts_with(from.path())).cloned().collect();
                    for target in moved { if let Some(bytes) = files.remove(&target) { files.insert(FileTarget::new(to.path().join(target.path().strip_prefix(from.path()).unwrap_or(target.path()))), bytes); } }
                } else {
                    let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(bytes) = files.remove(from) { files.insert(to.clone(), bytes); }
                }
                Ok(())
            })
        }
        fn create_new<'a>(&'a self, target: &'a FileTarget, bytes: &'a [u8], cancel: &'a Cancel) -> FileFuture<'a, ()> {
            Box::pin(async move {
                if cancel.is_cancelled() { return Err(FileError::Cancelled); }
                self.failure(Op::CreateNew, target.path())?;
                if !cancel.begin_commit() { return Err(FileError::Cancelled); }
                if self.exists(target.path()) { return Err(FileError::Exists); }
                self.put(target.clone(), Arc::from(bytes));
                Ok(())
            })
        }
        fn recycle<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> {
            Box::pin(async move {
                if cancel.is_cancelled() { return Err(FileError::Cancelled); }
                self.failure(Op::Recycle, target.path())?;
                if !self.exists(target.path()) { return Err(FileError::NotFound); }
                self.files.lock().unwrap_or_else(|e| e.into_inner()).retain(|t, _| !t.path().starts_with(target.path()));
                let mut tree = self.tree.lock().unwrap_or_else(|e| e.into_inner());
                tree.folders.retain(|f| !f.starts_with(target.path()));
                tree.bin.push(target.path().to_path_buf());
                Ok(())
            })
        }
        fn remove_own<'a>(&'a self, target: &'a FileTarget) -> FileFuture<'a, ()> {
            Box::pin(async move {
                self.failure(Op::Remove, target.path())?;
                self.files.lock().unwrap_or_else(|e| e.into_inner()).remove(target).map(|_| ()).ok_or(FileError::NotFound)
            })
        }
    }
}
