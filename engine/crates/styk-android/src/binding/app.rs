//! The application core's native methods (`StykCore`, docs/ANDROID.md, "The Kotlin API"), and the catalogue's texts.
//!
//! Every function runs on the Kotlin thread that called it and only copies and posts to the core's thread, except
//! `coreStart` (waits for the core to start: Kotlin refuses the main thread for it), `coreClose` (waits for the core's thread
//! to end, a few seconds at most) and `coreTestPaint` (draws on the CPU: Kotlin refuses the main thread). `coreFacts` takes
//! the published snapshot with one `try_lock` and copies the sections that changed.

use std::cell::RefCell;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use jni::objects::{JByteBuffer, JClass, JIntArray, JLongArray, JObject, JObjectArray, JString};
use jni::sys::{jint, jintArray, jlong, jobjectArray, jstring};
use jni::JNIEnv;

use super::exports::{id, string, StageObject, STAGES};
use super::glue::{call, jni_error, Listener};
use crate::app::{Core, Platform};
use crate::failure::Failure;
use crate::registry::Registry;
use crate::schema;
use crate::stage::Backend;

pub static CORES: LazyLock<Registry<Core>> = LazyLock::new(|| Registry::new("core"));

/// How long closing a core waits for its thread at most.
const CLOSE_WAIT: Duration = Duration::from_secs(10);

fn backends(env: &mut JNIEnv, codes: &JIntArray) -> Result<Vec<Backend>, Failure> {
    let length = env.get_array_length(codes).map_err(jni_error("the backends"))?;
    let mut values = vec![0; length.max(0) as usize];
    env.get_int_array_region(codes, 0, &mut values).map_err(jni_error("the backends"))?;
    if values.is_empty() {
        return Ok(Backend::AUTO.to_vec());
    }
    values.into_iter().map(Backend::from_code).collect()
}

/// The bytes of a direct buffer Kotlin wrote, copied.
fn direct_bytes(env: &mut JNIEnv, buffer: &JByteBuffer, length: usize) -> Result<Vec<u8>, Failure> {
    let address = env.get_direct_buffer_address(buffer).map_err(jni_error("a direct buffer"))?;
    let capacity = env.get_direct_buffer_capacity(buffer).map_err(jni_error("a direct buffer"))?;
    if length > capacity {
        return Err(Failure::Error(format!("{length} bytes asked of a buffer of {capacity}")));
    }
    // SAFETY: a direct buffer of `capacity` bytes Kotlin keeps alive for the call; it is copied before the call returns.
    Ok(unsafe { std::slice::from_raw_parts(address, length) }.to_vec())
}

extern "system" fn core_start<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, data: JString<'local>, platform_code: jint, codes: JIntArray<'local>, language: JString<'local>, listener: JObject<'local>, bridge: JObject<'local>) -> jlong {
    call(&mut env, 0, |env| {
        // The platform halves Kotlin holds: the documents a person chooses (once per process, before a host can ask for one),
        // the clipboard and where an export goes.
        #[cfg(target_os = "android")]
        let platform = if bridge.is_null() {
            None
        } else {
            let bridge = super::platform::Bridge::new(env, &bridge)?;
            let _ = styk_platform::android::content::register(Arc::new(super::platform::Documents(bridge.clone())));
            Some(crate::app::PlatformHalves {
                clipboard: Arc::new(super::platform::Clipboard(bridge.clone())),
                export_destination: Arc::new(super::platform::Destination(bridge)),
            })
        };
        #[cfg(not(target_os = "android"))]
        let platform = {
            let _ = &bridge;
            None
        };
        let data = std::path::PathBuf::from(string(env, &data)?);
        let platform_kind = Platform::from_code(platform_code)?;
        let backends = backends(env, &codes)?;
        let language = string(env, &language)?;
        let listener = if listener.is_null() { None } else { Some(Arc::new(Listener::new(env, &listener)?)) };
        let notify = listener.clone().map(|listener| Arc::new(move |serial: u64, playing: bool| listener.facts(serial, playing)) as crate::app::painter::Notify);
        let core = Core::start(platform_kind, data, language, &backends, notify, platform)?;
        if let Some(listener) = listener {
            core.stage.set_listener(Some(Arc::new(move |event| listener.send(event))));
        }
        Ok(CORES.insert(core) as jlong)
    })
}

/// The core's stage as a stage handle (`StykStage`): attached, resized, detached and trimmed as any stage.
extern "system" fn core_stage<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong) -> jlong {
    call(&mut env, 0, |_| {
        let core = CORES.get(id(handle)?)?;
        Ok(STAGES.insert(StageObject::Core(core)) as jlong)
    })
}

extern "system" fn core_send<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong, batch: JByteBuffer<'local>, length: jint) {
    call(&mut env, (), |env| {
        let core = CORES.get(id(handle)?)?;
        let bytes = direct_bytes(env, &batch, length.max(0) as usize)?;
        core.send(bytes)
    })
}

extern "system" fn core_motion<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong, samples: JByteBuffer<'local>, count: jint) {
    call(&mut env, (), |env| {
        let core = CORES.get(id(handle)?)?;
        let count = count.max(0) as usize;
        let size = schema::record("MotionSample").expect("in the schema").size();
        let bytes = direct_bytes(env, &samples, count * size)?;
        core.motion(bytes, count)
    })
}

/// `known` is the serial and every section's revision Kotlin holds. When the core published since, it is overwritten with
/// the new ones and the bytes of each section that changed come back (null for the others); null when nothing changed
/// (or in the instant the core's thread exchanges its snapshot).
extern "system" fn core_facts<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong, known: JLongArray<'local>) -> jobjectArray {
    call(&mut env, std::ptr::null_mut(), |env| {
        let core = CORES.get(id(handle)?)?;
        let Some(snapshot) = core.facts() else { return Ok(std::ptr::null_mut()) };
        let count = snapshot.sections.len();
        let mut held = vec![0i64; count + 1];
        let length = env.get_array_length(&known).map_err(jni_error("the revisions"))? as usize;
        if length != count + 1 {
            return Err(Failure::Error(format!("the revisions hold {length} numbers, the snapshot {}", count + 1)));
        }
        env.get_long_array_region(&known, 0, &mut held).map_err(jni_error("the revisions"))?;
        if held[0] as u64 == snapshot.serial {
            return Ok(std::ptr::null_mut());
        }
        let array = env.new_object_array(count as i32, "[B", JObject::null()).map_err(jni_error("an array"))?;
        for (index, section) in snapshot.sections.iter().enumerate() {
            if held[index + 1] as u64 != section.revision {
                let bytes = env.byte_array_from_slice(&section.bytes).map_err(jni_error("a section"))?;
                env.set_object_array_element(&array, index as i32, &bytes).map_err(jni_error("an array"))?;
                env.delete_local_ref(bytes).map_err(jni_error("a section"))?;
            }
            held[index + 1] = section.revision as i64;
        }
        held[0] = snapshot.serial as i64;
        env.set_long_array_region(&known, 0, &held).map_err(jni_error("the revisions"))?;
        Ok(array.into_raw())
    })
}

/// The latest bounded immutable picture only. Never queues a render or waits on the painter.
/// Transforming a selection changes only its pose; callers keep the image until its id changes.
extern "system" fn core_preview<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong, kind: jint, token: jlong) -> jintArray {
    call(&mut env, std::ptr::null_mut(), |env| {
        let core = CORES.get(id(handle)?)?;
        let Some(snapshot) = core.facts() else { return Ok(std::ptr::null_mut()) };
        let Some(words) = snapshot.preview(kind, token) else { return Ok(std::ptr::null_mut()) };
        let array = env.new_int_array(words.len() as i32).map_err(jni_error("a preview"))?;
        env.set_int_array_region(&array, 0, &words).map_err(jni_error("a preview"))?;
        Ok(array.into_raw())
    })
}

/// The stage's picture on the CPU, for tests on a computer (`StykCore.Testing.paint`).
extern "system" fn core_test_paint<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong, width: jint, height: jint) -> jintArray {
    call(&mut env, std::ptr::null_mut(), |env| {
        let core = CORES.get(id(handle)?)?;
        let size = [width.max(1) as u32, height.max(1) as u32];
        let (answer, wait) = std::sync::mpsc::sync_channel(1);
        core.stage.update(move |painter| {
            let _ = answer.send(painter.cpu_frame(size));
        })?;
        let rgba = wait.recv_timeout(Duration::from_secs(30)).map_err(|_| Failure::error("the core's thread did not answer within 30 s"))?.ok_or_else(|| Failure::error("the stage has no frame yet"))?;
        let words: Vec<i32> = rgba.chunks_exact(4).map(|p| i32::from_be_bytes([p[3], p[0], p[1], p[2]])).collect();
        let array = env.new_int_array(words.len() as i32).map_err(jni_error("the picture"))?;
        env.set_int_array_region(&array, 0, &words).map_err(jni_error("the picture"))?;
        Ok(array.into_raw())
    })
}

/// Samples the last successfully posted frame, without crossing to the render thread.
extern "system" fn core_test_metrics<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong) -> jni::sys::jdoubleArray {
    call(&mut env, std::ptr::null_mut(), |env| {
        let status = CORES.get(id(handle)?)?.stage.measured();
        let mut values = [0.; 11];
        values[0] = status.presented as f64;
        values[1] = status.to_record()[1] as f64;
        values[2] = status.device_losses as f64;
        values[3] = status.draw_ms;
        values[4..].copy_from_slice(&status.picture_ms.unwrap_or([-1.; 7]));
        let array = env.new_double_array(values.len() as i32).map_err(jni_error("the timing sample"))?;
        env.set_double_array_region(&array, 0, &values).map_err(jni_error("the timing sample"))?;
        Ok(array.into_raw())
    })
}

/// A picture read back from the core's stage (`Bitmap.getPixels`: ARGB words) against the core's own CPU picture of its
/// frame, by D13, as `stageCompare` does for the proof's stage: solid pixels, mean, raw mean, largest difference, 1 when it
/// passes. When it fails and `dump` names a path, both pictures are written beside it.
extern "system" fn core_test_compare<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong, argb: JIntArray<'local>, width: jint, height: jint, dump: JString<'local>) -> jni::sys::jdoubleArray {
    call(&mut env, std::ptr::null_mut(), |env| {
        let core = CORES.get(id(handle)?)?;
        let (width, height) = (width.max(0) as usize, height.max(0) as usize);
        let mut words = vec![0; width * height];
        env.get_int_array_region(&argb, 0, &mut words).map_err(jni_error("the picture"))?;
        let rgba: Vec<u8> = words.iter().flat_map(|&word| {
            let [a, r, g, b] = (word as u32).to_be_bytes();
            [r, g, b, a]
        }).collect();
        let size = [width as u32, height as u32];
        let (answer, wait) = std::sync::mpsc::sync_channel(1);
        core.stage.update(move |painter| {
            let _ = answer.send(painter.cpu_frame(size));
        })?;
        let reference = wait.recv_timeout(Duration::from_secs(30)).map_err(|_| Failure::error("the core's thread did not answer within 30 s"))?.ok_or_else(|| Failure::error("the stage has no frame yet"))?;
        let difference = crate::parity::compare(&rgba, &reference, width, height)?;
        if !difference.passes() && !dump.is_null() {
            let prefix = string(env, &dump)?;
            for (name, pixels) in [("surface", &rgba), ("cpu", &reference)] {
                let mut file = format!("P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n").into_bytes();
                file.extend_from_slice(pixels);
                std::fs::write(format!("{prefix}-{name}.pam"), file).map_err(|e| Failure::Error(format!("the picture could not be written beside {prefix}: {e}")))?;
            }
        }
        let values = [difference.solid as f64, difference.mean, difference.raw, difference.max as f64, if difference.passes() { 1.0 } else { 0.0 }, 0.0];
        let array = env.new_double_array(values.len() as i32).map_err(jni_error("an array"))?;
        env.set_double_array_region(&array, 0, &values).map_err(jni_error("an array"))?;
        Ok(array.into_raw())
    })
}

/// Gives the core's stage a surface in memory of `width` × `height` pixels (`StykCore.Testing.attach`): its view, picking
/// and drags then work on a computer, with no window of the system.
extern "system" fn core_test_attach<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong, width: jint, height: jint) {
    call(&mut env, (), |_| {
        let core = CORES.get(id(handle)?)?;
        let window = crate::app::testing::MemoryWindow { posted: Default::default() };
        core.stage.attach(Box::new(window), [width.max(1) as u32, height.max(1) as u32])
    })
}

/// Every section written by the wire's rule (`wire::sample`), by index: what Kotlin's generated values must read back.
extern "system" fn test_wire_sections<'local>(mut env: JNIEnv<'local>, _: JClass<'local>) -> jobjectArray {
    call(&mut env, std::ptr::null_mut(), |env| {
        let sections = crate::wire::sample::sections();
        let array = env.new_object_array(sections.len() as i32, "[B", JObject::null()).map_err(jni_error("an array"))?;
        for (index, bytes) in sections.iter().enumerate() {
            let bytes = env.byte_array_from_slice(bytes).map_err(jni_error("a section"))?;
            env.set_object_array_element(&array, index as i32, &bytes).map_err(jni_error("an array"))?;
        }
        Ok(array.into_raw())
    })
}

/// A batch of every message Kotlin's generated writers wrote by the wire's rule: how many read back, or the first that did
/// not, as a `StykException`.
extern "system" fn test_wire_messages<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, batch: JByteBuffer<'local>, length: jint) -> jint {
    call(&mut env, 0, |env| {
        let bytes = direct_bytes(env, &batch, length.max(0) as usize)?;
        crate::wire::sample::check_messages(&bytes).map(|count| count as jint).map_err(Failure::Error)
    })
}

/// Stops the core: its thread ends (waits up to ten seconds), with the device, the surface and the documents it held.
extern "system" fn core_close<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, handle: jlong) {
    call(&mut env, (), |_| {
        if let Some(core) = CORES.remove(id(handle)?)
            && !core.stage.stop(CLOSE_WAIT)
        {
            return Err(Failure::Error(format!("the core's thread did not end within {} s", CLOSE_WAIT.as_secs())));
        }
        Ok(())
    })
}

/// The display's density and the person's language for the text environment (`AndroidTextEnvironment`), at start and on
/// every configuration change. Nothing elsewhere than on Android.
extern "system" fn platform_configure<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, density_dpi: jint, locale: JString<'local>) {
    call(&mut env, (), |env| {
        let locale = string(env, &locale)?;
        #[cfg(target_os = "android")]
        styk_platform::android::environment::AndroidTextEnvironment::shared().apply(density_dpi, &locale);
        #[cfg(not(target_os = "android"))]
        let _ = (density_dpi, locale);
        Ok(())
    })
}

/// The schema's hash, as the library was built with (Kotlin's `Wire.SCHEMA_HASH` is compared with it when it loads).
extern "system" fn schema_hash<'local>(_: JNIEnv<'local>, _: JClass<'local>) -> jlong {
    schema::hash() as i64
}

thread_local! {
    /// The catalogue's presentation for the last locale asked on this thread (formatting needs the locale's plural rules).
    static PRESENTATION: RefCell<Option<(String, styk_core::i18n::Presentation)>> = const { RefCell::new(None) };
}

/// A text of the core's catalogue in `locale` (empty: English), with its `{name}` arguments: numbers parse as numbers.
extern "system" fn text_get<'local>(mut env: JNIEnv<'local>, _: JClass<'local>, locale: JString<'local>, key: JString<'local>, names: JObjectArray<'local>, values: JObjectArray<'local>) -> jstring {
    call(&mut env, std::ptr::null_mut(), |env| {
        let locale = string(env, &locale)?;
        let key = string(env, &key)?;
        let mut message = styk_core::i18n::Msg::owned(key);
        if !names.is_null() {
            let count = env.get_array_length(&names).map_err(jni_error("the arguments"))?;
            for index in 0..count {
                let name = JString::from(env.get_object_array_element(&names, index).map_err(jni_error("an argument"))?);
                let value = JString::from(env.get_object_array_element(&values, index).map_err(jni_error("an argument"))?);
                let (name, value) = (string(env, &name)?, string(env, &value)?);
                message = match value.parse::<f64>() {
                    Ok(number) => message.with(name, number),
                    Err(_) => message.with(name, value),
                };
            }
        }
        let locale = if locale.is_empty() { "en".to_string() } else { locale };
        let text = PRESENTATION.with(|cached| {
            let mut cached = cached.borrow_mut();
            if cached.as_ref().is_none_or(|(id, _)| *id != locale) {
                let presentation = styk_core::i18n::Presentation::new(&locale).ok_or_else(|| Failure::Error(format!("there is no language {locale} in the catalogue")))?;
                *cached = Some((locale.clone(), presentation));
            }
            Ok::<_, Failure>(cached.as_ref().expect("set").1.text(&message))
        })?;
        Ok(env.new_string(text).map_err(jni_error("a string"))?.into_raw())
    })
}

/// Name, signature and function of every native method of this file, in `NativeBridge.kt`'s order.
pub const METHODS: [(&str, &str); 17] = [
    ("coreStart", "(Ljava/lang/String;I[ILjava/lang/String;Lcom/stykanimate/engine/NativeCoreListener;Ljava/lang/Object;)J"),
    ("coreStage", "(J)J"),
    ("coreSend", "(JLjava/nio/ByteBuffer;I)V"),
    ("coreMotion", "(JLjava/nio/ByteBuffer;I)V"),
    ("coreFacts", "(J[J)[[B"),
    ("corePreview", "(JIJ)[I"),
    ("coreTestPaint", "(JII)[I"),
    ("coreClose", "(J)V"),
    ("schemaHash", "()J"),
    ("textGet", "(Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;[Ljava/lang/String;)Ljava/lang/String;"),
    ("coreLive", "()J"),
    ("coreTestAttach", "(JII)V"),
    ("testWireSections", "()[[B"),
    ("testWireMessages", "(Ljava/nio/ByteBuffer;I)I"),
    ("platformConfigure", "(ILjava/lang/String;)V"),
    ("coreTestCompare", "(J[IIILjava/lang/String;)[D"),
    ("coreTestMetrics", "(J)[D"),
];

/// Cores Kotlin holds open (the tests of closing).
extern "system" fn core_live<'local>(_: JNIEnv<'local>, _: JClass<'local>) -> jlong {
    CORES.len() as i64
}

pub fn function(name: &str) -> Option<*mut std::ffi::c_void> {
    Some(match name {
        "coreStart" => core_start as *mut std::ffi::c_void,
        "coreStage" => core_stage as *mut std::ffi::c_void,
        "coreSend" => core_send as *mut std::ffi::c_void,
        "coreMotion" => core_motion as *mut std::ffi::c_void,
        "coreFacts" => core_facts as *mut std::ffi::c_void,
        "corePreview" => core_preview as *mut std::ffi::c_void,
        "coreTestPaint" => core_test_paint as *mut std::ffi::c_void,
        "coreClose" => core_close as *mut std::ffi::c_void,
        "schemaHash" => schema_hash as *mut std::ffi::c_void,
        "textGet" => text_get as *mut std::ffi::c_void,
        "coreLive" => core_live as *mut std::ffi::c_void,
        "coreTestAttach" => core_test_attach as *mut std::ffi::c_void,
        "testWireSections" => test_wire_sections as *mut std::ffi::c_void,
        "testWireMessages" => test_wire_messages as *mut std::ffi::c_void,
        "platformConfigure" => platform_configure as *mut std::ffi::c_void,
        "coreTestCompare" => core_test_compare as *mut std::ffi::c_void,
        "coreTestMetrics" => core_test_metrics as *mut std::ffi::c_void,
        _ => return None,
    })
}
