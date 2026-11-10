//! The window itself: its size remembered in the person's data folder (`window-size.txt`, two numbers), and the
//! profile's identity for the single instance. A run without a data folder remembers nothing.

use crate::State;
use std::path::PathBuf;

fn file() -> Option<PathBuf> {
    std::env::var_os("STYK_USER_DATA_DIR").filter(|dir| !dir.is_empty()).map(|dir| PathBuf::from(dir).join("window-size.txt"))
}

/// The size the window had when it last closed, in points.
pub fn remembered() -> Option<(f32, f32)> {
    let text = std::fs::read_to_string(file()?).ok()?;
    let mut numbers = text.split_whitespace().filter_map(|word| word.parse::<f32>().ok());
    let (width, height) = (numbers.next()?, numbers.next()?);
    (width >= 1100.0 && height >= 700.0 && width <= 16384.0 && height <= 16384.0).then_some((width, height))
}

/// Keeps the window's size for the next start. Small, and written where nothing else is: a failure loses only the size.
pub fn remember(s: &State) {
    let [width, height] = s.window;
    if let Some(file) = file()
        && width >= 1100.0
        && height >= 700.0
    {
        let _ = crate::shell::write_small(&file, format!("{width:.0} {height:.0}\n").as_bytes());
    }
}

/// A stable number for the profile folder (FNV-1a of its path), so two profiles run side by side.
pub fn profile_id(dir: &std::ffi::OsStr) -> u64 {
    dir.to_string_lossy().to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
}
