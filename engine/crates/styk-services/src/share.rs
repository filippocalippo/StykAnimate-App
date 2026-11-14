//! Where a finished export goes besides a folder: another app (the share sheet, a phone's usual way to post or send), or
//! the gallery.
//!
//! An export is first written and committed to a file of the app's own (the video service, the GIF and picture writers);
//! an [`ExportDestination`] then hands that file on. Sharing gives another app read access to the file through a content
//! address for as long as it needs it; saving copies it into the gallery so that it appears there only once it is
//! complete (Android's media store with its pending flag), and a failed or cancelled save leaves nothing in the gallery.
//! The Kotlin halves are `com.stykanimate.engine.ExportShare` and `com.stykanimate.engine.Gallery`.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::files::FileTarget;
use crate::Cancel;

/// What a finished export is, for the app that receives it and for the gallery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedFile {
    /// The committed file.
    pub file: FileTarget,
    /// The name the person sees and the gallery keeps, with its extension (`Kick combo.mp4`).
    pub display_name: String,
    /// Its media type (`video/mp4`); [`media_type`] gives the export's.
    pub media_type: String,
}

impl SharedFile {
    /// A finished export at `file`, named `display_name`, with the media type its extension says.
    pub fn new(file: FileTarget, display_name: &str) -> Option<SharedFile> {
        let extension = display_name.rsplit_once('.')?.1;
        Some(SharedFile { file, display_name: display_name.to_string(), media_type: media_type(extension)?.to_string() })
    }
}

/// The gallery collection a file belongs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Collection {
    /// Movies (`Movies/` on Android).
    Videos,
    /// Pictures (`Pictures/` on Android): animated GIF, APNG, PNG and JPEG.
    Pictures,
}

/// The media type of an export by its file extension (the extensions the export writes).
pub fn media_type(extension: &str) -> Option<&'static str> {
    Some(match extension.to_ascii_lowercase().as_str() {
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "wmv" => "video/x-ms-wmv",
        "gif" => "image/gif",
        "apng" => "image/apng",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "zip" => "application/zip",
        "styk" | "stkz" | "stykmov" => "application/octet-stream",
        "piv" | "stk" => "application/octet-stream",
        _ => return None,
    })
}

/// The gallery collection of a media type, or `None` for what a gallery does not show (a ZIP of pictures, a project, a
/// drawing as SVG).
pub fn collection(media_type: &str) -> Option<Collection> {
    match media_type {
        "video/mp4" | "video/webm" | "video/x-msvideo" | "video/x-ms-wmv" => Some(Collection::Videos),
        "image/gif" | "image/apng" | "image/png" | "image/jpeg" => Some(Collection::Pictures),
        _ => None,
    }
}

/// A file saved to the gallery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GalleryItem {
    /// Its address in the gallery (a `content://` address on Android).
    pub address: String,
    /// The name it was saved under (the gallery may add a number to a name that is taken).
    pub display_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShareError {
    Cancelled,
    /// The gallery does not show this kind of file; only videos and pictures are saved there.
    NotMedia,
    /// The platform cannot do it (no app takes the file, no gallery).
    Unavailable(String),
    /// The gallery has no room for the file.
    Full,
    Io(String),
}

impl std::fmt::Display for ShareError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ShareError::Cancelled => write!(f, "Cancelled."),
            ShareError::NotMedia => write!(f, "Only videos and pictures can be saved to the gallery."),
            ShareError::Unavailable(message) | ShareError::Io(message) => write!(f, "{message}"),
            ShareError::Full => write!(f, "There is not enough space to save the file."),
        }
    }
}

impl std::error::Error for ShareError {}

pub type ShareFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, ShareError>> + Send + 'a>>;

/// Hands a finished export to another app or to the gallery. Neither call blocks the caller's thread.
pub trait ExportDestination: Send + Sync {
    /// Offers `file` to the person's other apps (the system's share sheet). It is done once the system has the offer;
    /// the receiving app reads the file through a content address it is granted, for as long as it needs to.
    fn share<'a>(&'a self, file: &'a SharedFile, cancel: &'a Cancel) -> ShareFuture<'a, ()>;

    /// Copies `file` into the gallery's collection for its media type ([`collection`]). The copy is hidden until it is
    /// complete and then published in one step; a failure or a cancel before that removes it, so the gallery never shows
    /// a part of a file. Refuses what the gallery does not show with [`ShareError::NotMedia`].
    fn save_to_gallery<'a>(&'a self, file: &'a SharedFile, cancel: &'a Cancel) -> ShareFuture<'a, GalleryItem>;
}

/// A destination that records what it was given, for tests of the code above it.
pub mod fake {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    pub struct RecordingDestination {
        pub shared: Mutex<Vec<SharedFile>>,
        /// What is in the gallery, published.
        pub gallery: Mutex<Vec<(SharedFile, GalleryItem)>>,
        /// The next call fails with this error and changes nothing.
        pub fail: Mutex<Option<ShareError>>,
        serial: Mutex<u64>,
    }

    impl RecordingDestination {
        fn failure(&self, cancel: &Cancel) -> Result<(), ShareError> {
            if cancel.is_cancelled() {
                return Err(ShareError::Cancelled);
            }
            match self.fail.lock().unwrap_or_else(|e| e.into_inner()).take() {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }
    }

    impl ExportDestination for RecordingDestination {
        fn share<'a>(&'a self, file: &'a SharedFile, cancel: &'a Cancel) -> ShareFuture<'a, ()> {
            Box::pin(async move {
                self.failure(cancel)?;
                self.shared.lock().unwrap_or_else(|e| e.into_inner()).push(file.clone());
                Ok(())
            })
        }

        fn save_to_gallery<'a>(&'a self, file: &'a SharedFile, cancel: &'a Cancel) -> ShareFuture<'a, GalleryItem> {
            Box::pin(async move {
                if collection(&file.media_type).is_none() {
                    return Err(ShareError::NotMedia);
                }
                self.failure(cancel)?;
                let serial = {
                    let mut serial = self.serial.lock().unwrap_or_else(|e| e.into_inner());
                    *serial += 1;
                    *serial
                };
                let item = GalleryItem { address: format!("content://fake.gallery/{serial}"), display_name: file.display_name.clone() };
                self.gallery.lock().unwrap_or_else(|e| e.into_inner()).push((file.clone(), item.clone()));
                Ok(item)
            })
        }
    }

    /// The destination as the services hold it.
    pub fn destination() -> Arc<RecordingDestination> {
        Arc::new(RecordingDestination::default())
    }
}

#[cfg(test)]
mod tests {
    use super::fake::RecordingDestination;
    use super::*;

    fn block<T>(future: impl Future<Output = T>) -> T {
        use std::task::{Context, Poll, Waker};
        let mut future = std::pin::pin!(future);
        match future.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("the fake destination never waits"),
        }
    }

    #[test]
    fn an_export_knows_its_media_type_and_gallery() {
        let gif = SharedFile::new(FileTarget::new("exports/Kick combo.gif"), "Kick combo.gif").unwrap();
        assert_eq!((gif.media_type.as_str(), collection(&gif.media_type)), ("image/gif", Some(Collection::Pictures)));
        let mp4 = SharedFile::new(FileTarget::new("exports/a.MP4"), "a.MP4").unwrap();
        assert_eq!(collection(&mp4.media_type), Some(Collection::Videos));
        let zip = SharedFile::new(FileTarget::new("exports/frames.zip"), "frames.zip").unwrap();
        assert_eq!(collection(&zip.media_type), None);
        assert!(SharedFile::new(FileTarget::new("x"), "no extension").is_none());
        assert!(SharedFile::new(FileTarget::new("x.exe"), "x.exe").is_none());
    }

    #[test]
    fn a_share_and_a_save_hand_the_file_on() {
        let destination = RecordingDestination::default();
        let gif = SharedFile::new(FileTarget::new("exports/Kick combo.gif"), "Kick combo.gif").unwrap();
        block(destination.share(&gif, &Cancel::new())).unwrap();
        let item = block(destination.save_to_gallery(&gif, &Cancel::new())).unwrap();
        assert_eq!(item.display_name, "Kick combo.gif");
        assert_eq!(destination.shared.lock().unwrap().as_slice(), [gif.clone()]);
        assert_eq!(destination.gallery.lock().unwrap().as_slice(), [(gif, item)]);
    }

    #[test]
    fn a_refused_failed_or_cancelled_save_leaves_the_gallery_as_it_was() {
        let destination = RecordingDestination::default();
        let zip = SharedFile::new(FileTarget::new("exports/frames.zip"), "frames.zip").unwrap();
        assert_eq!(block(destination.save_to_gallery(&zip, &Cancel::new())), Err(ShareError::NotMedia));
        let mp4 = SharedFile::new(FileTarget::new("exports/a.mp4"), "a.mp4").unwrap();
        *destination.fail.lock().unwrap() = Some(ShareError::Full);
        assert_eq!(block(destination.save_to_gallery(&mp4, &Cancel::new())), Err(ShareError::Full));
        let cancel = Cancel::new();
        cancel.cancel();
        assert_eq!(block(destination.save_to_gallery(&mp4, &cancel)), Err(ShareError::Cancelled));
        assert!(destination.gallery.lock().unwrap().is_empty());
        assert_eq!(ShareError::NotMedia.to_string(), "Only videos and pictures can be saved to the gallery.");
    }
}
