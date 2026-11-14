//! The `movieclips` part's messages: the movieclip dialog's fields, Create and Cancel.

use styk_core::commands::Command;
use styk_core::movieclips::{Contents, Event};

use super::{unknown, Turn};
use crate::wire::Read;

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    let event = match message {
        "MovieclipName" => Event::Name(read.str("name")?.to_string()),
        "MovieclipStart" => Event::Start(read.f64("frame")?),
        "MovieclipEnd" => Event::End(read.f64("frame")?),
        "MovieclipContents" => Event::Contents(if read.u8("contents")? == 1 { Contents::All } else { Contents::Selected }),
        "MovieclipReplace" => Event::Replace(read.bool("on")?),
        "MovieclipCreate" => Event::Create,
        "MovieclipDialogCancel" => Event::Cancel,
        other => return Err(unknown("movieclips", other)),
    };
    turn.host.send(Command::Movieclip(event));
    Ok(())
}
