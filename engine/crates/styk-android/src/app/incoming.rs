//! Commands in: Kotlin's message batches and motion samples, decoded by [`crate::schema`] into what the core's thread runs.
//! Decoding happens on the core's thread too; the main thread only copies the bytes it wrote.

use std::path::PathBuf;

use styk_core::stage::input::{Button, Pointer, PointerPhase};
use styk_services::input::Modifiers;

use super::facts::Window;
use crate::schema;
use crate::wire::{self, Read};

/// One message, decoded.
#[derive(Clone, Debug, PartialEq)]
pub enum Incoming {
    Run(String),
    Seek(f64),
    Play,
    Pointer(Pointer),
    Zoom { factor: f64, at: [f64; 2] },
    Pan([f64; 2]),
    OpenFile(PathBuf),
    NewDocument,
    Activate(u64),
    AnswerDialog { dialog: u64, path: Option<PathBuf> },
    DismissMessage(u64),
    TimelineWindow(Window),
    Density(f64),
    Hold(u32),
    Motion(Vec<Sample>),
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

/// The messages of a batch, in order; one that cannot be read ends the batch with its reason.
pub fn decode(batch: &[u8]) -> Result<Vec<Incoming>, String> {
    let mut out = Vec::new();
    for message in wire::messages(batch) {
        let (code, body) = message?;
        let record = wire::message_record(code).ok_or_else(|| format!("there is no message {code}"))?;
        let mut read = Read::new(body, record)?;
        out.push(match record.name {
            "Run" => Incoming::Run(read.str("command")?.to_string()),
            "Seek" => Incoming::Seek(read.f64("tick")?),
            "Play" => Incoming::Play,
            "Pointer" => {
                let id = read.u32("id")?;
                let phase = match read.u8("phase")? {
                    0 => PointerPhase::Down,
                    1 => PointerPhase::Move,
                    2 => PointerPhase::Up,
                    _ => PointerPhase::Cancel,
                };
                let button = match read.u8("button")? {
                    1 => Button::Middle,
                    2 => Button::Right,
                    _ => Button::Left,
                };
                let modifiers = Modifiers(read.u16("modifiers")? as u8);
                let point = [f64::from(read.f32("x")?), f64::from(read.f32("y")?)];
                Incoming::Pointer(Pointer { id, phase, point, button, modifiers })
            }
            "Zoom" => Incoming::Zoom { factor: f64::from(read.f32("factor")?), at: [f64::from(read.f32("x")?), f64::from(read.f32("y")?)] },
            "Pan" => Incoming::Pan([f64::from(read.f32("dx")?), f64::from(read.f32("dy")?)]),
            "OpenFile" => Incoming::OpenFile(PathBuf::from(read.str("path")?)),
            "NewDocument" => Incoming::NewDocument,
            "Activate" => Incoming::Activate(read.u64("document")?),
            "AnswerDialog" => {
                let dialog = read.u64("dialog")?;
                let path = read.str("path")?;
                Incoming::AnswerDialog { dialog, path: (!path.is_empty()).then(|| PathBuf::from(path)) }
            }
            "DismissMessage" => Incoming::DismissMessage(read.u64("message")?),
            "TimelineWindow" => Incoming::TimelineWindow(Window { first_row: read.u32("first_row")?, rows: read.u32("rows")?.clamp(1, 4096), first_frame: read.u32("first_frame")?, frames: read.u32("frames")?.clamp(1, 100_000) }),
            "StageDensity" => Incoming::Density(f64::from(read.f32("dpr")?)),
            "Hold" => Incoming::Hold(read.u32("millis")?.min(10_000)),
            other => return Err(format!("message {other} has no meaning here")),
        });
    }
    Ok(out)
}

/// `count` motion samples, one after the other.
pub fn samples(bytes: &[u8], count: usize) -> Result<Vec<Sample>, String> {
    let record = schema::record("MotionSample").expect("in the schema");
    let size = record.size();
    if bytes.len() < size * count {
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
