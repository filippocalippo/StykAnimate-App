# The Build workspace (native)

Build is a bounded session on one figure definition, as in today's app (`src/builder-mode.mjs`,
`src/builder-session.mjs`, `src/builder-construction.mjs`; inventory rows BU-001 to BU-109). The core owns it in
`styk_core::builder`; the paused Rune trial on the `native-next` branch draws it in `engine/trials/rune/src/build.rs`.

## Owners

- **The session** (`builder::Builder`, held by `Core`). Entering binds to the selected figure (edit: every instance
  changes) or to the first figure drawn (create). It records the document's history marks when it began: Done leaves
  at once when nothing was recorded since, else the exit question asks (Update figure or Import into scene, Discard
  changes, Keep editing). Discard undoes the session's entries, which stay on the redo stack. A replaced or closed
  document ends the session.
- **The workspace switch.** `styk-host` answers the shell's `EnterBuild` and `RequestBuildExit` with the core's session
  (`Command::Build(Event::Enter | RequestExit)`) and follows it afterwards (`Host::follow_build`), so the band's Done and
  Test rig, the switch and the docked arrangement (`rig`) show Build exactly while the core is building.
- **Editing.** Every change is a `styk-edit` session command, one history entry each: `addSegment`, `addSegments`
  (a whole chain), `addPolygon`, `beginRigDrag` / `editRigJoint` / `commitDrag` (a drag), `splitBuilderSegments`,
  `unsplitSegment`, `deleteSingleSegment`, `deleteSegment`, `mirrorSegment`, `setOrigin`, `duplicateSegment[Branch]`,
  `moveBuilderOrder`, `updateBuilderSegmentStyle` (paste appearance), `updateFigureStyle` (the name),
  `moveBuilderSegment` (a Structure drop). Stroke lengths and angles use `styk-math` (V8's `hypot`, `atan2`).
- **Presses.** The construction tools (Edit joints, Line, Chain pen, Circle, Polygon) are answered by the builder on
  the turn of the input, from the bound instance's handles on show (`Core::build_pointer`): no pick worker. Select and
  Pan stay the stage's. A press that finds the document on its worker waits in order in the stage's one pointer queue,
  with Animate's (`Core::wait_pointer`; a newer move replaces a waiting move), and runs when it is free, routed to Build
  or the tools as it runs (`Core::route_pointer`): never refused. Losing the window ends a Build drag as a cancel.
- **Snapping** (`builder::snap`): joints, then the latched point (1.4× radius), then midpoints, then x/y alignment,
  then equal length; 8 screen points; Alt bypasses; built once per gesture, the dragged branch left out.
- **Handles.** While building, the stage asks for the bound figure's handles only, static joints included while the
  Static handles aid is on (`HandleRequest::{builder, show_static, only_uid}`).
- **Registry.** Build's commands (`split-segment`, `toggle-builder-branch`, the tool and order commands, F9 to F12, …)
  are routed to the builder while it is active, with the Builder shortcut scope; Delete, Ctrl+D and the flips stand
  for their Build versions. Shift+2 / Structure's Fit frames the bound figure.
- **Properties.** A part's colour and draw-order edits follow the whole-branch scope (`inspector::Panel::set_branch_scope`),
  which is also on while several parts are selected together; Properties' Whole branch switch is Build's. A part's
  Properties end with a `rig` section (`Panel::set_building`) whose one row is a slot (`Slot::Rig`) filled from Build's facts.
- **Rig setup** (`builder::rig`, the owner of every `rig-*` command, `Owner::Rig`). Connect links two selected joints at
  once, else opens a pick for the second; the anchor A and B and stretch-driver picks answer the next press on a joint of
  the figure (a press beside every joint says so; Escape or the hint's Cancel ends a pick); Weighted joint and Bind branch
  are one entry each. The Rig section's model is `rigSections` (link, Smart Stretch, response, angle lock, attachment,
  weighted joint, angle-driven path) and a control's change (`Event::Rig`) is the session command `rigControlChange` makes.
  The connector and Smart Stretch guides are facts by joint (`rig::Guides`).
- **Test rig** (`builder::rig_test`). The bound figure's `figureDocument` opened as a document of its own on an engine of
  its own: presses on the stage pose the copy (`poseJoint`, Ctrl stretches), the chosen joint's length or slide and angle
  are fields, Fit and Reset; nothing reaches the project. The stage draws the copy's frame while the test is open. Outside
  Build, `rig-test` opens it on the selected figure (the figure's ⋯ menu), and the other `rig-*` commands open Build on the
  selected figure first.
- **Fills** (`builder::fill`). The geometry is `styk_edit::fill` (the desktop app's too), read from the bound instance's
  evaluated outline: Shift with the Polygon tool fills the smallest closed region under the press in the selected part's
  colour, a press on a fill selects it, and on a phone a tap inside a closed outline with no joint under it fills it.
  Delete with a fill selected deletes the fill.
- **Menus.** A long press (or a right press) selects the joint, part or fill under it and answers Build's lists
  (`crate::actions`: a part with its Arrange, Branch and Rig rows, several parts, a fill, empty canvas). A right press, the
  dock's Bend on a phone, bends with Edit joints.
- **Exit.** Update figure or Import into scene, Import as new figure (an edit session: the capture is imported beside the
  original on the document's worker), Discard (the session's entries by the history's newest revision, then a repair when
  the history lost early entries), Keep editing.
- **Placement.** Duplicate part or branch waits for the joint the copy hangs from (Ctrl mirrors it).
- **Aids as settings.** Smart snapping, Static handles, Highlight part and the construction background read and switch
  `builderSmartSnapping`, `builderShowStaticHandles`, `builderHighlightSegment` and `useBuilderCanvasColor`; the
  construction background starts off and its colour is `builderCanvasColor`.
- **Over the stage.** `Core::build_overlay` gives what Build draws over the stage's picture, in stage points: the
  construction preview, Highlight part's guides, the rig guides, the parts selected together and Test rig's handles. On
  Android the binding's `build` part (block 12, [../ANDROID.md](../ANDROID.md)) carries it with the rest of Build's facts.

## The interface

Structure (`structure` panel: name, part count, the virtual tree with twisties, kinds, badges and fills, drag to
reparent, double press for the branch; Snap, Timeline, Fit), Build's rail (`RAIL_TOOLS.rig`) and quick actions, the
stage header's Build cluster (the tool's hint or the draft's count with Finish and Cancel, Edit joints' drag mode,
Static handles, Highlight part, the construction background), the dotted construction surface
(`surface_construction`, `construction_dot`), the construction preview (rubber band, circle, chain and polygon paths,
the snap label) and the exit question.

## Measured

`styk-probe` has two Build cases: a joint dragged with Edit joints, and a line drawn from a joint. On the 594-frame
scene (`--pace 6.9`) a Build joint drag shows each move at the next refresh (2 turns, as Animate's joint drag), one
history entry per gesture; the line's preview is at the pointer on the move's own turn every time.

## Not built yet

The rig examples gallery (the examples are `styk_edit::rig_examples`; the gallery's model is another package's), sprites
on segments (the image picker and the attach-image placement), attaching and detaching figures in Build, a fill's visible
sides, reference joints and flip (`builder-surface-ui.mjs`), the duplicate's preview following a hovering pointer (a phone
has no hover: the tap places the copy), the bucket's hover preview, the stage painting the construction background's
colour (the colour is in Build's facts; the stage's painter does not take it yet), rig detail handles, the Properties ⋯
menu in Build, and Build's menu rows that run no registry command (Select branch, the chain tool, Show timeline).
