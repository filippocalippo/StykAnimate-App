//! Known folders (`SHGetKnownFolderPath`): the Documents folder Electron's `app.getPath('documents')` names, which
//! follows a redirected Documents (OneDrive, a network share).

use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath};

/// The current user's Documents folder, or `None` when the shell cannot name it.
pub fn documents() -> Option<PathBuf> {
    let mut path: windows_sys::core::PWSTR = std::ptr::null_mut();
    // SAFETY: the out pointer is written by the call; it is freed with CoTaskMemFree whatever the result, as documented.
    let result = unsafe { SHGetKnownFolderPath(&FOLDERID_Documents, 0, std::ptr::null_mut(), &mut path) };
    let found = (result >= 0 && !path.is_null()).then(|| {
        // SAFETY: on success the shell returns a NUL-terminated wide string.
        let length = (0..).take_while(|&i| unsafe { *path.add(i) } != 0).count();
        // SAFETY: `length` wide characters were read above.
        PathBuf::from(std::ffi::OsString::from_wide(unsafe { std::slice::from_raw_parts(path, length) }))
    });
    // SAFETY: CoTaskMemFree accepts null and the shell's allocation.
    unsafe { CoTaskMemFree(path as *const core::ffi::c_void) };
    found
}
