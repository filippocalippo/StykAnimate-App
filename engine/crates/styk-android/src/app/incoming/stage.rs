//! The `stage` part's messages, and a `MotionEvent`'s samples (`Core::motion`): pointers, touch, pens, the dock.
//!
//! A motion event's samples go two ways, as on the desktop: every one into the core's pen queue (Draw's strokes read it,
//! with pressure and tilt), and the newest of each pointer as the stage's pointer event, with what made it (a finger, a
//! pen, the mouse) and when, so the core's touch model decides what it means (`docs/native/stage.md`, "Touch").

use styk_core::commands::Command;
use styk_core::stage::input::{Button, Pointer, PointerKind, PointerPhase};
use styk_core::stage::touch::{Device, Modifier, Press};
use styk_core::stage::Event;
use styk_services::input::{InputEvent, InterruptReason, Modifiers, PenButtons, PenSample, Phase, Tool};

use super::{unknown, Turn};
use crate::schema;
use crate::wire::Read;

/// The dock's buttons in the schema's order (`Modifier.modifier`).
const MODIFIERS: [Modifier; 11] = [
    Modifier::Bend,
    Modifier::Stretch,
    Modifier::Add,
    Modifier::Transform,
    Modifier::Handles,
    Modifier::Depth,
    Modifier::Line,
    Modifier::Pick,
    Modifier::Size,
    Modifier::Subtract,
    Modifier::Snap,
];

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    let event = match message {
        "Pointer" => {
            let id = read.u32("id")?;
            let phase = match read.u8("phase")? {
                0 => PointerPhase::Down,
                1 => PointerPhase::Move,
                2 => PointerPhase::Up,
                _ => PointerPhase::Cancel,
            };
            let kind = match read.u8("kind")? {
                1 => PointerKind::Pen,
                2 => PointerKind::Finger,
                _ => PointerKind::Mouse,
            };
            let button = match read.u8("button")? {
                1 => Button::Middle,
                2 => Button::Right,
                _ => Button::Left,
            };
            let modifiers = Modifiers(read.u16("modifiers")? as u8);
            let point = [f64::from(read.f32("x")?), f64::from(read.f32("y")?)];
            let time = read.u64("time_ms")?;
            Event::Pointer(Pointer { id, phase, point, button, modifiers, kind, time })
        }
        "Zoom" => Event::Zoom { factor: f64::from(read.f32("factor")?), at: [f64::from(read.f32("x")?), f64::from(read.f32("y")?)] },
        "Pan" => Event::Pan([f64::from(read.f32("dx")?), f64::from(read.f32("dy")?)]),
        "StageDensity" => {
            turn.state.dpr = f64::from(read.f32("dpr")?).clamp(0.25, 8.0);
            return Ok(());
        }
        "Modifier" => {
            let modifier = *MODIFIERS.get(usize::from(read.u8("modifier")?)).ok_or("there is no such dock button")?;
            let press = read.u8("press")?;
            let time = read.u64("time_ms")?;
            let press = match press {
                0 => Press::Down(time),
                1 => Press::Up(time),
                2 => Press::Cancel,
                _ => Press::Toggle,
            };
            Event::Modifier { modifier, press }
        }
        "Device" => Event::Device(Device { coarse: read.bool("coarse")?, width: read.f32("width")?, height: read.f32("height")? }),
        other => return Err(unknown("stage", other)),
    };
    turn.host.send(Command::Stage(event));
    Ok(())
}

/// One `MotionSample`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub time_ns: u64,
    pub pointer: u32,
    pub tool: u8,
    pub phase: u8,
    pub buttons: u8,
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
    pub tilt: f32,
    pub orientation: f32,
}

/// `count` motion samples, one after the other.
pub fn samples(bytes: &[u8], count: usize) -> Result<Vec<Sample>, String> {
    let record = schema::record("MotionSample").expect("in the schema");
    let size = record.size();
    if bytes.len() < size.saturating_mul(count) {
        return Err(format!("{count} samples need {} bytes, there are {}", size * count, bytes.len()));
    }
    (0..count)
        .map(|index| {
            let mut read = Read::new(&bytes[index * size..(index + 1) * size], record)?;
            Ok(Sample {
                time_ns: read.u64("time_ns")?,
                pointer: read.u32("pointer")?,
                tool: read.u8("tool")?,
                phase: read.u8("phase")?,
                buttons: read.u8("buttons")?,
                x: read.f32("x")?,
                y: read.f32("y")?,
                pressure: read.f32("pressure")?,
                tilt: read.f32("tilt")?,
                orientation: read.f32("orientation")?,
            })
        })
        .collect()
}

fn tool(code: u8) -> Tool {
    match code {
        1 => Tool::Pen,
        2 => Tool::Eraser,
        3 => Tool::Mouse,
        _ => Tool::Touch,
    }
}

/// A motion event's samples: into the pen queue, and the newest of each pointer to the stage.
pub fn motion(turn: &mut Turn, samples: &[Sample]) {
    for sample in samples {
        if sample.phase == 4 {
            // A contact the system cancelled (a palm it rejected): the gesture ends and leaves nothing.
            turn.state.input.push(InputEvent::Interrupted { pointer: sample.pointer, time_ns: sample.time_ns, reason: InterruptReason::Canceled });
            continue;
        }
        let mut pen = PenSample::at(sample.time_ns, sample.pointer, tool(sample.tool), f64::from(sample.x), f64::from(sample.y));
        pen.phase = match sample.phase {
            1 => Phase::Down,
            2 => Phase::Move,
            3 => Phase::Up,
            _ => Phase::Hover,
        };
        pen.pressure = if matches!(pen.phase, Phase::Up | Phase::Hover) { 0.0 } else { sample.pressure.clamp(0.0, 1.0) };
        // Android's tilt is an angle from upright and an orientation about the screen's normal; the core's two tilts are
        // the angles in x and y.
        let (tilt, orientation) = (sample.tilt.to_degrees(), sample.orientation);
        pen.tilt_x = tilt * orientation.sin();
        pen.tilt_y = -tilt * orientation.cos();
        let mut buttons = if matches!(pen.phase, Phase::Down | Phase::Move) { PenButtons::TIP } else { PenButtons::NONE };
        if sample.buttons & 1 != 0 {
            buttons = buttons | PenButtons::BARREL;
        }
        pen.buttons = buttons;
        turn.state.input.push(InputEvent::Sample(pen));
    }
    // The stage's pointer events: one per pointer per event, from its newest sample, in logical stage pixels.
    let mut newest: Vec<&Sample> = Vec::new();
    for sample in samples.iter().rev() {
        if !newest.iter().any(|seen| seen.pointer == sample.pointer) {
            newest.push(sample);
        }
    }
    newest.reverse();
    for sample in newest {
        let phase = match sample.phase {
            1 => PointerPhase::Down,
            2 => PointerPhase::Move,
            3 => PointerPhase::Up,
            4 => PointerPhase::Cancel,
            _ => continue,
        };
        let down = turn.state.down.contains(&sample.pointer);
        if phase != PointerPhase::Down && !down {
            continue;
        }
        match phase {
            PointerPhase::Down => turn.state.down.push(sample.pointer),
            PointerPhase::Up | PointerPhase::Cancel => turn.state.down.retain(|pointer| *pointer != sample.pointer),
            PointerPhase::Move => {}
        }
        let point = [f64::from(sample.x) / turn.state.dpr, f64::from(sample.y) / turn.state.dpr];
        let button = if sample.buttons & 1 != 0 { Button::Right } else { Button::Left };
        let kind = PointerKind::of(tool(sample.tool));
        let pointer = Pointer { id: sample.pointer, phase, point, button, modifiers: Modifiers::NONE, kind, time: sample.time_ns / 1_000_000 };
        turn.host.send(Command::Stage(Event::Pointer(pointer)));
    }
}
