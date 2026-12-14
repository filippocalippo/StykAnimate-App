//! Facts out (docs/ANDROID.md, "The Kotlin API"): the core's models encoded by [`crate::schema`], one buffer per section,
//! published as one immutable [`Snapshot`]. One file here per part with a section: its encoder, listed in [`ENCODERS`].
//!
//! The core's thread encodes every section after each of its turns into a buffer it keeps, and compares it with what it
//! published last: a section whose bytes did not change keeps its buffer and its revision, so nothing crosses for it. A
//! section that changed gets a new buffer (the only allocation) and the snapshot a new serial. Readers take the current
//! snapshot with one `try_lock` and never wait: while the core's thread swaps it (a pointer exchange) a reader keeps the one
//! it holds. Long lists cross as the window a screen asked for (the timeline's rows and frames), never whole.

mod build;
mod dialogs;
mod documents;
pub(crate) mod effects;
mod editor;
mod home;
mod jobs;
mod notices;
mod playhead;
mod properties;
mod registry;
pub(crate) mod selection;
mod recovery;
mod settings;
mod share;
mod sound;
mod stage;
mod strip;
mod timeline;
mod tools;

pub use jobs::EXPORT as EXPORT_JOB;

use std::sync::{Arc, Mutex};

use styk_core::{command_states::CommandProjection, layout::Workspace, timeline::Identity};
use styk_host::Host;

use super::state::State;
use crate::schema;
use crate::wire::Writer;

/// What an encoder reads: the host, and what the front end told the core's thread about its screen.
pub struct Sources<'a> {
    pub host: &'a Host,
    pub state: &'a State,
}

type Encode = fn(&mut Writer, &Sources);

/// Each part's encoder, by the part's name. A part with a section and no encoder fails the tests.
const ENCODERS: &[(&str, Encode)] = &[
    ("registry", registry::encode),
    ("documents", documents::encode),
    ("playhead", playhead::encode),
    ("selection", selection::encode),
    ("timeline", timeline::encode),
    ("notices", notices::encode),
    ("dialogs", dialogs::encode),
    ("jobs", jobs::encode),
    ("stage", stage::encode),
    ("build", build::encode),
    ("effects", effects::encode),
    ("editor", editor::encode),
    ("strip", strip::encode),
    ("home", home::encode),
    ("settings", settings::encode),
    ("tools", tools::encode),
    ("properties", properties::encode),
    ("share", share::encode),
    ("sound", sound::encode),
    ("recovery", recovery::encode),
];

/// One section as published: its revision (it changes when its bytes do) and its bytes.
#[derive(Clone)]
pub struct Section {
    pub revision: u64,
    pub bytes: Arc<Vec<u8>>,
}

/// Every section at one moment, indexed by block (a block without a section stays empty).
pub struct Snapshot {
    pub serial: u64,
    pub sections: Vec<Section>,
    previews: Vec<properties::Preview>,
}

impl Snapshot {
    pub(crate) fn preview(&self, kind: i32, token: i64) -> Option<Vec<i32>> {
        self.previews.iter().find_map(|picture| picture.words(kind, token))
    }
}

fn empty_sections() -> Vec<Section> {
    let empty = Arc::new(Vec::new());
    (0..schema::section_count()).map(|_| Section { revision: 0, bytes: empty.clone() }).collect()
}

/// Where the current snapshot is kept for readers.
pub struct Published {
    current: Mutex<Arc<Snapshot>>,
}

impl Published {
    pub fn new() -> Arc<Published> {
        Arc::new(Published { current: Mutex::new(Arc::new(Snapshot { serial: 0, sections: empty_sections(), previews: Vec::new() })) })
    }

    /// The current snapshot, or `None` while the core's thread is exchanging it (the reader keeps its own): never waits.
    pub fn try_current(&self) -> Option<Arc<Snapshot>> {
        self.current.try_lock().ok().map(|current| current.clone())
    }

    fn publish(&self, snapshot: Snapshot) {
        *self.current.lock().unwrap_or_else(|e| e.into_inner()) = Arc::new(snapshot);
    }
}

/// The core's thread's side: a scratch buffer per section and the last published section of each.
pub struct Encoders {
    scratch: Vec<Writer>,
    last: Vec<Section>,
    serial: u64,
    published: Arc<Published>,
    encoders: Vec<Option<Encode>>,
    registry: Option<CommandProjection>,
    visible: Option<(Identity, Workspace, &'static str, bool, bool)>,
}

impl Encoders {
    pub fn new(published: Arc<Published>) -> Encoders {
        let encoders = (0..schema::section_count())
            .map(|index| schema::section(index).and_then(|part| ENCODERS.iter().find(|(name, _)| *name == part.name)).map(|(_, encode)| *encode))
            .collect();
        Encoders { scratch: (0..schema::section_count()).map(|_| Writer::default()).collect(), last: empty_sections(), serial: 0, published, encoders, registry: None, visible: None }
    }

    /// Encodes every section and publishes a new snapshot when one changed: its serial, or `None` when nothing changed.
    pub fn publish(&mut self, sources: &Sources) -> Option<u64> {
        let core = &sources.host.core;
        // A seek lends the session to its worker. No view for a turn does NOT mean "deselect
        // everything": keep the current picture's controls until the answer arrives, like the
        // desktop Inspector. Never carry them to another document, revision, or workspace.
        // Playhead.pending and stage_ready, input, notices and jobs keep updating throughout.
        let visible = core.timeline().model().identity.map(|id| {
            (id, core.dock().workspace(), core.presentation().locale(), core.touch_active(), core.timeline().playing())
        });
        let lent = core.timeline().steering() && core.documents.active().is_some_and(|doc| doc.view().is_err());
        let keep = lent && visible.is_some() && self.visible == visible;
        if !keep { self.visible = (!lent).then_some(visible).flatten(); }
        let mut changed = false;
        for (index, writer) in self.scratch.iter_mut().enumerate() {
            let Some(encode) = self.encoders[index] else { continue };
            if keep && [schema::registry::PART.block, schema::selection::PART.block, schema::stage::PART.block].contains(&(index as u16)) {
                continue;
            }
            if index == schema::registry::PART.block as usize {
                // Localizing and serializing every registry entry on every pointer event is expensive,
                // even when a byte comparison would ultimately suppress the transfer.
                let key = core.command_projection();
                if self.registry.as_ref() == Some(&key) { continue; }
                self.registry = Some(key);
            }
            writer.clear();
            encode(writer, sources);
            if writer.bytes() != self.last[index].bytes.as_slice() {
                self.last[index] = Section { revision: self.last[index].revision + 1, bytes: Arc::new(writer.bytes().to_vec()) };
                changed = true;
            }
        }
        if !changed {
            return None;
        }
        self.serial += 1;
        self.published.publish(Snapshot { serial: self.serial, sections: self.last.clone(), previews: properties::previews(sources) });
        Some(self.serial)
    }
}

/// A label of the core's catalogue in the interface's language.
fn label(host: &Host, key: &'static str) -> String {
    host.core.presentation().label(&styk_core::i18n::Label::key(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_with_a_section_has_its_encoder_and_every_encoder_its_part() {
        for part in schema::PARTS {
            assert_eq!(ENCODERS.iter().filter(|(name, _)| *name == part.name).count(), usize::from(part.section.is_some()), "{}: one encoder exactly when it has a section", part.name);
        }
        for (name, _) in ENCODERS {
            assert!(schema::PARTS.iter().any(|part| part.name == *name), "the encoder {name} has a part");
        }
    }
}
