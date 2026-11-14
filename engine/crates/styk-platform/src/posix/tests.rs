//! The POSIX twins of the Windows behaviour tests that are not already portable (`tests/document_files.rs` and
//! `tests/recovery.rs` run on every target): locks that another process cannot take and that a killed holder gives
//! back, storage transactions that leave the old bytes on failure, moves that never replace, and the machine's memory.
//! They run in the Linux CI job.

use super::*;
use crate::recovery::LocalRecovery;
use crate::storage::LocalStorage;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use styk_services::files::{FileError, FileTarget, Files};
use styk_services::recovery::{MAX_BYTES, Recovery};
use styk_services::storage::Storage;
use styk_services::worker::run_future;
use styk_services::Cancel;

const PROJECT: &[u8] = include_bytes!("../../../../tests/containers/project-channels.styk");
static SERIAL: AtomicU64 = AtomicU64::new(0);

/// A folder of this test's own, removed with what is in it: under the folder a device run gives the tests
/// (`STYK_NATIVE_TEST_DIR`, `scripts/android.mjs native-test`), else under the system's temporary folder.
struct Folder(std::path::PathBuf);
impl Folder {
    fn new(label: &str) -> Folder {
        let base = std::env::var_os("STYK_NATIVE_TEST_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let path = base.join(format!("styk-posix-{label}-{}-{}", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir(&path).unwrap();
        Folder(path)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// This test binary again, running one ignored helper test that holds something for the parent and says `HELD`.
struct Holder(Child);
impl Holder {
    fn start(helper: &str, folder: &Path) -> Holder {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", helper, "--ignored", "--nocapture", "--test-threads=1"])
            .env("STYK_POSIX_HOLD", folder)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let started = Instant::now();
        loop {
            assert!(started.elapsed() < Duration::from_secs(30), "the holder said it holds");
            match lines.next() {
                Some(Ok(line)) if line.contains("HELD") => break,
                Some(_) => continue,
                None => panic!("the holder ended before it held"),
            }
        }
        Holder(child)
    }
    /// Kills the holder as the system kills an app: no destructor, no unlock.
    fn kill(mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

fn held_folder() -> Option<std::path::PathBuf> {
    std::env::var_os("STYK_POSIX_HOLD").map(std::path::PathBuf::from)
}

#[test]
#[ignore = "a helper the lock tests run in a process of its own"]
fn hold_a_recovery_lease_for_the_parent() {
    let Some(folder) = held_folder() else { return };
    let store = LocalRecovery::new(&folder);
    let copy = run_future(store.create(&Cancel::new())).unwrap();
    run_future(copy.write(None, PROJECT, "Held", &Cancel::new())).unwrap();
    println!("HELD");
    std::thread::sleep(Duration::from_secs(120));
    drop(copy);
}

#[test]
#[ignore = "a helper the lock tests run in a process of its own"]
fn hold_the_storage_lock_for_the_parent() {
    let Some(folder) = held_folder() else { return };
    let lock = open_lock(&folder.join(".storage.lock"), true).unwrap();
    assert!(try_lock(&lock).unwrap());
    println!("HELD");
    std::thread::sleep(Duration::from_secs(120));
    drop(lock);
}

#[test]
#[ignore = "a helper the lock tests run in a process of its own"]
fn stop_a_save_between_its_stage_and_the_rename() {
    let Some(folder) = held_folder() else { return };
    crate::files::WRITE_OBSERVER.with(|observer| {
        *observer.borrow_mut() = Some(Box::new(|step, _, _| {
            if step == crate::files::WriteStep::Commit {
                // The stage is written and flushed; the rename has not happened. The parent kills us here.
                println!("HELD");
                std::thread::sleep(Duration::from_secs(120));
            }
        }));
    });
    let _ = run_future(crate::files::LocalFiles.replace(&FileTarget::new(folder.join("Walk.styk")), &[7u8; 300_000], &Cancel::new()));
}

#[test]
fn a_save_failing_at_each_step_before_its_commit_keeps_the_old_bytes_and_leaves_no_stage() {
    let folder = Folder::new("steps");
    let target = FileTarget::new(folder.0.join("Walk.styk"));
    std::fs::write(target.path().unwrap(), b"the saved project").unwrap();
    for step in [crate::files::WriteStep::Created, crate::files::WriteStep::Written, crate::files::WriteStep::Flushed] {
        crate::files::WRITE_FAILURE.with(|failure| failure.set(Some(step)));
        let result = run_future(crate::files::LocalFiles.replace(&target, &[1u8; 300_000], &Cancel::new()));
        crate::files::WRITE_FAILURE.with(|failure| failure.set(None));
        assert_eq!(result, Err(FileError::Full), "{step:?}");
        assert_eq!(std::fs::read(target.path().unwrap()).unwrap(), b"the saved project", "{step:?}");
        let names: Vec<_> = std::fs::read_dir(&folder.0).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["Walk.styk"], "{step:?}: only the project, no stage");
    }
    // Atomic replace: the new bytes whole, read back, and nothing beside them.
    run_future(crate::files::LocalFiles.replace(&target, &[2u8; 300_000], &Cancel::new())).unwrap();
    assert_eq!(std::fs::read(target.path().unwrap()).unwrap(), vec![2u8; 300_000]);
    assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 1);
}

#[test]
fn a_process_killed_between_its_stage_and_the_rename_leaves_the_old_file_whole() {
    let folder = Folder::new("killed");
    let target = FileTarget::new(folder.0.join("Walk.styk"));
    std::fs::write(target.path().unwrap(), b"the saved project").unwrap();
    let holder = Holder::start("posix::tests::stop_a_save_between_its_stage_and_the_rename", &folder.0);
    assert_eq!(std::fs::read(target.path().unwrap()).unwrap(), b"the saved project", "nothing replaced before the rename");
    holder.kill();
    assert_eq!(std::fs::read(target.path().unwrap()).unwrap(), b"the saved project", "a killed save leaves the old file");
    // The next save goes through; what the killed one staged is a stray file beside it, never the project.
    run_future(crate::files::LocalFiles.replace(&target, b"saved again", &Cancel::new())).unwrap();
    assert_eq!(std::fs::read(target.path().unwrap()).unwrap(), b"saved again");
}

#[test]
fn a_full_disk_is_said_as_full() {
    use std::io::Write;
    let Ok(mut full) = std::fs::OpenOptions::new().write(true).open("/dev/full") else {
        eprintln!("skipped: this system has no /dev/full");
        return;
    };
    let error = full.write_all(&[0u8; 4096]).and_then(|()| full.sync_all()).unwrap_err();
    assert_eq!(crate::files::io(error), FileError::Full);
}

#[test]
fn another_process_cannot_take_a_held_recovery_lease_and_a_killed_holders_is_free_again() {
    let folder = Folder::new("lease");
    let holder = Holder::start("posix::tests::hold_a_recovery_lease_for_the_parent", &folder.0);
    let store = LocalRecovery::new(&folder.0);
    assert!(run_future(store.list(&Cancel::new())).unwrap().is_empty(), "a copy another process holds is never offered");
    holder.kill();
    // The kernel let the lock go with the process: the copy is offered and can be taken, read and removed.
    let records = run_future(store.list(&Cancel::new())).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].name, "Held");
    let copy = run_future(store.claim(&records[0], &Cancel::new())).unwrap();
    assert_eq!(&*run_future(copy.read(&records[0], MAX_BYTES, &Cancel::new())).unwrap(), PROJECT);
    let second = LocalRecovery::new(&folder.0);
    assert!(matches!(run_future(second.claim(&records[0], &Cancel::new())), Err(styk_services::recovery::RecoveryError::Owned)), "one holder at a time");
    run_future(copy.remove(&records[0], &Cancel::new())).unwrap();
    drop(copy);
    let left: Vec<_> = std::fs::read_dir(&folder.0).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert!(left.iter().all(|name| !name.ends_with(".styk") && !name.ends_with(".lock")), "a released lease leaves no lock file: {left:?}");
}

#[test]
fn a_storage_update_waits_for_another_processs_lock_and_goes_on_when_it_is_killed() {
    let folder = Folder::new("storage");
    let store = std::sync::Arc::new(LocalStorage::new(&folder.0, &crate::spawn::ThreadSpawner).unwrap());
    run_future(store.update("settings.json", 1024, Box::new(|_| Ok(b"first".to_vec())), &Cancel::new())).unwrap();
    let holder = Holder::start("posix::tests::hold_the_storage_lock_for_the_parent", &folder.0);
    let (done, finished) = std::sync::mpsc::channel();
    let waiting = store.clone();
    std::thread::spawn(move || {
        let result = run_future(waiting.update("settings.json", 1024, Box::new(|_| Ok(b"second".to_vec())), &Cancel::new()));
        let _ = done.send(result);
    });
    assert!(finished.recv_timeout(Duration::from_millis(400)).is_err(), "the update waits while another process holds the lock");
    holder.kill();
    assert_eq!(finished.recv_timeout(Duration::from_secs(10)).unwrap(), Ok(()));
    assert_eq!(&*run_future(store.load("settings.json", 1024)).unwrap().unwrap(), b"second");
}

#[test]
fn a_failed_or_cancelled_storage_update_leaves_the_old_bytes() {
    let folder = Folder::new("storage-fail");
    let store = LocalStorage::new(&folder.0, &crate::spawn::ThreadSpawner).unwrap();
    run_future(store.update("palettes.json", 1024, Box::new(|_| Ok(b"kept".to_vec())), &Cancel::new())).unwrap();
    assert!(run_future(store.update("palettes.json", 1024, Box::new(|_| Err("refused".into())), &Cancel::new())).is_err());
    assert!(run_future(store.update("palettes.json", 4, Box::new(|_| Ok(b"too long".to_vec())), &Cancel::new())).is_err());
    let cancelled = Cancel::new();
    cancelled.cancel();
    assert!(run_future(store.update("palettes.json", 1024, Box::new(|_| Ok(b"cancelled".to_vec())), &cancelled)).is_err());
    assert_eq!(&*run_future(store.load("palettes.json", 1024)).unwrap().unwrap(), b"kept");
    let stages: Vec<_> = std::fs::read_dir(&folder.0).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).filter(|name| name.ends_with(".tmp")).collect();
    assert!(stages.is_empty(), "no stage is left: {stages:?}");
    assert!(matches!(run_future(store.update("../escape", 16, Box::new(|_| Ok(Vec::new())), &Cancel::new())), Err(FileError::Io(_))));
}

#[test]
fn creating_and_moving_never_replace_and_the_bin_is_refused() {
    let folder = Folder::new("files");
    let files = crate::files::LocalFiles;
    let (a, b) = (FileTarget::new(folder.0.join("a.stkz")), FileTarget::new(folder.0.join("b.stkz")));
    run_future(files.create_new(&a, b"first", &Cancel::new())).unwrap();
    assert_eq!(run_future(files.create_new(&a, b"second", &Cancel::new())), Err(FileError::Exists));
    std::fs::write(b.path().unwrap(), b"other").unwrap();
    assert_eq!(run_future(files.move_new(&a, &b, &Cancel::new())), Err(FileError::Exists));
    assert_eq!((std::fs::read(a.path().unwrap()).unwrap(), std::fs::read(b.path().unwrap()).unwrap()), (b"first".to_vec(), b"other".to_vec()));
    let c = FileTarget::new(folder.0.join("c.stkz"));
    run_future(files.move_new(&a, &c, &Cancel::new())).unwrap();
    assert_eq!(std::fs::read(c.path().unwrap()).unwrap(), b"first");
    let sub = FileTarget::new(folder.0.join("Sub"));
    run_future(files.create_dir_new(&sub, &Cancel::new())).unwrap();
    run_future(files.move_new(&sub, &FileTarget::new(folder.0.join("Moved")), &Cancel::new())).unwrap();
    assert_eq!(run_future(files.recycle(&c, &Cancel::new())), Err(FileError::Unsupported));
    assert!(c.path().unwrap().exists(), "a refused recycle keeps the file");
    let content = FileTarget::content("content://provider/document/1", "Walk.styk");
    assert_eq!(run_future(files.read(&content, 16, &Cancel::new())), Err(FileError::Unsupported), "a content address is the provider's");
}

#[test]
fn a_lock_on_a_replaced_file_is_not_the_lock_on_its_name() {
    let folder = Folder::new("same");
    let path = folder.0.join("x.lock");
    let first = open_lock(&path, true).unwrap();
    assert!(same_file(&first, &path));
    std::fs::remove_file(&path).unwrap();
    let _second = open_lock(&path, true).unwrap();
    assert!(!same_file(&first, &path));
    // flock belongs to the open file: a second open of a held lock is refused even in one process.
    let held = open_lock(&folder.0.join("y.lock"), true).unwrap();
    assert!(try_lock(&held).unwrap());
    assert!(!try_lock(&open_lock(&folder.0.join("y.lock"), false).unwrap()).unwrap());
}

#[test]
fn the_machines_memory_is_read_from_meminfo() {
    let parsed = memory::parse("MemTotal:       16316460 kB\nMemFree:          912344 kB\nMemAvailable:    9873216 kB\n").unwrap();
    assert_eq!((parsed.physical, parsed.available), (16_316_460 * 1024, 9_873_216 * 1024));
    assert_eq!(memory::parse("MemTotal: 2048 kB\nMemFree: 1024 kB\n").unwrap().available, 1024 * 1024);
    assert!(memory::parse("nothing").is_none());
    let machine = memory::machine_memory().expect("this machine says how much memory it has");
    assert!(machine.physical > 0 && machine.available <= machine.physical);
}
