//! Registry file commands and native picker continuations. The documents host owns every file operation.
//!
//! Also the one rule for writing a file a person chose ([`write_out`]): a path is replaced atomically by the platform;
//! a provider's document (a content address, which no platform can replace atomically) is written only from a copy
//! kept in the app's own storage, flushed and read back first, so a content address is never the only copy of what was
//! written.
use crate::{commands::CommandId, documents::{Documents, PromptId, Request}, i18n::{Msg, Presentation}};
use styk_services::Cancel;
use styk_services::dialogs::{Choice, Filter, Request as Dialog};
use styk_services::files::{FileError, FileTarget, Files};
use styk_services::worker::run_future;

pub fn request(id: CommandId, documents: &Documents) -> Option<Request> {
    Some(match id {
        CommandId::Open => Request::OpenDialog,
        CommandId::New => Request::New,
        CommandId::Save | CommandId::SaveAs => Request::Save { document: documents.active()?.id(), save_as: id == CommandId::SaveAs },
        CommandId::SaveAll => Request::SaveAll,
        CommandId::CloseProject => Request::Close(documents.active()?.id()),
        CommandId::CloseSavedProjects => Request::CloseSaved,
        _ => return None,
    })
}

/// What the Open picker offers, the first filter being all of them.
pub const OPEN_EXTENSIONS: [&str; 10] = ["styk", "stykmov", "stkz", "piv", "stk", "json", "nodes", "nodemc", "stknds", "zip"];

enum Pending { Open, Save(PromptId), Audio { owner: (crate::identity::DocumentId, u64), track: Option<String>, start: Option<f64> } }
#[derive(Default)]
pub struct Pickers { serial: u64, pending: Option<(u64, Pending)> }
pub enum Answer { Document(Request), /// A recording for the timeline's Import audio (`path`: the file chosen), with the track and start it goes to.
    Audio { owner: (crate::identity::DocumentId, u64), path: FileTarget, track: Option<String>, start: Option<f64> }, None }
impl Pickers {
    pub fn pending(&self) -> bool { self.pending.is_some() }
    fn begin(&mut self, pending: Pending, request: Dialog) -> Option<(u64, Dialog)> {
        if self.pending.is_some() { return None; }
        self.serial = self.serial.wrapping_add(1); self.pending = Some((self.serial, pending)); Some((self.serial, request))
    }
    pub fn open(&mut self, presentation: &Presentation) -> Option<(u64, Dialog)> {
        let filters = [
            ("desktop.main.animationAndStickFigures", &OPEN_EXTENSIONS[..]),
            ("desktop.main.stykanimateMovieclip", &["stykmov"]),
            ("desktop.main.stykanimateFigure", &["stkz"]),
            ("desktop.main.pivotAnimation", &["piv"]),
            ("desktop.main.pivotStickFigure", &["stk"]),
            ("desktop.main.stykanimateProject", &["styk", "json"]),
        ].into_iter().map(|(key, extensions)| Filter::new(presentation.text(&Msg::new(key)), extensions)).collect();
        self.begin(Pending::Open, Dialog::Open { title: presentation.text(&Msg::new("desktop.main.openAnimationOrStickFigure")), filters })
    }
    pub fn save(&mut self, prompt: PromptId, presentation: &Presentation, name: String) -> Option<(u64, Dialog)> { self.begin(Pending::Save(prompt), Dialog::Save { title: presentation.text(&Msg::new("common.saveAs")), name, filter: Filter::new(presentation.text(&Msg::new("desktop.main.stykanimateProject")), &["styk"]) }) }
    /// Import audio's picker (`audio-timeline.mjs`: `.wav` and the formats the decoder reads).
    pub fn audio(&mut self, presentation: &Presentation, owner: (crate::identity::DocumentId, u64), track: Option<String>, start: Option<f64>) -> Option<(u64, Dialog)> {
        let filters = vec![Filter::new(presentation.text(&Msg::new("audioTimeline.audio2")), &["wav", "mp3", "m4a", "aac", "flac", "ogg", "opus", "aif", "aiff"])];
        self.begin(Pending::Audio { owner, track, start }, Dialog::Open { title: presentation.text(&Msg::new("audioTimeline.importAudio")), filters })
    }
    pub fn answer(&mut self, id: u64, choice: Option<Choice>) -> Result<Answer, Msg> {
        if self.pending.as_ref().is_none_or(|(serial, _)| *serial != id) { return Ok(Answer::None); }
        let Some((_, pending)) = self.pending.take() else { return Ok(Answer::None); };
        Ok(match (pending, choice) {
            (Pending::Open, Some(Choice::File(Some(target)))) => Answer::Document(Request::OpenFile(target)),
            (Pending::Audio { owner, track, start }, Some(Choice::File(Some(target)))) => Answer::Audio { owner, path: target, track, start },
            (Pending::Save(prompt), choice) => Answer::Document(Request::SaveTarget { prompt, target: match choice { Some(Choice::File(target)) => target, _ => None } }),
            _ => Answer::None,
        })
    }
}

/// The name a file is opened under. A picker that filters by type (Android's) offers the app's own files as any file,
/// and a provider may give a document a name without its extension: when the name's extension is not one the app opens,
/// the content says what the file is (the containers' magic, or JSON text), and that extension is added. Anything else
/// keeps its name, and the engine refuses it with its message.
pub fn openable_name(name: &str, bytes: &[u8]) -> String {
    let extension = name.rfind('.').filter(|dot| *dot > 0).map(|dot| name[dot + 1..].to_ascii_lowercase());
    if extension.is_some_and(|extension| OPEN_EXTENSIONS.contains(&extension.as_str())) {
        return name.to_string();
    }
    let sniffed = match bytes.get(..4) {
        Some(b"STYK") => Some("styk"),
        Some(b"STKZ") => Some("stkz"),
        Some(b"STMV") => Some("stykmov"),
        _ => bytes.iter().find(|byte| !byte.is_ascii_whitespace() && **byte != 0xef && **byte != 0xbb && **byte != 0xbf).filter(|byte| **byte == b'{').map(|_| "json"),
    };
    match sniffed {
        Some(extension) => format!("{name}.{extension}"),
        None => name.to_string(),
    }
}

/// Writes `bytes` to the file a person chose. A path is replaced by the platform atomically (staged, flushed, then
/// committed): a failure leaves what was there. A content address cannot be replaced atomically, so it is written only
/// after the same bytes are in `copy` (a file in the app's own storage: replaced atomically, then read back and compared),
/// and a failure while the provider writes leaves the copy whole. Without a `copy` a content address is refused.
/// Cancellation is observed up to the commit of the content write (`cancel`'s boundary); the copy is the app's own.
pub fn write_out(files: &dyn Files, copy: Option<&FileTarget>, target: &FileTarget, bytes: &[u8], cancel: &Cancel) -> Result<(), FileError> {
    if target.replaceable() {
        return run_future(files.replace(target, bytes, cancel));
    }
    let copy = copy.filter(|copy| copy.replaceable()).ok_or(FileError::Unsupported)?;
    if cancel.is_cancelled() { return Err(FileError::Cancelled); }
    keep_folder(files, copy);
    run_future(files.replace(copy, bytes, &Cancel::new()))?;
    let back = run_future(files.read(copy, bytes.len(), &Cancel::new()))?;
    if &*back != bytes {
        return Err(FileError::Io("the copy kept in the app's storage did not read back as written".into()));
    }
    run_future(files.replace(target, bytes, cancel))
}

/// The folder of `file` and the one above it, made when missing (a file's folder must exist before it is written). A
/// refusal here is left to the write that follows, which says why.
pub fn keep_folder(files: &dyn Files, file: &FileTarget) {
    let Some(folder) = file.path().and_then(std::path::Path::parent) else { return };
    for folder in [folder.parent(), Some(folder)].into_iter().flatten().filter(|folder| !folder.as_os_str().is_empty()) {
        let _ = run_future(files.create_dir_new(&FileTarget::new(folder), &Cancel::new()));
    }
}

/// The copy in `folder` (the app's projects) that backs a provider's document: one per address, under the document's name
/// so a person looking through the app's storage recognises it.
pub fn copy_for(folder: &FileTarget, target: &FileTarget) -> Option<FileTarget> {
    let address = target.address()?;
    // FNV-1a: a stable, short name for the address (not a secret, only distinct).
    let digest = address.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
    let name = styk_services::recovery::display_name(&target.name());
    Some(FileTarget::new(folder.path()?.join(".copies").join(format!("{digest:016x} {name}"))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use styk_services::files::Routed;
    use styk_services::files::fake::{MemoryFiles, MemoryProvider, Op};

    #[test]
    fn a_name_without_an_extension_the_app_opens_is_told_by_its_content() {
        assert_eq!(openable_name("Walk.styk", b"anything"), "Walk.styk");
        assert_eq!(openable_name("Walk", b"STYK\x01\x02"), "Walk.styk");
        assert_eq!(openable_name("Figure", b"STKZ...."), "Figure.stkz");
        assert_eq!(openable_name("Clip", b"STMV...."), "Clip.stykmov");
        assert_eq!(openable_name("Walk (1)", b"\xef\xbb\xbf  {\"version\":5}"), "Walk (1).json");
        assert_eq!(openable_name("photo.png", b"\x89PNG"), "photo.png", "not the app's: the engine refuses it by name");
    }

    #[test]
    fn a_content_address_is_written_only_after_a_kept_copy_reads_back() {
        let local = Arc::new(MemoryFiles::default());
        let provider = Arc::new(MemoryProvider::default());
        let files = Routed::new(local.clone(), provider.clone());
        let folder = FileTarget::new("/app/projects");
        let target = provider.document("Walk.styk", b"before");
        let copy = copy_for(&folder, &target).unwrap();
        assert!(copy.path().unwrap().starts_with("/app/projects/.copies") && copy.name().ends_with(" Walk.styk"));
        write_out(&files, Some(&copy), &target, b"after", &Cancel::new()).unwrap();
        assert_eq!((&*provider.bytes(&target).unwrap(), &*local.get(&copy).unwrap()), (&b"after"[..], &b"after"[..]));
        // No copy: refused, and nothing written.
        assert_eq!(write_out(&files, None, &target, b"lost", &Cancel::new()), Err(FileError::Unsupported));
        assert_eq!(&*provider.bytes(&target).unwrap(), b"after");
        // The copy cannot be written: the provider's document is left alone.
        local.fail_at(Op::Replace, copy.path().unwrap(), FileError::Full);
        assert_eq!(write_out(&files, Some(&copy), &target, b"later", &Cancel::new()), Err(FileError::Full));
        assert_eq!(&*provider.bytes(&target).unwrap(), b"after");
        // The provider breaks off part way: its document is damaged, the copy holds all of it.
        provider.fail_writes_after(Some(2));
        assert!(write_out(&files, Some(&copy), &target, b"broken off", &Cancel::new()).is_err());
        assert_eq!(&*local.get(&copy).unwrap(), b"broken off");
        // A path is the platform's atomic replace, with no copy.
        let path = FileTarget::new("/work/Walk.styk");
        write_out(&files, None, &path, b"local", &Cancel::new()).unwrap();
        assert_eq!(&*local.get(&path).unwrap(), b"local");
    }
}
