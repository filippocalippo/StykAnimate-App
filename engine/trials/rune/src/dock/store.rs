//! Where the arrangements are kept: loaded once and written after each change (the model's debounce and retries),
//! through the platform's storage service on worker threads. Only when `STYK_USER_DATA_DIR` names a folder: the
//! layouts then live in its `settings` folder. Without it nothing is read or written and the defaults stand.
//!
//! Also the `.stylayout` files of one saved layout, exported and imported through the system's file dialogs.

use crate::State;
use crate::ui::msg;
use rune::{FileDialogOptions, Tx};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;
use trial_shell::core::dock::{Event as DockEvent, Stored};
use trial_shell::core::i18n::Msg;
use trial_shell::core::layout::LayoutStore;

enum Answer {
    Loaded(Stored),
    Saved(bool),
}

#[derive(Default)]
pub struct Store {
    started: bool,
    store: Option<Arc<LayoutStore>>,
    answers: Option<(Sender<Answer>, Receiver<Answer>)>,
    writing: bool,
    /// The last dock message shown, so each is said once.
    said: Option<u64>,
}

fn folder() -> Option<PathBuf> {
    std::env::var_os("STYK_USER_DATA_DIR").filter(|v| !v.is_empty()).map(|dir| PathBuf::from(dir).join("settings"))
}

fn wall() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Starts the store on the first turn, takes what its workers answered, and hands the next write to a worker.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut touched = say_dock_messages(s);
    if !s.dock_ui.store.started {
        s.dock_ui.store.started = true;
        let writer = format!("{:x}-{:x}", std::process::id(), wall());
        let dock = s.session.core_mut().dock_mut();
        dock.set_writer(writer);
        dock.set_wall_time(wall());
        if let Some(dir) = folder() {
            match styk_platform::storage::LocalStorage::new(dir, &styk_platform::spawn::ThreadSpawner) {
                Ok(storage) => {
                    let store = Arc::new(LayoutStore::new(Arc::new(storage)));
                    let (send, receive) = channel();
                    let (loader, answer) = (store.clone(), send.clone());
                    let waker = s.waker.clone();
                    std::thread::Builder::new()
                        .name("styk-layouts".into())
                        .spawn(move || {
                            let stored = match styk_services::worker::run_future(loader.load()) {
                                Ok(Some(file)) => Stored::File(file),
                                Ok(None) => Stored::Nothing,
                                Err(trial_shell::core::layout::LayoutError::FutureVersion) => Stored::Newer,
                                Err(error) => Stored::Unreadable(format!("{error:?}")),
                            };
                            let _ = answer.send(Answer::Loaded(stored));
                            waker.wake();
                        })
                        .ok();
                    s.dock_ui.store.store = Some(store);
                    s.dock_ui.store.answers = Some((send, receive));
                }
                Err(error) => s.notice = Some((format!("{error}"), Instant::now())),
            }
        }
    }
    let Some(store) = s.dock_ui.store.store.clone() else { return touched };
    let now = s.session.now();
    let answers: Vec<Answer> = s.dock_ui.store.answers.as_ref().map(|(_, r)| r.try_iter().collect()).unwrap_or_default();
    for answer in answers {
        touched = true;
        let dock = s.session.core_mut().dock_mut();
        dock.set_wall_time(wall());
        match answer {
            Answer::Loaded(stored) => {
                let effects = dock.loaded(stored, now);
                let effects = s.session.core_mut().dock_effects(effects);
                drop(effects);
            }
            Answer::Saved(ok) => {
                s.dock_ui.store.writing = false;
                dock.save_done(ok, now);
            }
        }
    }
    let dock = s.session.core_mut().dock_mut();
    dock.set_wall_time(wall());
    if !s.dock_ui.store.writing
        && let Some(file) = dock.take_save(now)
        && let Some((send, _)) = &s.dock_ui.store.answers
    {
        s.dock_ui.store.writing = true;
        let answer = send.clone();
        let waker = s.waker.clone();
        std::thread::Builder::new()
            .name("styk-layouts-save".into())
            .spawn(move || {
                let ok = styk_services::worker::run_future(store.save(&file, wall(), &styk_services::Cancel::new())).is_ok();
                let _ = answer.send(Answer::Saved(ok));
                waker.wake();
            })
            .ok();
    }
    if let Some(deadline) = s.session.core().dock().deadline() {
        tx.wake_after(std::time::Duration::from_millis(deadline.saturating_sub(now).max(1)));
    }
    touched
}

/// The docking model's messages (a refused drop, a layout that did not load) are said over the window, once each.
fn say_dock_messages(s: &mut State) -> bool {
    let current = s.session.core().overlays().messages().current().filter(|m| m.key.starts_with("dock:")).map(|m| (m.id, m.text.clone()));
    if let Some((id, words)) = current
        && s.dock_ui.store.said != Some(id)
    {
        s.dock_ui.store.said = Some(id);
        s.notice = Some((words, Instant::now()));
        return true;
    }
    false
}

/// Saves one saved layout as a `.stylayout` file the person picks.
pub fn export(s: &mut State, tx: &mut Tx, id: String) {
    let dock = s.session.core().dock();
    let name = dock.named().into_iter().find(|n| n.id == id).map(|n| n.name).unwrap_or_else(|| "Layout".into());
    let bytes = match dock.export_layout(&id) {
        Ok(bytes) => bytes,
        Err(message) => {
            s.notice = Some((msg(s, &message), Instant::now()));
            return;
        }
    };
    let options = FileDialogOptions { title: msg(s, &Msg::new("dock.exportLayout")), file_name: Some(format!("{name}.stylayout")), ..Default::default() }.filter("StykAnimate layout", &["stylayout"]);
    tx.save_file(options, move |s: &mut State, result, _tx| match result {
        Ok(Some(path)) => {
            let shown = path.display().to_string();
            let words = match std::fs::write(&path, &bytes) {
                Ok(()) => msg(s, &Msg::new("dock.exported").with("path", shown)),
                Err(error) => msg(s, &Msg::new("dock.fileFailed").with("reason", error.to_string())),
            };
            s.notice = Some((words, Instant::now()));
        }
        Ok(None) => {}
        Err(error) => s.notice = Some((msg(s, &Msg::new("dock.fileFailed").with("reason", error.to_string())), Instant::now())),
    });
}

/// Reads a `.stylayout` file the person picks into a saved layout.
pub fn import(_s: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions { title: "Import layout".into(), ..Default::default() }.filter("StykAnimate layout", &["stylayout"]);
    tx.open_file(options, |s: &mut State, result, _tx| match result {
        Ok(Some(path)) => match std::fs::read(&path) {
            // A layout file is at most 256 KiB: the model refuses a larger one.
            Ok(bytes) => s.dock(DockEvent::ImportLayout(bytes)),
            Err(error) => s.notice = Some((msg(s, &Msg::new("dock.fileFailed").with("reason", error.to_string())), Instant::now())),
        },
        Ok(None) => {}
        Err(error) => s.notice = Some((msg(s, &Msg::new("dock.fileFailed").with("reason", error.to_string())), Instant::now())),
    });
}

