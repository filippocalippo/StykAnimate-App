//! The platform halves Kotlin holds, as the core's services (docs/ANDROID.md, "The Kotlin API"): every call goes to the
//! app's `AndroidBridge`, on the core worker that made it (attached to the JVM as a daemon).
//!
//! - **Documents** (`ContentProvider`, docs/native/documents.md "What Android's Kotlin half provides"): a document is read
//!   and written through the file descriptor the bridge detaches. Registered once per process
//!   (`styk_platform::android::content::register`).
//! - **The system clipboard** (`SystemClipboard`, D2's `AndroidClipboard`): text, and the app's packet whole.
//! - **Where an export goes** (`ExportDestination`, D2's `AndroidExportShare` and `MediaStoreGallery`): the share sheet, the
//!   gallery.

use std::fs::File;
use std::io::Write;
#[cfg(unix)]
use std::os::fd::FromRawFd;
use std::sync::Arc;

use jni::objects::{GlobalRef, JByteArray, JObject, JObjectArray, JString, JValue};
use jni::JNIEnv;
use styk_services::clipboard::{self, ClipboardError, ClipboardFuture, Kind, Packet, Payload, SystemClipboard};
use styk_services::files::{ContentProvider, ContentWriter, Described, FileError};
use styk_services::share::{ExportDestination, GalleryItem, ShareError, ShareFuture, SharedFile};
use styk_services::Cancel;

use super::glue::attached_env;

/// The app's `AndroidBridge`, held for the process.
pub struct Bridge {
    object: GlobalRef,
}

/// What a call into Kotlin answered: its value, or the Java exception's class and message.
type Answer<T> = Result<T, (String, String)>;

impl Bridge {
    pub fn new(env: &JNIEnv, object: &JObject) -> Result<Arc<Bridge>, crate::failure::Failure> {
        Ok(Arc::new(Bridge { object: env.new_global_ref(object).map_err(super::glue::jni_error("the platform bridge"))? }))
    }

    /// Calls the bridge on this thread (attached as a daemon if it is not).
    fn call<T>(&self, run: impl FnOnce(&mut JNIEnv<'static>, &JObject) -> jni::errors::Result<T>) -> Answer<T> {
        let mut env = attached_env().ok_or_else(|| (String::new(), "no Java thread to reach the platform".to_string()))?;
        let result = run(&mut env, self.object.as_obj());
        if env.exception_check().unwrap_or(false) {
            let thrown = env.exception_occurred().ok();
            let _ = env.exception_clear();
            return Err(match thrown {
                Some(thrown) => {
                    let class = env.get_object_class(&thrown).ok().map(|class| text(&mut env, &class, "getName")).unwrap_or_default();
                    (class, text(&mut env, &thrown, "getMessage"))
                }
                None => (String::new(), String::new()),
            });
        }
        result.map_err(|error| (String::new(), error.to_string()))
    }
}

/// A Java object's string from a no-argument method (`getName`, `getMessage`), or empty.
fn text(env: &mut JNIEnv, object: &JObject, method: &str) -> String {
    env.call_method(object, method, "()Ljava/lang/String;", &[])
        .ok()
        .and_then(|value| value.l().ok())
        .filter(|value| !value.is_null())
        .and_then(|value| env.get_string(&JString::from(value)).ok().map(String::from))
        .unwrap_or_default()
}

// --- Documents -----------------------------------------------------------------------------------------------------------

pub struct Documents(pub Arc<Bridge>);

fn file_error((class, message): (String, String)) -> FileError {
    match class.as_str() {
        "java.lang.SecurityException" => FileError::Denied,
        "java.io.FileNotFoundException" => FileError::NotFound,
        _ => FileError::Io(format!("the documents' provider: {class} {message}")),
    }
}

impl Documents {
    fn descriptor(&self, address: &str, mode: &str) -> Result<File, FileError> {
        let fd = self
            .0
            .call(|env, bridge| {
                let (address, mode) = (env.new_string(address)?, env.new_string(mode)?);
                env.call_method(bridge, "openFd", "(Ljava/lang/String;Ljava/lang/String;)I", &[JValue::Object(&address), JValue::Object(&mode)])?.i()
            })
            .map_err(file_error)?;
        if fd < 0 {
            return Err(FileError::NotFound);
        }
        #[cfg(unix)]
        // SAFETY: a descriptor the bridge detached from its ParcelFileDescriptor for us alone: this File owns and closes it.
        return Ok(unsafe { File::from_raw_fd(fd) });
        #[cfg(not(unix))]
        Err(FileError::Unsupported)
    }
}

struct DocumentWriter(File);

impl Write for DocumentWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl ContentWriter for DocumentWriter {
    fn finish(self: Box<Self>) -> Result<(), FileError> {
        self.0.sync_all().map_err(|error| FileError::Io(format!("the provider did not take the document whole: {error}")))
    }
}

impl ContentProvider for Documents {
    fn reader(&self, address: &str) -> Result<Box<dyn std::io::Read + Send>, FileError> {
        Ok(Box::new(self.descriptor(address, "r")?))
    }

    fn writer(&self, address: &str) -> Result<Box<dyn ContentWriter>, FileError> {
        Ok(Box::new(DocumentWriter(self.descriptor(address, "wt")?)))
    }

    fn describe(&self, address: &str) -> Result<Option<Described>, FileError> {
        let found = self
            .0
            .call(|env, bridge| {
                let address = env.new_string(address)?;
                let array = env.call_method(bridge, "describe", "(Ljava/lang/String;)[Ljava/lang/String;", &[JValue::Object(&address)])?.l()?;
                if array.is_null() {
                    return Ok(None);
                }
                let array = JObjectArray::from(array);
                let mut values = Vec::new();
                for index in 0..env.get_array_length(&array)? {
                    let item = env.get_object_array_element(&array, index)?;
                    values.push(if item.is_null() { String::new() } else { env.get_string(&JString::from(item))?.into() });
                }
                Ok(Some(values))
            })
            .map_err(file_error)?;
        Ok(found.map(|values| {
            let field = |index: usize| values.get(index).cloned().unwrap_or_default();
            Described {
                name: field(0),
                len: field(1).parse().ok(),
                modified: field(2).parse::<u64>().ok().map(|millis| millis.saturating_mul(1_000_000)),
                mime: Some(field(3)).filter(|mime| !mime.is_empty()),
            }
        }))
    }

    fn keep(&self, address: &str) -> Result<(), FileError> {
        self.0
            .call(|env, bridge| {
                let address = env.new_string(address)?;
                env.call_method(bridge, "keep", "(Ljava/lang/String;)V", &[JValue::Object(&address)]).map(|_| ())
            })
            .map_err(file_error)
    }

    fn forget(&self, address: &str) {
        let _ = self.0.call(|env, bridge| {
            let address = env.new_string(address)?;
            env.call_method(bridge, "forget", "(Ljava/lang/String;)V", &[JValue::Object(&address)]).map(|_| ())
        });
    }
}

// --- The system clipboard ------------------------------------------------------------------------------------------------

pub struct Clipboard(pub Arc<Bridge>);

/// The label a clip carries (Android shows it in the clipboard's preview).
const LABEL: &str = "StykAnimate";

fn clipboard_error((class, message): (String, String)) -> ClipboardError {
    match class.as_str() {
        "com.stykanimate.engine.ClipboardTooLargeException" => {
            ClipboardError::Refused { key: "desktop.sharedClipboard.errors.theClipboardExceedsThe256MBLimit", message: "The clipboard exceeds the 256 MB limit." }
        }
        "java.lang.SecurityException" | "java.lang.IllegalStateException" => ClipboardError::Unavailable(message),
        _ => ClipboardError::Io(format!("the clipboard: {class} {message}")),
    }
}

impl SystemClipboard for Clipboard {
    fn write<'a>(&'a self, payload: &'a Payload, cancel: &'a Cancel) -> ClipboardFuture<'a, ()> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(ClipboardError::Cancelled);
            }
            self.0
                .call(|env, bridge| {
                    let label = env.new_string(LABEL)?;
                    match payload {
                        Payload::Text(text) => {
                            let text = env.new_string(text)?;
                            env.call_method(bridge, "clipWriteText", "(Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(&label), JValue::Object(&text)]).map(|_| ())
                        }
                        Payload::Packet(packet) => {
                            let bytes = env.byte_array_from_slice(packet.bytes())?;
                            env.call_method(bridge, "clipWritePacket", "(Ljava/lang/String;[B)V", &[JValue::Object(&label), JValue::Object(&bytes)]).map(|_| ())
                        }
                    }
                })
                .map_err(clipboard_error)
        })
    }

    fn read<'a>(&'a self, accept: &'a [Kind], cancel: &'a Cancel) -> ClipboardFuture<'a, Option<Payload>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(ClipboardError::Cancelled);
            }
            let codes: Vec<i32> = accept.iter().map(|kind| if *kind == Kind::Text { 1 } else { 2 }).collect();
            let found = self
                .0
                .call(|env, bridge| {
                    let kinds = env.new_int_array(codes.len() as i32)?;
                    env.set_int_array_region(&kinds, 0, &codes)?;
                    let limit = (clipboard::MAX_BYTES + clipboard::ID_BYTES) as i64;
                    let value = env.call_method(bridge, "clipRead", "([IJ)Ljava/lang/Object;", &[JValue::Object(&kinds), JValue::Long(limit)])?.l()?;
                    if value.is_null() {
                        return Ok(None);
                    }
                    if env.is_instance_of(&value, "java/lang/String")? {
                        return Ok(Some(Err(env.get_string(&JString::from(value))?.into())));
                    }
                    Ok(Some(Ok(env.convert_byte_array(JByteArray::from(value))?)))
                })
                .map_err(clipboard_error)?;
            match found {
                None => Ok(None),
                Some(Err(text)) => {
                    let text: String = text;
                    clipboard::check_text(&text)?;
                    Ok(Some(Payload::Text(text)))
                }
                Some(Ok(bytes)) => Ok(Some(Payload::Packet(Packet::from_bytes(&bytes)?))),
            }
        })
    }
}

// --- Where an export goes ------------------------------------------------------------------------------------------------

pub struct Destination(pub Arc<Bridge>);

fn share_error((class, message): (String, String)) -> ShareError {
    match class.as_str() {
        "java.lang.IllegalArgumentException" => ShareError::NotMedia,
        "android.content.ActivityNotFoundException" => ShareError::Unavailable(message),
        _ if message.contains("ENOSPC") || message.contains("No space") => ShareError::Full,
        _ => ShareError::Io(format!("{class} {message}")),
    }
}

fn path_of(file: &SharedFile) -> Result<String, ShareError> {
    file.file.path().map(|path| path.to_string_lossy().into_owned()).ok_or_else(|| ShareError::Unavailable("only a file of the app's own storage can be shared".into()))
}

impl ExportDestination for Destination {
    fn share<'a>(&'a self, file: &'a SharedFile, cancel: &'a Cancel) -> ShareFuture<'a, ()> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(ShareError::Cancelled);
            }
            let path = path_of(file)?;
            self.0
                .call(|env, bridge| {
                    let (path, media, title) = (env.new_string(&path)?, env.new_string(&file.media_type)?, env.new_string(&file.display_name)?);
                    env.call_method(bridge, "share", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(&path), JValue::Object(&media), JValue::Object(&title)]).map(|_| ())
                })
                .map_err(share_error)
        })
    }

    fn save_to_gallery<'a>(&'a self, file: &'a SharedFile, cancel: &'a Cancel) -> ShareFuture<'a, GalleryItem> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(ShareError::Cancelled);
            }
            let path = path_of(file)?;
            let address = self
                .0
                .call(|env, bridge| {
                    let (path, media, name) = (env.new_string(&path)?, env.new_string(&file.media_type)?, env.new_string(&file.display_name)?);
                    let uri = env.call_method(bridge, "gallerySave", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&path), JValue::Object(&media), JValue::Object(&name)])?.l()?;
                    Ok(env.get_string(&JString::from(uri))?.into())
                })
                .map_err(share_error)?;
            Ok(GalleryItem { address, display_name: file.display_name.clone() })
        })
    }
}
