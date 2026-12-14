//! Asynchronous document file service. The core owns targets; dialogs are core effects.
//!
//! A file is a [`FileTarget`]: an opaque target only the platform opens, backed by a path (a file the platform can
//! replace atomically) or by a content address (a document of a provider the person chose, such as Android's
//! `content://`, read and written whole and never replaced atomically). [`Routed`] is the `Files` of a platform with
//! both: paths go to its local files, content addresses to its [`ContentProvider`].
use std::future::Future;
use std::hash::{Hash, Hasher};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use crate::Cancel;

/// What a file is to the core: where the platform finds it, the name a person sees, and its type where the platform
/// knows it (a picker's or a provider's MIME type). Two targets are the same file when they name the same path or the
/// same address; the display name and the type do not take part.
#[derive(Clone, Debug)]
pub struct FileTarget {
    at: At,
    mime: Option<Arc<str>>,
}

#[derive(Clone, Debug)]
enum At {
    Path(PathBuf),
    Content { address: Arc<str>, name: Arc<str>, read_only: bool },
}

impl PartialEq for FileTarget {
    fn eq(&self, other: &Self) -> bool {
        match (&self.at, &other.at) {
            (At::Path(a), At::Path(b)) => a == b,
            (At::Content { address: a, .. }, At::Content { address: b, .. }) => a == b,
            _ => false,
        }
    }
}
impl Eq for FileTarget {}
impl Hash for FileTarget {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match &self.at {
            At::Path(path) => { 0u8.hash(state); path.hash(state) }
            At::Content { address, .. } => { 1u8.hash(state); address.hash(state) }
        }
    }
}

impl FileTarget {
    /// A file at a path.
    pub fn new(path: impl Into<PathBuf>) -> Self { Self { at: At::Path(path.into()), mime: None } }
    /// A provider's document at `address`, shown as `name` (the provider's display name, extension included).
    pub fn content(address: impl Into<String>, name: impl Into<String>) -> Self {
        Self { at: At::Content { address: Arc::from(address.into()), name: Arc::from(name.into()), read_only: false }, mime: None }
    }
    /// Mark a provider's read grant as import-only. The address and display name stay intact, but
    /// a subsequent Save must ask for a different destination, not truncate a shared attachment.
    pub fn read_only(mut self) -> Self {
        if let At::Content { read_only, .. } = &mut self.at { *read_only = true; }
        self
    }
    pub fn is_read_only(&self) -> bool { matches!(self.at, At::Content { read_only: true, .. }) }
    /// The same file, of type `mime`.
    pub fn with_mime(mut self, mime: impl Into<String>) -> Self { self.mime = Some(Arc::from(mime.into())); self }
    pub fn mime(&self) -> Option<&str> { self.mime.as_deref() }
    /// The path, for a file the platform can replace atomically; `None` for a content address.
    pub fn path(&self) -> Option<&Path> { match &self.at { At::Path(path) => Some(path), At::Content { .. } => None } }
    /// The content address; `None` for a path.
    pub fn address(&self) -> Option<&str> { match &self.at { At::Content { address, .. } => Some(address), At::Path(_) => None } }
    /// Whether the platform can replace it atomically (a path). A content address can only be written over.
    pub fn replaceable(&self) -> bool { matches!(self.at, At::Path(_)) }
    /// The name a person sees: a path's file name, a content address's display name.
    pub fn name(&self) -> String {
        match &self.at {
            At::Path(path) => path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
            At::Content { name, .. } => name.to_string(),
        }
    }
    /// The name without its extension.
    pub fn stem(&self) -> String {
        let name = self.name();
        match name.rfind('.') { Some(dot) if dot > 0 => name[..dot].to_string(), _ => name }
    }
    /// The extension of the name, lower case, without its dot.
    pub fn extension(&self) -> Option<String> {
        let name = self.name();
        name.rfind('.').filter(|dot| *dot > 0 && *dot + 1 < name.len()).map(|dot| name[dot + 1..].to_ascii_lowercase())
    }
    pub fn has_extension(&self, extension: &str) -> bool { self.extension().is_some_and(|own| own.eq_ignore_ascii_case(extension)) }
    /// A file named `name` in the same folder: only a path has one (a provider's documents have no folder the core can
    /// name).
    pub fn sibling(&self, name: &str) -> Option<FileTarget> {
        let path = self.path()?;
        Some(FileTarget::new(path.parent().map_or_else(|| PathBuf::from(name), |parent| parent.join(name))))
    }
    /// The same file under the display name its provider gives it now (a provider may rename a document it creates,
    /// `Walk.styk` to `Walk (1).styk`). A path's name is its own, so a path is returned unchanged.
    pub fn named(&self, name: &str) -> FileTarget {
        match &self.at {
            At::Content { address, read_only, .. } => FileTarget { at: At::Content { address: address.clone(), name: Arc::from(name), read_only: *read_only }, mime: self.mime.clone() },
            At::Path(_) => self.clone(),
        }
    }
    /// The text a list keeps it under: the path, or the address.
    pub fn key(&self) -> String {
        match &self.at { At::Path(path) => path.to_string_lossy().into_owned(), At::Content { address, .. } => address.to_string() }
    }
    /// The target a list's `key` names: a content address when it has a scheme (`content://…`), else a path. A content
    /// address without a kept `name` is shown under the last part of its address.
    pub fn from_key(key: &str, name: Option<&str>) -> FileTarget {
        if Self::is_address(key) {
            FileTarget::content(key, name.map_or_else(|| address_name(key), str::to_string))
        } else {
            FileTarget::new(key)
        }
    }
    /// Whether `text` is a content address (`scheme://…`) rather than a path. A drive letter (`C:\`) is a path.
    pub fn is_address(text: &str) -> bool {
        let Some((scheme, rest)) = text.split_once("://") else { return false };
        scheme.len() > 1 && scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c)) && !rest.is_empty()
    }
}

/// The readable end of an address: its last segment, percent-decoded, after its last `/` or `:`
/// (`…/document/primary%3ADocuments%2FWalk.styk` is `Walk.styk`).
fn address_name(address: &str) -> String {
    let last = address.rsplit('/').next().unwrap_or(address);
    let bytes = last.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = |at: usize| bytes.get(at).and_then(|b| (*b as char).to_digit(16));
        match (bytes[index], hex(index + 1), hex(index + 2)) {
            (b'%', Some(high), Some(low)) => { decoded.push((high * 16 + low) as u8); index += 3; }
            (byte, _, _) => { decoded.push(byte); index += 1; }
        }
    }
    let text = String::from_utf8_lossy(&decoded).into_owned();
    text.rsplit(['/', ':']).next().filter(|tail| !tail.is_empty()).unwrap_or(&text).to_string()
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
    /// The app may not reach the file (any more): the permission the person gave for a provider's document was
    /// withdrawn, or never kept.
    Denied,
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
    /// A content address cannot be replaced atomically (see [`Routed`]): the core writes one only from a copy it keeps.
    fn replace<'a>(&'a self, target: &'a FileTarget, bytes: &'a [u8], cancel: &'a Cancel) -> FileFuture<'a, ()>;
    /// The entries of the folder `dir` (`.` and `..` excluded), each from its own metadata, links not followed.
    /// Refuses with `TooLarge` past `maximum` entries rather than truncating; `NotFound` when `dir` is missing.
    fn list<'a>(&'a self, dir: &'a FileTarget, maximum: usize, cancel: &'a Cancel) -> FileFuture<'a, Vec<DirEntry>> {
        let _ = (dir, maximum, cancel);
        unsupported()
    }
    /// The entry at `target` from its own metadata (a link is reported as `Link`), or `None` when nothing is there.
    /// A provider's document answers with the provider's name, size and last change.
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
    /// bin cannot take it (or the platform has none) the call fails and `target` stays.
    fn recycle<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> {
        let _ = (target, cancel);
        unsupported()
    }
    /// Removes a file the caller created itself in the same operation (its rollback); never anything else.
    fn remove_own<'a>(&'a self, target: &'a FileTarget) -> FileFuture<'a, ()> {
        let _ = target;
        unsupported()
    }
    /// Keeps the app's access to `target` across restarts, for a list that names it (a provider's persisted
    /// permission). Nothing to keep for a path.
    fn keep<'a>(&'a self, target: &'a FileTarget) -> FileFuture<'a, ()> {
        let _ = target;
        Box::pin(async { Ok(()) })
    }
    /// Lets kept access go: no list names `target` any more. Never refused.
    fn forget<'a>(&'a self, target: &'a FileTarget) -> FileFuture<'a, ()> {
        let _ = target;
        Box::pin(async { Ok(()) })
    }
}
/// Developer export producer; invoked on the file worker, never on the interface.
#[cfg(feature = "devtools")]
pub type StreamBody<'a> = Box<dyn FnOnce(&mut dyn std::io::Write) -> Result<(), FileError> + Send + 'a>;
#[cfg(feature = "devtools")]
pub trait StreamFiles: Send + Sync {
    fn replace_stream<'a>(&'a self, target: &'a FileTarget, body: StreamBody<'a>, cancel: &'a Cancel) -> FileFuture<'a, ()>;
}

/// What the provider says of one of its documents.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Described {
    /// Its display name, extension included (`DISPLAY_NAME`).
    pub name: String,
    /// Its size in bytes, when the provider says (`SIZE`).
    pub len: Option<u64>,
    /// Its last change in nanoseconds since the Unix epoch, when the provider says (`LAST_MODIFIED`, optional per
    /// provider).
    pub modified: Option<u64>,
    /// Its MIME type (`MIME_TYPE`).
    pub mime: Option<String>,
}

/// The documents of a provider the person chose (Android's Storage Access Framework): everything the core needs from
/// the platform half that reaches it. On Android the front end's Kotlin half implements it through the binding
/// (`ContentResolver.openFileDescriptor`, `DocumentsContract`, `takePersistableUriPermission`); [`fake::MemoryProvider`]
/// stands in for it in tests. Every call is made on a worker of the core, never on an interface thread, and may block.
/// An address the app holds no permission for answers [`FileError::Denied`]; one that is gone answers
/// [`FileError::NotFound`].
pub trait ContentProvider: Send + Sync {
    /// The document from its start, for reading (mode `"r"`).
    fn reader(&self, address: &str) -> Result<Box<dyn std::io::Read + Send>, FileError>;
    /// The document from its start, truncated, for writing (mode `"wt"`). Opening it discards what it held: its
    /// content is whole again only once [`ContentWriter::finish`] answers `Ok`.
    fn writer(&self, address: &str) -> Result<Box<dyn ContentWriter>, FileError>;
    /// What the provider says of the document; `None` when it is gone.
    fn describe(&self, address: &str) -> Result<Option<Described>, FileError>;
    /// Keeps the permission to read and write the document across restarts.
    fn keep(&self, address: &str) -> Result<(), FileError>;
    /// Releases a kept permission.
    fn forget(&self, address: &str);
}

/// A provider's document open for writing.
pub trait ContentWriter: std::io::Write + Send {
    /// Flushes what was written to the provider (the descriptor's `fsync`) and closes it: `Ok` means the provider holds
    /// all of it. Dropping a writer without finishing abandons the write.
    fn finish(self: Box<Self>) -> Result<(), FileError>;
}

const PIECE: usize = 256 * 1024;

fn cancelled(cancel: &Cancel) -> Result<(), FileError> {
    if cancel.is_cancelled() { Err(FileError::Cancelled) } else { Ok(()) }
}

fn io(error: std::io::Error) -> FileError {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => FileError::Denied,
        std::io::ErrorKind::NotFound => FileError::NotFound,
        std::io::ErrorKind::StorageFull => FileError::Full,
        _ => FileError::Io(error.to_string()),
    }
}

/// The files of a platform with a provider: a path goes to `local`, a content address to `content`.
///
/// A content address is read in bounded pieces. It cannot be replaced atomically: `replace` crosses the commit boundary
/// before the document is opened for writing (which truncates it), so a cancel or failure before then changes nothing,
/// and a failure after it can leave the document partly written. That is why the core never makes a content address the
/// only copy of a project: it writes one only from a copy it keeps in the app's own storage and has read back
/// (`styk_core::file_actions::write_out`). The folder calls and `create_new` are paths only.
pub struct Routed {
    local: Arc<dyn Files>,
    content: Arc<dyn ContentProvider>,
}

impl Routed {
    pub fn new(local: Arc<dyn Files>, content: Arc<dyn ContentProvider>) -> Routed {
        Routed { local, content }
    }
}

impl Files for Routed {
    fn read<'a>(&'a self, target: &'a FileTarget, maximum: usize, cancel: &'a Cancel) -> FileFuture<'a, Arc<[u8]>> {
        let Some(address) = target.address() else { return self.local.read(target, maximum, cancel) };
        Box::pin(async move {
            cancelled(cancel)?;
            let mut reader = self.content.reader(address)?;
            let mut bytes = Vec::new();
            let mut buffer = vec![0; PIECE.min(maximum.saturating_add(1))];
            loop {
                cancelled(cancel)?;
                // At most one byte past the limit is ever read.
                let room = buffer.len().min(maximum.saturating_sub(bytes.len()).saturating_add(1));
                let count = match reader.read(&mut buffer[..room]) {
                    Ok(count) => count,
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(error) => return Err(io(error)),
                };
                if count == 0 { break; }
                if count > maximum.saturating_sub(bytes.len()) { return Err(FileError::TooLarge); }
                bytes.try_reserve(count).map_err(|_| FileError::TooLarge)?;
                bytes.extend_from_slice(&buffer[..count]);
            }
            cancelled(cancel)?;
            Ok(Arc::from(bytes))
        })
    }

    fn replace<'a>(&'a self, target: &'a FileTarget, bytes: &'a [u8], cancel: &'a Cancel) -> FileFuture<'a, ()> {
        let Some(address) = target.address() else { return self.local.replace(target, bytes, cancel) };
        Box::pin(async move {
            cancelled(cancel)?;
            if target.is_read_only() { return Err(FileError::Denied); }
            // A missing permission or document is said before anything is touched.
            if self.content.describe(address)?.is_none() { return Err(FileError::NotFound); }
            if !cancel.begin_commit() { return Err(FileError::Cancelled); }
            let mut writer = self.content.writer(address)?;
            for piece in bytes.chunks(PIECE) {
                writer.write_all(piece).map_err(io)?;
            }
            writer.finish()
        })
    }

    fn list<'a>(&'a self, dir: &'a FileTarget, maximum: usize, cancel: &'a Cancel) -> FileFuture<'a, Vec<DirEntry>> {
        if dir.address().is_some() { return unsupported(); }
        self.local.list(dir, maximum, cancel)
    }

    fn entry<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, Option<DirEntry>> {
        let Some(address) = target.address() else { return self.local.entry(target, cancel) };
        Box::pin(async move {
            cancelled(cancel)?;
            Ok(self.content.describe(address)?.map(|described| DirEntry { name: described.name, kind: EntryKind::File, len: described.len.unwrap_or(0), modified: described.modified.unwrap_or(0) }))
        })
    }

    fn create_dir_new<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> {
        if target.address().is_some() { return unsupported(); }
        self.local.create_dir_new(target, cancel)
    }

    fn move_new<'a>(&'a self, from: &'a FileTarget, to: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> {
        if from.address().is_some() || to.address().is_some() { return unsupported(); }
        self.local.move_new(from, to, cancel)
    }

    fn create_new<'a>(&'a self, target: &'a FileTarget, bytes: &'a [u8], cancel: &'a Cancel) -> FileFuture<'a, ()> {
        if target.address().is_some() { return unsupported(); }
        self.local.create_new(target, bytes, cancel)
    }

    fn recycle<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> {
        if target.address().is_some() { return unsupported(); }
        self.local.recycle(target, cancel)
    }

    fn remove_own<'a>(&'a self, target: &'a FileTarget) -> FileFuture<'a, ()> {
        if target.address().is_some() { return unsupported(); }
        self.local.remove_own(target)
    }

    fn keep<'a>(&'a self, target: &'a FileTarget) -> FileFuture<'a, ()> {
        let Some(address) = target.address() else { return self.local.keep(target) };
        Box::pin(async move { self.content.keep(address) })
    }

    fn forget<'a>(&'a self, target: &'a FileTarget) -> FileFuture<'a, ()> {
        let Some(address) = target.address() else { return self.local.forget(target) };
        Box::pin(async move {
            self.content.forget(address);
            Ok(())
        })
    }
}

/// Failure injection belongs to the service, so document tests exercise the real host workflow.
pub mod fake {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Failure { #[default] None, ReadOnly, Full, CancelBeforeCommit }
    /// Files at paths, in memory. A content address is not a path: hand those to [`MemoryProvider`] through [`Routed`].
    #[derive(Default)]
    pub struct MemoryFiles { files: Mutex<HashMap<FileTarget, Arc<[u8]>>>, failure: Mutex<Failure>, tree: Mutex<Tree> }
    /// Folders, links and write stamps of the in-memory tree (files are `files`).
    #[derive(Default)]
    struct Tree { folders: std::collections::BTreeSet<std::path::PathBuf>, links: std::collections::BTreeSet<std::path::PathBuf>, stamps: HashMap<FileTarget, u64>, serial: u64, failures: Vec<(Op, std::path::PathBuf, FileError)>, bin: Vec<std::path::PathBuf> }
    /// A write call a test makes fail once, at a path.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Op { CreateDir, Move, CreateNew, Recycle, Remove, Replace }
    /// The path of a target this fake can hold.
    fn at(target: &FileTarget) -> Result<&std::path::Path, FileError> { target.path().ok_or(FileError::Unsupported) }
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
            let mut all: Vec<_> = self.files.lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(|(t, b)| t.path().filter(|path| path.starts_with(root)).map(|path| (path.to_path_buf(), Some(b.clone())))).collect();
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
                at(target)?;
                if cancel.is_cancelled() { return Err(FileError::Cancelled); }
                let bytes = self.get(target).ok_or_else(|| FileError::Io("missing file".into()))?;
                if bytes.len() > maximum { return Err(FileError::TooLarge); }
                Ok(bytes)
            })
        }
        fn replace<'a>(&'a self, target: &'a FileTarget, bytes: &'a [u8], cancel: &'a Cancel) -> FileFuture<'a, ()> {
            Box::pin(async move {
                let path = at(target)?;
                let failure = *self.failure.lock().unwrap_or_else(|e| e.into_inner());
                if failure == Failure::ReadOnly { return Err(FileError::ReadOnly); }
                if cancel.is_cancelled() { return Err(FileError::Cancelled); }
                self.failure(Op::Replace, path)?;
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
                let dir = at(dir)?;
                if cancel.is_cancelled() { return Err(FileError::Cancelled); }
                if self.entry_at(dir).map(|entry| entry.kind) != Some(EntryKind::Folder) { return Err(FileError::NotFound); }
                let mut paths: std::collections::BTreeSet<std::path::PathBuf> = self.files.lock().unwrap_or_else(|e| e.into_inner()).keys().filter_map(|target| target.path().map(std::path::Path::to_path_buf)).collect();
                { let tree = self.tree.lock().unwrap_or_else(|e| e.into_inner()); paths.extend(tree.folders.iter().cloned()); paths.extend(tree.links.iter().cloned()); }
                let children: Vec<_> = paths.into_iter().filter(|path| path.parent() == Some(dir)).collect();
                if children.len() > maximum { return Err(FileError::TooLarge); }
                Ok(children.iter().filter_map(|path| self.entry_at(path)).collect())
            })
        }
        fn entry<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, Option<DirEntry>> {
            Box::pin(async move { let path = at(target)?; if cancel.is_cancelled() { return Err(FileError::Cancelled); } Ok(self.entry_at(path)) })
        }
        fn create_dir_new<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> {
            Box::pin(async move {
                let path = at(target)?;
                if cancel.is_cancelled() { return Err(FileError::Cancelled); }
                self.failure(Op::CreateDir, path)?;
                if self.exists(path) { return Err(FileError::Exists); }
                if !path.parent().is_some_and(|parent| self.entry_at(parent).is_some_and(|e| e.kind == EntryKind::Folder)) { return Err(FileError::NotFound); }
                self.tree.lock().unwrap_or_else(|e| e.into_inner()).folders.insert(path.to_path_buf());
                Ok(())
            })
        }
        fn move_new<'a>(&'a self, from: &'a FileTarget, to: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> {
            Box::pin(async move {
                let (from_path, to_path) = (at(from)?, at(to)?);
                if cancel.is_cancelled() { return Err(FileError::Cancelled); }
                self.failure(Op::Move, from_path)?;
                let Some(entry) = self.entry_at(from_path) else { return Err(FileError::NotFound) };
                let same = from_path.to_string_lossy().to_lowercase() == to_path.to_string_lossy().to_lowercase();
                if self.exists(to_path) && !same { return Err(FileError::Exists); }
                if entry.kind == EntryKind::Folder {
                    let mut tree = self.tree.lock().unwrap_or_else(|e| e.into_inner());
                    let moved: Vec<_> = tree.folders.iter().filter(|f| f.starts_with(from_path)).cloned().collect();
                    for folder in moved { tree.folders.remove(&folder); tree.folders.insert(to_path.join(folder.strip_prefix(from_path).unwrap_or(&folder))); }
                    drop(tree);
                    let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());
                    let moved: Vec<_> = files.keys().filter(|t| t.path().is_some_and(|path| path.starts_with(from_path))).cloned().collect();
                    for target in moved {
                        if let (Some(bytes), Some(path)) = (files.remove(&target), target.path()) {
                            files.insert(FileTarget::new(to_path.join(path.strip_prefix(from_path).unwrap_or(path))), bytes);
                        }
                    }
                } else {
                    let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(bytes) = files.remove(from) { files.insert(to.clone(), bytes); }
                }
                Ok(())
            })
        }
        fn create_new<'a>(&'a self, target: &'a FileTarget, bytes: &'a [u8], cancel: &'a Cancel) -> FileFuture<'a, ()> {
            Box::pin(async move {
                let path = at(target)?;
                if cancel.is_cancelled() { return Err(FileError::Cancelled); }
                self.failure(Op::CreateNew, path)?;
                if !cancel.begin_commit() { return Err(FileError::Cancelled); }
                if self.exists(path) { return Err(FileError::Exists); }
                self.put(target.clone(), Arc::from(bytes));
                Ok(())
            })
        }
        fn recycle<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> {
            Box::pin(async move {
                let path = at(target)?;
                if cancel.is_cancelled() { return Err(FileError::Cancelled); }
                self.failure(Op::Recycle, path)?;
                if !self.exists(path) { return Err(FileError::NotFound); }
                self.files.lock().unwrap_or_else(|e| e.into_inner()).retain(|t, _| !t.path().is_some_and(|own| own.starts_with(path)));
                let mut tree = self.tree.lock().unwrap_or_else(|e| e.into_inner());
                tree.folders.retain(|f| !f.starts_with(path));
                tree.bin.push(path.to_path_buf());
                Ok(())
            })
        }
        fn remove_own<'a>(&'a self, target: &'a FileTarget) -> FileFuture<'a, ()> {
            Box::pin(async move {
                self.failure(Op::Remove, at(target)?)?;
                self.files.lock().unwrap_or_else(|e| e.into_inner()).remove(target).map(|_| ()).ok_or(FileError::NotFound)
            })
        }
    }

    /// A provider's documents in memory, as Android's Storage Access Framework hands them over: each document has an
    /// address, a display name and a permission. A test picks one ([`MemoryProvider::document`]), creates one in a
    /// picker ([`MemoryProvider::create`], renamed as providers do when the name is taken), withdraws a permission
    /// ([`MemoryProvider::revoke`]), or makes the next writes break off part way ([`MemoryProvider::fail_writes_after`]).
    #[derive(Default)]
    pub struct MemoryProvider(Arc<Mutex<Provided>>);
    #[derive(Default)]
    struct Provided {
        documents: std::collections::BTreeMap<String, (String, Arc<[u8]>, u64)>,
        permitted: std::collections::BTreeSet<String>,
        kept: std::collections::BTreeSet<String>,
        serial: u64,
        fail_after: Option<usize>,
    }
    impl MemoryProvider {
        fn lock(&self) -> std::sync::MutexGuard<'_, Provided> { self.0.lock().unwrap_or_else(|e| e.into_inner()) }
        fn add(&self, name: &str, bytes: Arc<[u8]>) -> FileTarget {
            let mut provided = self.lock();
            provided.serial += 1;
            let address = format!("content://fake.provider/document/{}", provided.serial);
            let stamp = provided.serial;
            provided.documents.insert(address.clone(), (name.to_string(), bytes, stamp));
            provided.permitted.insert(address.clone());
            FileTarget::content(address, name)
        }
        /// A document the person picked to open, holding `bytes`.
        pub fn document(&self, name: &str, bytes: &[u8]) -> FileTarget { self.add(name, Arc::from(bytes)) }
        /// A document the person created in a save picker under `name`: empty, and renamed `Walk (1).styk` when a
        /// document of that name exists.
        pub fn create(&self, name: &str) -> FileTarget {
            let taken = |candidate: &str| self.lock().documents.values().any(|(own, _, _)| own == candidate);
            let (stem, extension) = name.rsplit_once('.').map_or((name.to_string(), String::new()), |(stem, extension)| (stem.to_string(), format!(".{extension}")));
            let mut candidate = name.to_string();
            let mut count = 0;
            while taken(&candidate) {
                count += 1;
                candidate = format!("{stem} ({count}){extension}");
            }
            self.add(&candidate, Arc::from(&b""[..]))
        }
        /// What the document holds now.
        pub fn bytes(&self, target: &FileTarget) -> Option<Arc<[u8]>> { self.lock().documents.get(target.address()?).map(|(_, bytes, _)| bytes.clone()) }
        /// The person (or the system) withdrew the app's permission to the document.
        pub fn revoke(&self, target: &FileTarget) {
            let mut provided = self.lock();
            if let Some(address) = target.address() { provided.permitted.remove(address); provided.kept.remove(address); }
        }
        /// A new run of the app: only kept permissions remain.
        pub fn restart(&self) {
            let mut provided = self.lock();
            provided.permitted = provided.kept.clone();
        }
        pub fn kept(&self, target: &FileTarget) -> bool { target.address().is_some_and(|address| self.lock().kept.contains(address)) }
        /// The next writes break off after `bytes` bytes (the document keeps what was written), until `None`.
        pub fn fail_writes_after(&self, bytes: Option<usize>) { self.lock().fail_after = bytes; }
        fn permitted(&self, address: &str) -> Result<(), FileError> {
            let provided = self.lock();
            if !provided.documents.contains_key(address) { return Err(FileError::NotFound); }
            if !provided.permitted.contains(address) { return Err(FileError::Denied); }
            Ok(())
        }
    }
    struct Writer { provided: Arc<Mutex<Provided>>, address: String, written: Vec<u8>, limit: Option<usize> }
    impl Writer {
        fn store(&self) {
            let mut provided = self.provided.lock().unwrap_or_else(|e| e.into_inner());
            provided.serial += 1;
            let stamp = provided.serial;
            if let Some(document) = provided.documents.get_mut(&self.address) { document.1 = Arc::from(self.written.as_slice()); document.2 = stamp; }
        }
    }
    impl std::io::Write for Writer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if let Some(limit) = self.limit {
                let room = limit.saturating_sub(self.written.len());
                self.written.extend_from_slice(&bytes[..room.min(bytes.len())]);
                self.store();
                if room < bytes.len() { return Err(std::io::Error::other("the provider broke the write off")); }
                return Ok(bytes.len());
            }
            self.written.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    }
    impl ContentWriter for Writer {
        fn finish(self: Box<Self>) -> Result<(), FileError> {
            self.store();
            Ok(())
        }
    }
    impl ContentProvider for MemoryProvider {
        fn reader(&self, address: &str) -> Result<Box<dyn std::io::Read + Send>, FileError> {
            self.permitted(address)?;
            let bytes = self.lock().documents.get(address).map(|(_, bytes, _)| bytes.clone()).ok_or(FileError::NotFound)?;
            Ok(Box::new(std::io::Cursor::new(bytes.to_vec())))
        }
        fn writer(&self, address: &str) -> Result<Box<dyn ContentWriter>, FileError> {
            self.permitted(address)?;
            let limit = self.lock().fail_after;
            let writer = Writer { provided: self.0.clone(), address: address.to_string(), written: Vec::new(), limit };
            // Opened "wt": the document is empty from here on until the write finishes.
            writer.store();
            Ok(Box::new(writer))
        }
        fn describe(&self, address: &str) -> Result<Option<Described>, FileError> {
            match self.permitted(address) {
                Err(FileError::NotFound) => return Ok(None),
                other => other?,
            }
            Ok(self.lock().documents.get(address).map(|(name, bytes, stamp)| Described { name: name.clone(), len: Some(bytes.len() as u64), modified: Some(*stamp), mime: None }))
        }
        fn keep(&self, address: &str) -> Result<(), FileError> {
            self.permitted(address)?;
            self.lock().kept.insert(address.to_string());
            Ok(())
        }
        fn forget(&self, address: &str) { self.lock().kept.remove(address); }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{MemoryFiles, MemoryProvider};
    use super::*;
    use crate::worker::run_future;

    #[test]
    fn a_target_is_a_path_or_an_address_with_a_name_and_compares_by_where_it_is() {
        let path = FileTarget::new(Path::new("/work").join("Walk.STYK"));
        assert_eq!((path.name(), path.stem(), path.extension()), ("Walk.STYK".to_string(), "Walk".to_string(), Some("styk".to_string())));
        assert!(path.replaceable() && path.address().is_none());
        assert_eq!(path.sibling("Walk-00001.png").unwrap().path(), Some(Path::new("/work").join("Walk-00001.png").as_path()));
        let content = FileTarget::content("content://provider/document/7", "Walk (1).styk").with_mime("application/octet-stream");
        assert!(!content.replaceable() && content.path().is_none() && content.sibling("x").is_none());
        assert_eq!(content.stem(), "Walk (1)");
        assert_eq!(content.mime(), Some("application/octet-stream"));
        assert_eq!(content, FileTarget::content("content://provider/document/7", "Another name"), "the same address is the same file");
        assert_eq!(content.named("Walk (2).styk").name(), "Walk (2).styk");
        assert_eq!(FileTarget::from_key(&content.key(), Some("Walk (1).styk")), content);
        assert_eq!(FileTarget::from_key("content://com.android.externalstorage.documents/document/primary%3ADocuments%2FWalk.styk", None).name(), "Walk.styk");
        assert!(FileTarget::from_key(r"C:\work\Walk.styk", None).replaceable(), "a drive letter is a path");
        assert!(FileTarget::from_key("/work/Walk.styk", None).replaceable());
    }

    #[test]
    fn routed_files_read_and_write_a_provider_and_keep_paths_local() {
        let local = Arc::new(MemoryFiles::default());
        let provider = Arc::new(MemoryProvider::default());
        let files = Routed::new(local.clone(), provider.clone());
        let cancel = Cancel::new();
        let picked = provider.document("Walk.styk", b"first");
        assert_eq!(&*run_future(files.read(&picked, 64, &cancel)).unwrap(), b"first");
        assert_eq!(run_future(files.read(&picked, 3, &cancel)), Err(FileError::TooLarge), "bounded before it is all read");
        let shared = picked.clone().read_only().named("Read only.styk");
        assert_eq!(picked, shared, "the permission is not the document's identity");
        assert!(shared.is_read_only());
        assert_eq!(&*run_future(files.read(&shared, 64, &cancel)).unwrap(), b"first");
        assert_eq!(run_future(files.replace(&shared, b"forbidden", &Cancel::new())), Err(FileError::Denied));
        assert_eq!(&*provider.bytes(&picked).unwrap(), b"first");
        run_future(files.replace(&picked, b"second", &Cancel::new())).unwrap();
        assert_eq!(&*provider.bytes(&picked).unwrap(), b"second");
        let entry = run_future(files.entry(&picked, &cancel)).unwrap().unwrap();
        assert_eq!((entry.name.as_str(), entry.len), ("Walk.styk", 6));
        // A path never reaches the provider.
        let path = FileTarget::new("/app/projects/Walk.styk");
        run_future(files.replace(&path, b"local", &Cancel::new())).unwrap();
        assert_eq!(&*local.get(&path).unwrap(), b"local");
        // Folder calls are paths only.
        assert_eq!(run_future(files.create_new(&picked, b"x", &Cancel::new())), Err(FileError::Unsupported));
        // A kept permission survives a restart; a withdrawn one is refused, before anything is written.
        run_future(files.keep(&picked)).unwrap();
        provider.restart();
        assert_eq!(&*run_future(files.read(&picked, 64, &cancel)).unwrap(), b"second");
        provider.revoke(&picked);
        assert_eq!(run_future(files.read(&picked, 64, &cancel)), Err(FileError::Denied));
        assert_eq!(run_future(files.replace(&picked, b"third", &Cancel::new())), Err(FileError::Denied));
        assert_eq!(run_future(files.entry(&picked, &cancel)), Err(FileError::Denied));
        // A cancel before the commit boundary leaves the document as it was.
        let other = provider.document("Run.styk", b"kept");
        let cancelled = Cancel::new();
        cancelled.cancel();
        assert_eq!(run_future(files.replace(&other, b"gone", &cancelled)), Err(FileError::Cancelled));
        assert_eq!(&*provider.bytes(&other).unwrap(), b"kept");
    }

    #[test]
    fn a_provider_renames_a_created_document_whose_name_is_taken() {
        let provider = MemoryProvider::default();
        provider.document("Walk.styk", b"");
        assert_eq!(provider.create("Walk.styk").name(), "Walk (1).styk");
        assert_eq!(provider.create("Walk.styk").name(), "Walk (2).styk");
        assert_eq!(provider.create("Run.styk").name(), "Run.styk");
    }
}
