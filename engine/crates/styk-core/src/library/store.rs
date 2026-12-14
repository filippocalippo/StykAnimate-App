//! The library store's rules and its read work, run on the panel's lanes (never on the interface thread): today's
//! `desktop/library-store.cjs` (`resolve`, `validName`, `list`, `asset`, `thumbnail`, `beginRead`).
//!
//! Every path the panel names is relative to the injected root, `/`-separated. Nothing here follows a link.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use styk_services::files::{DirEntry, EntryKind, FileError, FileTarget, Files};
use styk_services::worker::run_future;
use styk_services::Cancel;

use super::model::Kind;
use crate::i18n::{Label, Msg};

/// A reserved app-private storage key, never a display label. Ordinary typed names cannot begin
/// with a dot. Only mobile library lanes resolve this exact first path component.
pub const MOBILE_BIN: &str = ".styk-recycle-v1";

/// The asset extensions (`EXTENSIONS`).
pub const EXTENSIONS: [&str; 2] = ["stkz", "stykmov"];
/// The largest asset a read takes (`FileStreams` `maxBytes`).
pub const MAX_ASSET: usize = 256 * 1024 * 1024;
/// A preview sidecar larger than this is not shown (`thumbnail`).
pub const MAX_PREVIEW: usize = 1024 * 1024;
/// The set metadata sidecar is read only under this size.
pub const MAX_METADATA: u64 = 4096;
const PNG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// One listed item, as the store answers it.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub path: Arc<str>,
    pub name: Arc<str>,
    pub kind: Kind,
    pub len: u64,
    pub modified: u64,
}

/// A folder's listing.
#[derive(Clone, Debug, PartialEq)]
pub struct Listing { pub folder: Arc<str>, pub items: Vec<Item> }

/// A store refusal as the status line says it.
pub fn error(key: &'static str) -> Label { Label::Msg(Msg::new(key)) }

fn file_error(failure: FileError) -> Label {
    match failure {
        FileError::NotFound => Label::Plain(Arc::from("ENOENT: no such file or directory")),
        FileError::TooLarge => error("desktop.fileStreams.errors.theFileSizeIsInvalidOrExceedsThe256MBLimit"),
        FileError::Cancelled => error("desktop.fileStreams.errors.theFileTransferWasCancelled"),
        FileError::Unsupported => error("userLibrary.libraryIsAvailableInTheDesktopApp"),
        other => Label::Plain(Arc::from(other.to_string())),
    }
}

/// `validName(value, max)`: 1 to `max` characters, no reserved characters or control characters, no trailing dot or
/// space, no leading dot, no device name. Answers the trimmed name.
pub fn valid_name(value: &str, max: usize) -> Result<String, Label> {
    let refused = || error("desktop.libraryStore.errors.useANameOf1120CharactersWithoutReservedFilenameCharacters");
    let length = value.encode_utf16().count();
    if value.trim().is_empty() || length > max || value.chars().any(|c| "<>:\"/\\|?*".contains(c) || (c as u32) < 0x20)
        || value.ends_with('.') || value.ends_with(' ') || value.starts_with('.') || is_device(value) {
        return Err(refused());
    }
    Ok(value.trim().to_string())
}

/// `/^(con|prn|aux|nul|com[0-9]|lpt[0-9])(?:\.|$)/i`.
fn is_device(value: &str) -> bool {
    let stem = value.split('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || (stem.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")) && stem.as_bytes()[3].is_ascii_digit())
}

/// `resolve(relative)`'s syntax: at most 2000 characters, `/` separators only, never absolute, no `.`, `..`, `:` or
/// control characters, each part a valid name of up to 255 characters. Answers the parts.
pub fn parts(relative: &str) -> Result<Vec<&str>, Label> {
    parts_for(relative, false)
}

pub(super) fn parts_for(relative: &str, mobile: bool) -> Result<Vec<&str>, Label> {
    let invalid = || error("desktop.libraryStore.errors.invalidLibraryPath");
    if relative.encode_utf16().count() > 2000 || relative.contains('\\') || relative.starts_with('/') || Path::new(relative).is_absolute() {
        return Err(invalid());
    }
    let parts: Vec<&str> = relative.split('/').filter(|part| !part.is_empty()).collect();
    for (index, part) in parts.iter().enumerate() {
        if mobile && index == 0 && *part == MOBILE_BIN { continue; }
        if *part == "." || *part == ".." || part.chars().any(|c| c == ':' || (c as u32) < 0x20) { return Err(invalid()); }
        valid_name(part, 255)?;
    }
    Ok(parts)
}

/// The store's root and its file service.
#[derive(Clone)]
pub struct Store {
    root: PathBuf,
    files: Arc<dyn Files>,
    pub(super) mobile: Arc<std::sync::atomic::AtomicBool>,
}

impl Store {
    pub fn new(root: PathBuf, files: Arc<dyn Files>) -> Store { Store { root, files, mobile: Default::default() } }
    fn mobile(&self) -> bool { self.mobile.load(std::sync::atomic::Ordering::Relaxed) }
    pub fn root(&self) -> &Path { &self.root }

    /// `resolve`: the path on disk, refusing a link anywhere along it. `Ok(None)` when a part is missing.
    fn resolve(&self, relative: &str, cancel: &Cancel) -> Result<Option<(PathBuf, DirEntry)>, Label> {
        let parts = parts_for(relative, self.mobile())?;
        let mut current = self.root.clone();
        let mut entry = match run_future(self.files.entry(&FileTarget::new(&current), cancel)).map_err(file_error)? { Some(entry) => entry, None => return Ok(None) };
        for part in parts {
            if entry.kind == EntryKind::Link { break; }
            current.push(part);
            entry = match run_future(self.files.entry(&FileTarget::new(&current), cancel)).map_err(file_error)? { Some(entry) => entry, None => return Ok(None) };
        }
        if entry.kind == EntryKind::Link { return Err(error("desktop.libraryStore.errors.linkedFoldersAndFilesAreNotSupportedInTheLibrary")); }
        Ok(Some((current, entry)))
    }

    /// `init`: the root and any missing parent of it, created (never anything else); a link in its place is refused.
    pub fn ensure_root(&self, cancel: &Cancel) -> Result<(), Label> {
        let mut missing = Vec::new();
        let mut current = Some(self.root.as_path());
        while let Some(path) = current {
            match run_future(self.files.entry(&FileTarget::new(path), cancel)).map_err(file_error)? {
                Some(entry) if entry.kind == EntryKind::Folder => break,
                Some(_) => return Err(error("desktop.libraryStore.errors.linkedFoldersAndFilesAreNotSupportedInTheLibrary")),
                None => { missing.push(path.to_path_buf()); current = path.parent().filter(|parent| !parent.as_os_str().is_empty()); }
            }
        }
        for path in missing.iter().rev() {
            match run_future(self.files.create_dir_new(&FileTarget::new(path), cancel)) {
                Ok(()) | Err(FileError::Exists) => {}
                Err(failure) => return Err(file_error(failure)),
            }
        }
        Ok(())
    }

    /// `list(relative)`: folders first, then names in natural order; dotfiles, links and other files hidden; a figure with
    /// a `{kind: "set"}` sidecar under 4 KiB is a set. A folder that vanished lists the root instead (`ENOENT`).
    pub fn list(&self, folder: &str, maximum: usize, cancel: &Cancel) -> Result<Listing, Label> {
        if folder.is_empty() { self.ensure_root(cancel)?; }
        let (path, entry) = match self.resolve(folder, cancel)? {
            Some(found) => found,
            None if !folder.is_empty() => return self.list("", maximum, cancel),
            None => return Ok(Listing { folder: Arc::from(""), items: Vec::new() }),
        };
        if entry.kind != EntryKind::Folder { return Err(error("desktop.libraryStore.errors.chooseALibraryFolder")); }
        let entries = match run_future(self.files.list(&FileTarget::new(&path), maximum, cancel)) {
            Ok(entries) => entries,
            Err(FileError::NotFound) if !folder.is_empty() => return self.list("", maximum, cancel),
            Err(error) => return Err(file_error(error)),
        };
        let prefix = parts_for(folder, self.mobile())?.join("/");
        let relative = |name: &str| -> Arc<str> { if prefix.is_empty() { Arc::from(name) } else { Arc::from(format!("{prefix}/{name}")) } };
        let mut items = Vec::new();
        for entry in &entries {
            let bin = prefix.is_empty() && entry.name == MOBILE_BIN && entry.kind == EntryKind::Folder && self.mobile();
            if (entry.name.starts_with('.') && !bin) || entry.kind == EntryKind::Link { continue; }
            if cancel.is_cancelled() { return Err(file_error(FileError::Cancelled)); }
            let kind = match entry.kind {
                EntryKind::Folder => Kind::Folder,
                EntryKind::File => match extension(&entry.name) {
                    Some("stykmov") => Kind::Movieclip,
                    Some("stkz") => if self.is_set(&path, entry, &entries, cancel) { Kind::Set } else { Kind::Figure },
                    _ => continue,
                },
                _ => continue,
            };
            let name = if kind == Kind::Folder { entry.name.clone() } else { entry.name[..entry.name.len() - extension(&entry.name).map_or(0, |e| e.len() + 1)].to_string() };
            items.push(Item { path: relative(&entry.name), name: Arc::from(name), kind, len: entry.len, modified: entry.modified });
        }
        items.sort_by(|a, b| (b.kind == Kind::Folder).cmp(&(a.kind == Kind::Folder)).then_with(|| natural(&a.name, &b.name)));
        Ok(Listing { folder: Arc::from(prefix.as_str()), items })
    }

    fn is_set(&self, folder: &Path, asset: &DirEntry, entries: &[DirEntry], cancel: &Cancel) -> bool {
        let sidecar = format!("{}.json", asset.name);
        let Some(meta) = entries.iter().find(|entry| entry.name == sidecar && entry.kind == EntryKind::File && entry.len < MAX_METADATA) else { return false };
        let Ok(bytes) = run_future(self.files.read(&FileTarget::new(folder.join(&meta.name)), MAX_METADATA as usize, cancel)) else { return false };
        styk_doc::json::parse(&bytes).ok().and_then(|value| value.get("kind").and_then(styk_doc::Value::as_str).map(|kind| kind == "set")).unwrap_or(false)
    }

    /// `asset(relative)` then a bounded read: refuses what is not a saved figure or movieclip, and a file whose size
    /// changed while it was read (`theLibraryFileChangedWhileReading`).
    pub fn read_asset(&self, relative: &str, cancel: &Cancel) -> Result<Arc<[u8]>, Label> {
        let not_asset = || error("desktop.libraryStore.errors.chooseASavedFigureOrMovieclip");
        let Some((path, entry)) = self.resolve(relative, cancel)? else { return Err(file_error(FileError::NotFound)) };
        if entry.kind != EntryKind::File || !extension(&entry.name).is_some_and(|e| EXTENSIONS.contains(&e)) { return Err(not_asset()); }
        let bytes = run_future(self.files.read(&FileTarget::new(&path), MAX_ASSET, cancel)).map_err(file_error)?;
        if bytes.len() as u64 != entry.len { return Err(error("errors.libraryFiles.theLibraryFileChangedWhileReading")); }
        Ok(bytes)
    }

    /// `thumbnail(relative)`: the PNG sidecar's bytes, or `None` when it is missing, larger than 1 MiB or not a PNG.
    pub fn read_preview(&self, relative: &str, cancel: &Cancel) -> Result<Option<Arc<[u8]>>, Label> {
        let sidecar = format!("{relative}.png");
        let Some((path, entry)) = self.resolve(&sidecar, cancel)? else { return Ok(None) };
        if entry.kind != EntryKind::File || entry.len > MAX_PREVIEW as u64 { return Ok(None); }
        let bytes = match run_future(self.files.read(&FileTarget::new(&path), MAX_PREVIEW, cancel)) {
            Ok(bytes) => bytes,
            Err(FileError::Cancelled) => return Err(file_error(FileError::Cancelled)),
            Err(_) => return Ok(None),
        };
        Ok((bytes.len() >= 8 && bytes[..8] == PNG).then_some(bytes))
    }
}

/// `safeName(value)`: a display name made safe for a file name (Add selection's name).
pub fn safe_name(value: &str, untitled: &str) -> String {
    let replaced: String = value.chars().map(|c| if "<>:\"/\\|?*".contains(c) || (c as u32) < 0x20 { '-' } else { c }).collect();
    let trimmed = replaced.trim_start_matches('.').trim_end_matches(['.', ' ']);
    let units: Vec<u16> = trimmed.encode_utf16().take(110).collect();
    let mut name = String::from_utf16_lossy(&units).trim().to_string();
    if name.is_empty() { name = untitled.to_string(); }
    if is_device(&name) { name = format!("Asset {name}"); }
    name
}

/// What a write answers: the item's new store path, and a warning (a cleanup that failed after the commit, or a
/// rollback that could not finish) the status line shows with it.
#[derive(Clone, Debug, PartialEq)]
pub struct Wrote { pub path: Option<Arc<str>>, pub warning: Option<Label> }

fn joined(a: &Label, b: &Label) -> Label {
    let text = |label: &Label| match label { Label::Plain(text) => text.to_string(), Label::Msg(msg) => msg.key.to_string() };
    Label::Plain(Arc::from(format!("{}; {}", text(a), text(b))))
}

impl Store {
    fn relative(&self, path: &Path) -> Arc<str> {
        let parts: Vec<String> = path.strip_prefix(&self.root).map(|rest| rest.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        Arc::from(parts.join("/"))
    }
    fn folder_path(&self, folder: &str, cancel: &Cancel) -> Result<PathBuf, Label> {
        if folder.is_empty() { self.ensure_root(cancel)?; }
        match self.resolve(folder, cancel)? {
            Some((path, entry)) if entry.kind == EntryKind::Folder => Ok(path),
            _ => Err(error("desktop.libraryStore.errors.chooseALibraryFolder")),
        }
    }
    /// `available(folder, name, suffix, unique)`: a name nothing in `folder` takes (case-insensitively), its sidecars
    /// included for an asset; `unique` adds " (2)", " (3)"... instead of refusing.
    fn available(&self, folder: &Path, name: &str, suffix: &str, unique: bool, cancel: &Cancel) -> Result<PathBuf, Label> {
        let taken: std::collections::HashSet<String> = run_future(self.files.list(&FileTarget::new(folder), super::MAX_ENTRIES, cancel)).map_err(file_error)?
            .into_iter().map(|entry| entry.name.to_lowercase()).collect();
        let free = |candidate: &str| !taken.contains(&candidate.to_lowercase()) && (suffix.is_empty() || ["png", "json"].iter().all(|ext| !taken.contains(&format!("{candidate}.{ext}").to_lowercase())));
        let mut candidate = format!("{name}{suffix}");
        let mut index = 2u64;
        while !free(&candidate) {
            if !unique { return Err(error("desktop.libraryStore.errors.anItemWithThisNameAlreadyExists")); }
            candidate = format!("{name} ({index}){suffix}");
            index += 1;
        }
        Ok(folder.join(candidate))
    }

    /// `createFolder`: commits at the folder's creation; nothing follows.
    pub fn create_folder(&self, folder: &str, name: &str, cancel: &Cancel) -> Result<Wrote, Label> {
        let parent = self.folder_path(folder, cancel)?;
        let target = self.available(&parent, &valid_name(name, super::MAX_NAME)?, "", false, cancel)?;
        run_future(self.files.create_dir_new(&FileTarget::new(&target), cancel)).map_err(|failure| match failure {
            FileError::Exists => error("desktop.libraryStore.errors.anItemWithThisNameAlreadyExists"),
            other => file_error(other),
        })?;
        Ok(Wrote { path: Some(self.relative(&target)), warning: None })
    }

    /// `change`: rename (`name`) or move (`folder`). An asset moves first, then its `.png`, then its `.json`; a sidecar
    /// that fails moves the moved sidecars back in reverse, then the asset. A rollback that fails is reported with the
    /// first failure; nothing is retried and the next listing shows the real state. A folder moves in one step.
    pub fn change(&self, relative: &str, name: Option<&str>, folder: Option<&str>, cancel: &Cancel) -> Result<Wrote, Label> {
        self.change_to(relative, name, folder, false, cancel)
    }

    /// Paged mobile clients have no system bin. Reuse the store's checked, no-replace move,
    /// including sidecars and rollback. Neither repeated removals nor restore can overwrite a name.
    pub(super) fn mobile_bin(&self, relative: &str, restore: bool, cancel: &Cancel) -> Result<Wrote, Label> {
        let path = parts_for(relative, self.mobile())?;
        let in_bin = path.first().is_some_and(|part| *part == MOBILE_BIN);
        if !self.mobile() || path.is_empty() || in_bin != restore || (restore && path.len() != 2) {
            return Err(error("desktop.libraryStore.errors.invalidLibraryPath"));
        }
        if !restore && self.resolve(MOBILE_BIN, cancel)?.is_none() {
            let target = FileTarget::new(self.root.join(MOBILE_BIN));
            run_future(self.files.create_dir_new(&target, cancel)).map_err(file_error)?;
        }
        self.change_to(relative, None, Some(if restore { "" } else { MOBILE_BIN }), true, cancel)
    }

    fn change_to(&self, relative: &str, name: Option<&str>, folder: Option<&str>, unique: bool, cancel: &Cancel) -> Result<Wrote, Label> {
        if relative.is_empty() || relative == MOBILE_BIN { return Err(error("desktop.libraryStore.errors.theLibraryRootCannotBeMovedOrRenamed")); }
        let Some((source, entry)) = self.resolve(relative, cancel)? else { return Err(file_error(FileError::NotFound)) };
        let is_folder = entry.kind == EntryKind::Folder;
        if !is_folder && (entry.kind != EntryKind::File || !extension(&entry.name).is_some_and(|e| EXTENSIONS.contains(&e))) { return Err(error("desktop.libraryStore.errors.chooseASavedFigureOrMovieclip")); }
        let parent = match folder { Some(folder) => self.folder_path(folder, cancel)?, None => source.parent().map(Path::to_path_buf).unwrap_or_else(|| self.root.clone()) };
        if is_folder && parent.starts_with(&source) { return Err(error("desktop.libraryStore.errors.aFolderCannotBeMovedIntoItself")); }
        let ext = if is_folder { String::new() } else { format!(".{}", entry.name.rsplit_once('.').map_or("", |(_, e)| e)) };
        let current_stem = &entry.name[..entry.name.len() - ext.len()];
        let stem = match name { Some(name) => valid_name(name, super::MAX_NAME)?, None => current_stem.to_string() };
        if Some(parent.as_path()) == source.parent() && format!("{stem}{ext}") == entry.name { return Ok(Wrote { path: Some(Arc::from(relative)), warning: None }); }
        let desired = parent.join(format!("{stem}{ext}"));
        let destination = if desired.to_string_lossy().to_lowercase() == source.to_string_lossy().to_lowercase() { desired } else { self.available(&parent, &stem, &ext, unique, cancel)? };
        let moved = |from: &Path, to: &Path| run_future(self.files.move_new(&FileTarget::new(from), &FileTarget::new(to), cancel));
        moved(&source, &destination).map_err(|failure| match failure {
            FileError::Exists => error("desktop.libraryStore.errors.anItemWithThisNameAlreadyExists"),
            other => file_error(other),
        })?;
        if !is_folder {
            let mut done: Vec<&str> = Vec::new();
            for sidecar in ["png", "json"] {
                let (from, to) = (PathBuf::from(format!("{}.{sidecar}", source.display())), PathBuf::from(format!("{}.{sidecar}", destination.display())));
                let present = run_future(self.files.entry(&FileTarget::new(&from), cancel)).ok().flatten().is_some_and(|e| e.kind == EntryKind::File);
                if !present { continue; }
                if let Err(failure) = moved(&from, &to) {
                    let first = file_error(failure);
                    // Roll back in reverse: the sidecars moved, then the asset. Never past a step that fails.
                    let never = Cancel::new();
                    let back = |from: &Path, to: &Path| run_future(self.files.move_new(&FileTarget::new(from), &FileTarget::new(to), &never));
                    for sidecar in done.iter().rev() {
                        if let Err(again) = back(&PathBuf::from(format!("{}.{sidecar}", destination.display())), &PathBuf::from(format!("{}.{sidecar}", source.display()))) { return Err(joined(&first, &file_error(again))); }
                    }
                    if let Err(again) = back(&destination, &source) { return Err(joined(&first, &file_error(again))); }
                    return Err(first);
                }
                done.push(sidecar);
            }
        }
        Ok(Wrote { path: Some(self.relative(&destination)), warning: None })
    }

    /// `trash`: the asset goes to the Recycle Bin first, then its `.png`, then its `.json`. A sidecar that fails is
    /// reported (the asset is already in the bin; nothing is taken back, nothing is deleted permanently). A folder goes in
    /// one step.
    pub fn trash(&self, relative: &str, cancel: &Cancel) -> Result<Wrote, Label> {
        if relative.is_empty() { return Err(error("desktop.libraryStore.errors.theLibraryRootCannotBeRemoved")); }
        let Some((target, entry)) = self.resolve(relative, cancel)? else { return Err(file_error(FileError::NotFound)) };
        let is_folder = entry.kind == EntryKind::Folder;
        if !is_folder && (entry.kind != EntryKind::File || !extension(&entry.name).is_some_and(|e| EXTENSIONS.contains(&e))) { return Err(error("desktop.libraryStore.errors.chooseASavedFigureOrMovieclip")); }
        run_future(self.files.recycle(&FileTarget::new(&target), cancel)).map_err(file_error)?;
        if !is_folder {
            for sidecar in ["png", "json"] {
                let path = PathBuf::from(format!("{}.{sidecar}", target.display()));
                let present = run_future(self.files.entry(&FileTarget::new(&path), &Cancel::new())).ok().flatten().is_some_and(|e| e.kind == EntryKind::File);
                if present && let Err(failure) = run_future(self.files.recycle(&FileTarget::new(&path), &Cancel::new())) { return Err(file_error(failure)); }
            }
        }
        Ok(Wrote { path: None, warning: None })
    }

    /// `beginSave` + `finish`: `<name>.png` and `<name>.json` are created exclusively, then the asset's exclusive
    /// create commits. Before that commit a failure removes the sidecars this save created (a removal that fails is
    /// reported with it); a clash with a name taken meanwhile is refused (`thisNameWasTakenWhileSavingTryAgain`).
    #[allow(clippy::too_many_arguments)]
    pub fn save(&self, folder: &str, name: &str, ext: &str, kind: &str, bytes: &[u8], png: &[u8], cancel: &Cancel) -> Result<Wrote, Label> {
        if !EXTENSIONS.contains(&ext) { return Err(error("desktop.libraryStore.errors.unsupportedLibraryFormat")); }
        if png.len() < 8 || png[..8] != PNG { return Err(error("desktop.libraryStore.errors.invalidPNGThumbnail")); }
        let parent = self.folder_path(folder, cancel)?;
        let destination = self.available(&parent, &valid_name(name, super::MAX_NAME)?, &format!(".{ext}"), true, cancel)?;
        let side = |sidecar: &str| FileTarget::new(PathBuf::from(format!("{}.{sidecar}", destination.display())));
        let taken = |failure: FileError| match failure { FileError::Exists => error("desktop.libraryStore.errors.thisNameWasTakenWhileSavingTryAgain"), other => file_error(other) };
        let mut created = Vec::new();
        let result = (|| {
            run_future(self.files.create_new(&side("png"), png, &Cancel::new())).map_err(taken)?;
            created.push(side("png"));
            let metadata = format!(r#"{{"version":1,"kind":"{kind}"}}"#);
            run_future(self.files.create_new(&side("json"), metadata.as_bytes(), &Cancel::new())).map_err(taken)?;
            created.push(side("json"));
            // The commit: the asset itself, never over anything.
            run_future(self.files.create_new(&FileTarget::new(&destination), bytes, cancel)).map_err(taken)
        })();
        match result {
            Ok(()) => Ok(Wrote { path: Some(self.relative(&destination)), warning: None }),
            Err(first) => {
                for target in created.iter().rev() {
                    if let Err(again) = run_future(self.files.remove_own(target)) { return Err(joined(&first, &file_error(again))); }
                }
                Err(first)
            }
        }
    }

    /// `cacheThumbnail`: a generated preview kept beside an asset that still has the write stamp it was drawn from;
    /// an existing sidecar is kept. A set's metadata follows; its failure changes nothing that was committed.
    pub fn cache_preview(&self, relative: &str, modified: u64, png: &[u8], set: bool, cancel: &Cancel) -> Result<bool, Label> {
        if png.len() < 8 || png[..8] != PNG { return Err(error("desktop.libraryStore.errors.invalidPNGThumbnail")); }
        let Some((target, entry)) = self.resolve(relative, cancel)? else { return Ok(false) };
        if entry.kind != EntryKind::File || entry.modified != modified { return Ok(false); }
        let side = |sidecar: &str| FileTarget::new(PathBuf::from(format!("{}.{sidecar}", target.display())));
        match run_future(self.files.create_new(&side("png"), png, cancel)) { Ok(()) | Err(FileError::Exists) => {}, Err(failure) => return Err(file_error(failure)) }
        if set { let _ = run_future(self.files.create_new(&side("json"), br#"{"version":1,"kind":"set"}"#, &Cancel::new())); }
        Ok(true)
    }

    /// The folder on disk Show in folder opens.
    pub fn folder_on_disk(&self, folder: &str, cancel: &Cancel) -> Result<PathBuf, Label> { self.folder_path(folder, cancel) }
}

/// The lower-case extension of an asset name.
pub fn extension(name: &str) -> Option<&str> {
    let (_, extension) = name.rsplit_once('.')?;
    EXTENSIONS.iter().copied().find(|known| known.eq_ignore_ascii_case(extension))
}

/// `a.localeCompare(b, undefined, {numeric: true})` for file names: runs of digits compare by value, other text
/// case-insensitively first, then by case, then the shorter run first.
pub fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    fn runs(text: &str) -> Vec<(bool, String)> {
        let mut runs: Vec<(bool, String)> = Vec::new();
        for c in text.chars() {
            let digit = c.is_ascii_digit();
            match runs.last_mut() { Some((d, run)) if *d == digit => run.push(c), _ => runs.push((digit, c.to_string())) }
        }
        runs
    }
    let (left, right) = (runs(a), runs(b));
    for ((ld, l), (rd, r)) in left.iter().zip(&right) {
        let order = match (ld, rd) {
            (true, true) => {
                let (l, r) = (l.trim_start_matches('0'), r.trim_start_matches('0'));
                l.len().cmp(&r.len()).then_with(|| l.cmp(r))
            }
            _ => l.to_lowercase().cmp(&r.to_lowercase()),
        };
        if order != Ordering::Equal { return order; }
    }
    left.len().cmp(&right.len()).then_with(|| a.to_lowercase().cmp(&b.to_lowercase())).then_with(|| b.cmp(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_valid_name() {
        assert_eq!(valid_name(" Hero", 120).unwrap(), "Hero");
        for bad in ["", "   ", "a/b", "a:b", "dot.", "space ", ".hidden", "CON", "com1.txt", "lpt9", "a\u{1}"] { assert!(valid_name(bad, 120).is_err(), "{bad:?}"); }
        assert!(valid_name("console", 120).is_ok(), "only device names, not their prefixes");
        assert!(valid_name(&"x".repeat(121), 120).is_err());
    }

    #[test]
    fn paths_refuse_escapes() {
        assert_eq!(parts("a/b").unwrap(), ["a", "b"]);
        assert!(parts("").unwrap().is_empty());
        for bad in ["../x", "a/./b", "a\\b", "/abs", "C:/x", "a/b:c"] { assert!(parts(bad).is_err(), "{bad}"); }
    }

    #[test]
    fn natural_order_counts_digits() {
        let mut names = vec!["Item 10", "item 2", "Item 1", "Alpha", "beta"];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(names, ["Alpha", "beta", "Item 1", "item 2", "Item 10"]);
    }
}
