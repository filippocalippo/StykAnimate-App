//! The `lifecycle` part's messages: the background, the foreground, memory pressure.

use styk_core::lifecycle::Pressure;

use super::{unknown, Turn};
use crate::wire::Read;

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "Background" => turn.host.background(),
        "Foreground" => turn.host.foreground(),
        "TrimMemory" => {
            let pressure = match read.u8("level")? {
                0 => Pressure::Moderate,
                1 => Pressure::Low,
                _ => Pressure::Critical,
            };
            turn.host.trim_memory(pressure);
        }
        other => return Err(unknown("lifecycle", other)),
    }
    Ok(())
}
