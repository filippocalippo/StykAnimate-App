//! The application menus: the mark's StykAnimate menu and the menus it leads with (SH-057 to SH-065).
//!
//! What a menu holds and in which order is today's `src/application-menu.mjs` (`applicationMenuItems`, and `markMenuItems` for the mark's),
//! `showMenu` in `src/app.mjs`, row for row: the registry command a row runs, its glyph, its catalogue label, and when it is
//! disabled. Everything else a row shows comes from the one registry at display time (`overlay::menu::Item::shortcuts` reads
//! the user's first binding, `Info::danger` colours a delete). Nothing here runs a command: a row carries its `CommandId`
//! and the overlay host reports it to `Core::dispatch`, which answers `Effect::NotAvailable` for a feature not ported yet.
//!
//! [`Facts`] is the small state the rows depend on, read by the core from its owners (`Core::menu_facts`) and handed in, so the
//! rows are a pure function of it and the language.

use crate::commands::CommandId as C;
use crate::i18n::{Label, Presentation};
use crate::identity::DocumentId;
use crate::overlay::menu::{Entry, Item, RowAction};

/// The application menus, in the order the mark lists them (`data-app-menu`: `file`, `edit`, `view`, `editor`, `animation`, `help`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppMenu {
    File,
    Edit,
    View,
    /// The Joint menu (`editor`): the selected joint's segment and branch.
    Joint,
    Animation,
    Help,
}

impl AppMenu {
    pub const ALL: [AppMenu; 6] = [AppMenu::File, AppMenu::Edit, AppMenu::View, AppMenu::Joint, AppMenu::Animation, AppMenu::Help];

    /// Today's `data-app-menu` value.
    pub const fn id(self) -> &'static str {
        match self {
            AppMenu::File => "file",
            AppMenu::Edit => "edit",
            AppMenu::View => "view",
            AppMenu::Joint => "editor",
            AppMenu::Animation => "animation",
            AppMenu::Help => "help",
        }
    }

    /// The catalogue key of the menu's name (`chrome.*`).
    pub const fn label(self) -> &'static str {
        match self {
            AppMenu::File => "chrome.file",
            AppMenu::Edit => "chrome.edit",
            AppMenu::View => "chrome.view",
            AppMenu::Joint => "chrome.joint",
            AppMenu::Animation => "chrome.animation",
            AppMenu::Help => "chrome.help",
        }
    }
}

/// What the desktop shell can do (today's `desktop?.newWindow`, `listRecentFiles`, ...): a row it lacks is disabled or absent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Desktop {
    pub new_window: bool,
    pub recent_files: bool,
    pub feedback: bool,
    pub updates: bool,
    /// The packaged app's anonymous statistics (today's `getStatsState`): Help then offers Privacy and the website.
    pub statistics: bool,
}

impl Desktop {
    /// The desktop application with every capability (the packaged app).
    pub const FULL: Desktop = Desktop { new_window: true, recent_files: true, feedback: true, updates: true, statistics: true };
}

/// A panel of the View > Panels submenu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Properties,
    Vfx,
    Library,
    Structure,
    Timeline,
}

/// One open project, as the open-projects submenu lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub id: DocumentId,
    /// Its name; empty for an untitled project.
    pub name: String,
}

/// The state the menus' rows depend on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// A figure is selected (`editor.object`).
    pub figure: bool,
    /// One joint of a figure that is not a movieclip is selected: the Joint menu works.
    pub joint: bool,
    pub desktop: Desktop,
    /// The view toggles that are on (a row of a toggle command shows a check).
    pub on: Vec<C>,
    /// The panels that show.
    pub panels: Vec<Panel>,
    /// The open projects, in tab order.
    pub projects: Vec<Project>,
    /// The project in front.
    pub front: Option<DocumentId>,
    /// The selected figure is a movieclip.
    pub movieclip: bool,
    /// How many figures are selected.
    pub count: usize,
    /// Isolate is on (`toggle-isolate`): a joint's drag poses it alone.
    pub isolating: bool,
}

impl Facts {
    fn checked(&self, command: C) -> bool {
        self.on.contains(&command)
    }
}

impl Default for Facts {
    /// A window with no selection and nothing open, on the packaged desktop; the stage's overlay flags at their starting
    /// state (Joints, Onion skin and Loop on).
    fn default() -> Facts {
        Facts { figure: false, joint: false, desktop: Desktop::FULL, on: vec![C::ToggleHandles, C::ToggleOnion, C::ToggleLoop], panels: Vec::new(), projects: Vec::new(), front: None, movieclip: false, count: 0, isolating: false }
    }
}

/// The view toggles whose rows show a check (today's `TOGGLE_STATES`, the ones the menus carry).
pub const TOGGLES: [C; 5] = [C::ToggleHandles, C::ToggleMotionPaths, C::ToggleGrid, C::ToggleOnion, C::ToggleLoop];

struct Builder<'a> {
    presentation: &'a Presentation,
    facts: &'a Facts,
}

impl Builder<'_> {
    fn text(&self, key: &'static str) -> String {
        self.presentation.label(&Label::key(key))
    }

    /// A row of a command: glyph, catalogue label and (when it applies) the disabled state.
    fn row(&self, command: C, icon: &str, key: &'static str, disabled: bool) -> Entry {
        let checked = TOGGLES.contains(&command).then(|| self.facts.checked(command));
        Entry::Item(Item { icon: Some(icon.to_owned()), checked, disabled, danger: command.info().danger, ..Item::new(command, self.text(key)) })
    }

    fn on(&self, command: C, icon: &str, key: &'static str) -> Entry {
        self.row(command, icon, key, false)
    }

    /// A row that needs a selected figure.
    fn figure(&self, command: C, icon: &str, key: &'static str) -> Entry {
        self.row(command, icon, key, !self.facts.figure)
    }

    /// A row that needs one joint of a figure.
    fn segment(&self, command: C, icon: &str, key: &'static str) -> Entry {
        self.row(command, icon, key, !self.facts.joint)
    }

    /// A row that opens a submenu: it names no command (the host never reports it).
    fn submenu(&self, label: String, icon: Option<&str>, disabled: bool, children: Vec<Entry>) -> Entry {
        Entry::Item(Item { icon: icon.map(str::to_owned), disabled, submenu: Some(children), ..Item::new(C::Menu, label) })
    }

    fn menu(&self, menu: AppMenu) -> Vec<Entry> {
        use Entry::Separator as Rule;
        let desktop = self.facts.desktop;
        match menu {
            AppMenu::File => vec![
                self.on(C::Home, "home", "commands.home"),
                Rule,
                self.on(C::New, "plus", "applicationMenu.newAnimation"),
                self.row(C::NewWindow, "plus", "applicationMenu.newWindow", !desktop.new_window),
                self.on(C::Open, "folder", "applicationMenu.openProject"),
                self.row(C::OpenRecent, "clock", "applicationMenu.openRecent", !desktop.recent_files),
                Rule,
                self.on(C::Save, "save", "common.save"),
                self.on(C::SaveAs, "save", "common.saveAs"),
                self.on(C::Rename, "file", "applicationMenu.renameProject"),
                self.on(C::CloseProject, "close", "commands.closeProject"),
                Rule,
                self.submenu(self.text("applicationMenu.import"), Some("import"), false, vec![
                    self.on(C::Import, "import", "applicationMenu.importFigures"),
                    self.on(C::ImportSprite, "image", "applicationMenu.importSpriteImage"),
                    self.on(C::ImportBackground, "image", "applicationMenu.importBackground"),
                ]),
                self.figure(C::ExportStkz, "person", "applicationMenu.saveFigure"),
                self.on(C::Export, "export", "common.export"),
            ],
            AppMenu::Edit => vec![
                self.on(C::Undo, "undo", "common.undo"),
                self.on(C::Redo, "redo", "common.redo"),
                Rule,
                self.figure(C::Copy, "duplicate", "common.copy"),
                self.on(C::Paste, "clipboard", "common.paste"),
                self.on(C::PasteInPlace, "clipboard", "applicationMenu.pasteInPlace"),
                self.figure(C::Duplicate, "duplicate", "applicationMenu.duplicateSelection"),
                self.figure(C::Delete, "trash", "applicationMenu.deleteSelection"),
                Rule,
                self.on(C::SelectAll, "cursor", "applicationMenu.selectAll"),
                self.on(C::SelectInvert, "cursor", "applicationMenu.invertSelection"),
                Rule,
                self.on(C::Settings, "settings", "applicationMenu.preferences"),
            ],
            AppMenu::View => vec![
                self.on(C::ZoomIn, "plus", "applicationMenu.zoomIn"),
                self.on(C::ZoomOut, "minus", "applicationMenu.zoomOut"),
                self.on(C::ZoomReset, "frame", "applicationMenu.fitCanvas"),
                self.figure(C::ZoomSelection, "center", "applicationMenu.fitSelection"),
                Rule,
                self.on(C::ToggleHandles, "joints", "applicationMenu.joints"),
                self.on(C::ToggleMotionPaths, "motion-path", "applicationMenu.motionPaths"),
                self.on(C::ToggleOnion, "onion", "applicationMenu.onionSkin"),
                self.on(C::ToggleGrid, "grid", "applicationMenu.grid"),
                Rule,
                self.on(C::SceneSettings, "scene", "applicationMenu.sceneProperties"),
                Rule,
                self.panels(),
                self.on(C::LayoutFocus, "maximize", "applicationMenu.focusMode"),
                self.on(C::LayoutMenu, "layout", "applicationMenu.layout"),
            ],
            AppMenu::Joint => vec![
                self.segment(C::SegmentValues, "sliders", "applicationMenu.exactValues"),
                Rule,
                self.segment(C::SplitSegment, "split", "applicationMenu.splitSegment"),
                self.segment(C::UnsplitSegment, "builder-unsplit", "applicationMenu.removeJointKeepEnds"),
                self.segment(C::OriginSegment, "origin", "applicationMenu.setAsOrigin"),
                Rule,
                self.submenu(self.text("common.duplicate"), Some("duplicate"), !self.facts.joint, vec![
                    self.segment(C::DuplicateSegment, "duplicate", "applicationMenu.duplicateSegment"),
                    self.segment(C::DuplicateBranch, "duplicate", "applicationMenu.duplicateBranch"),
                ]),
                self.submenu(self.text("applicationMenu.flip"), Some("flip"), !self.facts.joint, vec![
                    self.segment(C::MirrorSegment, "flip", "applicationMenu.flipSegmentHorizontally"),
                    self.segment(C::MirrorSegmentVertical, "flip-vertical", "applicationMenu.flipSegmentVertically"),
                    Rule,
                    self.segment(C::MirrorBranch, "flip", "applicationMenu.flipBranchHorizontally"),
                    self.segment(C::MirrorBranchVertical, "flip-vertical", "applicationMenu.flipBranchVertically"),
                ]),
                self.submenu(self.text("applicationMenu.arrange"), Some("layers"), !self.facts.joint, vec![
                    self.segment(C::SegmentOrderFront, "bring-to-front", "applicationMenu.bringSegmentToFront"),
                    self.segment(C::SegmentOrderUp, "up", "applicationMenu.bringSegmentForward"),
                    self.segment(C::SegmentOrderDown, "down", "applicationMenu.sendSegmentBackward"),
                    self.segment(C::SegmentOrderBack, "send-to-back", "applicationMenu.sendSegmentToBack"),
                ]),
                Rule,
                self.segment(C::DeleteSingleSegment, "trash", "applicationMenu.deleteSegment"),
                self.segment(C::DeleteSegment, "trash", "applicationMenu.deleteBranch"),
            ],
            AppMenu::Animation => vec![
                self.on(C::Play, "play", "applicationMenu.playPause"),
                self.on(C::ToggleLoop, "loop", "applicationMenu.loop"),
                Rule,
                self.on(C::FirstFrame, "first", "applicationMenu.firstFrame"),
                self.on(C::PreviousFrame, "previous", "applicationMenu.previousFrame"),
                self.on(C::NextFrame, "next", "applicationMenu.nextFrame"),
                self.on(C::LastFrame, "last", "applicationMenu.lastFrame"),
                Rule,
                self.on(C::AddFrame, "plus", "applicationMenu.addFrame"),
                Rule,
                self.submenu(self.text("applicationMenu.movieclip"), Some("frame"), false, vec![
                    self.on(C::MovieclipNew, "frame", "applicationMenu.newMovieclip"),
                    self.figure(C::MovieclipCreate, "frame", "applicationMenu.movieclipFromSelection"),
                    self.on(C::MovieclipRange, "frame", "applicationMenu.movieclipFromFrameRange"),
                ]),
                Rule,
                self.on(C::DeleteFrame, "trash", "applicationMenu.deleteKeyframe"),
            ],
            AppMenu::Help => {
                // Today's Help (12 November): Tutorials after the shortcuts; Privacy and the website only with statistics.
                let mut rows = vec![self.on(C::Help, "help", "applicationMenu.keyboardShortcuts"), self.on(C::Tutorials, "learn", "commands.tutorials"), self.on(C::Performance, "activity", "applicationMenu.performance")];
                if desktop.feedback {
                    rows.extend([Rule, self.on(C::Feedback, "help", "applicationMenu.sendFeedbackReportABug")]);
                }
                if desktop.updates {
                    rows.extend([Rule, self.on(C::CheckUpdates, "import", "applicationMenu.checkForUpdates"), self.on(C::ReleaseNotes, "file", "applicationMenu.whatSNew"), self.on(C::Donate, "help", "applicationMenu.supportDevelopment")]);
                }
                if desktop.statistics {
                    rows.extend([Rule, self.on(C::Privacy, "settings", "commands.privacy"), self.on(C::Website, "help", "applicationMenu.stykanimateWebsite")]);
                }
                rows
            }
        }
    }

    /// View > Panels: each panel checked while it shows.
    fn panels(&self) -> Entry {
        let panel = |command: C, shown: Panel, icon: &str, label: Label| {
            Entry::Item(Item { icon: Some(icon.to_owned()), checked: Some(self.facts.panels.contains(&shown)), ..Item::new(command, self.presentation.label(&label)) })
        };
        self.submenu(self.text("app.panels"), Some("layout"), false, vec![
            panel(C::PanelToggleProperties, Panel::Properties, "inspector", Label::key("app.properties")),
            panel(C::PanelToggleVfx, Panel::Vfx, "fx", Label::plain("VFX")),
            panel(C::PanelToggleLibrary, Panel::Library, "library", Label::key("app.library")),
            panel(C::PanelToggleStructure, Panel::Structure, "structure", Label::key("app.structure")),
            panel(C::PanelToggleTimeline, Panel::Timeline, "timeline", Label::key("app.timeline")),
        ])
    }

    /// The open projects as a submenu, for two or more (`openProjectsMenu`).
    fn projects(&self) -> Option<Entry> {
        if self.facts.projects.len() < 2 {
            return None;
        }
        let rows = self.facts.projects.iter().map(|project| {
            let name = if project.name.is_empty() { self.text("app.untitled") } else { project.name.clone() };
            Entry::Item(Item { checked: Some(self.facts.front == Some(project.id)), ..Item::new(RowAction::Document(project.id), name) })
        });
        Some(self.submenu(self.text("projectTabs.openProjects"), Some("layers"), false, rows.collect()))
    }

    /// Today's `markMenuItems`: Search commands, the six application menus as submenus, the open projects where two or more
    /// are open, then Settings. Every other command has its home in one of those menus, the band or the canvas.
    fn mark(&self) -> Vec<Entry> {
        use Entry::Separator as Rule;
        // The palette's row shows its first key only (Ctrl+P), from the registry.
        let mut rows = vec![self.on(C::CommandPalette, "search", "overlays.palette.open"), Rule];
        rows.extend(AppMenu::ALL.iter().map(|menu| self.submenu(self.text(menu.label()), None, false, self.menu(*menu))));
        if let Some(projects) = self.projects() {
            rows.extend([Rule, projects]);
        }
        rows.extend([Rule, self.on(C::Settings, "settings", "app.settings")]);
        rows
    }
}

/// The selection's menu (Properties' more button on the desktop; on a phone, its pill's more button and a long press on its
/// name): today's `objectMenuItems` in Animate, its less frequent commands under names, a family in a submenu, Delete last.
/// Build's own menu is Build's.
pub fn object(facts: &Facts, presentation: &Presentation) -> Vec<Entry> {
    use Entry::Separator as Rule;
    let builder = Builder { presentation, facts };
    let none = !facts.figure;
    let label = |key: &'static str| Entry::Label(builder.text(key));
    let mut rows = vec![
        label("studioShell.edit"),
        builder.row(C::Duplicate, "duplicate", "common.duplicate", none),
        builder.row(C::Mirror, "flip", "studioShell.flipHorizontally", none),
        builder.row(C::Rotate, "rotate", "studioShell.rotate15", none),
        builder.row(C::Center, "center", "studioShell.center", none),
        builder.row(C::ResetPose, "undo", "studioShell.resetPose", none),
        builder.row(C::ToggleIsolate, "detach", if facts.isolating { "studioShell.stopIsolatingJoint" } else { "studioShell.isolateJoint" }, none),
        Rule,
        label("studioShell.arrange"),
        builder.row(C::SelectionUp, "bring-to-front", "studioShell.bringForward", none),
        builder.row(C::SelectionDown, "send-to-back", "studioShell.sendBackward", none),
        Rule,
        builder.submenu(builder.text("studioShell.movieclip"), Some("frame"), false, vec![
            builder.row(C::MovieclipCreate, "frame", "studioShell.createMovieclip", none),
            builder.row(C::MovieclipEdit, "frame", "studioShell.editMovieclip", !facts.movieclip),
            builder.on(C::MovieclipRange, "frame", "studioShell.movieclipFromFrames"),
        ]),
        builder.row(C::AddToLibrary, "plus", "studioShell.addToLibrary", none),
    ];
    if facts.figure && !facts.movieclip {
        rows.push(builder.row(C::EditInBuildMode, "nodes", "studioShell.editInBuild", facts.count != 1));
    }
    rows.extend([Rule, builder.row(C::Delete, "trash", "common.delete", none)]);
    rows
}

/// A project tab's menu (today's `projectMenuItems`; on a phone, a long press on a project in the switcher): another tab
/// offers to switch to it or close it, the one in front Save, Save as, Rename, Close and Close saved projects.
pub fn tab(project: DocumentId, facts: &Facts, presentation: &Presentation) -> Vec<Entry> {
    use Entry::Separator as Rule;
    let builder = Builder { presentation, facts };
    if facts.front != Some(project) {
        return vec![
            Entry::Item(Item { icon: Some("layers".into()), ..Item::new(RowAction::Document(project), builder.text("projectTabs.switchToThisProject")) }),
            builder.on(C::CloseProject, "close", "commands.closeProject"),
        ];
    }
    vec![
        builder.on(C::Save, "save", "common.save"),
        builder.on(C::SaveAs, "save", "common.saveAs"),
        builder.on(C::Rename, "file", "commands.rename"),
        Rule,
        builder.on(C::CloseProject, "close", "commands.closeProject"),
        builder.row(C::CloseSavedProjects, "close", "commands.closeSavedProjects", facts.projects.len() < 2),
    ]
}

/// The rows of one application menu.
pub fn application(menu: AppMenu, facts: &Facts, presentation: &Presentation) -> Vec<Entry> {
    Builder { presentation, facts }.menu(menu)
}

/// The mark's StykAnimate menu: Search commands, the six application menus as submenus, the open projects when two or more are
/// open, and Settings.
pub fn mark(facts: &Facts, presentation: &Presentation) -> Vec<Entry> {
    Builder { presentation, facts }.mark()
}

/// What the stage's context menu is opened over: empty canvas, or the figures it selected (named by `name` for one,
/// counted for more), with whether the press named a joint of a figure that is not a movieclip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CanvasTarget {
    Empty,
    Figures { name: Option<String>, count: usize, joint: bool, joined: bool },
}

/// The stage's context menu (today's canvas menus, revision 5: `src/app.mjs`'s `contextmenu` handler): named groups, the
/// rarer paste kinds in a submenu, and Delete last.
/// A row whose command has no handler yet shows disabled, never as a row that does nothing.
pub fn canvas(target: &CanvasTarget, facts: &Facts, presentation: &Presentation) -> Vec<Entry> {
    canvas_ported(canvas_rows(target, facts, presentation))
}

/// Rows whose command has no handler yet show disabled (Scene properties is the core's own).
fn canvas_ported(entries: Vec<Entry>) -> Vec<Entry> {
    entries.into_iter().map(|entry| match entry {
        Entry::Item(mut item) => {
            if let RowAction::Command(id) = item.action && id.info().owner == crate::commands::Owner::NotYet && id != C::SceneSettings { item.disabled = true; }
            item.submenu = item.submenu.map(canvas_ported);
            Entry::Item(item)
        }
        other => other,
    }).collect()
}

/// The Add menu beside the rail's + (today's `addMenuItems` for Animate): what can be added to the scene. The project's
/// own figures and the examples' animations are not listed yet; a row whose command has no handler shows disabled.
pub fn add(facts: &Facts, presentation: &Presentation) -> Vec<Entry> {
    let b = Builder { presentation, facts };
    use Entry::Separator as Rule;
    canvas_ported(vec![
        b.on(C::AddFigure, "person", "app.stickFigure"),
        b.on(C::AddText, "text", "app.text"),
        b.on(C::ImportSprite, "image", "app.image"),
        b.on(C::Import, "import", "app.importFigures"),
        b.on(C::MovieclipNew, "frame", "app.movieclip"),
        b.figure(C::MovieclipCreate, "frame", "app.movieclipFromSelection"),
        b.on(C::MovieclipRange, "frame", "app.movieclipFromFrames"),
        Rule,
        b.submenu(b.text("app.examples"), Some("layers"), false, vec![b.on(C::RigExamples, "person", "app.rigExamples2")]),
    ])
}

fn canvas_rows(target: &CanvasTarget, facts: &Facts, presentation: &Presentation) -> Vec<Entry> {
    let builder = Builder { presentation, facts };
    let b = &builder;
    use Entry::Separator as Rule;
    let paste_kinds = || vec![
        b.on(C::PasteInPlace, "clipboard", "app.pasteInPlace"),
        b.on(C::PasteInstance, "clipboard", "app.pasteInstance"),
        b.on(C::PasteUnique, "duplicate", "app.pasteUniqueCopy"),
    ];
    match target {
        CanvasTarget::Empty => {
            let mut rows = vec![Entry::Label(b.text("common.paste")), b.on(C::Paste, "clipboard", "common.paste")];
            rows.extend(paste_kinds());
            rows.extend([Rule, b.on(C::SelectAll, "cursor", "app.selectAll"), Rule, b.on(C::SceneSettings, "scene", "app.sceneProperties"), b.on(C::ZoomReset, "fit", "app.fitCanvas")]);
            rows
        }
        CanvasTarget::Figures { name, count, joint, joined } => {
            let title = if *count > 1 {
                presentation.text(&crate::i18n::Msg::count("counts.figures", *count as f64))
            } else {
                name.clone().filter(|name| !name.is_empty()).unwrap_or_else(|| b.text("app.figure"))
            };
            let mut rows = vec![
                Entry::Label(title),
                b.on(C::Copy, "duplicate", "common.copy"),
                b.on(C::Paste, "clipboard", "common.paste"),
                b.submenu(b.text("app.pasteAs"), Some("clipboard"), false, paste_kinds()),
                b.on(C::Duplicate, "duplicate", "common.duplicate"),
                Rule,
                b.on(C::Mirror, "flip", "app.flipHorizontally"),
                b.on(C::MirrorVertical, "flip-vertical", "app.flipVertically"),
                b.on(C::JoinFigure, if *joined { "detach" } else { "link" }, if *joined { "app.unjoinFigure" } else { "app.joinFigure" }),
            ];
            if *joint { rows.push(b.on(C::DisconnectSegment, "cut", "app.disconnectSegment")); }
            rows.push(b.on(C::CameraFollow, "camera", "app.followWithCamera"));
            if *joint { rows.push(b.on(C::SegmentValues, "sliders", "app.exactValues")); }
            rows.push(b.on(C::SelectionMore, "more", "app.moreFigureActions"));
            rows.extend([Rule, b.row(C::EditInBuildMode, "nodes", "app.editInBuild", *count != 1), Rule, b.on(C::Delete, "trash", "common.delete")]);
            rows
        }
    }
}

#[cfg(feature = "engine")]
impl crate::app::Core {
    /// The registry and menus share this exact set. A command-state refresh need not copy project
    /// names and panel IDs merely to know whether a view option is on.
    pub(crate) fn checked_commands(&self) -> Vec<C> {
        use crate::settings::SettingId as S;
        let setting = |id| self.settings().value(id).as_bool().unwrap_or(false);
        [
            (C::ToggleHandles, setting(S::ShowHandles)),
            (C::ToggleMotionPaths, setting(S::MotionPaths)),
            (C::ToggleGrid, setting(S::CanvasGrid)),
            (C::ToggleOnion, self.timeline().model().onion.on),
            (C::ToggleLoop, self.settings().animation().loop_playback),
        ]
        .into_iter()
        .filter_map(|(command, on)| on.then_some(command))
        .collect()
    }

    /// The state the menus' rows depend on, read from the owners that hold it: the selection of the project in front (only the
    /// reads that never evaluate), the settings, the dock's visible panels and the open projects.
    ///
    /// Opening a menu never evaluates or scans a frame: the selection is read from the session, and what kind of figure it is from
    /// the Inspector's resolved instance facts ([`crate::inspector::Panel::instance_of`]). While those are pending the Joint rows are
    /// disabled, as the Inspector's own controls are (today's menu always has the frame at hand; the other answer, no selection,
    /// would be wrong for a figure that is selected).
    ///
    /// The View checks are live: Joints, Motion paths and Grid are the stage's settings, Onion skin the timeline's switch,
    /// Loop the playback setting.
    pub fn menu_facts(&self) -> Facts {
        use crate::inspector::facts;
        let on = self.checked_commands();
        let panels = [(Panel::Properties, "properties"), (Panel::Vfx, "vfx"), (Panel::Library, "library"), (Panel::Structure, "structure"), (Panel::Timeline, "timeline")];
        let visible = &self.dock().solution().visible;
        let (mut figure, mut joint, mut movieclip, mut count) = (false, false, false, 0);
        if let Some(document) = self.documents.active() {
            let selection = facts::selection(document);
            figure = selection.uid.is_some() || !selection.uids.is_empty();
            // The Joint menu needs one joint of one figure that is not a movieclip (`noJoint`). Whether it is a movieclip comes from
            // the resolved instance facts the worker made for exactly this revision and selection; while they are pending the
            // Joint rows are disabled until they land: nothing is evaluated or scanned here.
            let instance = selection.uid.or_else(|| selection.uids.first().copied()).and_then(|uid| self.inspector().instance_of(document, uid));
            joint = figure && selection.joint >= 0 && selection.uids.len() <= 1 && instance.is_some_and(|figure| figure.movieclip.is_none());
            movieclip = instance.is_some_and(|figure| figure.movieclip.is_some());
            count = selection.uids.len().max(usize::from(selection.uid.is_some()));
        }
        Facts {
            figure,
            joint,
            desktop: Desktop::FULL,
            on,
            panels: panels.into_iter().filter(|(_, kind)| visible.contains(&crate::layout::PanelId::new(kind))).map(|(panel, _)| panel).collect(),
            projects: self.documents.tabs().iter().map(|document| Project { id: document.id(), name: document.name().to_owned() }).collect(),
            front: self.documents.active().map(|document| document.id()),
            movieclip,
            count,
            isolating: self.tools.as_ref().is_some_and(|tools| tools.hold(crate::tools::Hold::IsolateMode)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(entries: &[Entry]) -> Vec<&Item> {
        entries.iter().filter_map(|entry| if let Entry::Item(item) = entry { Some(item) } else { None }).collect()
    }

    #[test]
    fn the_mark_is_search_the_six_menus_and_settings() {
        let english = Presentation::english();
        let rows = mark(&Facts::default(), &english);
        let labels: Vec<&str> = items(&rows).iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, ["Search commands…", "File", "Edit", "View", "Joint", "Animation", "Help", "Settings…"], "no open-projects row below two projects");
        assert!(items(&rows)[1..7].iter().all(|item| item.submenu.is_some() && item.icon.is_none()));
        assert_eq!((&rows[1], &rows[8]), (&Entry::Separator, &Entry::Separator));
        assert_eq!(rows.len(), 1 + 1 + 6 + 1 + 1);
    }

    #[test]
    fn two_projects_add_the_open_projects_submenu_and_choosing_one_names_its_document() {
        let english = Presentation::english();
        let a = DocumentId::preview(1);
        let b = DocumentId::preview(2);
        let facts = Facts { projects: vec![Project { id: a, name: "One".into() }, Project { id: b, name: String::new() }], front: Some(b), ..Facts::default() };
        let rows = mark(&facts, &english);
        // After the six menus, between rules, before Settings.
        assert_eq!((&rows[8], &rows[10]), (&Entry::Separator, &Entry::Separator));
        let open = items(&rows)[7];
        assert_eq!(open.label, "Open projects");
        let children = items(open.submenu.as_deref().unwrap());
        assert_eq!(children.iter().map(|child| (child.label.as_str(), child.checked)).collect::<Vec<_>>(), [("One", Some(false)), ("Untitled", Some(true))]);
        assert_eq!(children[0].action, RowAction::Document(a));
    }

    #[test]
    fn rows_that_need_a_figure_or_a_joint_are_disabled_without_one() {
        let english = Presentation::english();
        let bare = |menu| application(menu, &Facts::default(), &english);
        let disabled = |entries: &[Entry]| items(entries).iter().filter(|item| item.disabled).map(|item| item.label.clone()).collect::<Vec<_>>();
        assert_eq!(disabled(&bare(AppMenu::Edit)), ["Copy", "Duplicate selection", "Delete selection"]);
        assert!(items(&bare(AppMenu::Joint)).iter().all(|item| item.disabled));
        let with = Facts { figure: true, joint: true, ..Facts::default() };
        assert!(application(AppMenu::Edit, &with, &english).iter().all(|entry| !matches!(entry, Entry::Item(item) if item.disabled)));
        assert!(items(&application(AppMenu::Joint, &with, &english)).iter().all(|item| !item.disabled));
    }

    #[test]
    fn view_toggles_show_their_state_and_delete_rows_are_red() {
        let english = Presentation::english();
        let facts = Facts { on: vec![C::ToggleGrid], ..Facts::default() };
        let view = application(AppMenu::View, &facts, &english);
        let checked: Vec<(&str, Option<bool>)> = items(&view).iter().filter(|item| item.checked.is_some() && item.submenu.is_none()).map(|item| (item.label.as_str(), item.checked)).collect();
        assert_eq!(checked, [("Joints", Some(false)), ("Motion paths", Some(false)), ("Onion skin", Some(false)), ("Grid", Some(true))]);
        let edit = application(AppMenu::Edit, &Facts::default(), &english);
        assert!(items(&edit).iter().all(|item| item.danger == (item.label == "Delete selection")));
    }

    #[test]
    fn panels_are_a_submenu_of_view_ahead_of_focus_mode_and_check_what_shows() {
        let english = Presentation::english();
        let facts = Facts { panels: vec![Panel::Library, Panel::Timeline], ..Facts::default() };
        let view = application(AppMenu::View, &facts, &english);
        let labels: Vec<&str> = items(&view).iter().map(|item| item.label.as_str()).collect();
        let at = labels.iter().position(|label| *label == "Panels").unwrap();
        assert_eq!(labels[at + 1], "Focus mode");
        let panels = items(items(&view)[at].submenu.as_deref().unwrap()).iter().map(|item| (item.label.clone(), item.checked)).collect::<Vec<_>>();
        assert_eq!(panels.iter().map(|(_, checked)| *checked).collect::<Vec<_>>(), [Some(false), Some(false), Some(true), Some(false), Some(true)]);
        assert_eq!(panels[1].0, "VFX");
        let commands: Vec<C> = items(items(&view)[at].submenu.as_deref().unwrap()).iter().map(|item| match item.action { RowAction::Command(command) => command, _ => unreachable!() }).collect();
        assert_eq!(commands, [C::PanelToggleProperties, C::PanelToggleVfx, C::PanelToggleLibrary, C::PanelToggleStructure, C::PanelToggleTimeline]);
    }

    #[test]
    fn the_selections_menu_is_todays_object_menu_and_a_tab_offers_what_its_place_allows() {
        let english = Presentation::english();
        let labels = |entries: &[Entry]| entries.iter().map(|entry| match entry { Entry::Separator => "-".to_string(), Entry::Label(text) => format!("[{text}]"), Entry::Item(item) => item.label.clone() }).collect::<Vec<_>>();
        let figure = Facts { figure: true, count: 1, ..Facts::default() };
        let rows = object(&figure, &english);
        let edit = english.label(&Label::key("studioShell.edit"));
        assert_eq!(labels(&rows)[0], format!("[{edit}]"));
        assert_eq!(labels(&rows).len(), 17, "{:?}", labels(&rows));
        assert!(items(&rows).iter().filter(|item| item.submenu.is_none()).all(|item| !item.disabled), "a figure: every row works");
        let nothing = object(&Facts::default(), &english);
        assert!(items(&nothing).iter().filter(|item| item.submenu.is_none()).all(|item| item.disabled), "nothing selected: the rows wait, disabled");
        let build = english.label(&Label::key("studioShell.editInBuild"));
        assert!(!labels(&nothing).contains(&build));
        assert!(labels(&rows).contains(&build));
        let clip = object(&Facts { movieclip: true, ..figure.clone() }, &english);
        assert!(!labels(&clip).contains(&build), "a movieclip is not built");
        let isolating = object(&Facts { isolating: true, ..figure.clone() }, &english);
        assert!(labels(&isolating).contains(&english.label(&Label::key("studioShell.stopIsolatingJoint"))));
        let (front, other) = (DocumentId::preview(1), DocumentId::preview(2));
        let two = Facts { front: Some(front), projects: vec![Project { id: front, name: "A".into() }, Project { id: other, name: "B".into() }], ..Facts::default() };
        let mine = tab(front, &two, &english);
        assert_eq!(labels(&mine).len(), 6);
        assert!(items(&mine).iter().all(|item| !item.disabled), "two projects: Close saved projects works");
        let alone = Facts { projects: vec![Project { id: front, name: "A".into() }], ..two.clone() };
        assert!(items(&tab(front, &alone, &english)).last().unwrap().disabled, "one project: nothing else to close");
        let theirs = tab(other, &two, &english);
        assert_eq!(items(&theirs)[0].action, RowAction::Document(other));
    }

    #[test]
    fn the_desktop_decides_new_window_recent_files_and_the_help_groups() {
        let english = Presentation::english();
        let web = Facts { desktop: Desktop::default(), ..Facts::default() };
        let file = application(AppMenu::File, &web, &english);
        let disabled: Vec<&str> = items(&file).iter().filter(|item| item.disabled).map(|item| item.label.as_str()).collect();
        assert_eq!(disabled, ["New window", "Open recent…", "Save figure…"]);
        // Today's Help: Keyboard shortcuts, Tutorials, Performance; Feedback, the updates group, and Privacy with the website
        // only on a desktop that has them (a phone has none of them).
        let help: Vec<String> = items(&application(AppMenu::Help, &web, &english)).iter().map(|item| item.label.clone()).collect();
        assert_eq!(help, ["Keyboard shortcuts", "Tutorials", "Performance"], "{help:?}");
        let full: Vec<String> = items(&application(AppMenu::Help, &Facts::default(), &english)).iter().map(|item| item.label.clone()).collect();
        assert_eq!(full.len(), 3 + 1 + 3 + 2, "{full:?}");
        assert!(full.iter().any(|label| label == "Privacy"));
    }
}
