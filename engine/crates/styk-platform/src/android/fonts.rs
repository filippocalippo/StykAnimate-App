//! The phone's fonts, for the text tool's font list.
//!
//! Android says which font files it has through its font iterator (`ASystemFontIterator`, API 29): `/system/fonts`, the
//! product and vendor partitions' folders, and updated fonts under `/data/fonts`. Their folders become the roots of the same
//! bounded, validated walk the desktop runs ([`crate::fonts::SystemFonts`]): every file passes
//! `styk_services::fonts::inspect_file` before anything parses it, a face of a collection is repacked into a standalone
//! font when it is read, and reads re-check the file. Below API 29 the conventional folders are walked.
//!
//! What the text tool can use is what its reader takes (opentype.js's, `styk_core::text::Font`): TrueType or CFF outlines
//! in a plain font or one face of a collection. A variable font lists once, as its default instance (the reader applies no
//! variation, as opentype.js did); a CFF2 font (Android's CJK fonts on recent versions) and a colour bitmap font (its
//! emoji) are not readable and are left out by the walk.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use styk_services::fonts::{FontError, FontFace, FontId, FontService};

use crate::fonts::SystemFonts;

/// Where Android keeps fonts when its iterator cannot say (before API 29).
pub const CONVENTIONAL_ROOTS: [&str; 4] = ["/system/fonts", "/product/fonts", "/system_ext/fonts", "/vendor/fonts"];

/// The folders that hold `files`, each once, in the order first seen: the walk's roots.
pub fn font_roots(files: &[PathBuf]) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for file in files {
        if let Some(folder) = file.parent().filter(|folder| folder.has_root()) {
            if !roots.iter().any(|root| root == folder) {
                roots.push(folder.to_path_buf());
            }
        }
    }
    roots
}

/// One font the system lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemFont {
    pub path: PathBuf,
    /// The face's index in a collection.
    pub index: u32,
    pub weight: u16,
    pub italic: bool,
    /// Variation axes the system applies to this entry (a variable font listed at several weights).
    pub axes: u32,
}

/// The fonts the system's iterator lists, or `None` when this Android has no iterator (before API 29).
#[cfg(target_os = "android")]
pub fn system_fonts() -> Option<Vec<SystemFont>> {
    use std::ffi::{c_char, c_void, CStr};
    use std::os::unix::ffi::OsStrExt;
    type Open = unsafe extern "C" fn() -> *mut c_void;
    type Next = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
    type Close = unsafe extern "C" fn(*mut c_void);
    type FontPath = unsafe extern "C" fn(*const c_void) -> *const c_char;
    type FontIndex = unsafe extern "C" fn(*const c_void) -> usize;
    type FontWeight = unsafe extern "C" fn(*const c_void) -> u16;
    type FontItalic = unsafe extern "C" fn(*const c_void) -> bool;
    let symbol = |name: &CStr| super::system_symbol(c"libandroid.so", name);
    let (open, next, close, font_close, path, index, weight, italic, axes) = (
        symbol(c"ASystemFontIterator_open")?,
        symbol(c"ASystemFontIterator_next")?,
        symbol(c"ASystemFontIterator_close")?,
        symbol(c"AFont_close")?,
        symbol(c"AFont_getFontFilePath")?,
        symbol(c"AFont_getCollectionIndex")?,
        symbol(c"AFont_getWeight")?,
        symbol(c"AFont_isItalic")?,
        symbol(c"AFont_getAxisCount")?,
    );
    // SAFETY: the functions of libandroid's font API (API 29) with their declared signatures; every font is closed after it
    // is read, and the iterator after the last one.
    unsafe {
        let (open, next, close, font_close) = (std::mem::transmute::<*mut c_void, Open>(open.as_ptr()), std::mem::transmute::<*mut c_void, Next>(next.as_ptr()), std::mem::transmute::<*mut c_void, Close>(close.as_ptr()), std::mem::transmute::<*mut c_void, Close>(font_close.as_ptr()));
        let path = std::mem::transmute::<*mut c_void, FontPath>(path.as_ptr());
        let (index, axes) = (std::mem::transmute::<*mut c_void, FontIndex>(index.as_ptr()), std::mem::transmute::<*mut c_void, FontIndex>(axes.as_ptr()));
        let (weight, italic) = (std::mem::transmute::<*mut c_void, FontWeight>(weight.as_ptr()), std::mem::transmute::<*mut c_void, FontItalic>(italic.as_ptr()));
        let iterator = open();
        if iterator.is_null() {
            return None;
        }
        let mut fonts = Vec::new();
        // The system lists a few hundred; the walk's own limits apply after this.
        while fonts.len() < styk_services::fonts::MAX_FILES {
            let font = next(iterator);
            if font.is_null() {
                break;
            }
            let file = path(font);
            if !file.is_null() {
                fonts.push(SystemFont {
                    path: PathBuf::from(std::ffi::OsStr::from_bytes(CStr::from_ptr(file).to_bytes())),
                    index: index(font) as u32,
                    weight: weight(font),
                    italic: italic(font),
                    axes: axes(font) as u32,
                });
            }
            font_close(font);
        }
        close(iterator);
        Some(fonts)
    }
}

/// The phone's installed fonts as a [`FontService`]. The system is asked on first use (on the font worker), not when
/// the service is made.
pub struct AndroidFonts {
    roots: Box<dyn Fn() -> Vec<PathBuf> + Send + Sync>,
    fonts: OnceLock<SystemFonts>,
}

impl AndroidFonts {
    /// The fonts the system lists (the conventional folders below API 29).
    #[cfg(target_os = "android")]
    pub fn new() -> AndroidFonts {
        AndroidFonts::with_roots(|| match system_fonts() {
            Some(fonts) if !fonts.is_empty() => font_roots(&fonts.into_iter().map(|font| font.path).collect::<Vec<_>>()),
            _ => CONVENTIONAL_ROOTS.iter().map(PathBuf::from).collect(),
        })
    }

    /// The fonts under the folders `roots` gives when first asked.
    pub fn with_roots(roots: impl Fn() -> Vec<PathBuf> + Send + Sync + 'static) -> AndroidFonts {
        AndroidFonts { roots: Box::new(roots), fonts: OnceLock::new() }
    }

    fn fonts(&self) -> &SystemFonts {
        self.fonts.get_or_init(|| SystemFonts::with_directories((self.roots)()))
    }

    /// The folders walked (once the service was first used).
    pub fn roots(&self) -> Vec<PathBuf> {
        (self.roots)()
    }

    /// Counters of the walk, for tests and diagnostics.
    pub fn stats(&self) -> crate::fonts::ScanStats {
        self.fonts().stats()
    }
}

impl FontService for AndroidFonts {
    fn list(&self, cancel: &dyn Fn() -> bool) -> Result<Arc<[FontFace]>, FontError> {
        self.fonts().list(cancel)
    }
    fn read(&self, id: &FontId, cancel: &dyn Fn() -> bool) -> Result<Arc<[u8]>, FontError> {
        self.fonts().read(id, cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_roots_are_the_folders_of_the_listed_files_each_once() {
        let files: Vec<PathBuf> = ["/system/fonts/Roboto-Regular.ttf", "/system/fonts/NotoSansCJK-Regular.ttc", "/product/fonts/GoogleSans.ttf", "/data/fonts/files/~~a1/NotoColorEmoji.ttf", "/system/fonts/Roboto-Italic.ttf", "relative.ttf"]
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let roots = font_roots(&files);
        assert_eq!(roots, ["/system/fonts", "/product/fonts", "/data/fonts/files/~~a1"].map(PathBuf::from));
        assert!(files[..5].iter().all(|file| roots.iter().any(|root| file.starts_with(root))));
        assert!(font_roots(&[]).is_empty());
    }

    #[test]
    fn a_phone_s_folder_lists_its_readable_faces_once_and_leaves_the_rest_out() {
        // A folder as a phone has one: a plain TrueType font (twice, as Android lists a variable font at every weight it
        // offers), and files the text tool cannot read.
        let folder = std::env::temp_dir().join(format!("styk-android-fonts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let noto = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../vendor/text/NotoSans-Bold.ttf")).unwrap();
        std::fs::write(folder.join("NotoSans-Bold.ttf"), &noto).unwrap();
        // A colour bitmap font has no outlines (no glyf, no CFF): its table directory names only CBDT/CBLC.
        let mut bitmap = vec![0, 1, 0, 0, 0, 3, 0, 32, 0, 1, 0, 0];
        for (i, tag) in [b"CBDT", b"CBLC", b"cmap"].iter().enumerate() {
            bitmap.extend_from_slice(*tag);
            bitmap.extend_from_slice(&[0; 4]);
            bitmap.extend_from_slice(&(60u32 + i as u32 * 4).to_be_bytes());
            bitmap.extend_from_slice(&4u32.to_be_bytes());
        }
        bitmap.extend_from_slice(&[0; 12]);
        std::fs::write(folder.join("NotoColorEmoji.ttf"), &bitmap).unwrap();
        // A CFF2 (variable PostScript) font is refused the same way.
        let mut cff2 = b"OTTO".to_vec();
        cff2.extend_from_slice(&[0, 2, 0, 32, 0, 1, 0, 0]);
        for (i, tag) in [b"CFF2", b"cmap"].iter().enumerate() {
            cff2.extend_from_slice(*tag);
            cff2.extend_from_slice(&[0; 4]);
            cff2.extend_from_slice(&(44u32 + i as u32 * 4).to_be_bytes());
            cff2.extend_from_slice(&4u32.to_be_bytes());
        }
        cff2.extend_from_slice(&[0; 8]);
        std::fs::write(folder.join("NotoSansCJK-VF.otf"), &cff2).unwrap();
        let listed = vec![folder.join("NotoSans-Bold.ttf"), folder.join("NotoSans-Bold.ttf"), folder.join("NotoColorEmoji.ttf"), folder.join("NotoSansCJK-VF.otf")];
        let service = AndroidFonts::with_roots(move || font_roots(&listed));
        let faces = service.list(&|| false).unwrap();
        assert_eq!(faces.iter().map(|f| (f.family.as_str(), f.style.as_str())).collect::<Vec<_>>(), [("Noto Sans", "Bold")]);
        let stats = service.stats();
        assert_eq!((stats.candidates, stats.skipped, stats.faces), (3, 2, 1));
        assert_eq!(&*service.read(&faces[0].id, &|| false).unwrap(), &noto[..]);
        assert_eq!(service.list(&|| true).map(|l| l.len()), Ok(1), "a finished walk is kept");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
