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
    // The ending is kept after the job is let go: what it made and how it ended, numbered.
    let ended = host.ended_export().expect("the ended export is kept");
    assert_eq!((ended.serial, ended.kind, ended.name.as_str()), (1, Kind::PngSequence, "Walk"));
    assert!(matches!(&ended.outcome, styk_core::export::jobs::Outcome::Done(file) if file.path().is_some_and(|path| path.ends_with("Walk-00001.png"))), "{:?}", ended.outcome);

    // A platform without a video service refuses a video export, and says why.
    let refused = host.start_video_export(styk_core::export::jobs::Video { format: "mp4".into(), quality: "recommended".into(), audio: false }, FileTarget::new("/exports/Walk.mp4"));
    assert!(refused.unwrap_err().contains("not available"));
}

// A phone's files: the app's own storage (paths, replaced atomically) and a provider's documents (content addresses),
// as Android hands them over. Projects live in the app's storage; a content address is only ever a copy.

mod content {
    use super::pump;
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;
    use styk_core::commands::{Command, CommandId, DialogRequest};
    use styk_core::engine::Value;
    use styk_host::{Host, Options};
    use styk_services::files::fake::MemoryProvider;
    use styk_services::files::{FileTarget, Routed};
    use styk_services::services::fake::{Stores, services_on};

    /// A host on fakes whose files are the app's storage in memory plus a provider, with projects under `/app/projects`
    /// and the project list under `/app`.
    fn phone(stores: &Stores, provider: &Arc<MemoryProvider>) -> Host {
        let mut services = services_on(stores);
        services.files = Arc::new(Routed::new(stores.files.clone(), provider.clone()));
        Host::start(Options { user_data: Some("/app".into()), projects: Some("/app/projects".into()), ..Options::new(services) }).expect("the host starts")
    }

    fn active_target(host: &Host) -> Option<FileTarget> {
        host.core.documents.active().and_then(|document| document.target()).cloned()
    }

    /// An edit: a frame rate the project has not had before.
    fn dirty(host: &mut Host) {
        static RATE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(40);
        let rate = RATE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let id = host.core.documents.active().unwrap().id();
        host.core.documents.call(id, "setFPS", &[Value::Num(f64::from(rate))], &Value::Null).unwrap().result.unwrap();
        assert!(host.core.documents.active().unwrap().dirty());
    }

    fn saved(host: &mut Host, what: &str) {
        pump(host, what, |host| host.core.documents.active().is_some_and(|document| !document.dirty() && !host.core.documents.saving(document.id())));
    }

    /// A project saved for the first time lands in the app's storage, under its name, with no picker; its bytes.
    fn first_save(host: &mut Host, stores: &Stores) -> Arc<[u8]> {
        host.open_document(Host::startup_document().unwrap(), "Walk".into());
        pump(host, "the new animation opened", |host| host.core.documents.active().is_some());
        dirty(host);
        host.send(Command::Run(CommandId::Save));
        let home = FileTarget::new(Path::new("/app/projects").join("Walk.styk"));
        pump(host, "the first save landed in the app's storage", |host| active_target(host).as_ref() == Some(&home) && !host.core.documents.active().unwrap().dirty());
        assert!(host.take_dialogs().is_empty(), "a first save in the app's storage asks nothing");
        stores.files.get(&home).expect("written to the app's storage")
    }

    #[test]
    fn a_providers_document_is_saved_through_a_kept_copy_and_save_as_takes_the_name_the_provider_gives() {
        let (_, stores) = styk_services::services::fake::services();
        let provider = Arc::new(MemoryProvider::default());
        let mut host = phone(&stores, &provider);
        let project = first_save(&mut host, &stores);

        // Open: the person picks a document of a provider; it keeps that document as its file.
        let picked = provider.document("Walk.styk", &project);
        host.open(picked.clone());
        pump(&mut host, "the provider's document opened", |host| host.opened().len() == 2);
        assert_eq!(active_target(&host), Some(picked.clone()));

        // Save: the copy kept in the app's storage is written and read back first, then the provider's document.
        dirty(&mut host);
        host.send(Command::Run(CommandId::Save));
        saved(&mut host, "the save to the provider landed");
        let written = provider.bytes(&picked).unwrap();
        assert_ne!(written, project, "the edit reached the provider's document");
        let copies: Vec<_> = stores.files.snapshot(Path::new("/app/projects/.copies")).into_iter().filter_map(|(path, bytes)| bytes.map(|bytes| (path, bytes))).collect();
        assert_eq!(copies.len(), 1, "one kept copy per document: {copies:?}");
        assert_eq!(copies[0].1, written, "the kept copy holds what the provider holds");

        // Save as: the provider renames the new document (its name was taken); the tab takes that name.
        dirty(&mut host);
        host.send(Command::Run(CommandId::SaveAs));
        let mut dialogs = Vec::new();
        pump(&mut host, "the save picker was asked for", |host| {
            dialogs.extend(host.take_dialogs());
            !dialogs.is_empty()
        });
        let (id, request) = dialogs.remove(0);
        assert!(matches!(&request, DialogRequest::Save { name, filter, .. } if name == "Walk.styk" && filter.mime_types == ["application/octet-stream"]), "{request:?}");
        let created = provider.create("Walk.styk");
        assert_eq!(created.name(), "Walk (1).styk");
        host.answer_dialog(id, Ok(Some(created.clone())));
        saved(&mut host, "the save as landed");
        assert_eq!(active_target(&host), Some(created.clone()));
        assert_eq!(host.core.documents.active().unwrap().project_name(), "Walk (1)");
        assert!(host.title().contains("Walk (1)"), "{}", host.title());
        assert!(!provider.bytes(&created).unwrap().is_empty());
        assert_eq!(host.take_failures(), Vec::<String>::new());
    }

    #[test]
    fn a_failed_copy_to_a_providers_document_leaves_the_project_and_its_recovery_copy() {
        let (_, stores) = styk_services::services::fake::services();
        let provider = Arc::new(MemoryProvider::default());
        let mut host = phone(&stores, &provider);
        let project = first_save(&mut host, &stores);
        let picked = provider.document("Walk.styk", &project);
        host.open(picked.clone());
        pump(&mut host, "the provider's document opened", |host| host.opened().len() == 2);

        // An edit, and the quiet moment after it: a recovery copy is written.
        dirty(&mut host);
        stores.clock.advance(Duration::from_secs(10));
        pump(&mut host, "a recovery copy was written", |_| !stores.recovery.copies().is_empty());

        // The provider breaks the write off part way.
        provider.fail_writes_after(Some(16));
        host.send(Command::Run(CommandId::Save));
        let mut failures = Vec::new();
        pump(&mut host, "the save failed and said so", |host| {
            failures.extend(host.take_failures());
            !failures.is_empty()
        });
        let document = host.core.documents.active().unwrap();
        assert!(document.dirty(), "the work is still unsaved, so still offered on close");
        assert_eq!(document.target(), Some(&picked));
        assert!(!stores.recovery.copies().is_empty(), "the recovery copy stays");
        let copies: Vec<_> = stores.files.snapshot(Path::new("/app/projects/.copies")).into_iter().filter_map(|(_, bytes)| bytes).collect();
        assert!(copies.len() == 1 && copies[0].len() > 16, "the kept copy holds the whole save");
        assert_eq!(provider.bytes(&picked).unwrap().len(), 16, "only the provider's document was cut short");

        let original = document.id();
        let notice = host.core.overlays().messages().current().expect("error is visible").id;
        assert!(host.can_save_copy(notice));
        let other = host.opened()[0];
        assert_ne!(other, original);
        host.send(Command::Activate(other));
        host.save_copy(notice);
        assert!(!host.can_save_copy(notice) && host.take_dialogs().is_empty(), "a stale tap does not save a different project");
        host.send(Command::Activate(original));
        host.save_copy(notice);
        host.save_copy(notice);
        let mut dialogs = host.take_dialogs();
        assert_eq!(dialogs.len(), 1, "a double tap asks once");
        let (prompt, _) = dialogs.remove(0);
        host.answer_dialog(prompt, Ok(None));
        assert!(host.can_save_copy(notice) && host.core.documents.active().unwrap().dirty());
        provider.fail_writes_after(None);
        host.save_copy(notice);
        let (prompt, _) = host.take_dialogs().remove(0);
        let new = provider.create("Rescued.styk");
        host.answer_dialog(prompt, Ok(Some(new.clone())));
        saved(&mut host, "saved a new copy");
        assert_eq!(active_target(&host), Some(new));
        assert!(!host.can_save_copy(notice));
        assert_ne!(host.core.overlays().messages().current().map(|message| message.id), Some(notice));
        assert_eq!(provider.bytes(&picked).unwrap().len(), 16, "Save As left the failed destination alone");
    }

    #[test]
    fn the_project_list_keeps_a_providers_document_and_refuses_it_once_its_permission_is_gone() {
        let (_, stores) = styk_services::services::fake::services();
        let provider = Arc::new(MemoryProvider::default());
        let mut host = phone(&stores, &provider);
        let project = first_save(&mut host, &stores);
        let picked = provider.document("Run.styk", &project);
        host.open(picked.clone());
        let listed = |host: &Host| host.library().is_some_and(|lane| lane.latest().library.projects.iter().any(|entry| entry.target() == picked));
        pump(&mut host, "the opened document joined the project list", |host| host.opened().len() == 2 && listed(host));
        assert!(provider.kept(&picked), "a listed document keeps its permission across restarts");
        drop(host);

        // The app starts again: the list and the kept permission are there.
        provider.restart();
        let mut host = phone(&stores, &provider);
        pump(&mut host, "the list was read again", |host| listed(host));
        let entry = host.library().unwrap().latest().library.projects.iter().find(|entry| entry.target() == picked).cloned().unwrap();
        assert_eq!((entry.name(), entry.file_name()), ("Run", "Run.styk"));
        assert!(!host.library().unwrap().latest().facts[&entry.id].missing);
        host.open_listed(&entry.id);
        pump(&mut host, "the listed document opened", |host| host.opened().len() == 1);

        // The permission is withdrawn: the entry stays listed, and opening it is refused with today's words.
        provider.revoke(&picked);
        host.library_change(styk_host::library::Change::Refresh);
        pump(&mut host, "the list saw the permission go", |host| host.library().unwrap().latest().facts.get(&entry.id).is_some_and(|facts| facts.missing));
        host.open_listed(&entry.id);
        assert_eq!(host.take_failures(), ["Run.styk was moved or deleted."]);
        for _ in 0..20 {
            host.frame();
        }
        assert_eq!(host.opened().len(), 1, "nothing more opened");
        assert!(host.library().unwrap().latest().library.projects.iter().any(|listed| listed.id == entry.id), "still listed");
    }
}
