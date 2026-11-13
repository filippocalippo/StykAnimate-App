//! The project list's lane: `projects.json` and the projects' pictures, read and written on a worker of their own.
//!
//! The interface thread holds the last snapshot the worker published and sends it changes; nothing here waits on a
//! disk from the interface thread. The worker owns the list between snapshots, writes it atomically (staged, flushed,
//! renamed) and answers each change with the whole list and what it knows of each file (missing, last change, size).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use styk_core::shell::library::{FileFacts, Library, Refusal, Stats};

/// A change to the list, as Home or the document host asks for it.
#[derive(Clone, Debug)]
pub enum Change {
    /// Read the list again (Home shows).
    Refresh,
    /// A project was opened or saved here.
    Remember(PathBuf),
    Pin(String, bool),
    File(String, String),
    Remove(String),
    CreateFolder(String),
    RenameFolder(String, String),
    DeleteFolder(String),
    /// The counts and picture (a PNG) of the project at this path.
    Preview { path: PathBuf, stats: Option<Stats>, png: Option<Vec<u8>> },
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
}

impl Lane {
    /// Starts the worker over `directory` (`<user data>/project-library`). Nothing is read until the first change.
    pub fn start(directory: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Lane, String> {
        let (send, inbox) = sync_channel::<Change>(64);
        let (outbox, receive) = sync_channel::<Snapshot>(4);
        std::thread::Builder::new()
            .name("styk-project-library".into())
            .spawn(move || {
                let mut worker = Worker { directory, library: None, serial: 0, pictures: HashMap::new() };
                while let Ok(first) = inbox.recv() {
                    // A burst of changes is answered with one snapshot.
                    let mut refusal = worker.apply(first);
                    while let Ok(next) = inbox.try_recv() {
                        refusal = worker.apply(next).or(refusal);
                    }
                    let snapshot = worker.snapshot(refusal);
                    // A full outbox means the interface has not taken the last few: the newest replaces nothing, so drop the
                    // oldest by draining on the reading side; here keep trying without blocking forever.
                    if outbox.send(snapshot).is_err() {
                        break;
                    }
                    wake();
                }
            })
            .map_err(|error| error.to_string())?;
        let lane = Lane { send, receive, latest: Snapshot::default() };
        lane.change(Change::Refresh);
        Ok(lane)
    }

    /// Queues a change. A full queue drops a refresh (another follows), never an arrangement.
    pub fn change(&self, change: Change) {
        if let Err(std::sync::mpsc::TrySendError::Full(change)) = self.send.try_send(change) {
            if !matches!(change, Change::Refresh) {
                let send = self.send.clone();
                // The queue is bounded at 64: a burst that fills it waits on a helper thread, not on the interface.
                let _ = std::thread::Builder::new().name("styk-project-library-queue".into()).spawn(move || drop(send.send(change)));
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

    /// Takes the refusal of the last snapshot, once.
    pub fn take_refusal(&mut self) -> Option<Refusal> {
        self.latest.refusal.take()
    }
}

struct Worker {
    directory: PathBuf,
    library: Option<Library>,
    serial: u64,
    pictures: HashMap<String, Arc<[u8]>>,
}

const MAX_PICTURE_BYTES: u64 = 384 * 1024;

impl Worker {
    fn file(&self) -> PathBuf {
        self.directory.join("projects.json")
    }

    fn picture_file(&self, id: &str) -> PathBuf {
        self.directory.join("previews").join(format!("{id}.png"))
    }

    fn library(&mut self) -> &mut Library {
        if self.library.is_none() {
            let bytes = std::fs::metadata(self.file())
                .ok()
                .filter(|meta| meta.is_file() && meta.len() <= styk_core::shell::library::MAX_LIBRARY_BYTES as u64)
                .and_then(|_| std::fs::read(self.file()).ok());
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
            Change::Remember(path) => {
                let path = std::fs::canonicalize(&path).map(strip_verbatim).unwrap_or(path);
                if std::fs::metadata(&path).is_ok_and(|meta| meta.is_file()) {
                    if let Some((_, gone)) = library.remember(&path.to_string_lossy(), now, entropy) {
                        dropped = gone;
                    }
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
            Change::Preview { path, stats, png } => {
                let path = std::fs::canonicalize(&path).map(strip_verbatim).unwrap_or(path);
                let picture = png.as_ref().is_some_and(|png| png.len() as u64 <= MAX_PICTURE_BYTES && png.starts_with(b"\x89PNG\r\n\x1a\n"));
                if let Some(id) = library.set_preview(&path.to_string_lossy(), stats, picture)
                    && let Some(png) = png.filter(|_| picture)
                {
                    let file = self.picture_file(&id);
                    if write_atomic(&file, &png).is_ok() {
                        self.pictures.insert(id, png.into());
                    }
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
                    if write_atomic(&self.file(), &bytes).is_err() {
                        // The list on disk is what the person has: go back to it.
                        self.library = Some(before);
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
            let _ = std::fs::remove_file(self.picture_file(&id));
        }
        None
    }

    fn snapshot(&mut self, refusal: Option<Refusal>) -> Snapshot {
        let library = self.library().clone();
        let mut facts = HashMap::new();
        for project in &library.projects {
            let meta = std::fs::metadata(&project.path).ok().filter(std::fs::Metadata::is_file);
            facts.insert(
                project.id.clone(),
                FileFacts {
                    missing: meta.is_none(),
                    modified: meta.as_ref().and_then(|meta| meta.modified().ok()).and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map(|since| since.as_millis() as f64),
                    bytes: meta.as_ref().map(std::fs::Metadata::len),
                },
            );
            if project.preview && !self.pictures.contains_key(&project.id) {
                let file = self.picture_file(&project.id);
                if let Some(bytes) = std::fs::metadata(&file).ok().filter(|meta| meta.is_file() && meta.len() <= MAX_PICTURE_BYTES).and_then(|_| std::fs::read(&file).ok()) {
                    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                        self.pictures.insert(project.id.clone(), bytes.into());
                    }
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

/// `canonicalize` on Windows answers `\\?\C:\…`; the list keeps the path people know.
fn strip_verbatim(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => path,
    }
}

/// Staged, flushed and renamed: a failed write leaves the previous file whole.
pub(crate) fn write_atomic(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let directory = file.parent().ok_or_else(|| std::io::Error::other("no folder"))?;
    std::fs::create_dir_all(directory)?;
    let stage = directory.join(format!(".{}.{}.tmp", file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), std::process::id()));
    {
        let mut out = std::fs::File::create(&stage)?;
        out.write_all(bytes)?;
        out.sync_all()?;
    }
    std::fs::rename(&stage, file).inspect_err(|_| drop(std::fs::remove_file(&stage)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("styk-host-library-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn wait(lane: &mut Lane, serial: u64) {
        let start = std::time::Instant::now();
        while lane.latest().serial < serial {
            lane.poll();
            assert!(start.elapsed().as_secs() < 10, "the worker answered");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn a_remembered_project_is_written_listed_and_read_back_by_a_new_lane() {
        let dir = scratch("remember");
        let project = dir.join("Chase.styk");
        std::fs::write(&project, b"{}").unwrap();
        let mut lane = Lane::start(dir.join("project-library"), Arc::new(|| {})).unwrap();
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
        let mut again = Lane::start(dir.join("project-library"), Arc::new(|| {})).unwrap();
        wait(&mut again, 1);
        let project = &again.latest().library.projects[0];
        assert!(project.pinned);
        assert_eq!(project.folder, "Fights");
        std::fs::remove_file(dir.join("Chase.styk")).unwrap();
        again.change(Change::Refresh);
        wait(&mut again, 2);
        assert!(again.latest().facts.values().all(|facts| facts.missing), "a moved file stays listed as missing");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_refused_change_leaves_the_file_and_reports_why() {
        let dir = scratch("refuse");
        let mut lane = Lane::start(dir.clone(), Arc::new(|| {})).unwrap();
        wait(&mut lane, 1);
        lane.change(Change::CreateFolder("   ".into()));
        wait(&mut lane, 2);
        assert_eq!(lane.take_refusal(), Some(Refusal::FolderNeedsName));
        assert!(!dir.join("projects.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

impl Lane {
    /// Makes the project's picture (the frame it opens on, 320 points wide) and counts on a worker, then stores them.
    pub fn preview(&self, document: styk_core::engine::Value, name: String, path: PathBuf) {
        let send = self.send.clone();
        let _ = std::thread::Builder::new().name("styk-project-preview".into()).spawn(move || {
            if let Ok((png, stats)) = styk_core::export::jobs::preview(&document, &name, 0) {
                let _ = send.send(Change::Preview { path, stats: Some(stats), png: Some(png) });
            }
        });
    }
}
