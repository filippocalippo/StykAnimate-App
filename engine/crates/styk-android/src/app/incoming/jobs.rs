//! The `jobs` part's messages: cancelling a job.

use super::{unknown, Turn};
use crate::app::facts::EXPORT_JOB;
use crate::wire::Read;

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "CancelJob" => {
            let job = read.u64("job")?;
            match turn.host.export() {
                Some(export) if job == EXPORT_JOB => export.cancel(),
                _ => turn.host.notify_failure(format!("job {job} cannot be cancelled")),
            }
        }
        other => return Err(unknown("jobs", other)),
    }
    Ok(())
}
