//! The `share` part's message: an export of the project in front into the app's storage, for Share to hand on.

use std::path::Path;

use styk_core::export::jobs::{Kind, Video};
use styk_services::files::FileTarget;

use super::{unknown, Turn};
use crate::wire::Read;

/// A project's name as a file's: what a file system or another app would refuse is replaced, and it is never empty.
fn file_name(name: &str) -> String {
    let cleaned: String = name.chars().map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c }).take(100).collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    if cleaned.is_empty() { "Animation".to_string() } else { cleaned }
}

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "ShareExport" => {
            let (kind, quality, audio, folder) = (read.u8("kind")?, read.str("quality")?, read.bool("audio")?, read.str("folder")?);
            let name = file_name(turn.host.core.documents.active().map(|document| document.project_name()).unwrap_or_default());
            let extension = match kind {
                0 => "mp4",
                1 => "gif",
                2 => "png",
                3 => "piv",
                other => return Err(format!("there is no export kind {other}")),
            };
            let target = FileTarget::new(Path::new(folder).join(format!("{name}.{extension}")));
            let quality = if matches!(quality, "small" | "recommended" | "high") { quality } else { "recommended" };
            let started = match kind {
                0 => turn.host.start_video_export(Video { format: "mp4".into(), quality: quality.into(), audio }, target),
                1 => turn.host.start_export(Kind::Gif, target),
                2 => turn.host.start_export(Kind::PngSequence, target),
                _ => turn.host.start_export(Kind::Pivot, target),
            };
            match started {
                Ok(()) => turn.state.share_started = Some(std::time::Instant::now()),
                Err(error) => turn.host.notify_failure(error),
            }
        }
        other => return Err(unknown("share", other)),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_projects_name_becomes_a_files_name_another_app_takes() {
        assert_eq!(super::file_name("Walk cycle"), "Walk cycle");
        assert_eq!(super::file_name("a/b:c*?"), "a_b_c__");
        assert_eq!(super::file_name("  ..  "), "Animation");
        assert_eq!(super::file_name(""), "Animation");
    }
}
