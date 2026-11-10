//! The window itself: its size, place and whether it was maximized, remembered in the person's data folder
//! (`window-size.txt`: width and height in points, then the restored frame's left and top in desktop pixels and 1 when
//! maximized), and the profile's identity for the single instance. A run without a data folder remembers nothing.

use crate::State;
use std::path::PathBuf;

fn file() -> Option<PathBuf> {
    std::env::var_os("STYK_USER_DATA_DIR").filter(|dir| !dir.is_empty()).map(|dir| PathBuf::from(dir).join("window-size.txt"))
}

/// How the window last closed: its restored size in points, where it stood (when that place is still on a screen) and
/// whether it was maximized.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Remembered {
    pub size: (f32, f32),
    pub position: Option<(i32, i32)>,
    pub maximized: bool,
}

pub fn remembered() -> Option<Remembered> {
    read(&std::fs::read_to_string(file()?).ok()?, styk_platform::window::on_screen)
}

/// The file's words: two sizes (an older file), or the sizes, the place and the maximized flag.
fn read(text: &str, on_screen: impl Fn(i32, i32, i32, i32) -> bool) -> Option<Remembered> {
    let numbers: Vec<f64> = text.split_whitespace().filter_map(|word| word.parse::<f64>().ok()).collect();
    let (width, height) = (*numbers.first()? as f32, *numbers.get(1)? as f32);
    if !(width >= 1100.0 && height >= 700.0 && width <= 16384.0 && height <= 16384.0) {
        return None;
    }
    let position = match (numbers.get(2), numbers.get(3)) {
        (Some(x), Some(y)) => Some((*x as i32, *y as i32)).filter(|(x, y)| on_screen(*x, *y, width as i32, height as i32)),
        _ => None,
    };
    Some(Remembered { size: (width, height), position, maximized: numbers.get(4).is_some_and(|flag| *flag == 1.0) })
}

/// Keeps the window's size, place and state for the next start. Small, and written where nothing else is: a failure
/// loses only that.
pub fn remember(s: &State) {
    let Some(file) = file() else { return };
    let line = match styk_platform::window::own_placement() {
        Some(placement) => {
            let (width, height) = (placement.width as f32 / placement.scale, placement.height as f32 / placement.scale);
            if width < 1100.0 || height < 700.0 {
                return;
            }
            format!("{width:.0} {height:.0} {} {} {}\n", placement.x, placement.y, u8::from(placement.maximized))
        }
        None => {
            let [width, height] = s.window;
            if width < 1100.0 || height < 700.0 {
                return;
            }
            format!("{width:.0} {height:.0}\n")
        }
    };
    let _ = crate::shell::write_small(&file, line.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_comes_back_where_it_was_unless_that_place_is_gone() {
        let here = |_: i32, _: i32, _: i32, _: i32| true;
        let gone = |_: i32, _: i32, _: i32, _: i32| false;
        assert_eq!(read("1500 900 -1600 120 1\n", here), Some(Remembered { size: (1500.0, 900.0), position: Some((-1600, 120)), maximized: true }));
        assert_eq!(read("1500 900 -1600 120 0\n", gone).map(|r| (r.position, r.maximized)), Some((None, false)));
        assert_eq!(read("1440 900\n", here), Some(Remembered { size: (1440.0, 900.0), position: None, maximized: false }), "an older file");
        assert_eq!(read("800 600 0 0 0", here), None, "smaller than the window allows");
    }
}

/// A stable number for the profile folder (FNV-1a of its path), so two profiles run side by side.
pub fn profile_id(dir: &std::ffi::OsStr) -> u64 {
    dir.to_string_lossy().to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
}
