//! What applies here: for a pressed thing on the stage (a joint's handle, a part, a figure, empty canvas, several
//! selected), the commands that apply, in the registry's order, each with its label, glyph and whether it is enabled now.
//! A front end composes its own menu or sheet from it, without knowing the rules (`docs/native/stage.md`, "What applies
//! here"). The commands are those of today's canvas menu (`src/canvas-context-menu.mjs`), its submenus flattened; its
//! layout is the desktop's and is not part of the fact.
//!
//! In Build the lists are Build's own (`src/builder-context-menu.mjs`): a part, several parts selected together, a fill,
//! empty canvas, in the order and with the words of Build's menu, its submenus flattened.

#[cfg(feature = "engine")]
use crate::app::Core;
use crate::commands::CommandId as C;
#[cfg(feature = "engine")]
use crate::commands::{Gates, Mode};

/// What a press landed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    /// Empty canvas.
    Empty,
    /// A figure's origin or its artwork.
    Figure { uid: u32 },
    /// A joint's handle.
    Joint { uid: u32, joint: i32 },
    /// A part's line (it poses the joint it ends in).
    Part { uid: u32, joint: i32 },
    /// One of several selected figures (in Build: one of several parts selected together).
    Several,
    /// A fill of the figure being built (Build), by its index among the figure's fills.
    Fill { uid: u32, index: u32 },
}

/// One command that applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action {
    pub id: C,
    /// Its label's catalogue key (the registry's, or the one the state names: Join or Unjoin, Cancel joining).
    pub label: &'static str,
    pub icon: Option<&'static str>,
    /// It does something now; a disabled one is shown greyed, so it is found.
    pub enabled: bool,
}

/// The commands for a pressed thing, at a place in the window (the front end places its menu there).
#[derive(Clone, Debug, PartialEq)]
pub struct Actions {
    pub at: [f64; 2],
    pub pressed: Pressed,
    pub actions: Vec<Action>,
}

/// The commands of today's canvas menu for a figure, its submenus flattened.
#[cfg(feature = "engine")]
const FIGURE: &[C] = &[C::Copy, C::Paste, C::PasteInPlace, C::PasteInstance, C::PasteUnique, C::Duplicate, C::Mirror, C::MirrorVertical,
    C::JoinFigure, C::CombineFigures, C::CameraFollow, C::SelectSame, C::SelectInvert, C::LocatePrevious, C::LocateNext, C::AddToLibrary,
    C::ZoomSelection, C::EditInBuildMode, C::Delete];
/// A joint's handle and a part add their own.
#[cfg(feature = "engine")]
const JOINT: &[C] = &[C::DisconnectSegment, C::SegmentValues];
/// Empty canvas.
#[cfg(feature = "engine")]
const EMPTY: &[C] = &[C::Paste, C::PasteInPlace, C::PasteInstance, C::PasteUnique, C::SelectAll, C::SceneSettings, C::ZoomReset];

/// Build's menu for a part (`builderContextItems`'s `joint` rows, its Arrange, Branch and Rig submenus flattened, in the
/// menu's order), each with the menu's own label. Rows that run no registry command (Select branch, the chain tool, the
/// timeline) are not here.
#[cfg(feature = "engine")]
const BUILD_PART: &[(C, &str)] = &[
    (C::SplitSegment, "builderContextMenu.split"),
    (C::DuplicateSegment, "builderContextMenu.duplicate"),
    (C::MirrorSegment, "builderContextMenu.flipHorizontally"),
    (C::MirrorSegmentVertical, "builderContextMenu.flipVertically"),
    (C::SegmentValues, "builderContextMenu.exactValues"),
    (C::CopyBuilderAppearance, "builderContextMenu.copyAppearance"),
    (C::PasteBuilderAppearance, "builderContextMenu.pasteAppearance"),
    (C::SegmentOrderFront, "builderContextMenu.bringToFront"),
    (C::SegmentOrderUp, "builderContextMenu.bringForward"),
    (C::SegmentOrderDown, "builderContextMenu.sendBackward"),
    (C::SegmentOrderBack, "builderContextMenu.sendToBack"),
    (C::DuplicateBranch, "builderContextMenu.duplicateBranch"),
    (C::MirrorBranch, "builderContextMenu.flipBranchHorizontally"),
    (C::MirrorBranchVertical, "builderContextMenu.flipBranchVertically"),
    (C::DeleteSegment, "builderContextMenu.deleteBranch"),
    (C::RigConnect, "builderContextMenu.connectToAnotherJoint"),
    (C::RigWeighted, "builderContextMenu.addWeightedJoint"),
    (C::RigTest, "builderContextMenu.testRig"),
    (C::OriginSegment, "builderContextMenu.setAsOrigin"),
    (C::UnsplitSegment, "builderContextMenu.removeJointKeepEnds"),
    (C::DeleteSingleSegment, "builderContextMenu.deletePart"),
];
/// Build's menu for several parts selected together: what acts on all of them (and Connect, which links two).
#[cfg(feature = "engine")]
const BUILD_SEVERAL: &[(C, &str)] = &[
    (C::CopyBuilderAppearance, "builderContextMenu.copyAppearance"),
    (C::PasteBuilderAppearance, "builderContextMenu.pasteAppearance"),
    (C::RigConnect, "builderContextMenu.connectToAnotherJoint"),
    (C::DeleteSingleSegment, "builderContextMenu.deletePart"),
];
/// Build's menu for a fill (`builderContextItems`'s `polygon` rows): Build's order and Delete act on the selected fill.
#[cfg(feature = "engine")]
const BUILD_FILL: &[(C, &str)] = &[
    (C::SegmentOrderFront, "builderContextMenu.bringFillToFront"),
    (C::SegmentOrderBack, "builderContextMenu.sendFillToBack"),
    (C::DeleteSingleSegment, "builderContextMenu.deleteFill"),
];
/// Build's menu on empty canvas: the drawing tools, the fits and the view switches.
#[cfg(feature = "engine")]
const BUILD_CANVAS: &[(C, &str)] = &[
    (C::ToolLine, "builderContextMenu.line"),
    (C::ToolCircle, "builderContextMenu.circle"),
    (C::ToolPolygon, "builderContextMenu.fillShape"),
    (C::ToolRig, "builderContextMenu.editJoints"),
    (C::ZoomSelection, "builderContextMenu.fitFigure"),
    (C::ZoomReset, "builderContextMenu.fitCanvas"),
    (C::BuilderStaticHandles, "builderContextMenu.staticHandles"),
    (C::BuilderHighlight, "builderContextMenu.highlightPart"),
    (C::ToggleIsolate, "builderContextMenu.isolateJoint"),
    (C::BuilderCanvasColor, "builderContextMenu.constructionBackground"),
];

#[cfg(feature = "engine")]
impl Core {
    /// Build's commands for `pressed` (`builderContextItems`), in its menu's order. With Whole branch on, a part's rows are
    /// its branch's (Split branch parts, Duplicate branch, the branch flips, Paste appearance to branch).
    fn build_actions(&self, pressed: Pressed) -> Vec<Action> {
        let gates = self.gates();
        let model = self.builder.model();
        let started = model.mode.is_some() && !model.tree.rows.is_empty();
        let branch = model.aids.branch;
        let rows: Vec<(C, &'static str)> = match pressed {
            Pressed::Joint { .. } | Pressed::Part { .. } => BUILD_PART.iter().map(|&(id, label)| match (id, branch) {
                (C::SplitSegment, true) => (id, "builderContextMenu.splitBranchParts"),
                (C::DuplicateSegment, true) => (C::DuplicateBranch, "builderContextMenu.duplicateBranch"),
                (C::MirrorSegment, true) => (C::MirrorBranch, "builderContextMenu.flipHorizontally"),
                (C::MirrorSegmentVertical, true) => (C::MirrorBranchVertical, "builderContextMenu.flipVertically"),
                (C::PasteBuilderAppearance, true) => (id, "builderContextMenu.pasteAppearanceToBranch"),
                _ => (id, label),
            }).collect(),
            Pressed::Several => BUILD_SEVERAL.to_vec(),
            Pressed::Fill { .. } => BUILD_FILL.to_vec(),
            Pressed::Empty | Pressed::Figure { .. } => BUILD_CANVAS.to_vec(),
        };
        let mut seen = Vec::new();
        rows.into_iter().filter(|(id, _)| { let first = !seen.contains(id); seen.push(*id); first }).map(|(id, label)| {
            let info = id.info();
            let mut enabled = info.availability(&gates, crate::app::routes::answered(id)).disabled.is_none();
            match (pressed, id) {
                // A fill's rows act on the selected fill, whatever joint is selected.
                (Pressed::Fill { .. }, _) => enabled = true,
                (_, C::PasteBuilderAppearance) => enabled &= model.can_paste,
                (Pressed::Several, C::RigConnect) => enabled = model.selected_parts.len() == 2,
                (Pressed::Several, _) => enabled = true,
                (_, C::ToolPolygon | C::ToolRig | C::ZoomSelection) => enabled &= started,
                _ => {}
            }
            Action { id, label, icon: info.icon, enabled }
        }).collect()
    }

    /// The commands that apply to `pressed` now, in the registry's order (see the module); in Build, Build's.
    pub fn actions_for(&self, pressed: Pressed) -> Vec<Action> {
        if self.builder.active() { return self.build_actions(pressed); }
        let mut ids: Vec<C> = match pressed {
            Pressed::Empty | Pressed::Fill { .. } => EMPTY.to_vec(),
            Pressed::Figure { .. } | Pressed::Several => FIGURE.to_vec(),
            Pressed::Joint { .. } | Pressed::Part { .. } => FIGURE.iter().chain(JOINT).copied().collect(),
        };
        let order = |id: &C| C::ALL.iter().position(|other| other == id).unwrap_or(usize::MAX);
        ids.sort_by_key(order);
        let gates = self.gates();
        let building = self.builder.active();
        let join = crate::figures::join_action(self);
        let attaching = self.attaching().is_some();
        ids.into_iter().map(|id| {
            let info = id.info();
            let mut enabled = info.availability(&gates, crate::app::routes::answered(id)).disabled.is_none();
            let mut label = info.label;
            match id {
                C::JoinFigure => {
                    enabled &= attaching || join.is_some_and(|join| join.unjoin || crate::figures::has_join_targets(self, join.uid));
                    label = if attaching { "app.cancelJoining" } else if join.is_some_and(|join| join.unjoin) { "app.unjoinFigure" } else { "app.joinFigure" };
                }
                C::CombineFigures => enabled &= self.joined_selection(),
                C::DisconnectSegment => enabled &= crate::figures::can_disconnect(self),
                C::CameraFollow => enabled &= !building,
                C::EditInBuildMode => enabled &= !building && gates.selection_count == 1,
                _ => {}
            }
            Action { id, label, icon: info.icon, enabled }
        }).collect()
    }

    /// The commands for the last thing a long press (or a right press) landed on, once its pick answered.
    pub fn stage_actions(&self) -> Option<&Actions> { self.touch.actions.as_ref() }

    /// The cheap facts the registry's requirements read, from the document's view (never a frame).
    fn gates(&self) -> Gates {
        let mode = match self.dock.workspace() { crate::layout::Workspace::Draw => Mode::Draw, crate::layout::Workspace::Rig => Mode::Build, _ => Mode::Animate };
        let mode = if self.builder.active() { Mode::Build } else { mode };
        let mut gates = Gates {
            mode: Some(mode),
            pixels: mode == Mode::Draw && self.draw.has_mask(),
            appearance: mode == Mode::Build && self.builder.model().can_paste,
            ..Gates::default()
        };
        if let Some(view) = self.documents.active().and_then(|document| document.view().ok()) {
            gates.figure = view.selection.uid.is_some() || !view.selection.uids.is_empty();
            gates.selection_count = view.selection.uids.len().max(usize::from(view.selection.uid.is_some()));
            gates.selected_joint = view.selection.joint >= 0;
        }
        gates
    }

    /// The selection holds a figure joined to another (Combine makes the group one figure).
    fn joined_selection(&self) -> bool {
        let Some(document) = self.documents.active() else { return false };
        let Ok(view) = document.view() else { return false };
        // The frame the session already holds: a menu never evaluates one.
        let Some(frame) = document.frame_records_ready() else { return false };
        let Some(objects) = frame.get("objects").and_then(styk_doc::Value::as_arr) else { return false };
        let joined = |object: &styk_doc::Value| object.get("join").is_some_and(styk_doc::Value::truthy);
        let uid = |object: &styk_doc::Value| object.get("unique_id").and_then(styk_doc::Value::as_f64).map(|uid| uid as u32);
        let slots: Vec<usize> = objects.iter().enumerate().filter(|(_, object)| uid(object).is_some_and(|uid| view.selection.uids.contains(&uid))).map(|(slot, _)| slot).collect();
        // A selected figure hangs from another, or another hangs from it.
        slots.iter().any(|slot| joined(&objects[*slot]))
            || objects.iter().any(|object| object.get("join").and_then(|join| join.get("target_object_slot")).and_then(styk_doc::Value::as_f64).is_some_and(|target| slots.contains(&(target as usize))))
    }
}
