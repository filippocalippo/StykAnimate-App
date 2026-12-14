//! Home's view model (`docs/HOME.md`): the project list as Home shows it, a port of today's `src/home/home-model.mjs` and
//! of the words its cards show (`home-view.mjs`): the scopes above the list with their counts (every project, the pinned
//! ones when there are any, each folder), a search over names and folders, the order (pinned first, then the person's
//! order, saved as `homeSort`), and each project's card: its name, folder, origin, when it was opened and changed, how long
//! it plays, its size, whether its file is gone, and whether it is already open in a tab.
//!
//! The list itself and what the files say are the project list's ([`crate::shell::library`]; the host reads and writes them
//! on a worker). Nothing here touches a disk.

use crate::i18n::{Msg, Presentation};
use crate::shell::library::{matches, FileFacts, Library, Project, Sort, Stats};

/// What a person browses: every project, the pinned ones, or one folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    Pinned,
    Folder(String),
}

impl Scope {
    /// Its title above the list: "All projects", "Pinned", or the folder's name.
    pub fn title(&self, presentation: &Presentation) -> String {
        match self {
            Scope::All => presentation.text(&Msg::new("home.scope.all")),
            Scope::Pinned => presentation.text(&Msg::new("home.scope.pinned")),
            Scope::Folder(name) => name.clone(),
        }
    }

    /// The kind as it crosses to an interface: 0 every project, 1 the pinned ones, 2 a folder.
    pub fn kind(&self) -> u8 {
        match self {
            Scope::All => 0,
            Scope::Pinned => 1,
            Scope::Folder(_) => 2,
        }
    }

    /// The scope of a kind and a folder's name ([`Scope::kind`]).
    pub fn of(kind: u8, folder: &str) -> Scope {
        match kind {
            1 => Scope::Pinned,
            2 => Scope::Folder(folder.to_string()),
            _ => Scope::All,
        }
    }

    /// Whether `project` is in it.
    pub fn holds(&self, project: &Project) -> bool {
        match self {
            Scope::All => true,
            Scope::Pinned => project.pinned,
            Scope::Folder(name) => project.folder == *name,
        }
    }
}

/// The scopes above the list with how many projects each holds: every project, the pinned ones (when any), every folder.
pub fn scopes(library: &Library) -> Vec<(Scope, usize)> {
    let pinned = library.projects.iter().filter(|project| project.pinned).count();
    let mut out = vec![(Scope::All, library.projects.len())];
    if pinned > 0 {
        out.push((Scope::Pinned, pinned));
    }
    out.extend(library.folders.iter().map(|name| (Scope::Folder(name.clone()), library.projects.iter().filter(|project| project.folder == *name).count())));
    out
}

/// A scope that no longer exists (its folder was deleted, the last pin removed) falls back to every project.
pub fn valid_scope(scope: Scope, library: &Library) -> Scope {
    match scope {
        Scope::Folder(name) if library.folders.contains(&name) => Scope::Folder(name),
        Scope::Pinned if library.projects.iter().any(|project| project.pinned) => Scope::Pinned,
        _ => Scope::All,
    }
}

/// Today's `homeSort` words: `recent`, `name`, `modified`.
pub fn sort_of(word: &str) -> Sort {
    match word {
        "name" => Sort::Name,
        "modified" => Sort::Changed,
        _ => Sort::Opened,
    }
}

fn folded(text: &str) -> String {
    #[cfg(feature = "engine")]
    {
        use unicode_normalization::UnicodeNormalization;
        text.nfd().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).collect::<String>().to_lowercase()
    }
    #[cfg(not(feature = "engine"))]
    text.to_lowercase()
}

/// The projects Home shows for a scope, a search and an order: pinned ones lead, then the order (last opened first; by
/// name; last changed first, a file whose change time is unknown last), ties by name and then id, as today.
pub fn visible<'a>(library: &'a Library, facts: &dyn Fn(&Project) -> FileFacts, scope: &Scope, query: &str, sort: Sort) -> Vec<&'a Project> {
    let mut shown: Vec<&Project> = library.projects.iter().filter(|project| scope.holds(project) && matches(project, query)).collect();
    let by_name = |a: &Project, b: &Project| folded(a.name()).cmp(&folded(b.name())).then_with(|| a.id.cmp(&b.id));
    shown.sort_by(|a, b| {
        b.pinned.cmp(&a.pinned).then_with(|| match sort {
            Sort::Opened => b.opened_at.total_cmp(&a.opened_at).then_with(|| by_name(a, b)),
            Sort::Name => by_name(a, b),
            Sort::Changed => {
                let changed = |project: &Project| facts(project).modified.unwrap_or(f64::NEG_INFINITY);
                changed(b).total_cmp(&changed(a)).then_with(|| by_name(a, b))
            }
        })
    });
    shown
}

/// A unit of [`relative_time`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Minute,
    Hour,
    Day,
    Week,
    Month,
    Year,
}

/// A moment as "3 hours ago": the unit and how many, in the largest whole unit; `None` for something that just happened
/// (under a minute, or in the future) or an unknown time. Today's `relativeTime`.
pub fn relative_time(time: f64, now: f64) -> Option<(u64, Unit)> {
    if !time.is_finite() {
        return None;
    }
    let elapsed = now - time;
    if elapsed < 60_000.0 {
        return None;
    }
    const UNITS: [(Unit, f64); 6] = [(Unit::Year, 31_536_000_000.0), (Unit::Month, 2_592_000_000.0), (Unit::Week, 604_800_000.0), (Unit::Day, 86_400_000.0), (Unit::Hour, 3_600_000.0), (Unit::Minute, 60_000.0)];
    UNITS.iter().find(|(_, size)| elapsed >= *size).map(|(unit, size)| ((elapsed / size).floor() as u64, *unit))
}

/// A moment in the interface's words: "Just now", "5 minutes ago", "3 weeks ago". Today's app shows a date once a moment is
/// a month old; the core has no date formatter, so it says how many months or years ago.
pub fn ago(time: f64, now: f64, presentation: &Presentation) -> String {
    match relative_time(time, now) {
        None => presentation.text(&Msg::new("home.time.now")),
        Some((count, unit)) => {
            let key = match unit {
                Unit::Minute => "native.time.minutesAgo",
                Unit::Hour => "native.time.hoursAgo",
                Unit::Day => "native.time.daysAgo",
                Unit::Week => "native.time.weeksAgo",
                Unit::Month => "native.time.monthsAgo",
                Unit::Year => "native.time.yearsAgo",
            };
            presentation.text(&Msg::new(key).with("count", count as f64))
        }
    }
}

/// How long a project plays, in seconds, from its counts; `None` when they are unknown.
pub fn play_seconds(stats: Option<Stats>) -> Option<f64> {
    stats.filter(|stats| stats.fps > 0.0).map(|stats| f64::from(stats.frames) / stats.fps)
}

/// A file size in the largest unit that keeps it readable, as today's `fileSize`: kilobytes (at least 1, whole) under a
/// megabyte, megabytes to a tenth above. `(value, megabytes)`.
pub fn file_size(bytes: Option<u64>) -> Option<(f64, bool)> {
    let bytes = bytes? as f64;
    Some(if bytes < 1024.0 * 1024.0 { ((bytes / 1024.0).round().max(1.0), false) } else { ((bytes / 1024.0 / 1024.0 * 10.0).round() / 10.0, true) })
}

/// Where a project came from, by its file's extension: the app's own format, Pivot or Stick Nodes.
pub fn origin(extension: &str) -> &'static str {
    match extension.to_ascii_lowercase().as_str() {
        "piv" => "pivot",
        "stknds" => "sticknodes",
        _ => "styk",
    }
}

/// A project as Home's card shows it, in the interface's language.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub id: String,
    pub name: String,
    /// Its folder on Home, or empty.
    pub folder: String,
    pub pinned: bool,
    /// Its file was moved or deleted (or may no longer be reached): opening it says so.
    pub missing: bool,
    /// It is open in a tab already: opening it brings that tab to the front.
    pub open: bool,
    /// `styk`, `pivot` or `sticknodes`.
    pub origin: &'static str,
    /// The origin's words for a project that is not the app's own ("Pivot", "Stick Nodes"); empty for the app's own.
    pub origin_label: String,
    /// When it was last opened: "5 minutes ago".
    pub opened: String,
    /// When its file last changed, or empty when that is not known.
    pub changed: String,
    /// How long it plays ("2.5 s"), or empty.
    pub length: String,
    /// Its file's size ("12 kB", "1.4 MB"), or empty.
    pub size: String,
    /// A picture of it is stored (the host's `previews/<id>.png`).
    pub preview: bool,
}

/// The card of `project`.
pub fn card(project: &Project, facts: FileFacts, open: bool, now: f64, presentation: &Presentation) -> Card {
    let origin = origin(&project.extension());
    Card {
        id: project.id.clone(),
        name: project.name().to_string(),
        folder: project.folder.clone(),
        pinned: project.pinned,
        missing: facts.missing,
        open,
        origin,
        origin_label: match origin {
            "pivot" => presentation.text(&Msg::new("home.origin.pivot")),
            "sticknodes" => presentation.text(&Msg::new("home.origin.sticknodes")),
            _ => String::new(),
        },
        opened: ago(project.opened_at, now, presentation),
        changed: facts.modified.map(|modified| ago(modified, now, presentation)).unwrap_or_default(),
        length: play_seconds(project.stats).map(|seconds| presentation.text(&Msg::new("home.project.length").with("seconds", presentation.number_fixed(seconds, 1)))).unwrap_or_default(),
        size: file_size(facts.bytes)
            .map(|(value, megabytes)| presentation.text(&Msg::new(if megabytes { "native.size.megabytes" } else { "native.size.kilobytes" }).with("value", presentation.number(value))))
            .unwrap_or_default(),
        preview: project.preview,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(name: &str, folder: &str, pinned: bool, opened_at: f64) -> Project {
        Project { id: name.to_lowercase(), path: format!("/work/{name}.styk"), name: None, read_only: false, pinned, folder: folder.into(), opened_at, stats: None, preview: false }
    }

    fn names(list: Vec<&Project>) -> Vec<&str> {
        list.into_iter().map(Project::name).collect()
    }

    // Today's `tests/home-model.test.mjs` cases.
    #[test]
    fn a_project_is_the_apps_own_pivot_or_stick_nodes_by_its_extension() {
        assert_eq!((origin("styk"), origin("PIV"), origin("stknds"), origin("json")), ("styk", "pivot", "sticknodes", "styk"));
    }

    #[test]
    fn pinned_projects_lead_then_the_chosen_order_and_ties_fall_back_to_the_name() {
        let library = Library {
            projects: vec![project("Bravo", "", false, 30.0), project("alpha", "", false, 10.0), project("Charlie", "", true, 20.0), project("Delta", "", false, 30.0)],
            folders: Vec::new(),
        };
        let modified = |project: &Project| FileFacts { modified: match project.name() { "Bravo" => Some(1.0), "alpha" => Some(3.0), "Charlie" => Some(2.0), _ => None }, ..FileFacts::default() };
        assert_eq!(names(visible(&library, &modified, &Scope::All, "", Sort::Opened)), ["Charlie", "Bravo", "Delta", "alpha"]);
        assert_eq!(names(visible(&library, &modified, &Scope::All, "", Sort::Name)), ["Charlie", "alpha", "Bravo", "Delta"]);
        assert_eq!(names(visible(&library, &modified, &Scope::All, "", Sort::Changed)), ["Charlie", "alpha", "Bravo", "Delta"], "an unknown change time goes last");
    }

    #[test]
    fn a_scope_a_search_and_an_order_make_the_visible_list_and_the_scopes_count_their_projects() {
        let library = Library { projects: vec![project("Walk", "Practice", false, 0.0), project("Run", "Practice", true, 0.0), project("Logo", "Clients", false, 0.0)], folders: vec!["Practice".into(), "Clients".into(), "Empty".into()] };
        let none = |_: &Project| FileFacts::default();
        assert_eq!(names(visible(&library, &none, &Scope::Folder("Practice".into()), "", Sort::Name)), ["Run", "Walk"]);
        assert_eq!(names(visible(&library, &none, &Scope::Pinned, "", Sort::Opened)), ["Run"]);
        assert_eq!(names(visible(&library, &none, &Scope::All, "lo", Sort::Name)), ["Logo"]);
        assert_eq!(scopes(&library), [(Scope::All, 3), (Scope::Pinned, 1), (Scope::Folder("Practice".into()), 2), (Scope::Folder("Clients".into()), 1), (Scope::Folder("Empty".into()), 0)]);
        let unpinned = Library { projects: vec![project("Walk", "", false, 0.0)], folders: vec!["Practice".into()] };
        assert_eq!(scopes(&unpinned).len(), 2, "Pinned shows only when something is pinned");
        assert_eq!(valid_scope(Scope::Folder("Gone".into()), &unpinned), Scope::All);
        assert_eq!(valid_scope(Scope::Pinned, &unpinned), Scope::All);
        assert_eq!(valid_scope(Scope::Folder("Practice".into()), &unpinned), Scope::Folder("Practice".into()));
    }

    #[test]
    fn times_read_as_how_long_ago_in_the_largest_whole_unit() {
        let now = 1_790_000_000_000.0;
        assert_eq!(relative_time(now - 30_000.0, now), None, "under a minute is now");
        assert_eq!(relative_time(now + 60_000.0, now), None, "the future is now");
        assert_eq!(relative_time(now - 5.0 * 60_000.0, now), Some((5, Unit::Minute)));
        assert_eq!(relative_time(now - 3.0 * 3_600_000.0, now), Some((3, Unit::Hour)));
        assert_eq!(relative_time(now - 9.0 * 86_400_000.0, now), Some((1, Unit::Week)));
        assert_eq!(relative_time(now - 400.0 * 86_400_000.0, now), Some((1, Unit::Year)));
        assert_eq!(relative_time(f64::NAN, now), None);
        let presentation = Presentation::english();
        assert_eq!(ago(now - 3.0 * 3_600_000.0, now, &presentation), "3 hours ago");
        assert_eq!(ago(now - 60_000.0, now, &presentation), "1 minute ago");
        assert_eq!(ago(now, now, &presentation), "Just now");
    }

    #[test]
    fn length_and_size_read_from_the_stored_counts() {
        assert_eq!(play_seconds(Some(Stats { frames: 48, fps: 24.0, width: 1, height: 1 })), Some(2.0));
        assert_eq!(play_seconds(Some(Stats { frames: 48, fps: 0.0, width: 1, height: 1 })), None);
        assert_eq!(play_seconds(None), None);
        assert_eq!(file_size(Some(10)), Some((1.0, false)), "never under one kilobyte");
        assert_eq!(file_size(Some(200 * 1024)), Some((200.0, false)));
        assert_eq!(file_size(Some(1536 * 1024)), Some((1.5, true)));
        assert_eq!(file_size(None), None);
        let presentation = Presentation::english();
        let mut walk = project("Walk", "", false, 0.0);
        walk.stats = Some(Stats { frames: 60, fps: 24.0, width: 1, height: 1 });
        let card = card(&walk, FileFacts { missing: false, modified: None, bytes: Some(1536 * 1024) }, true, 0.0, &presentation);
        assert_eq!((card.length.as_str(), card.size.as_str(), card.open, card.changed.as_str()), ("2.5 s", "1.5 MB", true, ""));
    }
}
