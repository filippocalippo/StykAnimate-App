//! The Library's file calls Windows makes directly (`styk_services::files::Files::move_new`, `recycle`, and the shell's
//! open-folder): a move that never replaces, the Recycle Bin that never deletes permanently, a folder opened in
//! Explorer as Electron's `shell.openPath` opens it. Worker-only.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_WRITE_THROUGH};
use windows_sys::Win32::UI::Shell::{
    SHFileOperationW, SHQueryRecycleBinW, ShellExecuteExW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
    FOF_WANTNUKEWARNING, FO_DELETE, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SHFILEOPSTRUCTW, SHQUERYRBINFO,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

fn wide(path: &Path, terminators: usize) -> Vec<u16> {
    let mut text: Vec<u16> = path.as_os_str().encode_wide().collect();
    text.extend(std::iter::repeat_n(0, terminators));
    text
}

/// `MoveFileExW` without `MOVEFILE_REPLACE_EXISTING`: fails when `to` exists (a rename that changes only the case of
/// the same entry is the same file and succeeds). Same volume only (no copy fallback).
pub fn move_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    let (from, to) = (wide(from, 1), wide(to, 1));
    // SAFETY: both are NUL-terminated wide strings that outlive the call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 { return Err(std::io::Error::last_os_error()); }
    Ok(())
}

/// Whether the drive of `path` has a Recycle Bin (`SHQueryRecycleBinW` answers for it).
fn has_bin(path: &Path) -> bool {
    let Some(root) = path.ancestors().last() else { return false };
    let root = wide(root, 1);
    let mut info = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    // SAFETY: a NUL-terminated root path and a sized out structure.
    unsafe { SHQueryRecycleBinW(root.as_ptr(), &mut info) >= 0 }
}

/// Sends `path` to the Recycle Bin. Refuses where the drive has none; asks Windows to warn (never silently) when an item
/// would be destroyed instead of recycled, and reports the person's refusal as a failure.
pub fn recycle(path: &Path) -> Result<(), String> {
    if !has_bin(path) { return Err("This drive has no Recycle Bin.".into()); }
    let from = wide(path, 2);
    let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING) as u16,
        ..Default::default()
    };
    // SAFETY: `pFrom` is double-NUL-terminated and outlives the call; the structure is fully initialised.
    let result = unsafe { SHFileOperationW(&mut operation) };
    if result != 0 { return Err(format!("The item could not be moved to the Recycle Bin (shell error {result}).")); }
    if operation.fAnyOperationsAborted != 0 { return Err("Moving to the Recycle Bin was cancelled.".into()); }
    Ok(())
}

/// Opens `folder` in the file manager (`shell.openPath`).
pub fn open_folder(folder: &Path) -> Result<(), String> {
    let (verb, file) = (wide(Path::new("open"), 1), wide(folder, 1));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    // SAFETY: the strings outlive the call; the structure is sized and initialised.
    if unsafe { ShellExecuteExW(&mut info) } == 0 { return Err(std::io::Error::last_os_error().to_string()); }
    Ok(())
}
