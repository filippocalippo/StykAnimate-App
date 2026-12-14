//! Local document I/O, polled only by the document job worker. No dialog or target state lives here.
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use styk_services::Cancel;
use styk_services::files::{DirEntry, EntryKind, FileError, FileFuture, FileTarget, Files};

static SERIAL: AtomicU64 = AtomicU64::new(0);
const PIECE: usize = 256 * 1024;
#[derive(Default)]
pub struct LocalFiles;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WriteStep { Created, Written, Flushed, Commit, Renamed }
#[cfg(test)]
type Observer = Box<dyn Fn(WriteStep, &Path, &Path)>;
#[cfg(test)]
thread_local! { pub(crate) static WRITE_OBSERVER: std::cell::RefCell<Option<Observer>> = const { std::cell::RefCell::new(None) }; }
#[cfg(test)]
thread_local! { pub(crate) static WRITE_FAILURE: std::cell::Cell<Option<WriteStep>> = const { std::cell::Cell::new(None) }; }
fn observe(step: WriteStep, target: &Path, stage: &Path) -> Result<(), FileError> {
    #[cfg(test)]
    WRITE_OBSERVER.with(|observer| { if let Some(observer) = observer.borrow().as_ref() { observer(step, target, stage); } });
    #[cfg(not(test))]
    let _ = (step, target, stage);
    #[cfg(test)]
    if matches!(step, WriteStep::Created | WriteStep::Written | WriteStep::Flushed)
        && WRITE_FAILURE.with(|failure| failure.get() == Some(step)) { return Err(FileError::Full); }
    Ok(())
}

pub(crate) fn io(error: std::io::Error) -> FileError {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => FileError::ReadOnly,
        std::io::ErrorKind::StorageFull => FileError::Full,
        _ => FileError::Io(error.to_string()),
    }
}
/// The path of a target these files can open: a content address is another platform half's (`styk_services::files::Routed`).
pub(crate) fn local(target: &FileTarget) -> Result<&Path, FileError> {
    target.path().ok_or(FileError::Unsupported)
}
pub(crate) fn cancelled(cancel: &Cancel) -> Result<(), FileError> {
    if cancel.is_cancelled() { Err(FileError::Cancelled) } else { Ok(()) }
}
struct Stage { path: PathBuf, committed: bool }
impl Drop for Stage {
    fn drop(&mut self) { if !self.committed { let _ = fs::remove_file(&self.path); } }
}

// Android's app sandbox can deny hard links even inside its own files directory. Move the
// flushed sibling with the platform's no-replace primitive. Never fall back to a plain rename
// after an existence check. A failed move still owns its stage; a successful move no longer does.
#[cfg(any(target_os = "android", test))]
impl Stage {
    fn commit_new_by_move(mut self, destination: &Path) -> Result<(), FileError> {
        move_no_replace(&self.path, destination).map_err(exclusive)?;
        self.committed = true;
        Ok(())
    }
}

/// Shared bounded reader for documents and small preference files; worker-only.
pub(crate) fn read_bounded(mut file: File, maximum: usize, cancel: &Cancel) -> Result<Arc<[u8]>, FileError> {
    cancelled(cancel)?;
    let length = usize::try_from(file.metadata().map_err(io)?.len()).map_err(|_| FileError::TooLarge)?;
    if length > maximum { return Err(FileError::TooLarge); }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).map_err(|_| FileError::TooLarge)?;
    let mut buffer = vec![0; PIECE.min(maximum.saturating_add(1))];
    loop {
        cancelled(cancel)?;
        // At most one excess byte, even if the file grows after its metadata was read.
        let remaining = buffer.len().min(maximum.saturating_sub(bytes.len()).saturating_add(1));
        let count = file.read(&mut buffer[..remaining]).map_err(io)?;
        if count == 0 { break; }
        if count > maximum.saturating_sub(bytes.len()) { return Err(FileError::TooLarge); }
        bytes.try_reserve_exact(count).map_err(|_| FileError::TooLarge)?;
        bytes.extend_from_slice(&buffer[..count]);
    }
    cancelled(cancel)?;
    Ok(Arc::from(bytes))
}

impl Files for LocalFiles {
    fn read<'a>(&'a self, target: &'a FileTarget, maximum: usize, cancel: &'a Cancel) -> FileFuture<'a, Arc<[u8]>> {
        Box::pin(async move {
            cancelled(cancel)?;
            read_bounded(File::open(local(target)?).map_err(io)?, maximum, cancel)
        })
    }

    fn replace<'a>(&'a self, target: &'a FileTarget, bytes: &'a [u8], cancel: &'a Cancel) -> FileFuture<'a, ()> {
        Box::pin(async move { replace_body(target, cancel, |file| {
            for piece in bytes.chunks(PIECE) { cancelled(cancel)?; file.write_all(piece).map_err(io)?; }
            Ok(())
        }) })
    }

    fn list<'a>(&'a self, dir: &'a FileTarget, maximum: usize, cancel: &'a Cancel) -> FileFuture<'a, Vec<DirEntry>> {
        Box::pin(async move {
            cancelled(cancel)?;
            let mut entries = Vec::new();
            for item in fs::read_dir(local(dir)?).map_err(missing)? {
                cancelled(cancel)?;
                let item = item.map_err(io)?;
                if entries.len() == maximum { return Err(FileError::TooLarge); }
                // The entry's own metadata: a link (or junction) is reported, never followed.
                match fs::symlink_metadata(item.path()) {
                    Ok(meta) => entries.push(dir_entry(item.file_name().to_string_lossy().into_owned(), &meta)),
                    // Removed between the listing and its metadata: not there any more.
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(io(error)),
                }
            }
            Ok(entries)
        })
    }

    fn entry<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, Option<DirEntry>> {
        Box::pin(async move {
            cancelled(cancel)?;
            match fs::symlink_metadata(local(target)?) {
                Ok(meta) => Ok(Some(dir_entry(target.name(), &meta))),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(io(error)),
            }
        })
    }

    fn create_dir_new<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> {
        Box::pin(async move { cancelled(cancel)?; fs::create_dir(local(target)?).map_err(exclusive) })
    }

    fn move_new<'a>(&'a self, from: &'a FileTarget, to: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> {
        Box::pin(async move { cancelled(cancel)?; move_no_replace(local(from)?, local(to)?).map_err(exclusive) })
    }

    fn create_new<'a>(&'a self, target: &'a FileTarget, bytes: &'a [u8], cancel: &'a Cancel) -> FileFuture<'a, ()> {
        Box::pin(async move {
            cancelled(cancel)?;
            let destination = local(target)?;
            let parent = destination.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
            let (stage, mut file) = loop {
                cancelled(cancel)?;
                let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
                let path = parent.join(format!(".styk-lib-{}-{serial:x}.tmp", std::process::id()));
                match OpenOptions::new().write(true).create_new(true).open(&path) {
                    Ok(file) => break (Stage { path, committed: false }, file),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(missing(error)),
                }
            };
            for piece in bytes.chunks(PIECE) { cancelled(cancel)?; file.write_all(piece).map_err(io)?; }
            file.sync_all().map_err(io)?;
            drop(file);
            if !cancel.begin_commit() { return Err(FileError::Cancelled); }
            #[cfg(target_os = "android")]
            { stage.commit_new_by_move(destination) }
            #[cfg(not(target_os = "android"))]
            {
                // A link refuses an existing name. Drop removes the temporary name on either path.
                fs::hard_link(&stage.path, destination).map_err(exclusive)?;
                drop(stage);
                sync_folder(parent);
                Ok(())
            }
        })
    }

    fn recycle<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> {
        Box::pin(async move {
            cancelled(cancel)?;
            let path = local(target)?;
            if fs::symlink_metadata(path).is_err() { return Err(FileError::NotFound); }
            recycle(path)
        })
    }

    fn remove_own<'a>(&'a self, target: &'a FileTarget) -> FileFuture<'a, ()> {
        Box::pin(async move { fs::remove_file(local(target)?).map_err(missing) })
    }
}

fn exclusive(error: std::io::Error) -> FileError {
    if error.kind() == std::io::ErrorKind::AlreadyExists { FileError::Exists } else { missing(error) }
}

fn missing(error: std::io::Error) -> FileError {
    if error.kind() == std::io::ErrorKind::NotFound { FileError::NotFound } else { io(error) }
}

/// Moves without replacing: `MoveFileExW` without `MOVEFILE_REPLACE_EXISTING`.
#[cfg(windows)]
fn move_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    crate::windows::library_files::move_no_replace(from, to)
}

#[cfg(windows)]
fn recycle(path: &Path) -> Result<(), FileError> {
    crate::windows::library_files::recycle(path).map_err(FileError::Io)
}

/// A committed rename or link is durable without flushing its folder on Windows (NTFS journals the entry).
#[cfg(windows)]
fn sync_folder(_: &Path) {}

#[cfg(any(target_os = "linux", target_os = "android"))]
use crate::posix::{move_no_replace, sync_folder};

/// POSIX has no bin the app may use: the file stays.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn recycle(_: &Path) -> Result<(), FileError> {
    Err(FileError::Unsupported)
}

fn dir_entry(name: String, meta: &fs::Metadata) -> DirEntry {
    let kind = meta.file_type();
    let kind = if kind.is_symlink() { EntryKind::Link } else if kind.is_dir() { EntryKind::Folder } else if kind.is_file() { EntryKind::File } else { EntryKind::Other };
    let modified = meta.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |since| u64::try_from(since.as_nanos()).unwrap_or(u64::MAX));
    DirEntry { name, kind, len: meta.len(), modified }
}

// One atomic replacement implementation for document bytes and streamed tool exports.
fn replace_body(target: &FileTarget, cancel: &Cancel, body: impl FnOnce(&mut File) -> Result<(), FileError>) -> Result<(), FileError> {
            cancelled(cancel)?;
            let destination = local(target)?;
            if destination.file_name().is_none() { return Err(FileError::Io("the destination has no file name".into())); }
            match fs::metadata(destination) {
                Ok(meta) if meta.permissions().readonly() => return Err(FileError::ReadOnly),
                Ok(meta) if !meta.is_file() => return Err(FileError::Io("the destination is not a file".into())),
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(io(error)),
            }
            let parent = destination.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
            // Short independent component; create_new refuses collisions and never owns another process's file.
            let (mut stage, mut file) = loop {
                cancelled(cancel)?;
                let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
                let path = parent.join(format!(".styk-doc-{}-{serial:x}.tmp", std::process::id()));
                match OpenOptions::new().write(true).create_new(true).open(&path) {
                    Ok(file) => break (Stage { path, committed: false }, file),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(io(error)),
                }
            };
            observe(WriteStep::Created, destination, &stage.path)?;
            body(&mut file)?;
            observe(WriteStep::Written, destination, &stage.path)?;
            cancelled(cancel)?;
            file.sync_all().map_err(io)?;
            observe(WriteStep::Flushed, destination, &stage.path)?;
            drop(file);
            observe(WriteStep::Commit, destination, &stage.path)?;
            if !cancel.begin_commit() { return Err(FileError::Cancelled); }
            // On Windows std::fs::rename uses a replacing move on the same volume. No copy/delete fallback.
            fs::rename(&stage.path, destination).map_err(io)?;
            stage.committed = true;
            sync_folder(parent);
            observe(WriteStep::Renamed, destination, &stage.path)?;
            Ok(())
}

#[cfg(feature = "devtools")]
impl styk_services::files::StreamFiles for LocalFiles {
    fn replace_stream<'a>(&'a self, target: &'a FileTarget, body: styk_services::files::StreamBody<'a>, cancel: &'a Cancel) -> FileFuture<'a, ()> {
        struct Output<'a> { file: &'a mut File, cancel: &'a Cancel }
        impl Write for Output<'_> {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                if self.cancel.is_cancelled() { return Err(std::io::Error::other("cancelled")); }
                self.file.write(&bytes[..bytes.len().min(PIECE)])
            }
            fn flush(&mut self) -> std::io::Result<()> { self.file.flush() }
        }
        Box::pin(async move { replace_body(target, cancel, |file| body(&mut Output { file, cancel })) })
    }
}

#[cfg(all(test,feature="devtools"))]
mod developer_tests {
    use super::*;
    use styk_services::{files::StreamFiles,worker::run_future};
    #[test]
    fn streamed_export_preserves_destination_on_failure_and_cancel() {
        let folder=std::env::temp_dir().join(format!("styk-stream-{}-{}",std::process::id(),SERIAL.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&folder).unwrap();let path=folder.join("capture.json");
        fs::write(&path,b"original").unwrap();let target=FileTarget::new(&path);
        let failed=run_future(LocalFiles.replace_stream(&target,Box::new(|out|{out.write_all(b"partial").map_err(io)?;Err(FileError::Full)}),&Cancel::new()));
        assert_eq!(failed,Err(FileError::Full));assert_eq!(fs::read(&path).unwrap(),b"original");
        let cancel=Cancel::new();let during=cancel.clone();
        assert!(run_future(LocalFiles.replace_stream(&target,Box::new(move|out|{out.write_all(b"partial").map_err(io)?;during.cancel();out.write_all(b"later").map_err(io)}),&cancel)).is_err());
        assert_eq!(fs::read(&path).unwrap(),b"original");
        run_future(LocalFiles.replace_stream(&target,Box::new(|out|out.write_all(b"complete").map_err(io)),&Cancel::new())).unwrap();
        assert_eq!(fs::read(&path).unwrap(),b"complete");
        fs::remove_file(path).unwrap();fs::remove_dir(folder).unwrap();
    }
}

#[cfg(test)]
mod listing_tests {
    use super::*;
    use styk_services::worker::run_future;

    #[test]
    fn a_listing_reports_links_without_following_them_and_a_missing_folder_as_not_found() {
        let folder = std::env::temp_dir().join(format!("styk-list-{}-{}", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("a.stkz"), b"abc").unwrap();
        fs::create_dir(folder.join("sub")).unwrap();
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_dir(folder.join("sub"), folder.join("link")).is_ok();
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(folder.join("sub"), folder.join("link")).is_ok();
        let cancel = Cancel::new();
        let mut entries = run_future(LocalFiles.list(&FileTarget::new(&folder), 16, &cancel)).unwrap();
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(entries[0].name, "a.stkz");
        assert_eq!((entries[0].kind, entries[0].len), (EntryKind::File, 3));
        assert!(entries[0].modified > 0);
        if linked { assert_eq!(entries.iter().find(|e| e.name == "link").unwrap().kind, EntryKind::Link); }
        assert_eq!(entries.iter().find(|e| e.name == "sub").unwrap().kind, EntryKind::Folder);
        assert_eq!(run_future(LocalFiles.list(&FileTarget::new(&folder), 1, &cancel)), Err(FileError::TooLarge), "refused, not truncated");
        assert_eq!(run_future(LocalFiles.list(&FileTarget::new(folder.join("gone")), 16, &cancel)), Err(FileError::NotFound));
        assert_eq!(run_future(LocalFiles.entry(&FileTarget::new(folder.join("gone")), &cancel)), Ok(None));
        #[cfg(windows)]
        if linked { fs::remove_dir(folder.join("link")).unwrap(); }
        #[cfg(unix)]
        if linked { fs::remove_file(folder.join("link")).unwrap(); }
        fs::remove_file(folder.join("a.stkz")).unwrap();
        fs::remove_dir(folder.join("sub")).unwrap();
        fs::remove_dir(folder).unwrap();
    }
}

#[cfg(test)]
mod library_write_tests {
    use super::*;
    use styk_services::worker::run_future;

    fn folder() -> PathBuf {
        let folder = std::env::temp_dir().join(format!("styk-libwrite-{}-{}", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&folder).unwrap();
        folder
    }

    #[test]
    fn creates_and_moves_never_replace_and_a_case_rename_is_allowed() {
        let dir = folder();
        let cancel = Cancel::new();
        let (a, b) = (FileTarget::new(dir.join("a.stkz")), FileTarget::new(dir.join("b.stkz")));
        run_future(LocalFiles.create_new(&a, b"first", &cancel)).unwrap();
        assert_eq!(run_future(LocalFiles.create_new(&a, b"second", &Cancel::new())), Err(FileError::Exists));
        assert_eq!(fs::read(a.path().unwrap()).unwrap(), b"first", "the existing file is untouched");
        fs::write(b.path().unwrap(), b"other").unwrap();
        assert_eq!(run_future(LocalFiles.move_new(&a, &b, &cancel)), Err(FileError::Exists));
        assert_eq!((fs::read(a.path().unwrap()).unwrap(), fs::read(b.path().unwrap()).unwrap()), (b"first".to_vec(), b"other".to_vec()));
        let upper = FileTarget::new(dir.join("A.stkz"));
        run_future(LocalFiles.move_new(&a, &upper, &cancel)).unwrap();
        assert!(fs::read_dir(&dir).unwrap().any(|e| e.unwrap().file_name() == "A.stkz"), "a case-only rename");
        let sub = FileTarget::new(dir.join("Sub"));
        run_future(LocalFiles.create_dir_new(&sub, &cancel)).unwrap();
        assert_eq!(run_future(LocalFiles.create_dir_new(&sub, &cancel)), Err(FileError::Exists));
        let stages: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".tmp")).collect();
        assert!(stages.is_empty(), "no stage is left: {stages:?}");
        fs::remove_file(dir.join("A.stkz")).unwrap(); fs::remove_file(b.path().unwrap()).unwrap(); fs::remove_dir(sub.path().unwrap()).unwrap(); fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn mobile_stage_commit_never_overwrites_a_taken_name_or_leaves_a_stage() {
        let dir = folder();
        let target = dir.join("frame-00001.png");
        let commit = |name: &str, data: &[u8]| {
            let path = dir.join(name);
            fs::write(&path, data).unwrap();
            Stage { path, committed: false }.commit_new_by_move(&target)
        };
        commit("first.tmp", b"first").unwrap();
        assert_eq!(commit("second.tmp", b"second"), Err(FileError::Exists));
        assert_eq!(fs::read(&target).unwrap(), b"first");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_file(target).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn a_create_cancelled_before_its_commit_leaves_nothing() {
        let dir = folder();
        let cancel = Cancel::new();
        cancel.cancel();
        let target = FileTarget::new(dir.join("x.stkz"));
        assert_eq!(run_future(LocalFiles.create_new(&target, b"x", &cancel)), Err(FileError::Cancelled));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0, "no file and no stage");
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    #[ignore = "sends a temporary file to this machine's Recycle Bin; run by hand: cargo test -p styk-platform recycle -- --ignored"]
    fn a_file_goes_to_the_recycle_bin_and_a_missing_one_is_not_found() {
        let dir = folder();
        let target = FileTarget::new(dir.join("bin-me.stkz"));
        fs::write(target.path().unwrap(), b"x").unwrap();
        let cancel = Cancel::new();
        // The temporary folder is on a drive with a Recycle Bin on the build machines; if not, the call must refuse
        // and leave the file, never delete it.
        match run_future(LocalFiles.recycle(&target, &cancel)) {
            Ok(()) => assert!(!target.path().unwrap().exists()),
            Err(_) => assert!(target.path().unwrap().exists(), "a refused recycle keeps the file"),
        }
        assert_eq!(run_future(LocalFiles.recycle(&target, &cancel)), Err(FileError::NotFound));
        let _ = fs::remove_file(target.path().unwrap());
        fs::remove_dir(dir).unwrap();
    }
}
