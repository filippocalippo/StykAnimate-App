//! The application core bound as Kotlin binds it, on this computer: a test core (`Platform::Test`) on its thread, messages
//! and motion samples in their wire layout, the stage on a surface in memory.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use styk_host::Host;

use super::painter::CorePainter;
use super::testing::{MemoryWindow, Posted};
use super::{Core, Platform};
use crate::schema;
use crate::stage::{Backend, Status};
use crate::wire::Writer;

#[allow(dead_code)]
#[path = "../../../styk-render/tests/support/gpu.rs"]
mod gpu;

const WAIT: Duration = Duration::from_secs(60);

/// Whether `backend` has a hardware adapter here that gives a device.
fn adapter_for(backend: Backend) -> Result<(), String> {
    let mut descriptor = styk_render::wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = backend.wgpu_backends();
    gpu::device(&styk_render::wgpu::Instance::new(descriptor), backend.wgpu_backends()).map(|_| ())
}

fn start(backends: &[Backend]) -> Core {
    let folder = std::env::temp_dir().join(format!("styk-android-core-{}", std::process::id()));
    Core::start(Platform::Test, folder, String::new(), backends, None, None).expect("the core starts")
}

/// Runs `question` on the core's thread and returns its answer.
fn ask<T: Send + 'static>(core: &Core, question: impl FnOnce(&mut CorePainter) -> T + Send + 'static) -> T {
    let (answer, wait) = mpsc::sync_channel(1);
    core.stage.update(move |painter| {
        let _ = answer.send(question(painter));
    }).unwrap();
    wait.recv_timeout(WAIT).expect("the core's thread answers")
}

/// Asks until `done` holds, at most a minute.
fn until(core: &Core, what: &str, done: impl Fn(&mut Host) -> bool + Send + Sync + Clone + 'static) {
    let started = Instant::now();
    loop {
        let check = done.clone();
        if ask(core, move |painter| painter.host().is_some_and(|host| check(host))) {
            return;
        }
        assert!(started.elapsed() < WAIT, "{what}: not within a minute");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// One message as Kotlin's generated writer lays it out, its fields written by `fill`.
fn message(name: &str, fill: impl FnOnce(&mut crate::wire::Rec<'_>)) -> Vec<u8> {
    let part = schema::PARTS.iter().find(|part| part.messages.contains(&name)).expect("a message");
    let mut writer = Writer::default();
    let mut rec = writer.root(name);
    fill(&mut rec);
    rec.done();
    let body = writer.bytes();
    let mut out = part.code(name).unwrap().to_le_bytes().to_vec();
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
    out
}

/// A pen's stroke as one `MotionEvent`'s samples: down, `moves` moves with pressure, then `last` (3 up, 4 a cancelled palm).
fn stroke(from: [f32; 2], to: [f32; 2], moves: u32, last: u8, tool: u8) -> (Vec<u8>, usize) {
    let mut bytes = Vec::new();
    let count = moves as usize + 2;
    for index in 0..count as u32 {
        let t = index as f32 / (count - 1) as f32;
        let phase = if index == 0 { 1 } else if index as usize == count - 1 { last } else { 2 };
        let mut writer = Writer::default();
        writer
            .root("MotionSample")
            .u64("time_ns", 1_000_000_000 + u64::from(index) * 4_000_000)
            .u32("pointer", 0)
            .u8("tool", tool)
            .u8("phase", phase)
            .u8("buttons", 0)
            .f32("x", from[0] + (to[0] - from[0]) * t)
            .f32("y", from[1] + (to[1] - from[1]) * t)
            .f32("pressure", if phase == 3 { 0.0 } else { 0.4 + 0.5 * t })
            .f32("tilt", 0.3)
            .f32("orientation", 0.0)
            .done();
        bytes.extend_from_slice(writer.bytes());
    }
    (bytes, count)
}

fn drawing_layers(host: &Host) -> usize {
    host.core.timeline().model().layers.iter().filter(|layer| layer.drawing).count()
}

fn dirty(host: &Host) -> bool {
    host.core.documents.active().is_some_and(|document| document.dirty())
}

/// A new animation in the Draw workspace, its stage on a surface in memory of 960 × 540 pixels.
fn drawing(core: &Core) -> Posted {
    let posted: Posted = Default::default();
    core.stage.attach(Box::new(MemoryWindow { posted: posted.clone() }), [960, 540]).unwrap();
    core.send(message("NewDocument", |_| {})).unwrap();
    until(core, "the new animation opens", |host| host.core.documents.active().is_some() && !host.opening());
    core.send(message("Workspace", |rec| {
        rec.u8("workspace", 1);
    }))
    .unwrap();
    until(core, "the Draw workspace", |host| host.core.painting());
    posted
}

#[test]
fn a_pen_stroke_with_pressure_through_the_binding_becomes_one_stroke_of_a_new_drawing_layer() {
    let _serial = crate::stage::test_serial();
    let core = start(&[Backend::Cpu]);
    drawing(&core);
    assert_eq!(ask(&core, |painter| drawing_layers(painter.host().unwrap())), 0);
    let (bytes, count) = stroke([380.0, 220.0], [600.0, 330.0], 24, 3, 1);
    core.motion(bytes, count).unwrap();
    until(&core, "the stroke lands in the document", |host| drawing_layers(host) == 1 && dirty(host));
    assert!(core.close(WAIT));
}

fn revision(host: &Host) -> u64 {
    host.core.documents.active().map_or(0, |document| document.revision())
}

/// A palm on a drawing: a finger the system cancels after its press and its moves. The document is as it was (same
/// revision, the same drawing layer), with the pen's stroke before it kept.
#[test]
fn a_palm_the_system_cancelled_leaves_nothing() {
    let _serial = crate::stage::test_serial();
    let core = start(&[Backend::Cpu]);
    drawing(&core);
    let (bytes, count) = stroke([380.0, 220.0], [600.0, 330.0], 24, 3, 1);
    core.motion(bytes, count).unwrap();
    until(&core, "the pen's stroke lands", |host| drawing_layers(host) == 1 && dirty(host));
    // The pen's stroke settled: its revision is the document's from now on.
    std::thread::sleep(Duration::from_millis(300));
    let before = ask(&core, |painter| revision(painter.host().unwrap()));
    let (bytes, count) = stroke([300.0, 300.0], [520.0, 380.0], 24, 4, 0);
    core.motion(bytes, count).unwrap();
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(800) {
        let (layers, now) = ask(&core, |painter| {
            let host = painter.host().unwrap();
            (drawing_layers(host), revision(host))
        });
        assert_eq!((layers, now), (1, before), "the cancelled contact changed nothing");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(core.close(WAIT));
}

/// Found here (14 November): on a document with no drawing layer, Draw makes the layer at the press (DR-008), as a
/// recorded edit, before it knows the contact will draw; a palm the system then cancels leaves that empty layer and an
/// unsaved project behind. Reported to Draw's owner; run it with `--ignored` to see it.
#[test]
#[ignore = "Draw makes its layer at the press, before a cancel can take it back: reported (docs/ANDROID.md, \"What is left\")"]
fn a_palm_cancelled_on_a_document_without_a_drawing_layer_leaves_no_layer() {
    let _serial = crate::stage::test_serial();
    let core = start(&[Backend::Cpu]);
    drawing(&core);
    let (bytes, count) = stroke([380.0, 220.0], [600.0, 330.0], 24, 4, 0);
    core.motion(bytes, count).unwrap();
    std::thread::sleep(Duration::from_millis(800));
    let (layers, unsaved) = ask(&core, |painter| {
        let host = painter.host().unwrap();
        (drawing_layers(host), dirty(host))
    });
    assert_eq!((layers, unsaved), (0, false), "the cancelled contact left a layer");
    assert!(core.close(WAIT));
}

#[test]
fn a_slow_command_never_makes_the_caller_wait() {
    let _serial = crate::stage::test_serial();
    let core = start(&[Backend::Cpu]);
    core.send(message("Hold", |rec| {
        rec.u32("millis", 800);
    }))
    .unwrap();
    let started = Instant::now();
    for tick in 0..200 {
        core.send(message("Seek", |rec| {
            rec.f64("tick", f64::from(tick % 5));
        }))
        .unwrap();
        let _ = core.facts();
    }
    assert!(started.elapsed() < Duration::from_millis(200), "200 sends and reads took {:?} while the core was busy", started.elapsed());
    assert!(core.close(WAIT));
}

/// The core's stage drawn with a GPU backend, read back from the surface in memory, against the core's own CPU picture of the
/// same frame over the same pasteboard, by the app's parity rule (D13).
#[test]
fn the_core_stage_draws_on_the_gpu_what_its_cpu_picture_shows() {
    let Some(backend) = [Backend::Vulkan, Backend::Gles].into_iter().find(|backend| adapter_for(*backend).is_ok()) else {
        eprintln!("no GPU here: the core's stage on the GPU is not compared");
        return;
    };
    let _serial = crate::stage::test_serial();
    let core = start(&[backend]);
    let posted: Posted = Default::default();
    core.stage.attach(Box::new(MemoryWindow { posted: posted.clone() }), [640, 360]).unwrap();
    core.send(message("NewDocument", |_| {})).unwrap();
    until(&core, "the new animation opens", |host| host.core.documents.active().is_some() && !host.opening());
    until(&core, "the stage shows its frame", |host| host.stage().is_some_and(|stage| stage.ready()));
    let status: Status = core.stage.wait(WAIT, |status| status.presented > 2);
    assert!(status.presented > 2, "{status:?}");
    let (pixels, size) = posted.lock().unwrap().clone().expect("a picture was posted");
    let reference = ask(&core, move |painter| painter.cpu_frame(size)).expect("the CPU picture of the frame");
    let difference = crate::parity::compare(&pixels, &reference, size[0] as usize, size[1] as usize).unwrap();
    eprintln!("{backend:?}: the core's stage against its CPU picture: {difference:?}");
    assert!(difference.passes(), "{difference:?}");
    assert!(core.close(WAIT));
}

fn fixture_path(path: &str) -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").join(path).to_string_lossy().into_owned()
}

/// Opens a repository file in the core and waits until it is the one in front.
fn open(core: &Core, path: &str, projects: usize) {
    let path = fixture_path(path);
    core.send(message("OpenFile", |rec| {
        rec.str("path", &path);
    }))
    .unwrap();
    until(core, "the project opens", move |host| host.core.documents.tabs().len() == projects && !host.opening());
}

/// The CPU picture of the stage's frame, once the scheduler has it.
fn cpu_frame(core: &Core, size: [u32; 2]) -> Vec<u8> {
    let started = Instant::now();
    loop {
        if let Some(picture) = ask(core, move |painter| painter.cpu_frame(size)) {
            return picture;
        }
        assert!(started.elapsed() < WAIT, "no CPU picture within a minute");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A project opened while another is shown at the same tick draws with its own pictures: the core's CPU picture of it is
/// the one it has opened alone (the phone's order of the proof's stage bug: a drawing, then a project with pictures).
#[test]
fn a_project_opened_after_another_at_the_same_tick_draws_its_own_pictures() {
    let _serial = crate::stage::test_serial();
    let size = [480, 270];
    let alone = {
        let core = start(&[Backend::Cpu]);
        core.stage.attach(Box::new(MemoryWindow { posted: Default::default() }), size).unwrap();
        open(&core, "engine/tests/containers/project-images.styk", 1);
        std::thread::sleep(Duration::from_millis(300));
        let picture = cpu_frame(&core, size);
        assert!(core.close(WAIT));
        picture
    };
    let core = start(&[Backend::Cpu]);
    core.stage.attach(Box::new(MemoryWindow { posted: Default::default() }), size).unwrap();
    open(&core, "engine/crates/styk-eval/tests/fixtures/drawlist/drawing-cel.json", 1);
    let first = cpu_frame(&core, size);
    open(&core, "engine/tests/containers/project-images.styk", 2);
    std::thread::sleep(Duration::from_millis(300));
    let second = cpu_frame(&core, size);
    assert_ne!(first, second, "the second project is on show");
    let differing = second.chunks_exact(4).zip(alone.chunks_exact(4)).filter(|(a, b)| a != b).count();
    assert_eq!(differing, 0, "the second project's picture is the one it has alone");
    assert!(core.close(WAIT));
}

/// Build through the binding as the Kotlin screens drive it: the workspace switch opens it on the selected figure and its
/// section crosses (`active` and `mode` lead the record), a Structure row selects a part, a rig control is one history entry,
/// a rig command runs through the registry's `Run`, Test rig opens and closes without touching the project.
#[test]
fn build_s_messages_reach_its_session_and_its_section_crosses() {
    let _serial = crate::stage::test_serial();
    let core = start(&[Backend::Cpu]);
    let posted: Posted = Default::default();
    core.stage.attach(Box::new(MemoryWindow { posted }), [960, 540]).unwrap();
    open(&core, "engine/tests/edit/startup.document.json", 1);
    core.send(message("Run", |rec| { rec.str("command", "select-all").f64("number", f64::NAN).str("text", ""); })).unwrap();
    until(&core, "the figure is selected", |host| host.core.documents.active().is_some_and(|document| document.selection().is_ok_and(|selection| selection.uid.is_some())));
    core.send(message("Workspace", |rec| { rec.u8("workspace", 2); })).unwrap();
    until(&core, "Build opens on the figure", |host| host.core.builder().active());
    let block = schema::PARTS.iter().find(|part| part.name == "build").unwrap().block as usize;
    let started = Instant::now();
    loop {
        let section = core.facts().map(|snapshot| snapshot.sections[block].bytes.clone()).unwrap_or_default();
        if section.len() > 2 && section[0] == 1 {
            assert_eq!(section[1], 1, "an edit session");
            break;
        }
        assert!(started.elapsed() < WAIT, "the build section did not cross");
        std::thread::sleep(Duration::from_millis(10));
    }
    core.send(message("StructureSelect", |rec| { rec.u32("index", 2).bool("toggle", false); })).unwrap();
    until(&core, "the part is selected", |host| host.core.builder().model().selected == Some(2));
    let undo = |host: &Host| host.core.documents.active().map_or(0, |document| document.view().map_or(0, |view| view.history.undo));
    let depth = ask(&core, move |painter| undo(painter.host().unwrap()));
    core.send(message("RigEdit", |rec| { rec.str("id", "rig-stretch-enabled").u8("kind", 3).f64("number", f64::NAN).str("choice", "").bool("on", true); })).unwrap();
    until(&core, "Smart Stretch is on, one entry", move |host| undo(host) == depth + 1 && host.core.builder().model().rig.as_ref().is_some_and(|panel| panel.find("rig-rest").is_some()));
    core.send(message("Run", |rec| { rec.str("command", "rig-test").f64("number", f64::NAN).str("text", ""); })).unwrap();
    until(&core, "Test rig opens", |host| host.core.builder().model().test.is_some());
    core.send(message("RigTest", |rec| { rec.u8("action", 5).f64("number", f64::NAN); })).unwrap();
    until(&core, "Test rig closes", move |host| host.core.builder().model().test.is_none() && undo(host) == depth + 1);
    assert!(core.close(WAIT));
}

/// The recovery offer on a first run: nothing left by an earlier run is offered, "not now" changes nothing, and an
/// answer naming no copy is refused rather than guessed.
#[test]
fn recovery_offers_nothing_on_a_first_run_and_refuses_a_copy_it_does_not_know() {
    let core = start(&[Backend::Cpu]);
    open(&core, "engine/tests/containers/project-images.styk", 1);
    core.send(message("RecoveryAnswer", |rec| {
        rec.u8("act", 0).str("slot", "");
    }))
    .unwrap();
    until(&core, "no copy is offered", |host| host.core.documents.recovery_view().is_none_or(|view| view.copies.is_empty()));
    // The batch is posted; its refusal is the core's, said to the person, and nothing is restored or removed.
    core.send(message("RecoveryAnswer", |rec| {
        rec.u8("act", 2).str("slot", "not-a-slot");
    }))
    .unwrap();
    until(&core, "the refusal is said", |host| !host.take_failures().is_empty());
    until(&core, "the project is still the one open", |host| host.core.documents.tabs().len() == 1);
    assert!(core.close(WAIT));
}

/// Share's export: a GIF of the project in front into a folder of the app's storage; its ending is kept with the file it
/// made after the host lets the job go, numbered, and an unknown kind is refused.
#[test]
fn share_exports_into_the_apps_storage_and_says_what_it_made() {
    let core = start(&[Backend::Cpu]);
    open(&core, "engine/tests/containers/project-images.styk", 1);
    core.send(message("ShareExport", |rec| {
        rec.u8("kind", 1).str("quality", "recommended").bool("audio", false).str("folder", "/exports");
    }))
    .unwrap();
    until(&core, "the export ended", |host| host.ended_export().is_some());
    let (serial, outcome) = ask(&core, |painter| {
        let ended = painter.host().unwrap().ended_export().unwrap().clone();
        (ended.serial, ended.outcome)
    });
    assert_eq!(serial, 1);
    assert!(matches!(&outcome, styk_core::export::jobs::Outcome::Done(file) if file.path().is_some_and(|path| path.ends_with("project-images.gif"))), "{outcome:?}");
    let refused = core.send(message("ShareExport", |rec| {
        rec.u8("kind", 9).str("quality", "").bool("audio", false).str("folder", "/exports");
    }));
    assert!(refused.is_ok(), "the batch is posted; its refusal is the core's");
    assert!(core.close(WAIT));
}
