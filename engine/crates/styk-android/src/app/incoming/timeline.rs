//! The `timeline` part's messages: the window a screen shows.

use super::{unknown, Turn};
use crate::app::state::Window;
use crate::wire::Read;

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "TimelineWindow" => {
            turn.state.window = Window {
                first_row: read.u32("first_row")?,
                rows: read.u32("rows")?.clamp(1, 4096),
                first_frame: read.u32("first_frame")?,
                frames: read.u32("frames")?.clamp(1, 100_000),
            };
        }
        other => return Err(unknown("timeline", other)),
    }
    Ok(())
}
