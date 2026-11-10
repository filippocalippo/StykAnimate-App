//! Every command the registry gives an owner has a handler there: none is answered "not in this version" or "not
//! supported" by the owner it names, on a real document with its figures selected. And every command the interface
//! offers as a button (the quick actions under Properties' target) has an owner, so no tile answers "not yet".
#![cfg(feature = "engine")]
use std::sync::Arc;

use styk_core::app::Core;
use styk_core::commands::{Command, CommandId, Effect, Owner};
use styk_core::testing;

const STARTUP: &[u8] = include_bytes!("../../../tests/edit/startup.document.json");

struct Threads;

impl styk_services::Spawner for Threads {
    fn spawn(&self, name: &str, job: styk_services::Job) -> Result<(), styk_services::SpawnError> {
        std::thread::Builder::new().name(name.to_owned()).spawn(job).map(|_| ()).map_err(|error| styk_services::SpawnError(error.to_string()))
    }
}

fn core() -> Core {
    let mut core = testing::core_with_document(STARTUP, "Test.styk", Arc::new(Threads)).unwrap();
    assert!(testing::select_all(&mut core).unwrap() > 0, "the startup document has a figure to act on");
    core
}

/// The owners whose commands run against the document in the core itself (the others answer by an effect the front
/// end or a panel carries out, tested where those live).
fn document_owner(owner: Owner) -> bool {
    matches!(owner, Owner::History | Owner::Selection | Owner::Camera | Owner::ViewState)
}

#[test]
fn every_command_with_an_owner_has_a_handler_there() {
    for &id in CommandId::ALL {
        let owner = id.info().owner;
        if owner == Owner::NotYet {
            continue;
        }
        // A fresh document for each, so one command's edit never stands in another's way.
        let mut core = core();
        let effects = core.dispatch(Command::Run(id));
        let _ = testing::settle_session(&mut core);
        assert!(!effects.contains(&Effect::NotAvailable(id)), "{} has the owner {owner:?} but is answered as not available", id.id());
        if document_owner(owner) {
            let words = format!("{effects:?}");
            assert!(!words.contains("notSupported"), "{} has the owner {owner:?}, which has no handler for it: {words}", id.id());
        }
    }
}

#[test]
fn every_quick_action_and_its_shift_command_has_an_owner() {
    use styk_core::inspector::quick;
    for context in ["figure", "figures", "text", "image", "joint", "camera"] {
        for item in quick::actions(context) {
            for id in std::iter::once(item.command).chain(item.shift) {
                assert_ne!(id.info().owner, Owner::NotYet, "the {context} quick action {} answers \"not yet\"", id.id());
            }
        }
    }
}
