//! Carrying an Electron user's data over to the native app, once, on its first start with a data folder.
//!
//! The native stores read the Electron app's own formats where they keep them (`docs/native/storage-replacement.md` on the `native-next` branch):
//! settings import `editor-settings.json`, the effect presets are `vfx-presets.json`, the project list is
//! `project-library/projects.json` with its pictures, recovery copies are `recovery.styk` and `recovery.json` (and
//! `recovery-<id>.*` for a named slot). So carrying over is placing those files where the native stores look, never
//! over anything the native app already has, and adding the recent files to the project list. My library stays the
//! folder Electron used: its place is recorded (`library-root.txt`) for the host to open.
//!
//! What is read is a folder named explicitly ([`carry_over`]'s `electron`), opened for reading only; nothing in it is
//! changed. Each file is copied staged and renamed. A marker (`carried-over.json`) written last says it is done, so it
//! never runs again; a carry-over cut short runs again on the next start and skips what is already there.

use std::path::{Path, PathBuf};

/// The marker in the native data folder.
pub const MARKER: &str = "carried-over.json";
/// The most bytes one carried file may have (a recovery copy can be a whole project).
const MAX_FILE: u64 = 512 << 20;
/// The most files of the project list's folder (its pictures).
const MAX_FILES: usize = 4096;

/// What was carried over.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The files placed, by their name in the native data folder.
    pub copied: Vec<String>,
    /// Recent files to add to the project list (oldest first), from `recent-files.json`.
    pub recent: Vec<PathBuf>,
    /// My library's folder, when one was given and exists.
    pub library: Option<PathBuf>,
    /// Nothing was done: an earlier start carried everything over.
    pub already: bool,
}

/// Carries over what the Electron app kept in `electron` (its data folder, `%APPDATA%\StykAnimate` for a person) into
/// `native` (the native app's data folder). `library` is the Electron app's My library folder, recorded for the host.
pub fn carry_over(electron: &Path, native: &Path, library: Option<&Path>) -> Result<Report, String> {
    let marker = native.join(MARKER);
    if marker.is_file() {
        return Ok(Report { already: true, ..Report::default() });
    }
    if !plain_dir(electron) {
        return Err(format!("{} is not a folder", electron.display()));
    }
    std::fs::create_dir_all(native).map_err(|error| format!("{}: {error}", native.display()))?;
    let mut report = Report::default();
    let place = |from: PathBuf, to: PathBuf, name: String, report: &mut Report| -> Result<(), String> {
        if to.exists() || !plain_file(&from) {
            return Ok(());
        }
        copy_staged(&from, &to)?;
        report.copied.push(name);
        Ok(())
    };
    // Settings and effect presets: where the native settings storage reads them (its folder is `settings/`). A
    // settings file of the native app's own means it ran before: its settings are not replaced.
    let settings = native.join("settings");
    if !settings.join("settings.json").exists() {
        place(electron.join("editor-settings.json"), settings.join("editor-settings.json"), "settings/editor-settings.json".into(), &mut report)?;
    }
    place(electron.join("vfx-presets.json"), settings.join("vfx-presets.json"), "settings/vfx-presets.json".into(), &mut report)?;
    // The project list and its pictures, unless the native app keeps one already.
    let projects = electron.join("project-library");
    if plain_dir(&projects) && !native.join("project-library").join("projects.json").exists() {
        let mut count = 0;
        for entry in std::fs::read_dir(&projects).map_err(|error| error.to_string())?.flatten() {
            count += 1;
            if count > MAX_FILES {
                break;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            place(entry.path(), native.join("project-library").join(&name), format!("project-library/{name}"), &mut report)?;
        }
    }
    // Recovery copies: the unnamed slot and named ones, by today's names only.
    for entry in std::fs::read_dir(electron).map_err(|error| error.to_string())?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if recovery_name(&name) {
            place(entry.path(), native.join(&name), name, &mut report)?;
        }
    }
    report.recent = recent(&electron.join("recent-files.json"));
    if let Some(library) = library.filter(|library| plain_dir(library)) {
        let file = native.join("library-root.txt");
        if !file.exists() {
            write_staged(&file, library.to_string_lossy().as_bytes())?;
            report.copied.push("library-root.txt".into());
        }
        report.library = Some(library.to_path_buf());
    }
    let summary = format!("{{\"version\":1,\"copied\":{}}}\n", report.copied.len());
    write_staged(&marker, summary.as_bytes())?;
    Ok(report)
}

/// My library's folder recorded by a carry-over, when it still exists.
pub fn library_root(native: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(native.join("library-root.txt")).ok()?;
    let root = PathBuf::from(text.trim());
    plain_dir(&root).then_some(root)
}

/// `recovery.styk`, `recovery.json`, `recovery-<uuid>.styk` and `.json`: today's recovery copies and nothing else.
fn recovery_name(name: &str) -> bool {
    let Some((stem, extension)) = name.rsplit_once('.') else { return false };
    if !matches!(extension, "styk" | "json") {
        return false;
    }
    stem == "recovery" || stem.strip_prefix("recovery-").is_some_and(|id| id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-'))
}

/// The recent files of `recent-files.json` (`{version: 1, entries: [{id, path}]}`, newest first), oldest first.
fn recent(file: &Path) -> Vec<PathBuf> {
    let Ok(bytes) = std::fs::read(file) else { return Vec::new() };
    if bytes.len() > 64 * 1024 {
        return Vec::new();
    }
    let Ok(value) = styk_core::engine::json::parse(&bytes) else { return Vec::new() };
    if value.get("version").and_then(|version| version.as_f64()) != Some(1.0) {
        return Vec::new();
    }
    let mut paths: Vec<PathBuf> = value.get("entries").and_then(|entries| entries.elements()).map(|entries| entries.iter().filter_map(|entry| entry.get("path").and_then(|path| path.as_str()).map(PathBuf::from)).take(20).collect()).unwrap_or_default();
    paths.reverse();
    paths
}

/// A folder that is not a link (a junction or a symbolic link is never followed).
fn plain_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink() && !reparse(&meta))
}

fn plain_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && !meta.file_type().is_symlink() && !reparse(&meta) && meta.len() <= MAX_FILE)
}

#[cfg(windows)]
fn reparse(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn reparse(_: &std::fs::Metadata) -> bool {
    false
}

/// Copied beside its place under a temporary name, then renamed: a copy cut short leaves nothing under the real name.
fn copy_staged(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    }
    let stage = to.with_extension("carrying");
    std::fs::copy(from, &stage).map_err(|error| format!("{}: {error}", from.display()))?;
    std::fs::rename(&stage, to).map_err(|error| {
        let _ = std::fs::remove_file(&stage);
        format!("{}: {error}", to.display())
    })
}

fn write_staged(file: &Path, bytes: &[u8]) -> Result<(), String> {
    let stage = file.with_extension("carrying");
    std::fs::write(&stage, bytes).map_err(|error| format!("{}: {error}", file.display()))?;
    std::fs::rename(&stage, file).map_err(|error| format!("{}: {error}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("styk-carry-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A copy of an Electron profile as it lies on disk, made here (never the person's own).
    fn electron(dir: &Path) {
        std::fs::write(dir.join("editor-settings.json"), br#"{"theme":"light","locale":"de"}"#).unwrap();
        std::fs::write(dir.join("vfx-presets.json"), br#"{"version":1,"presets":[]}"#).unwrap();
        std::fs::create_dir_all(dir.join("project-library")).unwrap();
        std::fs::write(dir.join("project-library").join("projects.json"), br#"{"version":1,"projects":[]}"#).unwrap();
        std::fs::write(dir.join("project-library").join("a.png"), b"png").unwrap();
        std::fs::write(dir.join("recovery.styk"), b"copy").unwrap();
        std::fs::write(dir.join("recovery.json"), b"{}").unwrap();
        std::fs::write(dir.join("recovery-0123abcd-0123-4567-89ab-0123456789ab.styk"), b"named").unwrap();
        std::fs::write(dir.join("telemetry-state.json"), b"{}").unwrap();
        std::fs::write(dir.join("recent-files.json"), br#"{"version":1,"entries":[{"id":"aaaaaaaaaaaaaaaa","path":"C:\\b.styk"},{"id":"bbbbbbbbbbbbbbbb","path":"C:\\a.styk"}]}"#).unwrap();
    }

    #[test]
    fn an_electron_profile_is_carried_over_once_and_never_over_native_data() {
        let (old, new, library) = (scratch("old"), scratch("new"), scratch("library"));
        electron(&old);
        let report = carry_over(&old, &new, Some(&library)).unwrap();
        assert!(new.join("settings").join("editor-settings.json").is_file(), "settings are where the native import reads them");
        assert!(new.join("settings").join("vfx-presets.json").is_file());
        assert!(new.join("project-library").join("projects.json").is_file() && new.join("project-library").join("a.png").is_file());
        assert!(new.join("recovery.styk").is_file() && new.join("recovery-0123abcd-0123-4567-89ab-0123456789ab.styk").is_file());
        assert!(!new.join("telemetry-state.json").exists(), "telemetry is never carried");
        assert_eq!(report.recent, [PathBuf::from("C:\\a.styk"), PathBuf::from("C:\\b.styk")], "oldest first");
        assert_eq!(library_root(&new), Some(library.clone()));
        assert!(new.join(MARKER).is_file());
        // Nothing of the old profile changed.
        assert_eq!(std::fs::read(old.join("editor-settings.json")).unwrap(), br#"{"theme":"light","locale":"de"}"#);
        // Once only.
        assert!(carry_over(&old, &new, Some(&library)).unwrap().already);
        let _ = [&old, &new, &library].map(std::fs::remove_dir_all);
    }

    #[test]
    fn a_native_app_that_ran_before_keeps_its_own_data() {
        let (old, new) = (scratch("old2"), scratch("new2"));
        electron(&old);
        std::fs::create_dir_all(new.join("settings")).unwrap();
        std::fs::write(new.join("settings").join("settings.json"), b"native").unwrap();
        std::fs::write(new.join("recovery.styk"), b"native copy").unwrap();
        let report = carry_over(&old, &new, None).unwrap();
        assert!(!new.join("settings").join("editor-settings.json").exists(), "the native settings are not replaced");
        assert_eq!(std::fs::read(new.join("recovery.styk")).unwrap(), b"native copy");
        assert!(!report.copied.iter().any(|name| name == "recovery.styk"));
        assert!(!new.join("library-root.txt").exists());
        let _ = [&old, &new].map(std::fs::remove_dir_all);
    }
}

// The settings are read back from the platform's own storage (Windows, Linux and Android have one).
#[cfg(all(test, any(windows, target_os = "linux", target_os = "android")))]
mod host_tests {
    /// A carried-over profile starts in its language and theme: the settings land, and the words follow them.
    #[test]
    fn a_carried_over_profile_starts_in_its_language() {
        let dir = std::env::temp_dir().join(format!("styk-carry-host-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (old, new) = (dir.join("electron"), dir.join("native"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("editor-settings.json"), br#"{"theme":"light","locale":"de"}"#).unwrap();
        let mut host = crate::Host::start(crate::Options { user_data: Some(new.clone()), electron: Some(old.clone()), ..crate::Options::new(styk_platform::services(Some(&new)).unwrap()) }).unwrap();
        let started = std::time::Instant::now();
        while host.core.settings().value(styk_core::settings::SettingId::Locale).as_str() != Some("de") {
            assert!(started.elapsed().as_secs() < 30, "the settings loaded");
            host.frame();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // (German has no words for Home yet: the language pass is later work. Settings' own are there.)
        let words = host.core.presentation().text(&styk_core::i18n::Msg::new("settings.language"));
        assert_eq!(words, "Sprache", "the interface speaks the carried-over language");
        assert_eq!(host.core.settings().value(styk_core::settings::SettingId::Theme).as_str(), Some("light"));
        drop(host);
        // The next start reads the native settings it now keeps, with nothing said.
        let mut host = crate::Host::start(crate::Options { user_data: Some(new.clone()), electron: Some(old.clone()), ..crate::Options::new(styk_platform::services(Some(&new)).unwrap()) }).unwrap();
        let started = std::time::Instant::now();
        while host.core.settings().value(styk_core::settings::SettingId::Locale).as_str() != Some("de") {
            assert!(started.elapsed().as_secs() < 30, "the settings loaded again");
            host.frame();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        for _ in 0..40 {
            host.frame();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let notices: Vec<String> = host.take_notices().into_iter().map(|notice| notice.message.key.to_string()).collect();
        assert!(notices.is_empty(), "{notices:?}");
        drop(host);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
