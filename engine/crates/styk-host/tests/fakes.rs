//! The host on fakes only: every service handed in (`styk_services::services::fake`), nothing from a platform. The same
//! start a front end on any target makes, so what passes here passes before any platform's services exist.

use std::path::Path;
use std::time::{Duration, Instant};
use styk_core::commands::{Command, CommandId, DialogRequest};
use styk_core::export::jobs::Kind;
use styk_host::{Host, Options};
use styk_services::files::FileTarget;

/// Turns the loop until `done` holds (the workers are threads: give them time, never forever).
fn pump(host: &mut Host, what: &str, mut done: impl FnMut(&mut Host) -> bool) {
    let started = Instant::now();
    while !done(host) {
        assert!(started.elapsed() < Duration::from_secs(60), "{what}");
        host.frame();
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_host_on_fakes_opens_saves_and_exports_into_memory_files() {
    let (services, stores) = styk_services::services::fake::services();
    let mut host = Host::start(Options::new(services)).expect("the host starts on fakes alone");

    // The startup document opens as a new animation.
    host.open_document(Host::startup_document().unwrap(), "Walk".into());
    pump(&mut host, "the startup document opened", |host| host.opened().len() == 1 && host.core.documents.active().is_some());

    // Save: the core asks for a file, the front end answers with a target, and the bytes land in the platform's files.
    host.send(Command::Run(CommandId::Save));
    let mut dialogs = Vec::new();
    pump(&mut host, "the save picker was asked for", |host| {
        dialogs.extend(host.take_dialogs());
        !dialogs.is_empty()
    });
    let (id, request) = dialogs.remove(0);
    assert!(matches!(&request, DialogRequest::Save { name, .. } if name == "Walk.styk"), "{request:?}");
    let target = FileTarget::new(Path::new("/projects").join("Walk.styk"));
    host.answer_dialog(id, Ok(Some(target.clone())));
    pump(&mut host, "the save landed", |host| host.core.documents.active().and_then(|document| document.target()) == Some(&target) && !host.core.documents.active().unwrap().dirty());
    let saved = stores.files.get(&target).expect("the project was written through Files");
    assert!(saved.len() > 100, "a whole project: {} bytes", saved.len());

    // What was saved opens again, from the same files.
    host.open(target.clone());
    pump(&mut host, "the saved project opened again", |host| host.opened().len() == 2);
    assert_eq!(host.take_failures(), Vec::<String>::new());

    // A PNG export writes its frames through the same files.
    host.start_export(Kind::PngSequence, FileTarget::new(Path::new("/exports").join("Walk.png"))).unwrap();
    pump(&mut host, "the export ended", |host| host.export().is_none());
    let first = stores.files.get(&FileTarget::new(Path::new("/exports").join("Walk-00001.png"))).expect("the first frame was written through Files");
    assert!(first.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(host.take_failures(), Vec::<String>::new());

    // A platform without a video service refuses a video export, and says why.
    let refused = host.start_video_export(styk_core::export::jobs::Video { format: "mp4".into(), quality: "recommended".into(), audio: false }, FileTarget::new("/exports/Walk.mp4"));
    assert!(refused.unwrap_err().contains("not available"));
}
