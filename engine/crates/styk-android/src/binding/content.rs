//! The documents a person chooses (Android's Storage Access Framework) as the core's `ContentProvider`
//! (docs/native/documents.md, "What Android's Kotlin half provides"): every call goes to Kotlin's `ContentBridge` over
//! `ContentResolver`, on the core worker that made it (attached to the JVM as a daemon), and a document is read and written
//! through the file descriptor the bridge detaches. Registered once per process when a core starts on Android
//! (`styk_platform::android::content::register`).

use std::fs::File;
use std::io::Write;
#[cfg(unix)]
use std::os::fd::FromRawFd;

use jni::objects::{GlobalRef, JObject, JObjectArray, JString, JValue};
use jni::JNIEnv;
use styk_services::files::{ContentProvider, ContentWriter, Described, FileError};

use super::glue::attached_env;

pub struct JniContentProvider {
    bridge: GlobalRef,
}

impl JniContentProvider {
    pub fn new(env: &JNIEnv, bridge: &JObject) -> Result<JniContentProvider, crate::failure::Failure> {
        Ok(JniContentProvider { bridge: env.new_global_ref(bridge).map_err(super::glue::jni_error("the document bridge"))? })
    }

    /// Calls the bridge; a Java exception becomes the file error it stands for.
    fn call<T>(&self, run: impl FnOnce(&mut JNIEnv<'static>, &JObject) -> jni::errors::Result<T>) -> Result<T, FileError> {
        let mut env = attached_env().ok_or_else(|| FileError::Io("no Java thread to reach the documents' provider".into()))?;
        let result = run(&mut env, self.bridge.as_obj());
        if env.exception_check().unwrap_or(false) {
            let thrown = env.exception_occurred().ok();
            let _ = env.exception_clear();
            let class = thrown
                .and_then(|thrown| env.get_object_class(&thrown).ok())
                .and_then(|class| env.call_method(&class, "getName", "()Ljava/lang/String;", &[]).ok())
                .and_then(|name| name.l().ok())
                .and_then(|name| env.get_string(&JString::from(name)).ok().map(String::from))
                .unwrap_or_default();
            return Err(match class.as_str() {
                "java.lang.SecurityException" => FileError::Denied,
                "java.io.FileNotFoundException" => FileError::NotFound,
                other => FileError::Io(format!("the documents' provider threw {other}")),
            });
        }
        result.map_err(|error| FileError::Io(format!("the documents' provider: {error}")))
    }

    fn descriptor(&self, address: &str, mode: &str) -> Result<File, FileError> {
        let fd = self.call(|env, bridge| {
            let (address, mode) = (env.new_string(address)?, env.new_string(mode)?);
            env.call_method(bridge, "openFd", "(Ljava/lang/String;Ljava/lang/String;)I", &[JValue::Object(&address), JValue::Object(&mode)])?.i()
        })?;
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

struct Writer(File);

impl Write for Writer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl ContentWriter for Writer {
    fn finish(self: Box<Self>) -> Result<(), FileError> {
        self.0.sync_all().map_err(|error| FileError::Io(format!("the provider did not take the document whole: {error}")))
    }
}

impl ContentProvider for JniContentProvider {
    fn reader(&self, address: &str) -> Result<Box<dyn std::io::Read + Send>, FileError> {
        Ok(Box::new(self.descriptor(address, "r")?))
    }

    fn writer(&self, address: &str) -> Result<Box<dyn ContentWriter>, FileError> {
        Ok(Box::new(Writer(self.descriptor(address, "wt")?)))
    }

    fn describe(&self, address: &str) -> Result<Option<Described>, FileError> {
        let found = self.call(|env, bridge| {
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
        })?;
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
        self.call(|env, bridge| {
            let address = env.new_string(address)?;
            env.call_method(bridge, "keep", "(Ljava/lang/String;)V", &[JValue::Object(&address)]).map(|_| ())
        })
    }

    fn forget(&self, address: &str) {
        let _ = self.call(|env, bridge| {
            let address = env.new_string(address)?;
            env.call_method(bridge, "forget", "(Ljava/lang/String;)V", &[JValue::Object(&address)]).map(|_| ())
        });
    }
}
