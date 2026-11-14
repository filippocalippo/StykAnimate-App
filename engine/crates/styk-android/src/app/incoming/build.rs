//! The `build` part's messages: Build's tools and aids, Structure, the drafts, the exit question, the rig's controls and
//! Test rig, each one Build event of the core's.

use std::sync::Arc;

use styk_core::builder::{rig, rig_test, Aid, Event, Exit, RigMode, Tool, Zone};
use styk_core::commands::Command;

use super::{unknown, Turn};
use crate::app::state::Rows;
use crate::wire::Read;

fn send(turn: &mut Turn, event: Event) {
    turn.host.send(Command::Build(event));
}

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "BuildAnswer" => {
            let answer = match read.u8("answer")? { 0 => Exit::Keep, 1 => Exit::ImportNew, 2 => Exit::Discard, _ => Exit::KeepEditing };
            send(turn, Event::Answer(answer));
        }
        "BuildTool" => {
            let tool = match read.u8("tool")? { 1 => Tool::Select, 2 => Tool::Line, 3 => Tool::Chain, 4 => Tool::Circle, 5 => Tool::Polygon, 6 => Tool::Hand, _ => Tool::Rig };
            send(turn, Event::Tool(tool));
        }
        "BuildRigMode" => send(turn, Event::RigMode(if read.u8("mode")? == 1 { RigMode::Rotate } else { RigMode::Move })),
        "BuildToggle" => {
            let aid = match read.u8("aid")? { 0 => Aid::Snap, 1 => Aid::Branch, 2 => Aid::StaticHandles, 3 => Aid::Highlight, 4 => Aid::Construction, 5 => Aid::Timeline, other => return Err(format!("there is no Build aid {other}")) };
            send(turn, Event::Toggle(aid));
        }
        "StructureWindow" => turn.state.structure = Rows { first_row: read.u32("first_row")?, rows: read.u32("rows")?.clamp(1, 4096) },
        "StructureSelect" => {
            let index = read.u32("index")? as usize;
            let toggle = read.bool("toggle")?;
            send(turn, Event::Select { index, toggle });
        }
        "StructureBranch" => send(turn, Event::SelectBranch(read.u32("index")? as usize)),
        "StructureChooseFill" => send(turn, Event::SelectFill(read.u32("index")? as usize)),
        "StructureFold" => send(turn, Event::Fold(read.u32("index")? as usize)),
        "StructureRename" => send(turn, Event::Rename(read.str("name")?.to_string())),
        "StructureMove" => {
            let (dragged, target) = (read.u32("dragged")? as usize, read.u32("target")? as usize);
            let zone = match read.u8("zone")? { 0 => Zone::Before, 1 => Zone::Child, _ => Zone::After };
            send(turn, Event::Reparent { dragged, target, zone });
        }
        "BuildDraft" => send(turn, match read.u8("action")? { 0 => Event::Finish, 2 => Event::Back, _ => Event::Cancel }),
        "RigEdit" => {
            let id: Arc<str> = Arc::from(read.str("id")?);
            let kind = read.u8("kind")?;
            let (number, choice, on) = (read.f64("number")?, read.str("choice")?.to_string(), read.bool("on")?);
            let change = match kind { 1 => rig::Change::Number(number), 2 => rig::Change::Choice(Arc::from(choice)), 3 => rig::Change::Switch(on), other => return Err(format!("there is no rig control kind {other}")) };
            send(turn, Event::Rig { id, change });
        }
        "RigTest" => {
            let (action, number) = (read.u8("action")?, read.f64("number")?);
            let event = match action {
                0 => rig_test::Event::Joint(number),
                1 => rig_test::Event::Value(number),
                2 => rig_test::Event::Angle(number),
                3 => rig_test::Event::Reset,
                4 => rig_test::Event::Fit,
                _ => rig_test::Event::Close,
            };
            send(turn, Event::Test(event));
        }
        other => return Err(unknown("build", other)),
    }
    Ok(())
}
