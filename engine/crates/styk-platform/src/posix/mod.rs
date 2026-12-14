//! The Linux and Android side of the services, on plain POSIX and Linux calls (`libc`): the few operations where they
//! differ from Windows. The services themselves are shared (`files`, `storage`, `recovery`): each asks this module for
//! the call it needs.
//!
//! - **Replacing a file** is `rename(2)` of a flushed stage beside it, then an `fsync` of the folder so the new name
//!   survives a power cut (`sync_folder`).
//! - **Creating without replacing** uses `link(2)` on Linux. Android moves its flushed sibling without replacing
//!   the destination instead: its app sandbox can refuse hard links even in the app-private directory.
//! - **Moving without replacing** is `renameat2(RENAME_NOREPLACE)` (Android from API 26); without it, a file is linked to its
//!   new name and unlinked from the old (both refuse to replace), and a folder moves when nothing is at its new name.
//! - **Locks** are `flock(LOCK_EX | LOCK_NB)` on a file opened without following links. The kernel releases them when
//!   the holder dies, so a killed app's settings lock and recovery leases are free again; nothing reads a process id.
//! - **The bin**: POSIX has none the app may use; `recycle` answers `Unsupported` and the file stays.

pub mod memory;

use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::io::AsRawFd;
use std::path::Path;

fn c_path(path: &Path) -> io::Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a path with a NUL byte"))
}

/// `renameat2`'s flag (linux/fs.h), the same on every Linux architecture.
const RENAME_NOREPLACE: libc::c_uint = 1;

/// Moves `from` to `to` without ever replacing `to` (`AlreadyExists` when it is taken).
pub(crate) fn move_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    if renameat2_allowed() {
        let (source, destination) = (c_path(from)?, c_path(to)?);
        // SAFETY: two NUL-terminated paths that outlive the call; the flag is a plain integer.
        let moved = unsafe { libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, source.as_ptr(), libc::AT_FDCWD, destination.as_ptr(), RENAME_NOREPLACE) };
        if moved == 0 {
            sync_parent(to);
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if !matches!(error.raw_os_error(), Some(libc::ENOSYS | libc::EINVAL | libc::ENOTSUP)) {
            return Err(error);
        }
    }
    // Without the flag (an older Android, a kernel or file system without it): a file moves by a link, which refuses an
    // existing name, and an unlink of the old one. A folder has no such step: it moves when nothing is at `to`, checked
    // just before (the app's own folders have no other writer).
    if std::fs::symlink_metadata(from)?.is_file() {
        std::fs::hard_link(from, to)?;
        std::fs::remove_file(from)?;
    } else {
        if std::fs::symlink_metadata(to).is_ok() {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        std::fs::rename(from, to)?;
    }
    sync_parent(to);
    Ok(())
}

/// Android 11 is the first release with a named libc wrapper, not the first release with the
/// atomic move. Both supported 64-bit ABIs already allow it on API 26 (AOSP bionic/libc/seccomp,
/// arm64_policy.cpp and x86_64_policy.cpp in android-8.0.0_r1). Do not assume that on other ABIs.
/// A kernel or filesystem lacking the flag gets the same non-overwriting fallback as Linux.
#[cfg(target_os = "android")]
fn renameat2_allowed() -> bool {
    static ALLOWED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ALLOWED.get_or_init(|| {
        let mut value = [0 as libc::c_char; 92];
        // SAFETY: a NUL-terminated name and a buffer of PROP_VALUE_MAX (92) bytes, which the call never exceeds.
        let length = unsafe { libc::__system_property_get(c"ro.build.version.sdk".as_ptr(), value.as_mut_ptr()) };
        let text: String = value[..length.clamp(0, 91) as usize].iter().map(|byte| *byte as u8 as char).collect();
        let minimum = if cfg!(any(target_arch = "aarch64", target_arch = "x86_64")) { 26 } else { 30 };
        text.trim().parse::<u32>().is_ok_and(|level| level >= minimum)
    })
}

#[cfg(not(target_os = "android"))]
fn renameat2_allowed() -> bool {
    true
}

fn sync_parent(path: &Path) {
    if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        sync_folder(parent);
    }
}

/// Flushes a folder, so a name committed in it (a rename or a link) survives a power cut. Best effort: a folder that
/// cannot be opened for it leaves the commit as durable as the file system makes it.
pub(crate) fn sync_folder(folder: &Path) {
    if let Ok(handle) = File::open(folder) {
        let _ = handle.sync_all();
    }
}

/// A lock file, opened for reading and writing without following a link, created when `create` (owner only).
pub(crate) fn open_lock(path: &Path, create: bool) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).create(create).truncate(false).mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC).open(path)
}

/// Takes the exclusive lock on `file` if no one holds it: `Ok(false)` when another open file holds it (in this process
/// or another).
pub(crate) fn try_lock(file: &File) -> io::Result<bool> {
    loop {
        // SAFETY: a valid descriptor owned by `file`; LOCK_NB never blocks.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return Ok(true);
        }
        let error = io::Error::last_os_error();
        match error.raw_os_error() {
            Some(libc::EWOULDBLOCK) => return Ok(false),
            Some(libc::EINTR) => continue,
            _ => return Err(error),
        }
    }
}

/// Whether `file` is still the file at `path` (a lock taken on a file that was unlinked or replaced since it was opened
/// guards nothing).
pub(crate) fn same_file(file: &File, path: &Path) -> bool {
    match (file.metadata(), std::fs::symlink_metadata(path)) {
        (Ok(own), Ok(named)) => own.dev() == named.dev() && own.ino() == named.ino(),
        _ => false,
    }
}

/// A file's last write in Windows' FILETIME units (100 ns since 1601), the unit the recovery records keep.
pub(crate) fn write_time(meta: &std::fs::Metadata) -> u64 {
    let since = meta.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).unwrap_or_default();
    u64::try_from(since.as_nanos() / 100).unwrap_or(u64::MAX).saturating_add(116_444_736_000_000_000)
}

#[cfg(test)]
mod tests;
