//! The project list's lane: `projects.json` and the projects' pictures, read and written on a worker of their own.
//!
//! The interface thread holds the last snapshot the worker published and sends it changes; nothing here waits on a
//! disk from the interface thread. The worker owns the list between snapshots, writes it through the platform's
//! `Files` (replaced atomically: staged, flushed, committed) and answers each change with the whole list and what it
//! knows of each file (missing, last change, size), asked of the same `Files`. A listed file is a path or a provider's
//! document: remembering a provider's document keeps the app's permission to it, and letting it go from the list
//! releases the permission.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use styk_core::shell::library::{FileFacts, Library, Refusal, Stats};
use styk_services::files::{EntryKind, FileTarget, Files};
use styk_services::worker::run_future;
use styk_services::{Cancel, Spawner};

/// A change to the list, as Home or the document host asks for it.
#[derive(Clone, Debug)]
pub enum Change {
    /// Read the list again (Home shows).
    Refresh,
    /// A project was opened or saved in this file.
    Remember(FileTarget),
    Pin(String, bool),
    File(String, String),
    Remove(String),
    CreateFolder(String),
    RenameFolder(String, String),
    DeleteFolder(String),
    /// The counts and picture (a PNG) of the project in this file.
    Preview { target: FileTarget, stats: Option<Stats>, png: Option<Vec<u8>> },
}

/// What the worker last published.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub library: Library,
    pub facts: HashMap<String, FileFacts>,
    /// Pictures read, by project id (PNG bytes).
    pub pictures: HashMap<String, Arc<[u8]>>,
    /// A change that was refused, for the message slot.
    pub refusal: Option<Refusal>,
    /// How many snapshots came before this one.
    pub serial: u64,
}

/// The lane: a bounded queue to the worker, and the newest snapshot back.
pub struct Lane {
    send: SyncSender<Change>,
    receive: Receiver<Snapshot>,
    latest: Snapshot,
    spawner: Arc<dyn Spawner>,
    /// The list's folder (`<user data>/project-library`), where the pictures are.
    pictures: PathBuf,
}

impl Lane {
    /// Starts the worker over `directory` (`<user data>/project-library`), reading and writing through `files`. Nothing
    /// is read until the first change.
    pub fn start(directory: PathBuf, files: Arc<dyn Files>, spawner: Arc<dyn Spawner>, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Lane, String> {
        let pictures = directory.join("previews");
        let (send, inbox) = sync_channel::<Change>(64);
        let (outbox, receive) = sync_channel::<Snapshot>(4);
        spawner
            .spawn(
                "styk-project-library",
                Box::new(move || {
                    let mut worker = Worker { directory, files, library: None, serial: 0, pictures: HashMap::new() };
                    while let Ok(first) = inbox.recv() {
                        // A burst of changes is answered with one snapshot.
                        let mut refusal = worker.apply(first);
                        while let Ok(next) = inbox.try_recv() {
                            refusal = worker.apply(next).or(refusal);
                        }
                        let snapshot = worker.snapshot(refusal);
                        if outbox.send(snapshot).is_err() {
                            break;
                        }
                        wake();
                    }
                }),
            )
            .map_err(|error| error.to_string())?;
        let lane = Lane { send, receive, latest: Snapshot::default(), spawner, pictures };
        lane.change(Change::Refresh);
        Ok(lane)
    }

    /// Queues a change. A full queue drops a refresh (another follows), never an arrangement.
    pub fn change(&self, change: Change) {
        if let Err(std::sync::mpsc::TrySendError::Full(change)) = self.send.try_send(change) {
            if !matches!(change, Change::Refresh) {
                let send = self.send.clone();
                // The queue is bounded at 64: a burst that fills it waits on a task of its own, not on the interface.
                let _ = self.spawner.spawn("styk-project-library-queue", Box::new(move || drop(send.send(change))));
            }
        }
    }

    /// Takes the worker's newest snapshot, if one arrived. True when the list changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        loop {
            match self.receive.try_recv() {
                Ok(snapshot) => {
                    self.latest = snapshot;
                    changed = true;
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return changed,
            }
        }
    }

    pub fn latest(&self) -> &Snapshot {
        &self.latest
    }

    /// Where a listed project's picture is kept (a PNG, 320 points wide), whether or not one was made yet: an interface
    /// decodes it there itself, off its main thread, when the project's card says it has one.
    pub fn picture_path(&self, id: &str) -> PathBuf {
        self.pictures.join(format!("{id}.png"))
    }

    /// Takes the refusal of the last snapshot, once.
    pub fn take_refusal(&mut self) -> Option<Refusal> {
        self.latest.refusal.take()
    }

    /// Makes the project's picture (the frame it opens on, 320 points wide) and counts on a task, then stores them.
    pub fn preview(&self, document: styk_core::engine::Value, name: String, target: FileTarget) {
        let send = self.send.clone();
        let _ = self.spawner.spawn(
            "styk-project-preview",
            Box::new(move || {
                if let Ok((png, stats)) = styk_core::export::jobs::preview(&document, &name, 0) {
                    let _ = send.send(Change::Preview { target, stats: Some(stats), png: Some(png) });
                }
            }),
        );
    }
}

struct Worker {
    directory: PathBuf,
    files: Arc<dyn Files>,
    library: Option<Library>,
    serial: u64,
    pictures: HashMap<String, Arc<[u8]>>,
}

const MAX_PICTURE_BYTES: u64 = 384 * 1024;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

impl Worker {
    fn file(&self) -> FileTarget {
        FileTarget::new(self.directory.join("projects.json"))
    }

    fn picture_file(&self, id: &str) -> FileTarget {
        FileTarget::new(self.directory.join("previews").join(format!("{id}.png")))
    }

    /// A small file of the lane's own, when it is there and within `maximum`.
    fn read_own(&self, target: &FileTarget, maximum: u64) -> Option<Arc<[u8]>> {
        let entry = run_future(self.files.entry(target, &Cancel::new())).ok().flatten()?;
        (entry.kind == EntryKind::File && entry.len <= maximum).then(|| run_future(self.files.read(target, maximum as usize, &Cancel::new())).ok()).flatten()
    }

    /// Writes a file of the lane's own, its folders made first (the list's, then the pictures'). A folder that cannot be
    /// made is left to the write, which says why.
    fn write_own(&self, target: &FileTarget, bytes: &[u8]) -> Result<(), styk_services::files::FileError> {
        let parent = target.path().and_then(std::path::Path::parent).map(std::path::Path::to_path_buf);
        for folder in [Some(self.directory.clone()), parent].into_iter().flatten() {
            let _ = run_future(self.files.create_dir_new(&FileTarget::new(folder), &Cancel::new()));
        }
        run_future(self.files.replace(target, bytes, &Cancel::new()))
    }

    fn library(&mut self) -> &mut Library {
        if self.library.is_none() {
            let bytes = self.read_own(&self.file(), styk_core::shell::library::MAX_LIBRARY_BYTES as u64);
            self.library = Some(bytes.map(|bytes| Library::parse(&bytes)).unwrap_or_default());
        }
        self.library.get_or_insert_with(Library::default)
    }

    fn apply(&mut self, change: Change) -> Option<Refusal> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |since| since.as_millis() as f64);
        let entropy = entropy();
        let mut library = self.library().clone();
        let before = library.clone();
        let mut dropped = Vec::new();
        let result: Result<(), Refusal> = match change {
            Change::Refresh => {
                self.library = None;
                self.library();
                return None;
            }
            Change::Remember(target) => {
                let file = run_future(self.files.entry(&target, &Cancel::new())).ok().flatten().is_some_and(|entry| entry.kind == EntryKind::File);
                if file && let Some((_, gone)) = library.remember(&target, now, entropy) {
                    // The list names it now: a provider's permission is kept across restarts.
                    let _ = run_future(self.files.keep(&target));
                    dropped = gone;
                }
                Ok(())
            }
            Change::Pin(id, pinned) => library.pin(&id, pinned),
            Change::File(id, folder) => library.file(&id, &folder),
            Change::Remove(id) => library.remove(&id).map(|project| dropped.push(project.id)),
            Change::CreateFolder(name) => library.create_folder(&name).map(drop),
            Change::RenameFolder(from, to) => library.rename_folder(&from, &to).map(drop),
            Change::DeleteFolder(name) => {
                library.delete_folder(&name);
                Ok(())
            }
            Change::Preview { target, stats, png } => {
                let picture = png.as_ref().is_some_and(|png| png.len() as u64 <= MAX_PICTURE_BYTES && png.starts_with(PNG));
                if let Some(id) = library.set_preview(&target.key(), stats, picture)
                    && let Some(png) = png.filter(|_| picture)
                    && self.write_own(&self.picture_file(&id), &png).is_ok()
                {
                    self.pictures.insert(id, png.into());
                }
                Ok(())
            }
        };
        if let Err(refusal) = result {
            return Some(refusal);
        }
        self.library = Some(library.clone());
        if library != before {
            match library.encode() {
                Ok(bytes) => {
                    if self.write_own(&self.file(), &bytes).is_err() {
                        // The list on disk is what the person has: go back to it.
                        self.library = Some(before);
                        return None;
                    }
                }
                Err(refusal) => {
                    self.library = Some(before);
                    return Some(refusal);
                }
            }
        }
        for id in dropped {
            self.pictures.remove(&id);
            if let Some(project) = before.projects.iter().find(|project| project.id == id) {
                // No list names it any more: a provider's permission goes too.
                let _ = run_future(self.files.forget(&project.target()));
            }
            let _ = run_future(self.files.remove_own(&self.picture_file(&id)));
        }
        None
    }

    fn snapshot(&mut self, refusal: Option<Refusal>) -> Snapshot {
        let library = self.library().clone();
        let mut facts = HashMap::new();
        for project in &library.projects {
            // A file that is gone, or a provider's document whose permission was withdrawn, is missing alike.
            let entry = run_future(self.files.entry(&project.target(), &Cancel::new())).ok().flatten().filter(|entry| entry.kind == EntryKind::File);
            facts.insert(
                project.id.clone(),
                FileFacts {
                    missing: entry.is_none(),
                    modified: entry.as_ref().map(|entry| entry.modified).filter(|nanos| *nanos > 0).map(|nanos| (nanos / 1_000_000) as f64),
                    bytes: entry.as_ref().map(|entry| entry.len),
                },
            );
            if project.preview && !self.pictures.contains_key(&project.id) {
                if let Some(bytes) = self.read_own(&self.picture_file(&project.id), MAX_PICTURE_BYTES).filter(|bytes| bytes.starts_with(PNG)) {
                    self.pictures.insert(project.id.clone(), bytes);
                }
            }
        }
        self.pictures.retain(|id, _| library.projects.iter().any(|project| &project.id == id));
        self.serial += 1;
        Snapshot { library, facts, pictures: self.pictures.clone(), refusal, serial: self.serial }
    }
}

fn entropy() -> u128 {
    use std::hash::{BuildHasher, Hasher};
    let mut bits = 0u128;
    for round in 0..2u64 {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u64(round);
        hasher.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
        bits = (bits << 64) | u128::from(hasher.finish());
    }
    bits
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use styk_services::files::fake::MemoryFiles;
    use styk_services::services::fake::Threads;

    fn wait(lane: &mut Lane, serial: u64) {
        let start = std::time::Instant::now();
        while lane.latest().serial < serial {
            lane.poll();
            assert!(start.elapsed().as_secs() < 10, "the worker answered");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn lane(files: &Arc<MemoryFiles>, directory: &Path) -> Lane {
        Lane::start(directory.to_path_buf(), files.clone(), Arc::new(Threads), Arc::new(|| {})).unwrap()
    }

    #[test]
    fn a_remembered_project_is_written_listed_and_read_back_by_a_new_lane() {
        let files = Arc::new(MemoryFiles::default());
        let dir = Path::new("/data");
        let project = FileTarget::new(dir.join("Chase.styk"));
        files.put(project.clone(), Arc::from(&b"{}"[..]));
        let mut lane = lane(&files, &dir.join("project-library"));
        wait(&mut lane, 1);
        assert!(lane.latest().library.projects.is_empty());
        lane.change(Change::Remember(project.clone()));
        wait(&mut lane, 2);
        let listed = lane.latest().library.projects.clone();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name(), "Chase");
        assert!(!lane.latest().facts[&listed[0].id].missing);
        lane.change(Change::CreateFolder("Fights".into()));
        lane.change(Change::File(listed[0].id.clone(), "Fights".into()));
        lane.change(Change::Pin(listed[0].id.clone(), true));
        wait(&mut lane, 3);
        drop(lane);
        assert!(files.get(&FileTarget::new(dir.join("project-library").join("projects.json"))).is_some(), "the list was written through Files");
        let mut again = self::lane(&files, &dir.join("project-library"));
        wait(&mut again, 1);
        let listed = &again.latest().library.projects[0];
        assert!(listed.pinned);
        assert_eq!(listed.folder, "Fights");
        files.remove(&project);
        again.change(Change::Refresh);
        wait(&mut again, 2);
        assert!(again.latest().facts.values().all(|facts| facts.missing), "a moved file stays listed as missing");
    }

    #[test]
    fn a_refused_change_leaves_the_file_and_reports_why() {
        let files = Arc::new(MemoryFiles::default());
        let mut lane = lane(&files, Path::new("/data"));
        wait(&mut lane, 1);
        lane.change(Change::CreateFolder("   ".into()));
        wait(&mut lane, 2);
        assert_eq!(lane.take_refusal(), Some(Refusal::FolderNeedsName));
        assert!(files.get(&FileTarget::new("/data/projects.json")).is_none());
    }
}
