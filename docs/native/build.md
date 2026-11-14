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
- **Properties.** A part's colour and draw-order edits follow the whole-branch scope (`inspector::Panel::set_branch_scope`);
  Properties' Whole branch switch is Build's.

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

Rig setup (connectors, Smart Stretch, weighted joints, angle locks, the Rig sections) and Test rig, the rig examples,
duplicate placement (a copy hangs from its source's parent), sprites on segments (the image picker and placement),
attaching and detaching figures in Build, the paint-bucket fill, the Build context menus, the reference-joints dialog
for fill surfaces, typing a value in Structure's name or Properties' fields beyond the name, and the construction
colour override of the scene background (F9 shows or hides the dotted desk instead).
