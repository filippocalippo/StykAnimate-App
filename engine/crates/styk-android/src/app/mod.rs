//! The application core bound to Kotlin (docs/ANDROID.md, "The application core"): `styk_host::Host` on a thread of its
//! own that also owns the stage's device and surface ([`painter::CorePainter`] on a [`Stage`]), Kotlin's messages and
//! samples in ([`incoming`]), the core's facts out ([`facts`]).
//!
//! Android's main thread never waits on the core: [`Core::send`] and [`Core::motion`] copy the bytes Kotlin wrote and
//! post them; [`Core::facts`] takes the published snapshot with one `try_lock`. Only [`Core::start`] waits, for the host to
//! start, and Kotlin calls it from a background thread.

pub mod facts;
pub mod incoming;
pub mod painter;

use std::sync::Arc;
use std::time::Duration;

use styk_services::input::InputQueue;

use crate::failure::Failure;
use crate::stage::{Backend, Stage};
use facts::{Published, Snapshot};
use painter::CorePainter;

pub struct Core {
    pub stage: Stage<CorePainter>,
    published: Arc<Published>,
}

impl Core {
    /// Starts the core's thread, then the host on it with the services `options` hands in. Waits up to a minute for the
    /// host to start: call it from a background thread.
    pub fn start(options: styk_host::Options, backends: &[Backend]) -> Result<Core, Failure> {
        let published = Published::new();
        // The host cannot cross threads: the painter that owns it is made on the core's thread.
        let shared = published.clone();
        let stage = Stage::start_with(move || CorePainter::new(shared, InputQueue::new()), backends)?;
        let (started, answer) = std::sync::mpsc::sync_channel(1);
        stage.update(move |painter| {
            let _ = started.send(painter.start(options));
        })?;
        answer.recv_timeout(Duration::from_secs(60)).map_err(|_| stage.status().failure.unwrap_or_else(|| Failure::error("the core did not start within a minute")))??;
        Ok(Core { stage, published })
    }

    /// A batch of messages as Kotlin's generated writer laid them out: run on the core's thread, in order. Never waits; a
    /// batch that cannot be read is reported there as a message for the person.
    pub fn send(&self, batch: Vec<u8>) -> Result<(), Failure> {
        self.stage.update(move |painter| match incoming::decode(&batch) {
            Ok(messages) => {
                for message in messages {
                    painter.receive(message);
                }
            }
            Err(error) => painter.refused(error),
        })
    }

    /// One motion event's samples, laid out as `MotionSample`s: into the core's pen queue and the stage's pointer events,
    /// on the core's thread. Never waits.
    pub fn motion(&self, bytes: Vec<u8>, count: usize) -> Result<(), Failure> {
        self.stage.update(move |painter| match incoming::samples(&bytes, count) {
            Ok(samples) => painter.receive(incoming::Incoming::Motion(samples)),
            Err(error) => painter.refused(error),
        })
    }

    /// The facts as last published, or `None` in the instant the core's thread exchanges them. Never waits.
    pub fn facts(&self) -> Option<Arc<Snapshot>> {
        self.published.try_current()
    }
}
