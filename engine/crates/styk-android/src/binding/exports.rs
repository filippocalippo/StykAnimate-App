//! The functions Kotlin calls, as `com.stykanimate.engine.NativeBridge`'s native methods ([`methods`] is the table
//! `JNI_OnLoad` registers; `NativeBridge.kt` declares the same names and signatures).
//!
//! Here: the library's own (`version`, `registered`, `liveResources`, `testPanic`), the stage's (`stage*`: the
//! application core's stage and the proof's alike), and the proof's document (`document*`) with what a proof stage shows of
//! it (`stageShow`, `stageCompare`), which bind the engine directly (docs/ANDROID.md, "The proof"). The application core's
//! are in `app.rs`.
//!
//! Every function runs on the Kotlin thread that called it and only posts to the render thread, except `stageDetach` (waits
//! until the render thread let go of the surface, as `surfaceDestroyed` requires) and `stageAwait` and `stageCompare` (tests;
//! the Kotlin side refuses them on the main thread). `documentOpen` decodes the file on the calling thread: Kotlin refuses
//! the main thread for it too. What a closed object held is freed on a thread of its own, never on the caller's.

use std::ffi::c_void;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use jni::objects::{JByteArray, JClass, JIntArray, JObject, JString};
use jni::sys::{jboolean, jdoubleArray, jint, jlong, jlongArray, jobjectArray, jstring, JNI_FALSE, JNI_TRUE};
use jni::{JNIEnv, NativeMethod};

use super::glue::{call, jni_error, Listener};
#[cfg(target_os = "android")]
use crate::android::window::NativeWindow;
use crate::document::{self, Document};
use crate::failure::Failure;
use crate::app::Core;
use crate::painter::{cpu_picture, DocumentPainter, ShownSlot};
use crate::parity;
use crate::registry::Registry;
use crate::stage::{self, Backend, Painter, Stage, Status, Window};

/// A stage Kotlin holds: the proof's, which shows one document, or the application core's.
pub enum StageObject {
    Proof { stage: Stage<DocumentPainter>, shown: ShownSlot },
    Core(Arc<Core>),
}

impl StageObject {
    fn control(&self) -> &dyn Control {
        match self {
            StageObject::Proof { stage, .. } => stage,
            StageObject::Core(core) => &core.stage,
        }
    }

    fn proof(&self) -> Result<(&Stage<DocumentPainter>, &ShownSlot), Failure> {
        match self {
            StageObject::Proof { stage, shown } => Ok((stage, shown)),
            StageObject::Core(_) => Err(Failure::error("the application core's stage shows what the core shows")),
        }
    }
}

/// What every stage does, whatever it paints.
trait Control {
    // Only Android has a window to hand over.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    fn attach(&self, window: Box<dyn Window>, size: [u32; 2]) -> Result<(), Failure>;
    fn resize(&self, size: [u32; 2]) -> Result<(), Failure>;
    fn detach(&self, timeout: Duration) -> bool;
    fn status(&self) -> Status;
    fn wait(&self, timeout: Duration, until: &dyn Fn(&Status) -> bool) -> Status;
    fn trim(&self) -> Result<(), Failure>;
    fn lose_device(&self) -> Result<(), Failure>;
    fn fail_for_test(&self, message: &str) -> Result<(), Failure>;
    fn refuse_for_test(&self, backend: Backend) -> Result<(), Failure>;
}

impl<P: Painter> Control for Stage<P> {
    fn attach(&self, window: Box<dyn Window>, size: [u32; 2]) -> Result<(), Failure> {
        Stage::attach(self, window, size)
    }
    fn resize(&self, size: [u32; 2]) -> Result<(), Failure> {
        Stage::resize(self, size)
    }
    fn detach(&self, timeout: Duration) -> bool {
        Stage::detach(self, timeout)
    }
    fn status(&self) -> Status {
        Stage::status(self)
    }
    fn wait(&self, timeout: Duration, until: &dyn Fn(&Status) -> bool) -> Status {
        Stage::wait(self, timeout, until)
    }
    fn trim(&self) -> Result<(), Failure> {
        Stage::trim(self)
    }
    fn lose_device(&self) -> Result<(), Failure> {
        Stage::lose_device(self)
    }
    fn fail_for_test(&self, message: &str) -> Result<(), Failure> {
        Stage::fail_for_test(self, message)
    }
    fn refuse_for_test(&self, backend: Backend) -> Result<(), Failure> {
        Stage::refuse_for_test(self, backend)
    }
}

static DOCUMENTS: LazyLock<Registry<Document>> = LazyLock::new(|| Registry::new("document"));
pub static STAGES: LazyLock<Registry<StageObject>> = LazyLock::new(|| Registry::new("stage"));

/// Engine threads a document runs.
const WORKERS_MAX: i32 = 4;

/// Frees `value` on a thread of its own: a document's memory is never given back on the thread that closed it.
fn drop_elsewhere<T: Send + 'static>(value: T) {
    if std::thread::Builder::new().name("styk-release".into()).spawn(move || drop(value)).is_err() {
        // No thread to be had: freed here rather than kept for ever.
    }
}

pub fn id(handle: jlong) -> Result<u64, Failure> {
    u64::try_from(handle).map_err(|_| Failure::error("not a handle"))
}

pub fn string(env: &mut JNIEnv, value: &JString) -> Result<String, Failure> {
    Ok(env.get_string(value).map_err(jni_error("a string argument"))?.into())
}

fn long_array(env: &mut JNIEnv, values: &[i64]) -> Result<jlongArray, Failure> {
    let array = env.new_long_array(values.len() as i32).map_err(jni_error("an array"))?;
    env.set_long_array_region(&array, 0, values).map_err(jni_error("an array"))?;
    Ok(array.into_raw())
}

fn double_array(env: &mut JNIEnv, values: &[f64]) -> Result<jdoubleArray, Failure> {
    let array = env.new_double_array(values.len() as i32).map_err(jni_error("an array"))?;
    env.set_double_array_region(&array, 0, values).map_err(jni_error("an array"))?;
    Ok(array.into_raw())
}

// --- The library ---------------------------------------------------------------------------------------------------------

extern "system" fn version<'local>(mut env: JNIEnv<'local>, _: JClass<'local>) -> jstring {
    call(&mut env, std::ptr::null_mut(), |env| Ok(env.new_string(concat!("styk-android ", env!("CARGO_PKG_VERSION"))).map_err(jni_error("a string"))?.into_raw()))
}

extern "system" fn registered<'local>(mut env: JNIEnv<'local>, _: JClass<'local>) -> jobjectArray {
    call(&mut env, std::ptr::null_mut(), |env| {
        let names = METHODS.iter().chain(super::app::METHODS.iter()).map(|m| m.0).collect::<Vec<_>>();
        let array = env.new_object_array(names.len() as i32, "java/lang/String", JObject::null()).map_err(jni_error("an array"))?;
        for (index, name) in names.iter().enumerate() {
            let text = env.new_string(name).map_err(jni_error("a string"))?;
            env.set_object_array_element(&array, index as i32, &text).map_err(jni_error("an array"))?;
        }
        Ok(array.into_raw())
    })
}

/// Windows, surfaces and graphics devices alive, documents not yet freed, engine threads running, then the stages and
/// documents Kotlin holds open.
extern "system" fn live_resources<'local>(mut env: JNIEnv<'local>, _: JClass<'local>) -> jlongArray {
    call(&mut env, std::ptr::null_mut(), |env| {
        let live = stage::live();
        let record = [live.windows, live.surfaces, live.devices, document::documents_alive(), document::engine_threads(), STAGES.len(), DOCUMENTS.len()].map(|n| n as i64);
        long_array(env, &record)
    })
}

/// A panic inside a call, for the test of how one reaches Kotlin.
extern "system" fn test_panic<'local>(mut env: JNIEnv<'local>, _: JClass<'local>) {
    call(&mut env, (), |_| -> Result<(), Failure> { panic!("a test asked the library to fail") })
}

// --- The proof's document ------------------------------------------------------------------------------------------------

extern "system" fn document_open<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, bytes: JByteArray<'local>, extension: JString<'local>, name: JString<'local>, workers: jint) -> jlong {
    call(&mut env, 0, |env| {
        let bytes = env.convert_byte_array(&bytes).map_err(jni_error("the file's bytes"))?;
        let (extension, name) = (string(env, &extension)?, string(env, &name)?);
        let document = Document::open(&bytes, &extension, &name, workers.clamp(1, WORKERS_MAX) as usize)?;
        Ok(DOCUMENTS.insert(document) as jlong)
    })
}

/// Width, height, frames, frames a second, figures, pictures.
extern "system" fn document_info<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong) -> jdoubleArray {
    call(&mut env, std::ptr::null_mut(), |env| {
        let document = DOCUMENTS.get(id(handle)?)?;
        document.check()?;
        double_array(env, &document.info().to_record())
    })
}

extern "system" fn document_close<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong) {
    call(&mut env, (), |_| {
        if let Some(document) = DOCUMENTS.remove(id(handle)?) {
            drop_elsewhere(document);
        }
        Ok(())
    })
}

/// Makes the document fail on purpose (tests): one of its engine threads panics, and the next call on it reports that.
extern "system" fn document_test_fail<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong) {
    call(&mut env, (), |_| {
        DOCUMENTS.get(id(handle)?)?.fail_on_engine_thread();
        Ok(())
    })
}

// --- The stage -----------------------------------------------------------------------------------------------------------

extern "system" fn stage_create<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, backends: JIntArray<'local>, listener: JObject<'local>) -> jlong {
    call(&mut env, 0, |env| {
        let length = env.get_array_length(&backends).map_err(jni_error("the backends"))?;
        let mut codes = vec![0; length.max(0) as usize];
        env.get_int_array_region(&backends, 0, &mut codes).map_err(jni_error("the backends"))?;
        let backends = if codes.is_empty() { Backend::AUTO.to_vec() } else { codes.into_iter().map(Backend::from_code).collect::<Result<Vec<_>, _>>()? };
        let painter = DocumentPainter::new();
        let shown = painter.shown();
        let stage = Stage::start(painter, &backends)?;
        if !listener.is_null() {
            let listener = Listener::new(env, &listener)?;
            stage.set_listener(Some(Arc::new(move |event| listener.send(event))));
        }
        Ok(STAGES.insert(StageObject::Proof { stage, shown }) as jlong)
    })
}

extern "system" fn stage_attach<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong, surface: JObject<'local>, width: jint, height: jint) {
    call(&mut env, (), |env| {
        let object = STAGES.get(id(handle)?)?;
        #[cfg(target_os = "android")]
        {
            let window = NativeWindow::from_surface(env, &surface).ok_or_else(|| Failure::error("the surface has no window (it was released)"))?;
            object.control().attach(Box::new(window), [width.max(1) as u32, height.max(1) as u32])
        }
        // The desktop build of the binding (the JVM tests) has no Android Surface to draw on.
        #[cfg(not(target_os = "android"))]
        {
            let _ = (env, surface, width, height, object);
            Err(Failure::error("a stage draws on an Android Surface: there is none on this platform"))
        }
    })
}

extern "system" fn stage_resize<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong, width: jint, height: jint) {
    call(&mut env, (), |_| STAGES.get(id(handle)?)?.control().resize([width.max(1) as u32, height.max(1) as u32]))
}

/// Waits until the render thread has dropped the surface and the window (`surfaceDestroyed`): true when it did in time.
extern "system" fn stage_detach<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong, timeout_ms: jlong) -> jboolean {
    call(&mut env, JNI_TRUE, |_| {
        let Ok(object) = STAGES.get(id(handle)?) else { return Ok(JNI_TRUE) };
        Ok(if object.control().detach(Duration::from_millis(timeout_ms.max(0) as u64)) { JNI_TRUE } else { JNI_FALSE })
    })
}

/// Shows the frame of `tick` of a document (0 for none: the card alone).
extern "system" fn stage_show<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong, document: jlong, tick: jint) {
    call(&mut env, (), |_| {
        let object = STAGES.get(id(handle)?)?;
        let (stage, _) = object.proof()?;
        if document == 0 {
            return stage.update(|painter| painter.clear());
        }
        let document = DOCUMENTS.get(id(document)?)?;
        document.check()?;
        let tick = tick.max(0) as u32;
        stage.update(move |painter| painter.show(document, tick))
    })
}

/// The stage's status record (`StageStatus.fromNative`).
extern "system" fn stage_status<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong) -> jlongArray {
    call(&mut env, std::ptr::null_mut(), |env| {
        let status = STAGES.get(id(handle)?)?.control().status();
        long_array(env, &status.to_record())
    })
}

/// A text of the status: 0 the adapter, 1 the painter's last error, 2 why the stage stopped; null for none.
extern "system" fn stage_text<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong, which: jint) -> jstring {
    call(&mut env, std::ptr::null_mut(), |env| {
        let status = STAGES.get(id(handle)?)?.control().status();
        let text = match which {
            0 => Some(format!("{} · {}", status.backend.map_or("none".into(), |b| format!("{b:?}")), status.adapter)),
            1 => status.error.map(|e| e.to_string()),
            2 => status.failure.map(|e| e.to_string()),
            other => return Err(Failure::Error(format!("there is no status text {other}"))),
        };
        match text {
            Some(text) => Ok(env.new_string(text).map_err(jni_error("a string"))?.into_raw()),
            None => Ok(std::ptr::null_mut()),
        }
    })
}

/// Waits up to `timeout_ms` until more than `after` frames were presented; the status then. Throws the stage's failure,
/// the painter's error, or that no frame came.
extern "system" fn stage_await<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong, after: jlong, timeout_ms: jlong) -> jlongArray {
    call(&mut env, std::ptr::null_mut(), |env| {
        let object = STAGES.get(id(handle)?)?;
        let status = object.control().wait(Duration::from_millis(timeout_ms.max(0) as u64), &|status| status.presented > after as u64 || status.error.is_some() || status.failure.is_some());
        if let Some(failure) = status.failure.clone() {
            return Err(failure);
        }
        if let Some(error) = status.error.clone() {
            return Err(error);
        }
        if status.presented <= after as u64 {
            return Err(Failure::Error(format!("no frame was presented within {timeout_ms} ms ({status:?})")));
        }
        long_array(env, &status.to_record())
    })
}

extern "system" fn stage_trim<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong) {
    call(&mut env, (), |_| STAGES.get(id(handle)?)?.control().trim())
}

extern "system" fn stage_test_lose_device<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong) {
    call(&mut env, (), |_| STAGES.get(id(handle)?)?.control().lose_device())
}

/// Draws the proof's stage with one sample per pixel, or the renderer's four again (the Mali GLES experiment).
extern "system" fn stage_test_single_sample<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong, single: jboolean) {
    call(&mut env, (), |_| {
        let object = STAGES.get(id(handle)?)?;
        let (stage, _) = object.proof()?;
        let single = single != JNI_FALSE;
        stage.update(move |painter| painter.set_single_sample(single))
    })
}

/// Makes a backend fail to open from now on (the tests of falling through to the next one).
extern "system" fn stage_test_refuse<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong, backend: jint) {
    call(&mut env, (), |_| STAGES.get(id(handle)?)?.control().refuse_for_test(Backend::from_code(backend)?))
}

extern "system" fn stage_test_panic<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong) {
    call(&mut env, (), |_| STAGES.get(id(handle)?)?.control().fail_for_test("a test asked the render thread to fail"))
}

/// The picture read back from the surface (`Bitmap.getPixels`: ARGB words, unpremultiplied) against the CPU rasterizer's
/// picture of the draw list the stage drew last, by D13: solid pixels, mean, raw mean, largest difference, 1 when it
/// passes, the tick shown. When it fails and `dump` names a path, both pictures are written beside it for a person to look
/// at (`<dump>-surface.pam`, `<dump>-cpu.pam`: a header and RGBA rows), in a folder of the app's own.
extern "system" fn stage_compare<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong, argb: JIntArray<'local>, width: jint, height: jint, dump: JString<'local>) -> jdoubleArray {
    call(&mut env, std::ptr::null_mut(), |env| {
        let object = STAGES.get(id(handle)?)?;
        let (_, shown) = object.proof()?;
        let shown = shown.lock().unwrap_or_else(|e| e.into_inner()).clone().ok_or_else(|| Failure::error("the stage has shown no document's frame"))?;
        let (width, height) = (width.max(0) as usize, height.max(0) as usize);
        if [width as u32, height as u32] != shown.size {
            return Err(Failure::Error(format!("the picture is {width} × {height}, the frame was drawn at {} × {}", shown.size[0], shown.size[1])));
        }
        let mut words = vec![0; width * height];
        env.get_int_array_region(&argb, 0, &mut words).map_err(jni_error("the picture"))?;
        let rgba: Vec<u8> = words.iter().flat_map(|&word| {
            let [a, r, g, b] = (word as u32).to_be_bytes();
            [r, g, b, a]
        }).collect();
        let reference = cpu_picture(&shown);
        let difference = parity::compare(&rgba, &reference, width, height)?;
        if !difference.passes() && !dump.is_null() {
            let prefix = string(env, &dump)?;
            for (name, pixels) in [("surface", &rgba), ("cpu", &reference)] {
                let mut file = format!("P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n").into_bytes();
                file.extend_from_slice(pixels);
                std::fs::write(format!("{prefix}-{name}.pam"), file).map_err(|e| Failure::Error(format!("the picture could not be written beside {prefix}: {e}")))?;
            }
        }
        double_array(env, &[difference.solid as f64, difference.mean, difference.raw, difference.max as f64, if difference.passes() { 1.0 } else { 0.0 }, shown.tick as f64])
    })
}

extern "system" fn stage_release<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong) {
    call(&mut env, (), |_| {
        if let Some(object) = STAGES.remove(id(handle)?) {
            // The render thread releases the device, the surface and the window; what the handle shared with it goes here.
            drop_elsewhere(object);
        }
        Ok(())
    })
}

/// Name, signature and function of every native method, in `NativeBridge.kt`'s order.
const METHODS: [(&str, &str); 23] = [
    ("version", "()Ljava/lang/String;"),
    ("registered", "()[Ljava/lang/String;"),
    ("liveResources", "()[J"),
    ("testPanic", "()V"),
    ("documentOpen", "([BLjava/lang/String;Ljava/lang/String;I)J"),
    ("documentInfo", "(J)[D"),
    ("documentClose", "(J)V"),
    ("documentTestFail", "(J)V"),
    ("stageCreate", "([ILcom/stykanimate/engine/StageListener;)J"),
    ("stageAttach", "(JLandroid/view/Surface;II)V"),
    ("stageResize", "(JII)V"),
    ("stageDetach", "(JJ)Z"),
    ("stageShow", "(JJI)V"),
    ("stageStatus", "(J)[J"),
    ("stageText", "(JI)Ljava/lang/String;"),
    ("stageAwait", "(JJJ)[J"),
    ("stageTrim", "(J)V"),
    ("stageTestLoseDevice", "(J)V"),
    ("stageTestPanic", "(J)V"),
    ("stageTestRefuse", "(JI)V"),
    ("stageTestSingleSample", "(JZ)V"),
    ("stageCompare", "(J[IIILjava/lang/String;)[D"),
    ("stageRelease", "(J)V"),
];

fn function(name: &str) -> *mut c_void {
    match name {
        "version" => version as *mut c_void,
        "registered" => registered as *mut c_void,
        "liveResources" => live_resources as *mut c_void,
        "testPanic" => test_panic as *mut c_void,
        "documentOpen" => document_open as *mut c_void,
        "documentInfo" => document_info as *mut c_void,
        "documentClose" => document_close as *mut c_void,
        "documentTestFail" => document_test_fail as *mut c_void,
        "stageCreate" => stage_create as *mut c_void,
        "stageAttach" => stage_attach as *mut c_void,
        "stageResize" => stage_resize as *mut c_void,
        "stageDetach" => stage_detach as *mut c_void,
        "stageShow" => stage_show as *mut c_void,
        "stageStatus" => stage_status as *mut c_void,
        "stageText" => stage_text as *mut c_void,
        "stageAwait" => stage_await as *mut c_void,
        "stageTrim" => stage_trim as *mut c_void,
        "stageTestLoseDevice" => stage_test_lose_device as *mut c_void,
        "stageTestPanic" => stage_test_panic as *mut c_void,
        "stageTestRefuse" => stage_test_refuse as *mut c_void,
        "stageTestSingleSample" => stage_test_single_sample as *mut c_void,
        "stageCompare" => stage_compare as *mut c_void,
        "stageRelease" => stage_release as *mut c_void,
        other => unreachable!("{other} has no function"),
    }
}

/// The table `JNI_OnLoad` registers: this file's methods, then the application core's.
pub fn methods() -> Vec<NativeMethod> {
    let own = METHODS.iter().map(|(name, sig)| NativeMethod { name: (*name).into(), sig: (*sig).into(), fn_ptr: function(name) });
    let app = super::app::METHODS.iter().map(|(name, sig)| NativeMethod { name: (*name).into(), sig: (*sig).into(), fn_ptr: super::app::function(name).expect("every method of app.rs has its function") });
    own.chain(app).collect()
}
