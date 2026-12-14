//! The application core bound to Kotlin (docs/ANDROID.md, "The Kotlin API"): `styk_host::Host` on a thread of its own that
//! also owns the stage's device and surface ([`painter::CorePainter`] on a [`Stage`]), Kotlin's messages and samples in
//! ([`incoming`], one handler per part of [`crate::schema`]), the core's facts out ([`facts`], one encoder per section).
//!
//! Android's main thread never waits on the core: [`Core::send`] and [`Core::motion`] copy the bytes Kotlin wrote and post
//! them; [`Core::facts`] takes the published snapshot with one `try_lock`. Only [`Core::start`] waits, for the host to
//! start, and Kotlin calls it from a background thread.

pub mod facts;
pub mod incoming;
pub mod painter;
pub mod screens;
pub mod state;
pub mod testing;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::failure::Failure;
use crate::stage::{Backend, Stage};
use facts::{Published, Snapshot};
use painter::{CorePainter, Notify};
use state::TestHooks;

/// Where a core runs (Kotlin's `StykCore.Platform`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    /// On the device, with the platform's services: files and stores under the data folder, sound, fonts.
    Device,
    /// Tests on a computer: files, settings, palettes and recovery in memory, no sound, a clock only a test moves.
    Test,
}

impl Platform {
    pub fn from_code(code: i32) -> Result<Platform, Failure> {
        match code {
            0 => Ok(Platform::Device),
            1 => Ok(Platform::Test),
            other => Err(Failure::Error(format!("there is no platform {other}"))),
        }
    }
}

/// What the binding hands in of the platform's Kotlin halves on the device: the core's services for them.
pub struct PlatformHalves {
    pub clipboard: Arc<dyn styk_services::clipboard::SystemClipboard>,
    pub export_destination: Arc<dyn styk_services::share::ExportDestination>,
}

pub struct Core {
    pub stage: Stage<CorePainter>,
    published: Arc<Published>,
}

/// The services and options a core starts on, and a test core's stores.
fn options(platform: Platform, data: &Path, halves: Option<PlatformHalves>) -> Result<(styk_host::Options, Option<TestHooks>), Failure> {
    match platform {
        Platform::Device => {
            let mut services = styk_platform::services(Some(data)).map_err(Failure::Error)?;
            if let Some(halves) = halves {
                services.clipboard = Some(halves.clipboard);
                services.export_destination = Some(halves.export_destination);
            }
            let mut options = styk_host::Options::new(services);
            options.user_data = Some(data.to_path_buf());
            options.projects = Some(data.join("projects"));
            options.library = Some(data.join("library"));
            options.audio = true;
            Ok((options, None))
        }
        Platform::Test => {
            let (services, stores) = styk_services::services::fake::services();
            // The Kotlin host has made the app's data directory on disk. Give the in-memory file
            // service the same parent, so the real library store can create its own folder on demand.
            stores.files.mkdir(data);
            let hooks = TestHooks { files: stores.files.clone(), clock: stores.clock.clone() };
            // The device's folders, in the test's memory: the project list and the projects a first save lands in.
            let mut options = styk_host::Options::new(services);
            options.user_data = Some(data.to_path_buf());
            options.projects = Some(data.join("projects"));
            options.library = Some(data.join("library"));
            Ok((options, Some(hooks)))
        }
    }
}

/// Only a single valid, absolute playhead target may be superseded before
/// the render thread runs. A compound batch, any edit, malformed data or even
/// a relative navigation command must be delivered in its original order.
fn isolated_seek(batch: &[u8]) -> bool {
    if batch.len() != crate::schema::MESSAGE_HEADER + size_of::<f64>() { return false; }
    let mut messages = crate::wire::messages(batch);
    let Some(Ok((code, body))) = messages.next() else { return false };
    if body.len() != size_of::<f64>() || messages.next().is_some() { return false; }
    let Some(record) = crate::wire::message_record(code) else { return false };
    record.name == "Seek" && crate::wire::Read::new(body, record)
        .and_then(|mut read| read.f64("tick")).is_ok_and(f64::is_finite)
}

impl Core {
    /// Starts the core's thread, then the host on it with the platform's services. Waits up to a minute for the host to
    /// start: call it from a background thread. `notify` hears the serial of every snapshot published.
    pub fn start(platform: Platform, data: PathBuf, locale: String, backends: &[Backend], notify: Option<Notify>, halves: Option<PlatformHalves>) -> Result<Core, Failure> {
        let (options, test) = options(platform, &data, halves)?;
        let published = Published::new();
        // The host cannot cross threads: the painter that owns it is made on the core's thread.
        let shared = published.clone();
        let stage = Stage::start_with(move || CorePainter::new(shared, test, notify), backends)?;
        let (started, answer) = std::sync::mpsc::sync_channel(1);
        stage.update(move |painter| {
            let result = painter.start(options).map(|()| {
                if !locale.is_empty()
                    && let Some(host) = painter.host()
                    && !host.core.set_locale(&locale)
                {
                    host.notify_failure(format!("there is no language {locale} in the catalogue"));
                }
            });
            let _ = started.send(result);
        })?;
        answer.recv_timeout(Duration::from_secs(60)).map_err(|_| stage.status().failure.unwrap_or_else(|| Failure::error("the core did not start within a minute")))??;
        Ok(Core { stage, published })
    }

    /// A batch of messages as Kotlin's generated writers laid them out: run on the core's thread, in order. Never waits.
    pub fn send(&self, batch: Vec<u8>) -> Result<(), Failure> {
        if isolated_seek(&batch) {
            self.stage.scrub(move |painter| painter.receive(&batch))
        } else {
            self.stage.update(move |painter| painter.receive(&batch))
        }
    }

    /// One motion event's samples, laid out as `MotionSample`s: into the core's pen queue and the stage's pointer events,
    /// on the core's thread. Never waits.
    pub fn motion(&self, bytes: Vec<u8>, count: usize) -> Result<(), Failure> {
        self.stage.update(move |painter| match incoming::stage::samples(&bytes, count) {
            Ok(samples) => painter.motion(&samples),
            Err(error) => painter.refused(error),
        })
    }

    /// The facts as last published, or `None` in the instant the core's thread exchanges them. Never waits.
    pub fn facts(&self) -> Option<Arc<Snapshot>> {
        self.published.try_current()
    }

    /// Stops the core's thread and waits for it (up to `timeout`): true when it ended in time.
    pub fn close(self, timeout: Duration) -> bool {
        self.stage.close(timeout)
    }
}
