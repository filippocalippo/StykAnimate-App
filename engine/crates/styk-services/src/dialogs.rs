//! Asynchronous native pickers. Results are choices, never permission to mutate a document.
use crate::files::FileTarget;

/// What a picker offers: a label, the extensions a desktop picker filters by, and the MIME types a picker that filters
/// by type uses (Android's `ACTION_OPEN_DOCUMENT` and `ACTION_CREATE_DOCUMENT`). The app's own files (`.styk`, `.piv`,
/// `.stk`, `.stkz`, `.stykmov`) have no registered type and are offered as `application/octet-stream`: a picker by type
/// then shows more than they, and the core checks what it was given by its name and its content.
#[derive(Clone, Debug, PartialEq)]
pub struct Filter { pub label: String, pub extensions: Vec<String>, pub mime_types: Vec<String> }

impl Filter {
    /// A filter of these extensions, each with the type it is offered under (`mime_type`).
    pub fn new(label: String, extensions: &[&str]) -> Filter {
        let mut mime_types: Vec<String> = Vec::new();
        for extension in extensions {
            let mime = mime_type(extension).to_string();
            if !mime_types.contains(&mime) { mime_types.push(mime); }
        }
        Filter { label, extensions: extensions.iter().map(|extension| (*extension).to_string()).collect(), mime_types }
    }
}

/// The MIME type a file of this extension is offered and created under.
pub fn mime_type(extension: &str) -> &'static str {
    match extension.to_ascii_lowercase().as_str() {
        "json" => "application/json",
        "zip" => "application/zip",
        "png" => "image/png",
        "gif" => "image/gif",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "ogg" => "audio/ogg",
        "opus" => "audio/opus",
        "aif" | "aiff" => "audio/aiff",
        // The app's own files and Stick Nodes' have no registered type.
        _ => "application/octet-stream",
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Open { title: String, filters: Vec<Filter> },
    /// `name` is a suggestion: a provider may give the file another (`Walk (1).styk`), and the answer's target carries it.
    Save { title: String, name: String, filter: Filter },
}
#[derive(Clone, Debug, PartialEq)]
pub enum Choice { File(Option<FileTarget>) }
pub type Completion = Box<dyn FnOnce(Result<Choice, String>) + Send>;

pub trait Dialogs: Send + Sync {
    /// Returns immediately. Exactly one callback follows an accepted request; dismissal is None.
    /// The implementation refuses unattended runs before creating any OS window.
    fn choose(&self, request: Request, complete: Completion) -> Result<(), String>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filter_offers_each_type_once_and_the_apps_own_files_as_bytes() {
        let filter = Filter::new("Animations".into(), &["styk", "stkz", "json", "piv"]);
        assert_eq!(filter.mime_types, ["application/octet-stream", "application/json"]);
        assert_eq!(Filter::new("Audio".into(), &["wav", "MP3"]).mime_types, ["audio/wav", "audio/mpeg"]);
    }
}
