//! The projects Home lists, and how the person arranged them: pins and folders (`desktop/project-library.cjs`).
//!
//! A project is an animation that was opened or saved (`.styk`, `.piv`, `.json`, `.stknds`). The list remembers where
//! it is (an absolute path, or a provider's content address with the name the provider gave it), when it was last opened,
//! its counts and whether it has a picture. A folder is a label on Home: nothing here
//! moves, renames or deletes a file, and removing a project from the list leaves its file alone. Unpinned projects
//! beyond [`MAX_PROJECTS`] leave oldest first; a pinned project stays until it is unpinned or removed.
//!
//! This is the pure model and today's file format (`projects.json`, version 1). The host reads and writes the file on a
//! worker and asks the file system what is missing; nothing here touches a disk.

use styk_doc::{Obj, Value, json};
use styk_services::files::FileTarget;

/// The most projects the list keeps.
pub const MAX_PROJECTS: usize = 200;
/// The most folders.
pub const MAX_FOLDERS: usize = 48;
/// The longest folder name, in characters.
pub const MAX_FOLDER_NAME: usize = 60;
/// The largest list file read or written.
pub const MAX_LIBRARY_BYTES: usize = 1024 * 1024;
/// The extensions of the files that are projects.
pub const EXTENSIONS: [&str; 4] = ["styk", "piv", "json", "stknds"];

/// What a project shows about itself: counts and sizes, never content.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub frames: u32,
    pub fps: f64,
    pub width: u32,
    pub height: u32,
}

/// One listed project.
#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    /// An opaque id (a version 4 UUID, as today's).
    pub id: String,
    /// Where the file is: its absolute path, or a provider's content address (`content://…`).
    pub path: String,
    /// The display name of a provider's document (an address has no file name of its own); `None` for a path.
    pub name: Option<String>,
    pub pinned: bool,
    /// The folder it is filed under, or empty.
    pub folder: String,
    /// When it was last opened or saved, in milliseconds since the Unix epoch.
    pub opened_at: f64,
    pub stats: Option<Stats>,
    /// Whether a picture is stored for it (`previews/<id>.png`).
    pub preview: bool,
}

impl Project {
    /// The file's name without its extension: what Home shows.
    pub fn name(&self) -> &str {
        let file = self.file_name();
        file.rfind('.').map_or(file, |dot| &file[..dot])
    }

    /// The file's name.
    pub fn file_name(&self) -> &str {
        match &self.name {
            Some(name) => name,
            None => self.path.rsplit(['/', '\\']).next().unwrap_or(&self.path),
        }
    }

    /// The folder the file is in (none for a provider's document).
    pub fn directory(&self) -> &str {
        if self.name.is_some() {
            return "";
        }
        let file = self.file_name().len();
        self.path[..self.path.len() - file].trim_end_matches(['/', '\\'])
    }

    /// The file, as the platform opens it.
    pub fn target(&self) -> FileTarget {
        FileTarget::from_key(&self.path, self.name.as_deref())
    }

    /// The extension, lower case, without its dot.
    pub fn extension(&self) -> String {
        let file = self.file_name();
        file.rfind('.').map(|dot| file[dot + 1..].to_ascii_lowercase()).unwrap_or_default()
    }
}

/// Why a change to the list was refused: a catalogue key of today's messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NoLongerListed,
    FolderGone,
    FolderNeedsName,
    TooManyFolders,
    FolderExists,
    Full,
}

impl Refusal {
    pub fn message_key(self) -> &'static str {
        match self {
            Refusal::NoLongerListed => "desktop.projectLibrary.errors.thisProjectIsNoLongerInTheList",
            Refusal::FolderGone => "desktop.projectLibrary.errors.thisFolderNoLongerExists",
            Refusal::FolderNeedsName => "desktop.projectLibrary.errors.giveTheFolderAName",
            Refusal::TooManyFolders => "desktop.projectLibrary.errors.thereCanBeAtMostFolders",
            Refusal::FolderExists => "desktop.projectLibrary.errors.aFolderNamedValueAlreadyExists",
            Refusal::Full => "desktop.projectLibrary.errors.theProjectListIsFull",
        }
    }
}

/// The list and the folders.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Library {
    pub projects: Vec<Project>,
    pub folders: Vec<String>,
}

/// Whether `path` names a file that can be a project: absolute, with one of [`EXTENSIONS`].
pub fn project_path(path: &str) -> bool {
    let absolute = path.starts_with('/') || path.starts_with("\\\\") || (path.len() > 2 && path.as_bytes()[1] == b':' && matches!(path.as_bytes()[2], b'\\' | b'/'));
    let extension = path.rsplit(['/', '\\']).next().and_then(|file| file.rfind('.').map(|dot| file[dot + 1..].to_ascii_lowercase()));
    absolute && !path.contains('\0') && path.len() <= 32767 && extension.is_some_and(|extension| EXTENSIONS.contains(&extension.as_str()))
}

/// Whether `key` names a file that can be listed: an absolute path with one of [`EXTENSIONS`], or a content address
/// whose display name `name` has one of them (the app's files have no registered type, so the name says what it is).
pub fn listable(key: &str, name: Option<&str>) -> bool {
    if !FileTarget::is_address(key) {
        return project_path(key);
    }
    let name = FileTarget::from_key(key, name).name();
    let extension = name.rfind('.').map(|dot| name[dot + 1..].to_ascii_lowercase());
    !key.contains('\0') && key.len() <= 32767 && extension.is_some_and(|extension| EXTENSIONS.contains(&extension.as_str()))
}

/// Two entries name the same file: Windows compares paths without case and with either slash; an address is itself.
pub fn same_path(a: &str, b: &str) -> bool {
    if FileTarget::is_address(a) || FileTarget::is_address(b) {
        return a == b;
    }
    key(a) == key(b)
}

fn key(path: &str) -> String {
    let path = path.replace('/', "\\");
    if cfg!(windows) { path.to_lowercase() } else { path }
}

/// A folder's name as it is kept: no control characters, single spaces, trimmed, at most [`MAX_FOLDER_NAME`].
pub fn clean_folder(name: &str) -> String {
    let spaced: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_FOLDER_NAME).collect()
}

fn folder_key(name: &str) -> String {
    name.to_lowercase()
}

fn uuid_shape(id: &str) -> bool {
    let bytes = id.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(index, byte)| if matches!(index, 8 | 13 | 18 | 23) { *byte == b'-' } else { byte.is_ascii_hexdigit() })
        && bytes[14] == b'4'
        && matches!(bytes[19].to_ascii_lowercase(), b'8' | b'9' | b'a' | b'b')
}

/// A fresh version 4 UUID from `entropy` (any 128 random bits).
pub fn new_id(entropy: u128) -> String {
    let mut bits = entropy;
    bits = (bits & !(0xf << 76)) | (0x4 << 76);
    bits = (bits & !(0x3 << 62)) | (0x2 << 62);
    let hex = format!("{bits:032x}");
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

fn whole(value: Option<f64>, min: f64, max: f64) -> Option<u32> {
    value.filter(|value| value.is_finite()).map(|value| value.round().clamp(min, max) as u32)
}

fn clean_stats(value: Option<&Value>) -> Option<Stats> {
    let value = value?.as_obj()?;
    let number = |key: &str| value.get(key).and_then(Value::as_f64);
    let fps = number("fps").filter(|fps| fps.is_finite()).map(|fps| ((fps * 100.0).round() / 100.0).clamp(0.01, 1000.0))?;
    Some(Stats { frames: whole(number("frames"), 0.0, 10_000_000.0)?, fps, width: whole(number("width"), 1.0, 100_000.0)?, height: whole(number("height"), 1.0, 100_000.0)? })
}

impl Library {
    /// Reads today's file. A damaged list loses what cannot be read and keeps the rest: pins and folders are the
    /// person's work.
    pub fn parse(bytes: &[u8]) -> Library {
        if bytes.len() > MAX_LIBRARY_BYTES {
            return Library::default();
        }
        let Ok(value) = json::parse(bytes) else { return Library::default() };
        if value.get("version").and_then(Value::as_f64) != Some(1.0) {
            return Library::default();
        }
        let mut library = Library::default();
        for raw in value.get("folders").and_then(Value::as_arr).unwrap_or(&[]).iter().take(MAX_FOLDERS) {
            let name = clean_folder(raw.as_str().unwrap_or(""));
            if !name.is_empty() && !library.folders.iter().any(|folder| folder_key(folder) == folder_key(&name)) {
                library.folders.push(name);
            }
        }
        for item in value.get("projects").and_then(Value::as_arr).unwrap_or(&[]) {
            let (Some(id), Some(path)) = (item.get("id").and_then(Value::as_str), item.get("path").and_then(Value::as_str)) else { continue };
            let name = item.get("name").and_then(Value::as_str).filter(|_| FileTarget::is_address(path)).map(str::to_string);
            if !uuid_shape(id) || !listable(path, name.as_deref()) || library.projects.iter().any(|p| p.id == id || same_path(&p.path, path)) {
                continue;
            }
            let folder = clean_folder(item.get("folder").and_then(Value::as_str).unwrap_or(""));
            let folder = library.folders.iter().find(|name| folder_key(name) == folder_key(&folder)).cloned().unwrap_or_default();
            library.projects.push(Project {
                id: id.to_string(),
                path: path.to_string(),
                name,
                pinned: item.get("pinned").and_then(Value::as_bool) == Some(true),
                folder,
                opened_at: item.get("openedAt").and_then(Value::as_f64).filter(|t| t.is_finite()).unwrap_or(0.0),
                stats: clean_stats(item.get("stats")),
                preview: item.get("preview").and_then(Value::as_bool) == Some(true),
            });
        }
        library.projects.truncate(MAX_PROJECTS);
        library
    }

    /// Today's file: `{"version":1,"folders":[…],"projects":[…]}`.
    pub fn encode(&self) -> Result<Vec<u8>, Refusal> {
        let projects = self
            .projects
            .iter()
            .map(|project| {
                let mut item = Obj::new();
                item.set("id", Value::str(&project.id));
                item.set("path", Value::str(&project.path));
                if let Some(name) = &project.name {
                    item.set("name", Value::str(name));
                }
                item.set("pinned", Value::Bool(project.pinned));
                item.set("folder", Value::str(&project.folder));
                item.set("openedAt", Value::Num(project.opened_at));
                item.set(
                    "stats",
                    project.stats.map_or(Value::Null, |stats| {
                        let mut obj = Obj::new();
                        obj.set("frames", Value::Num(f64::from(stats.frames)));
                        obj.set("fps", Value::Num(stats.fps));
                        obj.set("width", Value::Num(f64::from(stats.width)));
                        obj.set("height", Value::Num(f64::from(stats.height)));
                        Value::object(obj)
                    }),
                );
                item.set("preview", Value::Bool(project.preview));
                Value::object(item)
            })
            .collect();
        let mut root = Obj::new();
        root.set("version", Value::Num(1.0));
        root.set("folders", Value::array(self.folders.iter().map(|name| Value::str(name)).collect()));
        root.set("projects", Value::array(projects));
        let mut out = Vec::new();
        json::write(&Value::object(root), &mut out);
        if out.len() > MAX_LIBRARY_BYTES { Err(Refusal::Full) } else { Ok(out) }
    }

    /// Newest first; the unpinned ones beyond the limit leave. Returns the ids that left (their pictures go too).
    fn publish(&mut self, mut projects: Vec<Project>) -> Vec<String> {
        projects.sort_by(|a, b| b.opened_at.total_cmp(&a.opened_at));
        let room = MAX_PROJECTS.saturating_sub(projects.iter().filter(|p| p.pinned).count());
        let mut unpinned = 0;
        let mut dropped = Vec::new();
        self.projects = projects
            .into_iter()
            .filter(|project| {
                let keep = project.pinned || {
                    unpinned += 1;
                    unpinned <= room
                };
                if !keep {
                    dropped.push(project.id.clone());
                }
                keep
            })
            .collect();
        dropped
    }

    /// A project was opened or saved in `target` at `now`: it leads the list. Returns the project and the ids that left,
    /// or `None` for a file that is not a project.
    pub fn remember(&mut self, target: &FileTarget, now: f64, entropy: u128) -> Option<(Project, Vec<String>)> {
        let (key, name) = (target.key(), target.address().map(|_| target.name()));
        let path = key.as_str();
        if !listable(path, name.as_deref()) {
            return None;
        }
        let previous = self.projects.iter().position(|p| same_path(&p.path, path)).map(|index| self.projects.remove(index));
        let project = Project {
            id: previous.as_ref().map_or_else(|| new_id(entropy), |p| p.id.clone()),
            path: path.to_string(),
            name,
            pinned: previous.as_ref().is_some_and(|p| p.pinned),
            folder: previous.as_ref().map(|p| p.folder.clone()).unwrap_or_default(),
            opened_at: now,
            stats: previous.as_ref().and_then(|p| p.stats),
            preview: previous.as_ref().is_some_and(|p| p.preview),
        };
        let mut projects = vec![project.clone()];
        projects.append(&mut self.projects);
        let dropped = self.publish(projects);
        Some((project, dropped))
    }

    fn index(&self, id: &str) -> Result<usize, Refusal> {
        self.projects.iter().position(|p| p.id == id).ok_or(Refusal::NoLongerListed)
    }

    /// Pins or unpins a project.
    pub fn pin(&mut self, id: &str, pinned: bool) -> Result<(), Refusal> {
        let index = self.index(id)?;
        self.projects[index].pinned = pinned;
        let projects = std::mem::take(&mut self.projects);
        self.publish(projects);
        Ok(())
    }

    /// Files a project under a folder (`""` takes it out).
    pub fn file(&mut self, id: &str, folder: &str) -> Result<(), Refusal> {
        let index = self.index(id)?;
        let name = clean_folder(folder);
        let folder = if name.is_empty() { String::new() } else { self.folders.iter().find(|f| folder_key(f) == folder_key(&name)).cloned().ok_or(Refusal::FolderGone)? };
        self.projects[index].folder = folder;
        Ok(())
    }

    /// Takes a project off the list; its file stays where it is.
    pub fn remove(&mut self, id: &str) -> Result<Project, Refusal> {
        let index = self.index(id)?;
        Ok(self.projects.remove(index))
    }

    /// The picture and counts of the project at `path`. A project that is not listed is ignored.
    pub fn set_preview(&mut self, path: &str, stats: Option<Stats>, picture: bool) -> Option<String> {
        let project = self.projects.iter_mut().find(|p| same_path(&p.path, path))?;
        if stats.is_some() {
            project.stats = stats;
        }
        project.preview |= picture;
        Some(project.id.clone())
    }

    /// A new folder, or the one of that name that exists.
    pub fn create_folder(&mut self, name: &str) -> Result<String, Refusal> {
        let folder = clean_folder(name);
        if folder.is_empty() {
            return Err(Refusal::FolderNeedsName);
        }
        if let Some(existing) = self.folders.iter().find(|f| folder_key(f) == folder_key(&folder)) {
            return Ok(existing.clone());
        }
        if self.folders.len() >= MAX_FOLDERS {
            return Err(Refusal::TooManyFolders);
        }
        self.folders.push(folder.clone());
        Ok(folder)
    }

    pub fn rename_folder(&mut self, from: &str, to: &str) -> Result<String, Refusal> {
        let current = self.folders.iter().position(|f| folder_key(f) == folder_key(&clean_folder(from))).ok_or(Refusal::FolderGone)?;
        let folder = clean_folder(to);
        if folder.is_empty() {
            return Err(Refusal::FolderNeedsName);
        }
        if self.folders.iter().enumerate().any(|(index, f)| index != current && folder_key(f) == folder_key(&folder)) {
            return Err(Refusal::FolderExists);
        }
        let old = std::mem::replace(&mut self.folders[current], folder.clone());
        for project in &mut self.projects {
            if project.folder == old {
                project.folder = folder.clone();
            }
        }
        Ok(folder)
    }

    /// Deletes the label; its projects stay listed, outside any folder.
    pub fn delete_folder(&mut self, name: &str) -> bool {
        let Some(current) = self.folders.iter().position(|f| folder_key(f) == folder_key(&clean_folder(name))) else { return false };
        let old = self.folders.remove(current);
        for project in &mut self.projects {
            if project.folder == old {
                project.folder.clear();
            }
        }
        true
    }
}

/// How Home orders the list (`homeSort`): pinned projects lead in every order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Opened,
    Name,
    Changed,
}

/// What Home knows of a listed project's file, asked on a worker.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FileFacts {
    pub missing: bool,
    /// Last change, in milliseconds since the Unix epoch.
    pub modified: Option<f64>,
    pub bytes: Option<u64>,
}

fn fold(text: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    text.nfd().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).collect::<String>().to_lowercase()
}

/// Whether a project matches a search: every word in its name or folder, ignoring case and accents.
pub fn matches(project: &Project, query: &str) -> bool {
    let haystack = fold(&format!("{} {}", project.name(), project.folder));
    fold(query).split_whitespace().all(|word| haystack.contains(word))
}

/// The projects Home shows, in order: those that match `query` and are in `folder` (when one is chosen).
pub fn arrange<'a>(library: &'a Library, facts: &dyn Fn(&Project) -> FileFacts, query: &str, folder: Option<&str>, sort: Sort) -> Vec<&'a Project> {
    let mut shown: Vec<&Project> = library.projects.iter().filter(|p| folder.is_none_or(|folder| p.folder == folder) && matches(p, query)).collect();
    shown.sort_by(|a, b| {
        b.pinned.cmp(&a.pinned).then_with(|| match sort {
            Sort::Opened => b.opened_at.total_cmp(&a.opened_at),
            Sort::Name => fold(a.name()).cmp(&fold(b.name())),
            Sort::Changed => facts(b).modified.unwrap_or(0.0).total_cmp(&facts(a).modified.unwrap_or(0.0)),
        })
    });
    shown
}

/// A time relative to `now` in the catalogue's words: the key and its count (`home.time.*`).
pub fn relative_time(then: f64, now: f64) -> (&'static str, u64) {
    let seconds = ((now - then) / 1000.0).max(0.0);
    let minutes = seconds / 60.0;
    let hours = minutes / 60.0;
    let days = hours / 24.0;
    if seconds < 60.0 {
        ("justNow", 0)
    } else if minutes < 60.0 {
        ("minutes", minutes.floor() as u64)
    } else if hours < 24.0 {
        ("hours", hours.floor() as u64)
    } else if days < 30.0 {
        ("days", days.floor() as u64)
    } else if days < 365.0 {
        ("months", (days / 30.0).floor() as u64)
    } else {
        ("years", (days / 365.0).floor() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(name: &str) -> String {
        if cfg!(windows) { format!("C:\\work\\{name}") } else { format!("/work/{name}") }
    }

    fn at(name: &str) -> FileTarget {
        FileTarget::new(path(name))
    }

    #[test]
    fn only_animations_with_absolute_paths_are_projects() {
        assert!(project_path(&path("a.styk")) && project_path(&path("b.PIV")) && project_path(&path("c.stknds")));
        assert!(!project_path("a.styk") && !project_path(&path("figure.stk")) && !project_path(&path("clip.stykmov")));
    }

    #[test]
    fn remember_leads_the_list_keeps_pins_and_folders_and_reuses_the_id() {
        let mut library = Library::default();
        let (first, _) = library.remember(&at("a.styk"), 1.0, 1).unwrap();
        library.remember(&at("b.styk"), 2.0, 2).unwrap();
        library.create_folder("Fights").unwrap();
        library.file(&first.id, "fights").unwrap();
        library.pin(&first.id, true).unwrap();
        let (again, _) = library.remember(&FileTarget::new(path("A.styk").replace("A.styk", "a.styk")), 3.0, 3).unwrap();
        assert_eq!(again.id, first.id);
        assert!(again.pinned);
        assert_eq!(again.folder, "Fights");
        assert_eq!(library.projects[0].id, first.id);
        assert!(uuid_shape(&first.id), "{}", first.id);
    }

    #[test]
    fn unpinned_projects_beyond_the_limit_leave_oldest_first_and_pinned_ones_stay() {
        let mut library = Library::default();
        let (old, _) = library.remember(&at("pinned.styk"), 0.0, 7).unwrap();
        library.pin(&old.id, true).unwrap();
        let mut dropped = Vec::new();
        for index in 0..MAX_PROJECTS + 3 {
            dropped.extend(library.remember(&at(&format!("p{index}.styk")), 10.0 + index as f64, 100 + index as u128).unwrap().1);
        }
        assert_eq!(library.projects.len(), MAX_PROJECTS);
        assert!(library.projects.iter().any(|p| p.id == old.id));
        assert_eq!(dropped.len(), 4);
        assert!(!library.projects.iter().any(|p| p.path == path("p0.styk")));
    }

    #[test]
    fn the_file_round_trips_and_a_damaged_entry_is_dropped_alone() {
        let mut library = Library::default();
        library.create_folder("  Two\tWords  ").unwrap();
        let (project, _) = library.remember(&at("a.styk"), 5.0, 9).unwrap();
        library.file(&project.id, "two words").unwrap();
        library.set_preview(&path("a.styk"), Some(Stats { frames: 12, fps: 24.0, width: 960, height: 540 }), true);
        let bytes = library.encode().unwrap();
        assert_eq!(Library::parse(&bytes), library);
        assert_eq!(library.folders, ["Two Words"]);
        let text = String::from_utf8(bytes).unwrap().replacen("\"projects\":[", "\"projects\":[{\"id\":\"bad\",\"path\":\"x\"},", 1);
        assert_eq!(Library::parse(text.as_bytes()), library);
        assert_eq!(Library::parse(b"{\"version\":2}"), Library::default());
        assert_eq!(Library::parse(b"not json"), Library::default());
    }

    #[test]
    fn folders_are_labels_renaming_follows_and_deleting_keeps_the_projects() {
        let mut library = Library::default();
        let (project, _) = library.remember(&at("a.styk"), 1.0, 1).unwrap();
        assert_eq!(library.create_folder(""), Err(Refusal::FolderNeedsName));
        library.create_folder("Old").unwrap();
        library.create_folder("Other").unwrap();
        library.file(&project.id, "Old").unwrap();
        assert_eq!(library.rename_folder("old", "other"), Err(Refusal::FolderExists));
        library.rename_folder("Old", "New").unwrap();
        assert_eq!(library.projects[0].folder, "New");
        assert!(library.delete_folder("NEW"));
        assert_eq!(library.projects.len(), 1);
        assert_eq!(library.projects[0].folder, "");
        assert_eq!(library.file(&project.id, "Gone"), Err(Refusal::FolderGone));
        assert_eq!(library.remove("nobody"), Err(Refusal::NoLongerListed));
    }

    #[test]
    fn search_ignores_case_and_accents_and_pinned_projects_lead_every_order() {
        let mut library = Library::default();
        library.remember(&at("Café fight.styk"), 1.0, 1).unwrap();
        let (b, _) = library.remember(&at("zebra.styk"), 2.0, 2).unwrap();
        library.remember(&at("apple.piv"), 3.0, 3).unwrap();
        library.pin(&b.id, true).unwrap();
        let none = |_: &Project| FileFacts::default();
        let names = |shown: Vec<&Project>| shown.iter().map(|p| p.name().to_string()).collect::<Vec<_>>();
        assert_eq!(names(arrange(&library, &none, "", None, Sort::Name)), ["zebra", "apple", "Café fight"]);
        assert_eq!(names(arrange(&library, &none, "", None, Sort::Opened)), ["zebra", "apple", "Café fight"]);
        assert_eq!(names(arrange(&library, &none, "CAFE fig", None, Sort::Opened)), ["Café fight"]);
    }

    #[test]
    fn a_providers_document_is_listed_by_its_address_under_its_name_and_round_trips() {
        let mut library = Library::default();
        let walk = FileTarget::content("content://provider/document/7", "Walk (1).styk");
        let (project, _) = library.remember(&walk, 1.0, 1).unwrap();
        assert_eq!((project.name(), project.file_name(), project.directory(), project.extension().as_str()), ("Walk (1)", "Walk (1).styk", "", "styk"));
        assert_eq!(project.target(), walk);
        assert_eq!(project.target().name(), "Walk (1).styk");
        // Opened again under the same address (a new name from the provider): the same entry.
        let (again, _) = library.remember(&walk.named("Walk.styk"), 2.0, 2).unwrap();
        assert_eq!((again.id.as_str(), library.projects.len(), again.file_name()), (project.id.as_str(), 1, "Walk.styk"));
        let bytes = library.encode().unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("\"name\":\"Walk.styk\""));
        assert_eq!(Library::parse(&bytes), library);
        // A provider's document that is not a project is not listed, as a path's is not.
        assert!(library.remember(&FileTarget::content("content://provider/document/8", "photo.png"), 3.0, 3).is_none());
        assert!(listable("content://provider/document/9", Some("Old.piv")) && !listable("content://provider/document/9", None));
    }

    #[test]
    fn relative_times_use_the_largest_whole_unit() {
        assert_eq!(relative_time(0.0, 30_000.0), ("justNow", 0));
        assert_eq!(relative_time(0.0, 5.0 * 60_000.0), ("minutes", 5));
        assert_eq!(relative_time(0.0, 3.0 * 3_600_000.0), ("hours", 3));
        assert_eq!(relative_time(0.0, 2.0 * 86_400_000.0), ("days", 2));
    }

    #[test]
    fn names_directories_and_extensions_come_from_the_path() {
        let project = Project { id: new_id(1), path: path("Rooftop fight.STYK"), name: None, pinned: false, folder: String::new(), opened_at: 0.0, stats: None, preview: false };
        assert_eq!(project.name(), "Rooftop fight");
        assert_eq!(project.extension(), "styk");
        assert!(project.directory().ends_with("work"));
    }
}
