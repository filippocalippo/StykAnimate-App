//! The stage off Android: its thread, its lifecycle and its backends on windows held in memory. On the CPU always; on the
//! GPU (the frames are drawn into a texture, since a memory window has no handles) by the engine's rule for GPU tests: a
//! machine without a GPU adapter fails them unless `STYK_ALLOW_NO_GPU=1` says so on purpose (CI's runners), and software
//! adapters do not count (`styk-render/tests/support/gpu.rs`). What needs a real `Surface` is tested on a device
//! (`android/shell/src/androidTest`).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;
use crate::document::Document;
use crate::painter::{cpu_picture, DocumentPainter, ShownSlot};
use crate::parity;

#[allow(dead_code)]
#[path = "../../../styk-render/tests/support/gpu.rs"]
mod gpu;

const WAIT: Duration = Duration::from_secs(60);

/// The tests count windows, surfaces and devices of the whole process: one at a time (with the core's tests).
fn serial() -> std::sync::MutexGuard<'static, ()> {
    super::test_serial()
}

type Posted = Arc<Mutex<Option<(Vec<u8>, [u32; 2])>>>;

/// A window that keeps the last picture posted to it.
struct MemoryWindow {
    posted: Posted,
    /// Handles wgpu cannot make a surface from on the desktop, for the tests of a refused backend.
    bogus: bool,
}

impl Window for MemoryWindow {
    fn handles(&self) -> Option<(RawWindowHandle, RawDisplayHandle)> {
        self.bogus.then(|| {
            let window = wgpu::rwh::AndroidNdkWindowHandle::new(std::ptr::NonNull::<std::ffi::c_void>::dangling());
            (RawWindowHandle::AndroidNdk(window), RawDisplayHandle::Android(wgpu::rwh::AndroidDisplayHandle::new()))
        })
    }

    fn post(&mut self, rgba: &[u8], size: [u32; 2]) -> Result<(), String> {
        assert_eq!(rgba.len(), size[0] as usize * size[1] as usize * 4, "a picture of the size posted");
        *self.posted.lock().unwrap() = Some((rgba.to_vec(), size));
        Ok(())
    }
}

fn memory_window() -> (Box<dyn Window>, Posted) {
    let posted: Posted = Arc::default();
    (Box::new(MemoryWindow { posted: posted.clone(), bogus: false }), posted)
}

fn fixture(path: &str, extension: &str) -> Arc<Document> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let bytes = std::fs::read(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
    Arc::new(Document::open(&bytes, extension, "fixture", 2).unwrap_or_else(|e| panic!("{path}: {e}")))
}

fn stage(backends: &[Backend]) -> (Stage<DocumentPainter>, ShownSlot) {
    let painter = DocumentPainter::new();
    let shown = painter.shown();
    (Stage::start(painter, backends).unwrap(), shown)
}

/// Waits until more than `after` frames were presented.
fn presented_after(stage: &Stage<DocumentPainter>, after: u64) -> Status {
    let status = stage.wait(WAIT, |status| status.presented > after || status.error.is_some());
    assert!(status.presented > after, "no frame was presented: {status:?}");
    status
}

/// The picture posted last against the CPU rasterizer's picture of the draw list the stage drew, by D13.
fn check_picture(posted: &Posted, shown: &ShownSlot) -> parity::Difference {
    let (pixels, size) = posted.lock().unwrap().clone().expect("a picture was posted");
    let shown = shown.lock().unwrap().clone().expect("a frame was shown");
    assert_eq!(shown.size, size);
    let reference = cpu_picture(&shown);
    let difference = parity::compare(&pixels, &reference, size[0] as usize, size[1] as usize).unwrap();
    assert!(difference.passes(), "tick {} at {size:?}: {difference:?}", shown.tick);
    difference
}

/// Whether `backend` has a hardware adapter here that gives a device.
fn adapter_for(backend: Backend) -> Result<(), String> {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = backend.wgpu_backends();
    gpu::device(&wgpu::Instance::new(descriptor), backend.wgpu_backends()).map(|_| ())
}

#[test]
fn the_cpu_draws_the_card_then_a_documents_frame_and_follows_resizes() {
    let _serial = serial();
    let (stage, shown) = stage(&[Backend::Cpu]);
    let (window, posted) = memory_window();
    stage.attach(window, [64, 40]).unwrap();
    let status = presented_after(&stage, 0);
    assert_eq!((status.backend, status.attached, status.size), (Some(Backend::Cpu), true, [64, 40]));
    let (card, _) = posted.lock().unwrap().clone().unwrap();
    assert!(card.chunks(4).all(|p| p == [245, 245, 245, 255]), "nothing to show is the card");

    let document = fixture("engine/tests/containers/project-images.styk", "styk");
    let last = document.info().frames - 1;
    let shown_document = document.clone();
    stage.update(move |painter| painter.show(shown_document, last)).unwrap();
    let status = presented_after(&stage, status.presented);
    assert_eq!(shown.lock().unwrap().as_ref().map(|s| s.tick), Some(last));
    // The CPU against the CPU: the same bytes.
    assert_eq!(check_picture(&posted, &shown).max, 0);

    stage.resize([200, 120]).unwrap();
    presented_after(&stage, status.presented);
    assert_eq!(check_picture(&posted, &shown).max, 0);
    assert_eq!(posted.lock().unwrap().as_ref().unwrap().1, [200, 120]);
    assert!(stage.close(WAIT));
}

#[test]
fn detaching_lets_go_of_the_window_and_twenty_cycles_leave_nothing_behind() {
    let _serial = serial();
    let (stage, shown) = stage(&[Backend::Cpu]);
    let document = fixture("engine/crates/styk-eval/tests/fixtures/drawlist/outlined-text.json", "json");
    let held = document.clone();
    stage.update(move |painter| painter.show(held, 0)).unwrap();
    let before = live();
    let mut presented = 0;
    for cycle in 0..20u32 {
        let (window, posted) = memory_window();
        // A rotation: the other way round every cycle.
        let size = if cycle % 2 == 0 { [96, 54] } else { [54, 96] };
        stage.attach(window, size).unwrap();
        presented = presented_after(&stage, presented).presented;
        check_picture(&posted, &shown);
        assert!(stage.detach(Duration::from_secs(5)), "the render thread let go in time");
        let status = stage.status();
        assert!(!status.attached && status.failure.is_none(), "{status:?}");
    }
    assert_eq!(live(), before, "every window was released");
    assert!(stage.close(WAIT));
    assert_eq!(live(), before);
}

#[test]
fn a_panic_on_the_render_thread_stops_the_stage_and_every_later_call_reports_it() {
    let _serial = serial();
    let (stage, _) = stage(&[Backend::Cpu]);
    let (window, _posted) = memory_window();
    stage.attach(window, [32, 32]).unwrap();
    presented_after(&stage, 0);
    stage.fail_for_test("a test asked the render thread to fail").unwrap();
    let status = stage.wait(WAIT, |status| status.stopped);
    assert!(status.stopped && !status.attached, "{status:?}");
    let failure = status.failure.expect("the panic is the failure");
    assert!(failure.is_panic() && failure.message().contains("a test asked the render thread to fail"), "{failure:?}");
    assert_eq!(stage.resize([10, 10]).unwrap_err(), failure, "later calls answer the panic");
    assert!(stage.detach(Duration::from_secs(1)), "a stopped stage holds no surface to wait for");
    assert!(stage.close(WAIT));
}

#[test]
fn a_document_that_failed_is_an_error_of_the_stage_that_goes_on() {
    let _serial = serial();
    let (stage, _) = stage(&[Backend::Cpu]);
    let document = fixture("engine/crates/styk-eval/tests/fixtures/drawlist/outlined-text.json", "json");
    document.fail_on_engine_thread();
    std::thread::sleep(Duration::from_millis(200));
    let (window, _posted) = memory_window();
    stage.attach(window, [32, 32]).unwrap();
    stage.update(move |painter| painter.show(document, 0)).unwrap();
    let status = stage.wait(WAIT, |status| status.error.is_some());
    assert!(status.error.as_ref().is_some_and(|e| e.is_panic() && e.message().contains("an engine thread stopped")), "{status:?}");
    assert!(status.failure.is_none() && !status.stopped);
    stage.update(|painter| painter.clear()).unwrap();
    let status = stage.wait(WAIT, |status| status.error.is_none() && status.presented > 0);
    assert!(status.presented > 0, "the card is drawn again: {status:?}");
    assert!(stage.close(WAIT));
}

#[test]
fn a_backend_that_cannot_open_is_refused_and_the_next_one_draws() {
    let _serial = serial();
    let (stage, shown) = stage(&[Backend::Vulkan, Backend::Cpu]);
    let events: Arc<Mutex<Vec<(i32, String)>>> = Arc::default();
    let kept = events.clone();
    stage.set_listener(Some(Arc::new(move |event: &Event| kept.lock().unwrap().push(event.to_record()))));
    let posted: Posted = Arc::default();
    stage.attach(Box::new(MemoryWindow { posted: posted.clone(), bogus: true }), [48, 48]).unwrap();
    let document = fixture("engine/crates/styk-eval/tests/fixtures/drawlist/drawing-cel.json", "json");
    stage.update(move |painter| painter.show(document, 0)).unwrap();
    let status = stage.wait(WAIT, |status| status.presented > 0 && shown.lock().unwrap().is_some());
    assert_eq!(status.backend, Some(Backend::Cpu), "{status:?}");
    check_picture(&posted, &shown);
    let events = events.lock().unwrap().clone();
    assert!(events.iter().any(|(kind, message)| *kind == 2 && message.starts_with("Vulkan")), "{events:?}");
    assert!(events.iter().any(|(kind, message)| *kind == 1 && message.starts_with("Cpu")), "{events:?}");
    assert!(stage.close(WAIT));
}

/// The app's order (Vulkan, then GLES, then the CPU) when Vulkan fails to start: reported, never tried again, and the next
/// backend draws the frame right, with no crash.
#[test]
fn a_vulkan_that_fails_to_start_falls_through_to_the_next_backend() {
    let _serial = serial();
    let (stage, shown) = stage(&Backend::AUTO);
    let events: Arc<Mutex<Vec<(i32, String)>>> = Arc::default();
    let kept = events.clone();
    stage.set_listener(Some(Arc::new(move |event: &Event| kept.lock().unwrap().push(event.to_record()))));
    stage.refuse_for_test(Backend::Vulkan).unwrap();
    let (window, posted) = memory_window();
    stage.attach(window, [96, 54]).unwrap();
    let document = fixture("engine/crates/styk-eval/tests/fixtures/drawlist/drawing-cel.json", "json");
    stage.update(move |painter| painter.show(document, 0)).unwrap();
    let status = stage.wait(WAIT, |status| status.presented > 0 && shown.lock().unwrap().is_some());
    let next = if adapter_for(Backend::Gles).is_ok() { Backend::Gles } else { Backend::Cpu };
    assert_eq!((status.backend, status.failure.is_none()), (Some(next), true), "{status:?}");
    check_picture(&posted, &shown);
    let events = events.lock().unwrap().clone();
    assert!(events.iter().any(|(kind, message)| *kind == 2 && message.starts_with("Vulkan")), "{events:?}");
    assert!(stage.close(WAIT));
}

#[test]
fn nothing_able_to_draw_is_a_failure_the_host_reads() {
    let _serial = serial();
    let (stage, _) = stage(&[Backend::Vulkan]);
    stage.attach(Box::new(MemoryWindow { posted: Arc::default(), bogus: true }), [8, 8]).unwrap();
    let status = stage.wait(WAIT, |status| status.failure.is_some());
    let failure = status.failure.expect("refused");
    assert!(!failure.is_panic() && failure.message().starts_with("nothing can draw on this device"), "{failure:?}");
    assert!(stage.detach(Duration::from_secs(5)));
    assert!(stage.close(WAIT));
}

/// The repository documents `styk-raster`'s GPU parity test compares, at its ticks and sizes.
const CASES: [(&str, &str, u32, [u32; 2]); 8] = [
    ("engine/crates/styk-eval/tests/fixtures/spatial/mesh-instances.json", "json", 1, [512, 288]),
    ("engine/crates/styk-eval/tests/fixtures/drawlist/outlined-text.json", "json", 0, [320, 160]),
    ("engine/crates/styk-eval/tests/fixtures/generators/smoke.json", "json", 12, [512, 288]),
    ("engine/crates/styk-eval/tests/fixtures/vfx/pose-native.json", "json", 6, [320, 192]),
    ("engine/crates/styk-eval/tests/fixtures/generators/explosions.json", "json", 6, [512, 288]),
    ("engine/crates/styk-eval/tests/fixtures/drawlist/drawing-cel.json", "json", 0, [96, 54]),
    ("engine/tests/containers/project-images.styk", "styk", 0, [320, 180]),
    // A phone's portrait surface (a Galaxy A26: 1080 × 2340), the canvas letterboxed in it.
    ("engine/crates/styk-eval/tests/fixtures/spatial/mesh-instances.json", "json", 1, [1080, 2340]),
];

#[test]
fn the_gpu_draws_what_the_cpu_draws_and_a_lost_device_is_replaced() {
    let _serial = serial();
    let mut tested = Vec::new();
    for backend in [Backend::Vulkan, Backend::Gles] {
        if let Err(reason) = adapter_for(backend) {
            eprintln!("{backend:?} not tested here: {reason}");
            continue;
        }
        tested.push(backend);
        let (stage, shown) = stage(&[backend]);
        let (window, posted) = memory_window();
        stage.attach(window, [64, 64]).unwrap();
        let mut presented = presented_after(&stage, 0).presented;
        let mut failures = Vec::new();
        for (path, extension, tick, size) in CASES {
            let document = fixture(path, extension);
            stage.update(move |painter| painter.show(document, tick)).unwrap();
            stage.resize(size).unwrap();
            let status = stage.wait(WAIT, |status| status.presented > presented && shown.lock().unwrap().as_ref().is_some_and(|s| s.size == size && s.tick == tick));
            presented = status.presented;
            let (pixels, posted_size) = posted.lock().unwrap().clone().unwrap();
            let reference = cpu_picture(shown.lock().unwrap().as_ref().unwrap());
            let difference = parity::compare(&pixels, &reference, posted_size[0] as usize, posted_size[1] as usize).unwrap();
            eprintln!("{backend:?} {} · {path} tick {tick} at {size:?}: {difference:?}", status.adapter);
            if !difference.passes() {
                failures.push(format!("{path} tick {tick}: {difference:?}"));
            }
        }
        assert!(failures.is_empty(), "{backend:?}: {failures:#?}");

        // Back to a small surface: three losses must fit in the ten seconds that give a backend up, and making a device
        // again for a phone-sized surface takes GLES more than a second.
        let small = [512, 288];
        stage.resize(small).unwrap();
        presented = stage.wait(WAIT, |status| status.presented > presented && shown.lock().unwrap().as_ref().is_some_and(|s| s.size == small)).presented;

        // A lost device: reported, replaced, and the frame drawn again with its pictures on the new one.
        let devices = live().devices;
        stage.lose_device().unwrap();
        let status = stage.wait(WAIT, |status| status.device_losses == 1 && status.presented > presented);
        assert_eq!((status.device_losses, status.backend), (1, Some(backend)), "{status:?}");
        assert!(status.presented > presented);
        check_picture(&posted, &shown);
        assert_eq!(live().devices, devices, "the lost device was dropped");

        // Lost three times within the window (ten seconds; longer in the tests): that backend is given up.
        stage.lose_device().unwrap();
        stage.wait(WAIT, |status| status.device_losses == 2 && status.backend.is_some());
        stage.lose_device().unwrap();
        let status = stage.wait(WAIT, |status| status.device_losses == 3 && status.failure.is_some());
        assert!(status.failure.as_ref().is_some_and(|f| f.message().starts_with("nothing can draw")), "{status:?}");
        assert_eq!(live().devices, devices - 1, "no device is left");
        assert!(stage.detach(Duration::from_secs(5)));
        assert!(stage.close(WAIT));
        assert_eq!(live(), Live::default(), "a closed stage holds nothing");
    }
    if tested.is_empty() {
        gpu::missing("the stage on Vulkan or GLES");
    }
}

#[test]
fn a_detached_stage_keeps_its_device_until_trimmed() {
    let _serial = serial();
    let Some(backend) = [Backend::Vulkan, Backend::Gles].into_iter().find(|backend| adapter_for(*backend).is_ok()) else {
        gpu::missing("a stage that keeps its device");
        return;
    };
    let (stage, shown) = stage(&[backend]);
    let document = fixture("engine/crates/styk-eval/tests/fixtures/drawlist/outlined-text.json", "json");
    stage.update(move |painter| painter.show(document, 0)).unwrap();
    let devices = live().devices;
    let (window, posted) = memory_window();
    stage.attach(window, [160, 90]).unwrap();
    let mut presented = presented_after(&stage, 0).presented;
    assert_eq!(live().devices, devices + 1);
    for _ in 0..3 {
        assert!(stage.detach(Duration::from_secs(5)));
        assert_eq!(live().devices, devices + 1, "a detach keeps the device");
        let (window, again) = memory_window();
        stage.attach(window, [160, 90]).unwrap();
        presented = presented_after(&stage, presented).presented;
        check_picture(&again, &shown);
    }
    drop(posted);
    assert!(stage.detach(Duration::from_secs(5)));
    stage.trim().unwrap();
    stage.wait(WAIT, |status| status.backend.is_none());
    assert_eq!(live().devices, devices, "trimmed: the device is released");
    let (window, again) = memory_window();
    stage.attach(window, [160, 90]).unwrap();
    presented_after(&stage, presented);
    check_picture(&again, &shown);
    assert!(stage.close(WAIT));
    assert_eq!(live(), Live::default(), "a closed stage holds nothing");
}

/// The painter's colours are already encoded. An sRGB target would encode them again, and Android's wgpu backends
/// cannot request a linear view of an sRGB surface. Refuse it instead of showing the wrong colours.
#[test]
fn the_surface_preserves_already_encoded_frame_bytes() {
    use wgpu::TextureFormat::*;
    assert_eq!(choose_format(&[Bgra8UnormSrgb, Bgra8Unorm, Rgba8Unorm]), Some(Rgba8Unorm));
    assert_eq!(choose_format(&[Rgba8UnormSrgb, Bgra8Unorm]), Some(Bgra8Unorm));
    assert_eq!(choose_format(&[Bgra8UnormSrgb, Rgba8UnormSrgb]), None);
    assert_eq!(choose_format(&[Rgba16Float]), None);
    assert_eq!(choose_format(&[]), None);
}

/// A native renderer has no browser refinement loop. The very first frame after a cold start, a trim, a reset or a
/// backend change must have *all* the effect passes. A replacement backend gets its own loss budget.
#[test]
fn a_filtered_frame_survives_memory_pressure_and_backend_failover() {
    let _serial = serial();
    let backends: Vec<_> = Backend::AUTO.into_iter().filter(|b| *b == Backend::Cpu || adapter_for(*b).is_ok()).collect();
    if backends[0] == Backend::Cpu {
        gpu::missing("a filtered frame after device loss");
        return;
    }
    let before = live();
    let (stage, shown) = stage(&backends);
    let document = fixture("engine/crates/styk-eval/tests/fixtures/vfx/pose-native.json", "json");
    stage.update(move |painter| painter.show(document, 6)).unwrap();
    let size = [320, 192];
    let (window, posted) = memory_window();
    stage.attach(window, size).unwrap();
    let mut status = presented_after(&stage, 0);
    assert_eq!(status.backend, Some(backends[0]), "{status:?}");
    check_picture(&posted, &shown);

    // Pressure while drawing does not discard an active device. Detached, it must drop all GPU resources.
    stage.trim().unwrap();
    assert!(stage.detach(WAIT));
    assert_eq!(live().devices, before.devices + 1);
    stage.trim().unwrap();
    let trimmed = stage.wait(WAIT, |s| s.backend.is_none());
    assert_eq!((trimmed.backend, trimmed.device_losses, live()), (None, 0, before));
    let (window, posted) = memory_window();
    stage.attach(window, size).unwrap();
    status = presented_after(&stage, status.presented);
    assert_eq!(status.backend, Some(backends[0]), "{status:?}");
    check_picture(&posted, &shown);

    // When both GPU backends are available, the first loses a device and then refuses to reopen. Its loss must not
    // disqualify the next GPU after only two losses of its own. Only after three losses on that GPU should the CPU draw.
    let last_gpu = backends[backends.len() - 2];
    let mut lose = |expected| {
        let losses = status.device_losses + 1;
        stage.lose_device().unwrap();
        status = presented_after(&stage, status.presented);
        assert_eq!((status.device_losses, status.backend), (losses, Some(expected)), "{status:?}");
        assert!(status.failure.is_none() && status.error.is_none(), "{status:?}");
        assert_eq!(live().devices, before.devices + usize::from(expected != Backend::Cpu));
        let difference = check_picture(&posted, &shown);
        eprintln!("{expected:?} after loss {losses}, first filtered frame: {difference:?}");
        if expected == Backend::Cpu {
            assert_eq!(difference.max, 0);
        }
    };
    if backends[0] != last_gpu {
        stage.refuse_for_test(backends[0]).unwrap();
        lose(last_gpu);
    }
    for _ in 1..LOSSES {
        lose(last_gpu);
    }
    lose(Backend::Cpu);
    assert!(stage.close(WAIT));
    assert_eq!(live(), before);
}

/// Found on a phone (13 November): a document shown at the tick the stage last showed another one at kept the other's frame
/// and drew it with the new document's pictures. After `drawing-cel.json` at tick 0, `project-images.styk` at tick 0 showed
/// the drawing's white canvas without its strokes, and on the GPU a strip of the new background picture where the old frame's
/// drawing tiles sampled the atlas (2,516 solid pixels against the CPU on an RTX 4070 SUPER, 2,523 on a Mali-G68). Each
/// backend draws the second document as it draws it when it is shown first: the CPU the same bytes, the GPU by D13.
#[test]
fn a_document_shown_at_the_tick_of_the_one_before_draws_its_own_frame() {
    let _serial = serial();
    let size = [1080, 2340];
    let open = || fixture("engine/tests/containers/project-images.styk", "styk");
    // The document shown first, on the CPU.
    let alone = {
        let (stage, shown) = stage(&[Backend::Cpu]);
        let (window, posted) = memory_window();
        stage.attach(window, size).unwrap();
        let document = open();
        stage.update(move |painter| painter.show(document, 0)).unwrap();
        stage.wait(WAIT, |status| status.presented > 0 && shown.lock().unwrap().is_some());
        assert!(stage.close(WAIT));
        posted.lock().unwrap().clone().expect("a picture was posted").0
    };
    let gpu = adapter_for(Backend::Vulkan).is_ok();
    for backend in [Backend::Cpu, Backend::Vulkan].into_iter().filter(|backend| *backend == Backend::Cpu || gpu) {
        let (stage, shown) = stage(&[backend]);
        let (window, posted) = memory_window();
        stage.attach(window, size).unwrap();
        let before = fixture("engine/crates/styk-eval/tests/fixtures/drawlist/drawing-cel.json", "json");
        stage.update(move |painter| painter.show(before, 0)).unwrap();
        let presented = stage.wait(WAIT, |status| status.presented > 0 && shown.lock().unwrap().is_some()).presented;
        let document = open();
        let generation = document.generation().clone();
        stage.update(move |painter| painter.show(document, 0)).unwrap();
        let status = stage.wait(WAIT, |status| {
            status.presented > presented && shown.lock().unwrap().as_ref().is_some_and(|s| Arc::ptr_eq(&s.generation, &generation))
        });
        assert!(status.presented > presented, "{backend:?}: the second document was not drawn: {status:?}");
        check_picture(&posted, &shown);
        if backend == Backend::Cpu {
            assert!(posted.lock().unwrap().as_ref().is_some_and(|(pixels, _)| *pixels == alone), "the CPU drew another frame than the document's own");
        }
        assert!(stage.close(WAIT));
    }
    if !gpu {
        gpu::missing("the GPU's frame of a document shown after another");
    }
}

#[test]
fn the_virtual_queue_exception_does_not_skip_other_backends_or_devices() {
    let driver = "Mesa 24.2 (git-(git-l33t9)";
    for name in ["Goldfish GFXStream (SwiftShader Device (LLVM 10.0.0))", "Goldfish GFXStream (NVIDIA GeForce RTX 4070 SUPER)"] {
        assert!(super::broken_virtual_queue(Backend::Vulkan, name, driver));
        assert!(super::broken_virtual_queue(Backend::Vulkan, name, ""));
        assert!(!super::broken_virtual_queue(Backend::Vulkan, name, "Mesa 25.0"));
        assert!(!super::broken_virtual_queue(Backend::Gles, name, driver));
    }
    assert!(!super::broken_virtual_queue(Backend::Vulkan, "Mali", driver));
    assert!(!super::broken_virtual_queue(Backend::Vulkan, "NVIDIA GeForce RTX 4070 SUPER", ""));
}

/// The framework reports a failed surface setup through the device's error scope, not the return value.
/// Reproduce that contract offscreen: an invalid texture request synchronously triggers the same error sink.
#[test]
fn surface_configuration_errors_stop_acquisition_before_wgpu_can_panic() {
    let _serial = serial();
    let Some(backend) = [Backend::Vulkan, Backend::Gles].into_iter().find(|backend| adapter_for(*backend).is_ok()) else {
        gpu::missing("surface configuration validation");
        return;
    };
    let (window, _) = memory_window();
    let gpu = GpuState::open(backend, window.as_ref(), [64, 64]).unwrap();
    let resize = configure_window(&gpu.device, &gpu.lost, || {
        let _ = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("invalid size reproducing a refused configuration"),
            size: wgpu::Extent3d { width: 0, height: 64, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: gpu.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
    });
    let reason = resize.expect_err("an unconfigured target must never be treated as ready for acquisition");
    assert_eq!(gpu.lost().as_deref(), Some(reason.as_str()), "the existing failover policy owns recovery");
    assert!(gpu.take_errors().is_empty(), "the setup refusal was captured, not left to the ambient logger");
    let retry = configure_window(&gpu.device, &gpu.lost, || panic!("a lost device must not be used by a second queued resize"));
    assert_eq!(retry, Err(reason));
}
