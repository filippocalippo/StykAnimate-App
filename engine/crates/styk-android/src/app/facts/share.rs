//! The `share` section: the export Share started (its progress and time left) and how the last one ended, with the file it
//! made for the share sheet or the gallery.

use styk_core::export::jobs::{Kind, Outcome};
use styk_core::i18n::Msg;

use super::Sources;
use crate::wire::Writer;

/// The code a kind crosses as (`Share.kind`), and back (`ShareExport.kind`).
pub fn kind_code(kind: Kind) -> u8 {
    match kind {
        Kind::Video => 0,
        Kind::Gif => 1,
        Kind::PngSequence => 2,
        Kind::Pivot => 3,
        Kind::PngFrame => 4,
        Kind::Project => 5,
        Kind::Figure => 6,
    }
}

/// The type another app is told a finished export is.
fn mime(kind: Kind) -> &'static str {
    match kind {
        Kind::Video => "video/mp4",
        Kind::Gif => "image/gif",
        Kind::PngSequence | Kind::PngFrame => "image/png",
        Kind::Pivot | Kind::Project | Kind::Figure => "application/octet-stream",
    }
}

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let host = sources.host;
    let running = host.export().filter(|job| job.outcome().is_none());
    let progress = running.map_or(0.0, |job| job.progress().clamp(0.0, 1.0));
    let elapsed = match (running, sources.state.share_started) {
        (Some(_), Some(started)) => started.elapsed().as_millis().min(u128::from(u32::MAX)) as u32,
        _ => 0,
    };
    // The pace so far, once there is enough of it to say anything.
    let left = if progress >= 0.03 && elapsed >= 500 { (elapsed as f32 * (1.0 - progress) / progress) as u32 } else { 0 };
    let ended = host.ended_export();
    let (outcome, file, message) = match ended.map(|ended| &ended.outcome) {
        Some(Outcome::Done(target)) => (0, target.path().map(|path| path.to_string_lossy().into_owned()).unwrap_or_default(), String::new()),
        Some(Outcome::Cancelled) => (1, String::new(), String::new()),
        Some(Outcome::Failed(why)) => (2, String::new(), host.core.presentation().text(&Msg::new("native.export.failed").with("message", why.clone()))),
        None => (0, String::new(), String::new()),
    };
    let name = std::path::Path::new(&file).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    writer
        .root("Share")
        .bool("running", running.is_some())
        .f32("progress", progress)
        .u32("elapsed", elapsed)
        .u32("left", left)
        .u32("ended", ended.map_or(0, |ended| ended.serial.min(u64::from(u32::MAX)) as u32))
        .u8("outcome", outcome)
        .u8("kind", ended.map_or(0, |ended| kind_code(ended.kind)))
        .str("file", &file)
        .str("mime", ended.map_or("", |ended| mime(ended.kind)))
        .str("name", &name)
        .str("message", &message)
        .done();
}
