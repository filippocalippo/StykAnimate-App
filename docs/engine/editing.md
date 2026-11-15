# Engine: editing (stage S5, phase 1)

How editing moves from the JavaScript `Editor` (`src/editor.mjs` and about 80
`src/editor-*.mjs` modules, roughly 800 methods) into the engine without
changing the interface or breaking the app at any commit. The plan is
[`../RUST-ENGINE-PORT.md`](../RUST-ENGINE-PORT.md); the decision is D15.

The native host calls the same session directly through `Session::call_native`: native arguments,
the command's result/refusal and events, without a JSON read-view response. `Session::view` borrows
selection and history state; `with_document` and `frame_records` use the session's existing caches.
The panel-facing owner and its worker-preparation boundary are documented in
[`native/documents.md`](../native/documents.md). The JavaScript session protocol is unchanged.
Core logic names re-exported engine types through `styk_core::engine`; views must not name that module.

## Where it starts

The editor owned the document as JavaScript objects and ran every command; the engine
mirrored it ([D12](decisions/0012-document-mirror.md), superseded: the engine opens the document and
the session publishes it, [document.md](document.md)).
Commands mutate records copy-on-write, record history entries (records before
and after), and emit change events the interface listens to.

## Phase 1: commands one at a time, record for record

- A command is ported when `styk-edit` reproduces it **record for record**:
  given the same document, selection, tick and arguments, it changes the same
  records into the same bytes, leaves the same selection and returns the same
  event detail (`kind`, `frameIndices`, `figureIndices`, `sourceIds`,
  `structural`, `definition`, labels).
- In the app the engine owns the open document (Phase 3 below,
  [D15](decisions/0015-commands-record-for-record.md) and [D19](decisions/0019-engine-owns-the-document.md)):
  ported commands run in its session, and the editor shows what the session answers.
- Every port is checked by the **command-replay harness**: a tape (a document,
  editor options, a list of `[method, ...arguments]` steps including undo and redo,
  `engine/tests/edit/*.scenario.json`) and the reference the JavaScript editor recorded
  for it (`*.reference.json`: the document bytes, selection and events after every
  step); `styk edit-replay` runs the same steps in `styk-edit` and compares. The tapes
  and their references are frozen: nothing re-records them from the JavaScript
  ([README](README.md#fixtures)), and a new or changed command gets a Rust test that
  states its expected result.
  One allowance: effects gained parameters after the recordings were made (image filters
  and generated effects, 2026-11). The registry lists them (`registry::ADDED` in
  `styk-eval/src/vfx/registry.rs`), and a document that differs from its recording is
  compared again with those parameters taken out of every effect where they hold their
  defaults (`replay::as_recorded`; the JavaScript tape tests read the same list through
  `tests/support/recorded.mjs`). A parameter that is not listed, or one at another value,
  still differs, so a renamed or wrongly written parameter fails the replay. A parameter
  added later is listed in `ADDED` in the same change.
  A second allowance: the built-in preset catalogue changed after the recordings (2026-11:
  moments with a length, fades and keys, and a new set). The catalogue they were made with
  is kept beside the current one (`styk-edit/src/vfx_presets_recorded.json`), and a recorded
  `addVfxGroup` or `applyVfxPreset` of a preset by name is replayed with that name's
  definition from it (`replay::recorded_call`; the JavaScript tape tests use
  `recordedCall` in `tests/support/recorded.mjs`): both commands take a preset's name or its
  definition. What the command does with a preset is stated by tests/vfx.test.mjs.
- Order: what the app runs. The app constructs the editor with `propertyChannels` and
  `layerTimeline` (`src/app.mjs`), and `load` gives every document a layer sheet
  (`initializeLayerSheet`). Every gesture in the app therefore takes the authored path
  (`styk-edit/src/authored.rs`): a draft of the evaluated frame at the playhead, the same
  per-figure mutations as on a native frame, and a commit that captures the edited frame
  into pose sources and writes keys on the layer tracks (the sheet planner and publication: `styk-edit/src/sheet.rs`). The native-timeline commands
  ported first are those mutations, checked on native frames; the app needs, in order:
  1. **The evaluated frame as records**: `editor.evaluatedFrame` reproduced as JSON byte for
     byte (layer sheets, tweens, movieclips, layer order), because a commit stores it.
     Done: `styk_eval::records` ([evaluation.md](evaluation.md)).
  2. **The authored lifecycle and the sheet planner**: drafts, ownership, key writing,
     pose-source capture and the history entry `publish` records. Done for gestures on
     existing figures (see the status below).
  3. **The facade**: the app's gestures run in the engine.
  Then frames and keys, layers and the layer sheet, figures and the builder, movieclips,
  effects and clips, camera, drawings' metadata, clipboard, sessions.

### Camera and builder prerequisites (2026-10-04)

The camera owner includes V8-exact logarithms and the native editor follows cached travel.
`Prepared::travel_ready` reads worker preparation only (the stage presents with it and never shapes a
path on the interface thread); `Pose::shot` retains the source key for that view. An edit session shapes
the follow path of each revision it makes itself, as far as the frame it shows needs (see "Follow documents
in the session" below). Native read/bake replays match; canonical worker session publication remains
required before app bake adoption.

#### Follow documents in the session (2026-10-24)

A session started from the mirror's typed views (as the app starts one) edits a follow-camera document through
every revision it makes, as a session started from the document does; it never refuses for want of a worker's
preparation. `Follow` shapes a path nobody has started through the clip frame asked for and no further
(`Clip::path`); a path that exists grows a chunk of 256 frames at a time, so a playing clip extends it rarely.
Cost: each revision starts a cold path, so a call whose frame the follow clips shape costs about 13 µs per clip
frame up to the playhead, on the interface thread: measured natively (dev profile, `nudgeHandle` on the
recorded follow document with its clips and sheet lengthened) 0.4 ms at tick 6, 28 ms at tick 1994 and 280 ms
at tick 19994. Sharing the prefix of a path across revisions that leave the followed figures alone is the
way to bring that down (not done). Tests: `tests/follow_sessions.rs` (a mirror-started session and a
document-started one answer every call alike), `styk_eval::follow` (a cold path is shaped through the frame
asked, then grows in chunks).

Figure bounds (`alignSelection`, `alignFiguresInFrames`, `centerCamera`): the app's own
callback (`boundsOf` in `src/app.mjs`, registered with `markAppBounds` in
`src/engine/engine-edit-bounds.mjs`) reaches the session as `{"@boundsCallback": "app"}` and the
engine measures the figures itself (`styk-edit/src/bounds.rs`: the frame the editor measures,
its geometry built by `styk_eval::geometry::build_only_measured`, `objectBounds` and the reach
of the figures' effects in `styk_eval::drawlist::app_bounds`), as the app does once its images
and drawings have loaded: sprite sizes come from the document, not from the app's live
resources. The corners of sprites and text are placed with `styk-math`'s `sin`, `cos` and
`hypot` (the deltas and camera positions stored from these bounds depend on them); segment
points come from the evaluation geometry, whose straight-segment ends are single-precision
(plan section 6). Recorded measurements of any other callback still replay (8,192 samples,
receiver/UID/tick/range order preserved; the recorder hands them over); a callback the
session is not given as one of these, data where a function is wanted, and the editor's default
callback refuse or fail as the editor does. The four measured-bounds recordings give the editor's
documents at every step with the engine measuring, and `picking-bounds` fixtures compare the
engine's bounds with the editor's bit for bit. Joined spatial IK, branch thickness (also with
animation origins), native-property tokens, sprite insertion (also with animation origins) and
drawing a new figure (also into a native timeline's saved channels, which key the layer's pose)
have recorded native/sheet coverage. `CommandKind::FigureSplice` preserves library insertion and
native-frame undo/redo. Adding and deleting figures are admitted on documents with animation origins too (an added
figure gets its pivot as `createObject` gives it); no tape records them (they were compared with the editor, undone and redone,
on every origin document when they were admitted).

The joined pinned motion-path oracle correction is exercised in the app through cancel,
commit and history (one adopted + 11 exact calls). Measured bounds compare eight calls;
new-figure identity-capacity refusal compares two and preserves the whole project.
Electron follow pictures pass all nine stored/preview/onion captures (mean 0.0553–0.0884,
zero solid pixels). The strict follow app check (2026-10-04) refused cold paths and baking at
new revisions; sessions no longer refuse them (2026-10-24, above), and baking still waits for worker publication.
Forty-five admitted recordings match all 1,290 steps; four guard recordings confirm refusal.
The 41 derived evaluated groups / 362 ticks are included. Public portable additions are
`styk_math::log`, `Prepared::travel_ready`, `Pose::shot` and `CommandKind::FigureSplice`;
`math_log` is a browser export only in `styk-wasm`. The logarithm test reads its generated
binary at runtime so identical regeneration does not invalidate release compilation.

### Ordinary builder Split publication (2026-10-05)

`splitBuilderSegments`, `splitSegment` and `splitSegmentBranch` can request the
additive Session JSON field `view.topologyPublication: true` (strict boolean).
For an admitted ordinary sheet call with one structural definition edit,
`answer.topology` carries `{index, figure, frames}` and optional `animation` and
`sheetAnimation`. Each frame names an existing keyframe index or a local source
(`index: -1, sourceId`); its objects replace existing UIDs in their original order.
Animation fields use `{exists, value?}` to distinguish absence from explicit null.
The packet comes from pre-call/final COW reports, not the last undo entry. Consumers
must reject an absent or unusable packet before mutation.

Before mutation, the facade validates definition/pose identity, ordered frame/source
coverage and absent/null animation fields. It applies the packet, then runs the
history/publication tail of a topology edit; rollback and source pruning
remain in their existing owners. Native timelines, movieclip/source/origin figures,
live gestures and drafts retain the original route.

Focused checks pass 94 Rust tests, 12 recordings / 272 exact calls, 225 JS tests,
Main check and 1,340 byte-stable fixture JSON. The full warmed default run adopts
one Split with exact document/history/selection/full undo. Build UI Split/Undo,
branch scope, repeated sessions and drawing/discard also pass without page errors;
inspected desktop/compact screenshots use the compatibility renderer, not engine-1
GPU certification. Other Session answers
and Rust signatures are unchanged; mobile consumers opting in must read the fields.

### Ordinary sheet Unique publication (2026-10-05)

Literal `view.movieclipUniquePublication: true` requests optional
`answer.movieclipUnique: {definitionIndex}` for quiet ordinary-sheet
`makeMovieclipUnique`. Existing `definitions[0]`, sheet, layers, sources, result,
state and events remain the payload. The certificate binds a sole appended shallow
copy to the selected original, with unchanged existing definitions/keyframes,
complete new source frames and the original event order: definition edit, sheet
edit, seek, selection and closing batch edit. An absent or
unusable certificate retains the existing route; a native timeline has no sheet to
certify and runs the command without one.

The facade preserves original shallow definition children and runs the existing
`movieclipBatch`, definition publication and layer-sheet adoption tail. It validates
marker/scalars/events/state/source order before writing through the original
incremental layer-sheet validator. Application failure uses the original rollback
and retires the advanced Native session; tick/selection follow original event points. This is additive opt-in Session JSON only; Rust signatures,
document schema and stored math do not change. Mobile consumers opting in must
handle the requested certificate. Focused checks pass 233 Rust tests, five
recordings / 79 exact calls, 266 JS tests and Main check. Required-profile shipping
is 10,257,065 bytes. Actual warmed default UI copies at ticks 2 and 2.25 preserve
twelve paired document/history/selection/phase boundaries, undo/redo and full undo.
Both Unique calls have positive Native/adoption clocks without fallback; the
matched command timing is diagnostic only, not a class-cost gate.

### Layer folder publication (2026-10-05)

Literal `view.layerPublication: true` requests optional `answer.layerPublication`
for quiet ordinary-sheet create/rename/move/arrange/delete folder calls:
`{label, structural, updates: [{path, remove, value?}]}`. Original accepted operands
are captured in order before history recording or trimming. A null removal carries
`value: null`; undefined removal omits `value`. False no-ops and errors omit the
packet. Default answers remain unchanged without the opt-in field.

The facade validates the command certificate and metadata paths before applying
updates through the original `_layerEdit` filtering, history, source pruning,
selection and sheet-track publication owner. It reuses the existing folder
validator, copies metadata heads once and leaves retained tracks/report data in
their existing owners. Native/source/origin/active-edit contexts retain their
existing route. Public Rust signatures/layouts and stored math are unchanged;
mobile consumers opting in must handle the additive JSON field, while the current
mobile pin remains untouched.

`getLayerFolders` is an ordered UI projection of published records, including
unknown fields, with no independent validation, ordering or mutation. The module
is verified after actual positive default adoption of all five mutators with exact
query/return/history/selection/full undo. Normal editing-crate checks pass
236 tests (zero failed/ignored, 53 groups), three fresh recorded replays /
58 exact calls, 204 JS tests (zero failed/skipped) and final Main check. The actual
Advanced timeline Ungroup action and all 21 paired boundaries match; each mutator
has positive Native/adoption clocks and no editor fallback. Observed command timings
are diagnostic only; class-cost policy and full-class row counts are unchanged.

### Figure clipboard counter publication (2026-10-05)

Literal `view.figureClipboardPastes: true` requests successful top-level
`pasteSelection` and `duplicateSelection` answers with `figureClipboardPastes:
null | {before, after}`. Null represents no copied clipboard. A pair binds the
actual clipboard counter; duplicate captures its temporary clipboard before
restoring the saved clipboards. Defaults, errors and unrelated calls omit the field.

Before any copy or publication, the facade validates the captured counter and an
increment of zero or one. It runs the original events, then increments that same
clipboard only when certified; duplicate reuses `copySelection` and restores both
saved clipboards in the original `finally`. Listener-held temporary references,
listener mutation/replacement, no-op writes and failure recovery retain their
original behavior. Range paste history keeps its original geometry-retention flag
independently of whether a committed retained frame is present. Foreign clipboard
guards and unsupported-context routes are unchanged.

This is additive opt-in Session JSON; public Rust signatures/layouts, document
schema and stored math do not change. Mobile consumers opting in must handle the
requested null/pair field; the mobile pin remains untouched. Checks pass 238 Rust
tests, three recordings / 106 exact calls, 263 JS tests and Main check. The actual
default proof matches all 34 paired boundaries and full undo, including nine
successful pastes, three duplicates and three expected validation errors.

### Recorded worker movieclips, history and publication (2026-10-04)

Native and sheet movieclip creation, splitting, unique copies, break apart, placement,
playback and extension share the existing materializer, capture, `SheetPlan` and history
owners. Retained source documents preserve their original effect clocks. Worker-only
entry points do not bypass the app's readiness or document-class gates; unrecorded
IK/draft combinations and runtime adoption remain guarded.
`styk edit-replay --worker <reference.json>` exercises this same dispatch and compares
every editor step. Ordinary replay retains its explicit refusal behavior.

The materializer expands every kind of movieclip (`styk_eval::materialize`). A clip of 3D meshes becomes a figure of its own with a
depth-tested fill for each triangle it shows (one joint pair for each corner, `bake_mesh`); a clip joined to a spatial bone whose
drawings turn with it is expanded at the frame the bone selects, with the roll, scale and flip it is drawn with
(`geometry::drawing_view`). The editor strips the join of the clip it breaks apart, so these placements matter for clips
nested in it.

Native-timeline movieclip commands (create, empty, place, split, break apart, playback,
restart, unique, next-keyframe extension, library insertion) also run in the owner's
interface-thread Session (D19), through the same `Editor::call` implementation: the
editor ran them synchronously on that thread, the Session takes no lock, and a refused
call is refused to the interface. The Session's earlier "requires worker
preparation" refusal is gone: 67 recorded tape calls were refused, now none. Documents
with IK controllers or a saved working frame still refuse atomically before any change.
`tests/movieclip_session_integration.rs` replays 56 native tapes through the Session.

Awaited Bake now uses this central worker replay for 37 default-budget families /
234 calls, including recorded saved figure/scene VFX reads. The same materializer,
native source capture and checked SheetPlan/history owners handle publication;
direct Editor/legacy Session admission stays closed. A separate four-call object-limit
trace uses an explicit 1 GiB offline source allowance; the runtime/default replay
budget remains 128 MiB. The four-call concurrent stale trace remains unported until
the actual actor/yield lifecycle is matched. Its optional step `interleavings`
array records the real editor calls run during the awaited operation. The shared
offline replay refuses a nonempty array before dispatch; it does not compare that
unsupported step or claim stale runtime parity. The initial worker CLI check
revealed a step-2 mismatch in the old recording rather than the lane's claimed
refusal. Adding causal metadata preserves all of its original captured fields.

Full record observation is opt-in and disabled on normal Editor/Session calls.
At the canonical checked record boundary it captures attached metadata, actual
weights and enumerable carriers before batch insertion or trimming. The sole
history-weight projection supplies both sizing and the optional carrier; specialized
estimates remain separate from payload data. The strict replay compares every
captured field, including selection, history epochs/weights and nested batch records.
Two existing Frame/Ranges traces add 27 observer calls without extending command
admission. Unrecorded carrier variants refuse rather than inventing optional fields.
Materializer, topology and clipboard now share `styk_eval::vfx::remap_owner`.

History weights follow the editor's UTF-16 JSON accounting, source charges, trim order
and oversized-entry rules. A warm owner supplies its exact readiness checkpoint;
reconstructing it by summing entries can change stored floating-point results. Optional
selection metadata is kept in the central snapshot/restore owner and checked before
publication. The facade exchanges ordinary new figure IDs before their records arrive,
then publishes the document; restoration must preserve that ordering.

`Session::prepare_worker_history` and `prepare_worker_call_values` operate on the same
worker-owned editor. `PreparedPublication::guard_worker_checked` validates the original
report, selection, counters and history before exchanging heads. Nothing in the engine calls it any
more (see the removed worker-hosted Session below).

Recorded origin sheet motion paths use `Editor::motion_display_frame_worker` for the
editor's transient display read while the canonical shown-frame owner remains unchanged.
Checked `SheetPlan` state forwards cancellation checks and preserves removed tracks.
Unsupported native authored channels and complex live states refuse before mutation.

The five recorded native origin motion families also use that display owner. A remote
write splits a native row through `FrameSlice` / `CommandKind::Ranges`; membership,
attached-layer changes and UTF-16 history weights use the existing checked owners.
Twenty-two actual editor commands certify both their enumerable history and the
worker's retained weights. A native one-tick shown row holds its pose while scalar
channels keep the fractional clock; raw sampling remains distinct in the same bounded
cache, through `Records::evaluated_editor_with`.

The two recorded saved-native origin motion families extend the same private native
draft and pose-source owners. `Records::new_native_draft` composes validated transient
channels with the same immutable tree/Prepared projection, preserving live scalar-key
insertion order until commit; finalized channels still require normal ordering.
Repeated pointer writes reuse allocated source IDs, and only commit publishes their
registration and the ordinary Animation history entry. Separate `@frame` and
`@motionFrame` observations preserve authoritative and transient displays. Scalar-only
native motion, property projection, ordinary native targets and origin figures with a mesh, a
movieclip or a drawing remain atomic refusals; rigged figures are posed as the editor poses them. These worker prerequisites do not open an app
ownership gate.

Portable mobile pin additions include `HistoryLimits`, worker history configuration,
preparation and application methods, `Editor::set_revision_counters`,
`set_selection_metadata`, `motion_display_frame_worker`, prepared/guarded publication
types and accessors, and the Engine canonical publication APIs.
`CommandKind::Animation` gains structural metadata, `FigureRange` retains geometry when
recorded, and layer/movieclip command variants preserve their recorded history shape.
Browser bindings remain confined to `styk-wasm`.

The native motion milestone additionally exports `FrameSlice` and the
`CommandKind::Ranges` variant; downstream exhaustive matches need the new variant.
`Records::evaluated_editor_with` is an additive portable evaluation entry point.
The saved-native milestone adds portable `Records::new_native_draft` and changes no
public `styk-edit` API.
The Bake milestone adds `CommandKind::LayerSheet.retain_geometry: bool` (update explicit
constructors/patterns), portable `styk_eval::vfx::remap_owner`, and offline-only
`replay_worker_with_source_budget`; normal runtime budgets are unchanged.

Evaluation also adds `MovieclipSource`, `Document::movieclip_source` and
`Frame`/`Keyframe::retained_vfx_tick`. These portable fields keep cropped source clocks
and inherited effect evaluation intact; downstream struct literals need the new fields.

### The worker-hosted Session (removed)

An earlier route moved one Session onto the engine's worker (the "quiet actor": bounded packets,
acknowledgements, a paired publication of the engine's and the editor's heads). D19 superseded it: the
Session lives on the interface thread and publishes the document it changes itself
([document.md](document.md#opening-a-document)). The engine's side of that route (its `session` module,
the staged-record transfer, the guarded publications) and the interface's session and project workers are deleted. `styk-edit` still has the worker-side entry points they called
(`Session::start_worker_prepared`, `into_worker`, `PreparedPublication`, `styk edit-replay --live-worker`)
with their tests, and nothing in the engine or the app calls them.

## Status of phase 1

`engine/crates/styk-edit` holds an `Editor` over the document the engine holds, with
the playhead, the selection, the gesture in progress and a history of its own (for the
harness; the app's history stays in JavaScript in this phase). `styk edit-replay
<reference.json>…` and `cargo test -p styk-edit` replay every recording in
`engine/tests/edit/`.

| Call | Ported | Recorded in |
| --- | --- | --- |
| `select(uid, joint, {toggle, add})`, `selectMany(uids)` | yes | selection-native, every sheet scenario |
| `seek(tick)` (its return value, the evaluated frame, is read by the facade from its own copy) | yes | selection-native, move-joined, gestures-sheet |
| `beginDrag(label, {scope})`, `beginTranslationDrag`, `commitDrag`, `cancelDrag` | yes | move-native, drag-cancel, gestures-sheet |
| `moveSelection(dx, dy, {fromStart, detachExternal})`, joined roots refreshed from the engine's geometry | yes | move-native, move-joined, drag-cancel, move-sheet |
| `rotateSelection`, `scaleSelection`, `scaleSelected`, `mirrorSelection` (whole figures), `rotateFigure`, `centerFigure`, `resetPose`: pivots from the engine's geometry | yes | rotate-native, transform-native, transform-joined, gestures-sheet |
| `poseJoint`, `rotateJoint`, `bendJoint` (with `stretch`, `isolate`, snapping back to the definition), rotations carried into joined figures, Stick Nodes curves (a straight segment with a sagitta, which geometry reports with a bend of 1e-6) | yes, without 3D bones | pose-native, pose-joints, pose-joined, pose-snap, gestures-sheet, sticknodes-sheet |
| Every ported call on documents with property channels as the app holds them (a layer sheet's `legacyAnimation`): the frames a call drafts, captures and materializes are composed as the editor composes them (`styk_eval::records`) | yes | channels-figure-sheet, channels-pose-sheet, channels-vfx-sheet, channels-camera-scene-sheet, channels-movieclip-sheet, channels-style-sheet, channels-curves-sheet, channels-outline-sheet, channels-follow-sheet |
| Every ported call on documents with 3D bones, meshes, surfaces, perspective and part proportions | yes | spatial-mesh-perspective-sheet, spatial-mesh-sheet-sheet, spatial-surfaces-skin-sheet, spatial-surfaces-perspective-sheet, spatial-mesh-mechanism-sheet, spatial-clip-mesh-sheet |
| 3D bones (`styk-edit/src/spatial.rs`): turned (`setSpatialPose`, `rotateJoint` without `isolate`, from the angles the bone is drawn with), dragged flat on screen or swung in depth with the depth key, the alternate side and a mid-drag switch (`poseSpatialJoint`, `_flatSpatialJoint`, `_arcSpatialJoint`), stretched, twisted (`bendJoint` → `twistSpatialJoint`); mechanisms' hinges and slides set (`setSpatialMotion`, a hinge through `setSpatialPose`) and dragged along their track (`_moveMechanicalJoint`), a driven hinge included. Results go through `quaternionPose` with `styk-math`'s `asin` | yes | spatial-turn-sheet, spatial-mechanism-sheet, spatial-drag-sheet, spatial-mechanism-drag-sheet |
| Pose choices (`styk-edit/src/pose_choice.rs`, `setPoseChoice`): a group of 3D bones shown one at a time or all hidden (`_stykPoseChoice`), a group of presets over existing angle and length channels (`figure._styk.poseChoices`, `applyChannelPoseChoice`); what is selected read back from the channels as `poseChoiceGroups` does | yes | pose-choices-sheet, pose-presets-sheet, pose-choice-mechanism-sheet |
| 3D IK controllers (`spatialTarget`): every call on their frames, with posing a bone of a planted limb releasing it (`_releaseSpatialChain`), a posed hand or foot planting its new orientation (`_plantSpatialFollower`) and turned followers' 3D orientations (`spatialFollowers`, the editor's quirk of keeping only the last of several turned included) | yes | ik-spatial-sheet, ik-spatial-side-sheet, ik-spatial-mirrored-sheet |
| Steering planted 3D limbs: dragging a knee or elbow swings the limb's bend plane (`getSpatialIKPole`, `setSpatialIKPole`); twisting a bone of the limb swings its swivel and twisting the ankle or wrist marker turns the foot or hand (`twistSpatialJoint`); a whole figure turned with its 3D targets, bend planes and planted orientations (`setSpatialPose` with `wholeFigure`); `resetSpatialPose` for a bone, a mechanism or the whole rig, releasing its targets | yes | ik-spatial-steer-sheet, ik-spatial-side-steer-sheet, ik-spatial-mirrored-steer-sheet, spatial-reset-sheet |
| Posing 3D IK targets (`styk-edit/src/spatial_ik.rs`): a planted target moves with its knee kept on its side on screen (`_flatSpatialIKPole`), the depth key pushes it in depth and a plain drag continues from there (`poseSpatialIKDepth`, `_spatialIKPointer`), `setSpatialIKTarget` sets depth, pole and swivel; a free 3D limb is captured once per gesture with its 3D target and followers' orientations (`captureSpatialIK`, `_drag.ikCapture`) and solved without following the target's orientation; IK posing on rigged figures, the drawn angles read from the rig (`RigJoint`) | yes, not across joined figures | ik-spatial-target-sheet, ik-spatial-side-target-sheet, ik-spatial-free-sheet |
| Rig controls: a joint in a rig space takes the pointer through `authored_rig_target` (from `styk_eval::ik::rig`; the drawn shape and rig space from geometry's `RigJoint`), an angle lock only stretches along its chord and does not turn, a connector slides (`slideConnector`, `setConnectorPosition`) and bends through the pointer (`_bendConnector`); skins, angle paths and weighted joints are not posed by hand | yes, without 3D bones and IK posing on rigged figures | rig-sheet, ik-rig-follow-sheet, ik-rig-stretch-sheet |
| IK settings (`styk-edit/src/ik_settings.rs`): `setNodeIK` switches a controller on (pinned where the limb is drawn, refused on a joint a rig derives and on chains that would share bones; a part of a box figure drives its limb by default and refuses a stretch, and a side for a chain of one part: [boxes.md](boxes.md#inverse-kinematics)) or off (the limb kept as drawn, a 3D limb's record kept), pins and releases it (released lengths kept on the chain), sets stretch, chain length, bend side ("Both" recapturing the bend) and a 3D limb's swivel; `rotateIKTarget` turns a target (a free limb captured first, its branches turning with it); `setSpatialFeetPinned` plants or releases every foot of a 3D figure in one gesture. Across joined figures the same run on the assembly's temporary skeleton: the displayed pose is baked into every figure of it and the limb is captured across it | yes | ik-settings-sheet, ik-settings-pinned-sheet, ik-settings-spatial-sheet, ik-settings-rig-sheet, ik-settings-followers-sheet; joined: ik-spatial-joined-* (feet and pins), `tests/joined_node_ik.rs` (switching on from nothing, chain, stretch, bend, release, off, refusals, posing, a free target turning) |
| `poseJoint` on the end of a limb with an IK controller (`poseIKTarget`): a pinned target moves; an unpinned limb is captured as drawn, solved to the pointer and baked, its followers and bend kept in the controller; across joined figures on the assembly's skeleton (`poseGraph`, `captureFor`); any other bone of a figure with controllers, in perspective or not, poses as it does without them after the displayed solution of its pinned limbs is baked (`_objectEdit(…, {posed})`) | yes | startup-sheet, ik-unpinned-sheet, pinned-ik-sheet, ik-joined-unpinned-sheet, startup-join-sheet |
| Gestures around pinned limbs: the solution baked before a pose edit (`_objectEdit(…, {posed})`, `_bakeIKFollowers`), follower offsets turned with their joint (`_rotateIKFollowers`), the bend remembered after every change (`_rememberIKBends`), a stretched end followed by its pin (`_followStretchedIK`); a gesture on joined figures takes in their whole assembly (`_ikPoseSlots`, `_expandIKDrag`) | yes | pinned-ik-sheet, ik-followers-sheet, ik-chains-sheet, ik-joined-sheet, ik-joined-late-sheet |
| The project palette (`styk-edit/src/palette.rs`): `addPaletteColor`, `addPaletteColors`, `removePaletteColor`, `movePaletteColor` (colours as `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa` or bytes), one `palette` history entry each; compared in both editors | yes | palette-sheet |
| Audio tracks and clips (`styk-edit/src/audio.rs`): `setAudioTrack` (name, volume, mute, solo), `deleteAudioTrack`, `setAudioClip` (start, trim, duration, volume, fades kept within the clip, another track; the clip edited goes last on its track, as in the editor), `deleteAudioClip`, recordings nothing uses dropped; validated as `validateAudioState` does, each recording checked once (the editor's `WeakSet`, here by identity without keeping it alive); one `audio` history entry each. Not run in the app yet: the engine's document leaves the audio out ([document.md](document.md)), so these stay with the editor until the engine saves. Adding tracks, importing, splitting, duplicating and pasting clips draw random identities and ripples with frame edits are batches: they stay in the editor | yes | audio-sheet, audio-none-sheet |
| Camera motion clips (`styk-edit/src/camera_motion.rs`): `setCameraMotion` (start, duration, switch, parameters, followed figures; muted ranges move with the clip) and `deleteCameraMotion`, validated as `validateCameraMotion` does, one `camera-motion` history entry each, the sheet lengthened to the last clip; compared in both editors, not adopted. `addCameraMotion` (each preset; a follow clip following the selected figures to the end), `copyCameraMotion`, `pasteCameraMotion`, `duplicateCameraMotion` (muted ranges moving with the copy) and `randomizeCameraMotion` take the identities and seeds the editor drew (D18) | yes | camera-motion-sheet, camera-motion-add-sheet, camera-motion-paste-sheet |
| `updateSegment(patch)`: the selected joint's angle, length and bend (one posed edit; a connector's length within 0 to 1) and its definition's colour, transparency, thickness, shape and construction flag with the raw flags following (one `figure` history entry); compared in both editors, not adopted (its definition event is not a sheet publication) | yes | update-segment-sheet, update-segment-rig-sheet |
| `updateObject(patch)`, `updateSelection(patch)`: the inspector's figure fields (scale, position, opacity, name, colour, mirroring, metadata) with the editor's refusals; with several figures selected, shared fields edit them all | yes | update-object-sheet, update-object-native |
| `addFigure(typeId)` on a layer sheet: a new figure of a library definition in the middle of the canvas at the playhead, selected, in the active layer, through the range commit (`applyFigureRange`, `insert`, `_commitSheetRange`: only the inserted figure's layer is keyed, unlike a whole-frame transaction, which also stores joined figures' roots) | yes, not on a native timeline; a movieclip definition is added playing on the presence clock from the playhead, inside a layer's span as a frame replacement of its own (`replaceAt`) | add-figure-sheet, add-figure-layers-sheet |
| The layer list (`styk-edit/src/layers.rs`): `renameLayer`, `setLayerColor`, `setLayerVisible`, `setLayerLocked` (the scene and camera tracks too), `reorderLayers`, `moveLayerTo`, `createLayer`, and folders (`createLayerFolder`, `renameLayerFolder`, `moveLayersToFolder`, `arrangeLayers`, `deleteLayerFolder`): one `layers` history entry each, as the paths of the layer state it changed (`_layerEdit`, including its quirk of recording a removal of what was absent), the sheet's tracks following the layers | yes; run in both editors and compared, not adopted (cheap, and the session then lives through them) | layer-list-sheet, layers-folders-sheet, layers-native |
| `sheetInsertKey`, `sheetDuplicateFrameAfter`, `sheetSetEasing`, `sheetClearKeys`, `sheetClearFrames`, `sheetInsertFrames`, `sheetRemoveFrames`, `sheetSetDuration`, `sheetAppendFrame`, `sheetMoveFrames` (keys moved or copied along their tracks, replacing the keys they land on): the layer timeline's keys and frames, clips on the document's clock retimed (and, when their keys move, their span and restarts with them: `shiftClipTime`) | yes, without audio ripple; keys of a drawing layer copied are cels of their own (new definitions and cel identities, `drawingForks` for the pixels) | keys-sheet, frames-sheet, frames-movieclip-sheet, frames-timed-clip-sheet, move-frames-sheet, move-frames-imported-sheet, move-frames-clip-sheet, move-frames-presence-clip-sheet |
| The timeline clipboard (`styk-edit/src/sheet_clipboard.rs`): `sheetCopyFrames` keeps each layer's poses over a range (at its start, its keys and the layer's end inside it, with their easing; a figure joined to one on another layer is kept where geometry puts it, unjoined, as `ownedFrame` does) and `sheetPasteFrames` writes them over or inserted before what follows, on the same layers or on others (the figures, joins and IK followers renamed together, the new identities assigned to the destination; a movieclip on the presence clock, or a continuation of one, that takes a new identity carries on from where it was when copied: `phases`, from the evaluator's presence clock); a drawing cel pastes as a cel of its own (a new definition and cel identity; the copied cel's pixels, as they are when pasted, go to the interface in the answer's `drawingForks`; a drawing layer takes the cel when it has none there), and the parts of a broken-apart movieclip follow the instance they belong to when it takes a new identity; the copy's answer carries the clipboard (the owner returns the editor's mirror of it, see Clipboards below). Copied in another document or restored from the system's clipboard (`@setClipboard` with `foreign`), every figure it brings takes a new identity, every definition its rows show is added as a new one (the cels without forks: their tiles are in the definition) and, with the scene row, so is every background (`assets.backgrounds` of the entry; one undo takes them out), the frames' background references and continuation steps following | yes | sheet-clipboard-sheet, sheet-clipboard-empty-sheet, sheet-clipboard-ik-sheet, clipboard-presence-clip-sheet |
| Polygons (`styk-edit/src/polygons.rs`): `addPolygon` (through at least three distinct handles, a closing repeat dropped, behind the skeleton unless an order is given, the next identity kept in the definition), `updatePolygon` (handles, order, a surface removed), `removePolygon` (polygons without an identity take theirs from their place), refusing a cycle another polygon draws in either direction; one `figure` history entry each (`editDefinition`, native order arrays dropped); compared in both editors, not adopted. A colour edit of a figure on show is recoloured (below); a new surface is fitted to the figure's geometry: `Unported`; an opacity edit with property channels is keyed (property edits, below) | yes | polygons-sheet, polygons-native, polygons-native-file-sheet |
| Effect clips (`styk-edit/src/vfx_clips.rs`): `setVfxClip` (timing, name, switch, strength, fades, effects, keys), `trimVfxClipStart` (keys rebased when time before the source is revealed), `deleteVfxClip`, `moveVfxClipOrder` (among the clips of the same target), `reorderVfxGroupEffect`, `setVfxClipParameter(s)` (set, or keyed when asked, with auto key or where the parameter has keys), `toggleVfxClipKey`, `moveVfxClipKey(s)`, `deleteVfxClipKeys`, `setVfxClipEasing`, and the gizmo edit (`beginVfxClipEdit`, previews, one entry on commit; cancelled by cancel, undo and redo); one `vfx-clips` history entry each, the sheet lengthened to the last timed clip; validated as `validateVfxClips` does against the engine's effect registry (the clips and effects a command changes; the others were checked when they arrived, as the editor's set of checked clips assumes); compared in both editors, not adopted. Paint colours and connected scopes are validated through the same effect/paint owners; see the remaining-effect recordings below | yes | vfx-clips-sheet |
| Effect clips added, copied and pasted (`styk-edit/src/vfx_clips.rs`): `addVfxClip` (for the whole animation unless timed; a generated effect at the playhead's frame for its usual length, `GENERATOR_DURATIONS`), `copyVfxClip` (its effects sampled at the playhead: numbers and `0xRRGGBB` colours between keys, along the earlier key's easing), `pasteVfxClip` (with its keys, or with the values copied and no keys; a timed clip at the given start), `duplicateVfxClip` (after itself) and `addVfxGroupEffect`; identities and generated effects' seeds are the editor's (D18). Built-in and saved presets, attached scopes and paint colours sampled between keys also match the remaining-effect recordings below | yes | vfx-clip-add-sheet |
| Batches (`movieclipBatch`, as the timeline runs several commands as one entry): `beginBatch`, `endBatch`, `abortBatch` (and `@batch` in recordings) record the entries made in between as one `movieclip-batch` entry with the revision before the batch, send the batch's own change event, collect pose sources after it and undo the entries of a failed batch; undo and redo replay the entries in order and restore the batch's selection. In the app the facade opens and closes the session's batch around the editor's, compares the closing event and state, starts no session inside a batch and ends the session if the batch fails or brings its own starting selection | yes | batch-sheet |
| The timeline's layer selection: `selectSheetLayer` (the layer active and, with its contents, its figures on show selected, the first not joined to another the main one), seeks following it, `keepSelectionOnSeek`, any other selection dropping it, history restoring it; `setActiveLayer` | yes | sheet-selection-sheet |
| The figure clipboard (`styk-edit/src/figure_clipboard.rs`): `copySelection` (snapshots of the selected figures, joined ones where geometry draws them, joins kept only inside the copy, their definitions, layers and drawing order), `cutSelection` (pasted back in place), `pasteSelection` at the playhead (`insertionPlan`: new identities, a copy of each definition in the default and unique modes or the definition itself as an instance, offsets growing with each paste, front depth, joins and IK followers renamed, IK targets moved, node effects moved to the new definition; `insert`; `_commitSheetRange` keying the pasted figures' layers, with the new definitions added by the sheet's publication and removed by its undo), `duplicateSelection` (instances with new identities on their own layers, the clipboard kept). Movieclip instances: their definitions shared unless pasted as unique, a copy of one on show carrying on from where it was copied (`movieclipSamples`), an instance pasted where it is not on show keeping its identity (`linked`, `retained`), others playing on the presence clock from their start; movieclips alone are inserted as frame replacements of their own (`replaceAt`), and a pasted movieclip keys the playhead rather than a held cell. Figures with effect clips paste them too: the clips follow the copies with new clip and effect identities (draws), timed clips keep their distance from the frame they were copied at (trimmed where that takes them before the first frame), and the paste is one entry (a batch, unless one is open); copies of figures with an animation origin find their pivot again where they stand. A drawing cel is always a definition of its own with a new cel identity (`drawingForks` tell the interface which cel's pixels it copies). The clipboard of another document, or of the system's, is handed over with `@setClipboard` as `foreign`: every definition it pastes is a new one, and the colours of a figure copied from a legacy format (version below 5) or into one are converted as the editor does (`modernizeLegacyObjectColor`, `colorMode: 'segments'`); `freshTypes` names the definitions a copied branch made, which paste as new ones too. `copySelection({inPlace})` pastes in place (the frame range's cut) | yes, without branch selections (the editor copies those and hands the clipboard over) | figure-clipboard-sheet, figure-clipboard-ik-sheet, figure-clipboard-vfx-sheet, figure-clipboard-clip-sheet |
| Project settings (`styk-edit/src/project.rs`): `setFPS` (with the frame delay format 4 stores), `setCanvasSize`, `updateProject`, one `fields` history entry each (`_fields`, nothing recorded when unchanged); compared in both editors, not adopted | yes | project-settings-sheet, project-settings-format4-sheet |
| `importFigure(document, {position})`: a file's first frame (or a single definition) pasted as new figures with new definitions, centred on its unjoined roots at the position (the canvas's centre by default), joins named by slot in the file kept, the first figure selected; owned with the large figure class, adoption carrying the new definitions; a file with movieclips has its documents validated and normalized as the editor does one it opens (`prepare_editor_load`), its drawings become cels of the project with new identities (the pixels come with the file, nothing is forked), and the definitions it adds are validated first, then the poses it places (a scale below zero is refused, nothing changes) | yes | import-figure-sheet |
| `setLayerParallax(id, patch)`: a figure layer's response to camera travel (linked axes following the one given, the reference the camera on show unless set), validated as `validateParallax`, one `layers` history entry | yes | layer-parallax-sheet, layer-parallax-camera-sheet |
| `renameMovieclip(name)` (`styk-edit/src/movieclips.rs`): the selected movieclip's definition renamed (trimmed, 1 to 120 characters, unchanged names not recorded), one `movieclip-definition` history entry (`publishDefinition`) | yes | movieclip-rename-sheet |
| `publishMovieclipEdit(typeId, document, duration)` (`styk-edit/src/movieclips.rs`): what `leaveMovieclip` gives the document the clip was entered from: the definition of `typeId` with the clip's edited document and duration (the asset's other fields kept), one `movieclip-definition` entry labelled `Edit movieclip` | yes | `tests/engine-owner-movieclip-scope.test.mjs` (owner against the editor alone), `movieclips.rs` unit tests |
| `setMovieclipPlayback(patch)` and `setMovieclipDrawing(uid, group, view)` on the frame on show: an instance's mode, speed, offset, placement and restarts (or a drawing set's view, held), checked as `validatePlayback` checks them (presence-clock clips refuse placement), one object edit; across every frame (`{allFrames}`, `restartMovieclip`, `removeMovieclipRestart`), a clip on the presence clock takes the patch on every key of its layer, each written from the frame without its replacements, and in every replacement holding it (`sheetSetMovieclipPlayback`); a clip timed by the document's clock first has its layer sheet expanded to poses (run inline by the session) and every pose and pose source holding the instance takes the patch | yes | movieclip-playback-sheet, movieclip-playback-timed-sheet, clip-playback-all-sheet |
| `sheetTransferFrames(ids, destinations, start, end, tick, {copy})`: frames dragged to other rows, copied, cleared when moved and pasted in one batch, the clipboard left as it was; moved clips on the presence clock leave continuations on their source rows (`Retain moved movieclip phase`); compared in the app (its answer holds two publications, which the facade does not adopt) | yes | sheet-transfer-sheet, clipboard-presence-clip-sheet |
| Handle Edit Mode (`styk-edit/src/handle_edit.rs`): `beginHandleEditDrag({label, bend})`, `editHandlePosition(x, y, {bend})` (one edit outside a gesture), `commitHandleEditDrag`, `cancelHandleEditDrag`; the segments meeting the handle keep their arcs (`handleEditSegmentPose`, a bend edit keeping the tangent at the moved end), figures joined at the handle move with it, a gesture back at its start restores what it moved; angles of pinned limbs as solved, stretched lengths kept; rigged figures refused; a movieclip instance moves its single segment and root like any figure | yes | handle-edit-native, handle-edit-sheet, handle-edit-startup-sheet, handle-edit-ik-sheet, handle-edit-chain-sheet, handle-edit-sticknodes-sheet, handle-edit-full-turn-sheet |
| Whole figures by a handle (`styk-edit/src/figure_transform.rs`): `beginFigureHandleDrag(x, y, {rotate, scale, joint, label})`, `transformFigureHandle(x, y, {rotate, scale, ctrlKey, shiftKey})` (one edit outside a gesture), `commitFigureHandleDrag`, `cancelFigureHandleDrag`; the selected figures and those joined below them turn and scale about the dragged figure's origin, turns past a half turn accumulate, Ctrl keeps the scale and Shift the angle, back at the start the figures are restored | yes | figure-transform-native, figure-transform-sheet, figure-transform-ik-sheet |
| Handle commands (`styk-edit/src/handle_commands.rs`): `nudgeHandle(dx, dy, options)` (screen pixels through the view's zoom, rotation and mirroring; a root moves its figure, a joint poses, bends, stretches, moves in Handle Edit Mode or turns the whole figure), `alignHandle` (on an axis through its start or the figure's origin), `locateEditedHandle` (to where the handle is on the previous or next key; a hidden zero-length key, without a layer sheet or saved channels, is read as the key itself), `segmentValues`, `beginSegmentValueEdit`, `setSegmentValues` (degrees, relative to the incoming tangent through joined origins, in Handle Edit Mode or by turning), `copySegmentValues` (text, compared as a view), `pasteSegmentValues`; a session pastes only the values it copied. Nudges go through the frame's camera and the camera motion clips moving it at the playhead (`cameraAtTime`, computed with V8's `Math`: `styk_eval::camera::impulse`); follow clips: `Unported` | yes, without follow clips | handle-commands-native, handle-commands-sheet, handle-commands-ik-sheet, handle-commands-camera-native, handle-commands-camera-sheet, camera-motion-handles-sheet |
| Camera commands on a layer sheet (`styk-edit/src/camera_commands.rs`): `copyCamera`, `pasteCamera`, `setCameraValues`, `resetCamera`, `transformCamera`, `alignCameraToView`, `locateCamera` (each changed value a camera key through `addAnimationKeys`), camera drags (`beginCameraDrag`, `updateCameraDrag` previewing its keys on the frame on show, `commitCameraDrag`, `cancelCameraDrag`, and `commitDrag`/`cancelDrag` during one; other calls while one is open: `Unported`), `locateHandle` (the handle's figure moved by where the handle is on the neighbouring key); a session pastes only a camera it copied. `applyCameraToFigures(indices, {ticks})`: at each chosen frame whose camera is not the identity, every figure keyed where the camera shows it (root through the inverse camera matrix, scale, rotation) and the camera keyed back to the identity, through `_sheetPropertyEntries`, the camera being where camera motion clips put it at that frame. On a native timeline and for follow clips: `Unported`. `centerCamera` takes the app's bounds callback (see the measured bounds above) and, with the editor's default callback, is `Unported` | yes, on layer sheets | camera-commands-sheet, camera-bake-sheet, camera-motion-handles-sheet |
| Motion paths on a layer sheet (`styk-edit/src/motion_path.rs`): `beginMotionPathEdit(target, tick, {label, falloff})`, `updateMotionPathEdit(point, {stretch, isolate, movePins})`, `commitMotionPathEdit`, `cancelMotionPathEdit` (and `commitDrag`, `cancelDrag`, a seek and undo during one), `setMotionPathFalloff`, `motionPathFalloff`. A trail point dragged at its own tick poses a copy of the frame evaluated there while the playhead stays put: a figure's origin translates its connected figures (pinned targets carried with `movePins`; a joined figure's origin turns its parent's joint), a joint turns its subtree and the figures joined below it (stretched, isolated; pinned limbs' displayed solution baked first), the end of a limb with IK moves a pinned target or solves and bakes a free limb (across joined figures too), the camera's trail moves the camera; each pointer move rewrites one key per track in place (`_sheetPoseDraftWrite`: a held cell at its key unless auto key is on, the figures a key's movieclip replacements placed captured in those replacements), and the commit publishes once. A falloff (every shape) moves the target's keys inside the influence by weight, with edge keys holding the original pose and held keys claimed by the strongest write; the sharp shape's cube is `styk_math::pow` (V8's own `pow`, which is not always the correctly rounded cube; every weight is checked against the editor's). Refusals: ticks outside the animation or between frames, a figure, handle or static joint that is not there, locked layers, a full-turn bend stretched. Rigged and 3D figures are posed as the editor poses them: a rigged joint's turn is measured against the rig's own evaluation of it, drawn or not (`RigJoint`), and the end of a free 3D limb is captured with its 3D target and its followers' orientations (`captureSpatialIK`) and solved without following the target's orientation. On a native timeline, and turning a joint of joined figures with pinned limbs whose followers would turn (the editor reads those followers with the dragged figure's own definition and the assembly's layout, and throws once the assembly is larger): `Unported` | yes, on layer sheets | motion-path-sheet, motion-path-falloff-sheet, motion-path-autokey-sheet, motion-path-layers-sheet, motion-path-locked-sheet, motion-path-movieclip-sheet, motion-path-camera-sheet, motion-path-ik-sheet, motion-path-ik-unpinned-sheet, motion-path-ik-pinned-sheet, motion-path-ik-followers-sheet, motion-path-ik-joined-sheet, motion-path-ik-joined-unpinned-sheet, motion-path-sticknodes-sheet |
| `joinTo`, `unjoinFigure`, `joinFigure`, `deleteSelection`, `deleteFigure`, `duplicateFigure`: the editor's `transaction`, a draft of the whole frame in which figures come and go; deleting with a movieclip instance selected leaves the cell as replacements by nothing (`sheetDeleteFigures`, `replaceAt`); the copy of a movieclip instance plays on the presence clock from its start, in the original's mode and speed | yes, on a layer sheet; not for several figures at once | figures-sheet, figures-layers-sheet, figure-clipboard-clip-sheet |
| Property edits on a layer sheet (`styk-edit/src/property_edit.rs`): `addAnimationKeys`, `addAnimationKey`, the sheet branches of `beginAnimationEdit`, `previewAnimationEdit`, `commitAnimationEdit` and `cancelAnimationEdit`, and the commands that reach `_sheetPropertyEntries` there: `setSceneColor`, `setSceneBackground`, `setBackgroundColor`, `updateFigureStyle` with property channels, `updatePolygon`'s opacity, `setVfxParameter`. Per tick, the frame there with the one-key channels the entries build composed (`styk_eval::records::Records::compose_channels`) is written as a key of each layer they touch, through the planner and `publish` (a held cell at its key unless auto key is on); a value left out is the one on show (`animationValue`, `Records::property_value`). A scrub's preview (`_sheetPropertyPreview`) is the frame on show until the edit ends; the session holds it the same way and its answer to `previewAnimationEdit` carries it, which the app compares and does not adopt. While an edit is open only its own calls run in the engine; undo and redo cancel it first. Owned with the class: what the commands publish is adopted, `beginAnimationEdit`, `previewAnimationEdit` and `cancelAnimationEdit` run in both and are compared (a key whose movieclip frames are replaced keeps its replacements, its pose written from the frame without them: `at(…, {skipMovieclipPatches})`, `Records::evaluated_options`); a segment's `paint` is read as `segmentPaint` reads it when no override holds it (`styk_eval::records::paint`) and validated as `normalizePaint` does | yes, without native timelines | property-scrub-sheet, property-autokey-sheet, property-keys-sheet, property-locked-sheet, scene-color-sheet, figure-style-sheet, polygon-opacity-sheet, vfx-parameter-sheet, property-clip-patches-sheet |
| Effects in a figure's, a segment's or the scene's stack on a layer sheet (`styk-edit/src/vfx_stack.rs`): `addVfx` (to one or several targets, scene effects on the scene only, no vignette on figures), `removeVfx`, `resetVfx`, `duplicateVfx`, `moveVfx`, `reorderVfx`, `pasteVfx` (the same effect replaced, another kind of the same identity under a new one, the scope set when given), each the stack keyed at the playhead through `addAnimationKeys`; new identities are the editor's (D18) | yes, including recorded presets, `setVfxScope` and pasting with attached parts | vfx-stack-sheet |
| Figures changed across frames (`styk-edit/src/range.rs`, `range_plan.rs`: `applyFigureRange`, `planFigureFrameOperation`): `updateFiguresInFrames` (colour override, transparency, opacity; an override drops a colour transition), `orderFiguresInFrames`, `joinFiguresInFrames`, `detachFiguresInFrames`, `deleteFiguresInFrames`, `duplicateInFrames` (joins kept among the copies), `mirrorFiguresInFrames`, `scaleFiguresInFrames` (an absolute scale keeps the figures' proportions; a zero scale collapses), `rotateFiguresInFrames`, `centerFiguresInFrames`, `resetPoseInFrames`, `addFigureInFrames`, and `moveSelectionInFrames` (`sheetMoveSelection`). Every frame of the range (the timeline's chosen ticks as the app passes them, keyframe starts, or the playhead) is planned on its evaluated frame; figures joined below a changed one are re-joined at their parent's handle (`jointEndpoints`: single precision, `styk-math`); one `_commitSheetRange` keys every layer whose figures changed at each tick (a held cell at its key unless auto key is on), or on a native timeline one `figure-range` entry patches the keyframes | yes, without movieclips among the changed figures on a native timeline (on a layer sheet a deletion with a movieclip among them leaves replacements by nothing, and a duplicated movieclip plays on the presence clock from its start; figures duplicated with effect clips copy the clips in the same entry, a batch with new clip and effect identities), pasting across frames, and adding, duplicating or deleting across frames of a native timeline | range-appearance-sheet, range-appearance-colors-sheet, range-joins-sheet, range-transforms-sheet, range-autokey-sheet, range-locked-sheet, range-native, range-ik-pinned-sheet, range-ik-joined-sheet, range-ik-followers-sheet, range-movieclip-sheet, range-clip-sheet |
| Figure order: `bringToFront`, `sendToBack`, `moveSelectionLayer`, `orderSelection` on whole figures and `orderFiguresInFrames`, as depths (`_stykZIndex`) within each layer: reordered ties separated in the direction of the move, a run pushed past ±1,000,000 shifted back or numbered again | yes, with property channels or depths on show (always in the app); a partial selection of one figure orders its segments through `moveBuilderOrder` (below) | range-order-sheet, builder-order-sheet |
| Recolouring (`styk-edit/src/recolor.rs`): `editFigureColors`, `setFigureColor` (a colour left out, which reaches the session as `null`, changes the opacity only), `replaceFigureColor` (with a whole figure selected, the colour looked up in the palette of the figure and those joined below it, `attachedFigurePalette`, and replaced in each figure that shows it), `resetFigureColors`, and `updatePolygon`'s colour on a figure on show (`mode: 'style'`): the instance's style overlay (`_stykStyle`) written the way the recolor command writes it, from the colours on show (`resolveInstanceFigure`'s overlays, `displayedSegmentPaint`: overrides mixed in, a full override solid), gradient ends and paint stops, polygons and mesh colours; a reset samples the definition's paints; format 4's whole-figure colour switches the figure to its segments' colours; validated as the recolor command validates (palette targets, paints, refusing hidden or locked layers); through the range operation, so at the playhead or across a range | yes, without movieclips and the builder's segment styles (`updateBuilderSegmentStyle`) | recolor-sheet, recolor-format4-sheet, recolor-mesh-sheet, recolor-native |
| Flipping a branch: `mirrorSelection` and `mirrorFigure` with one figure's joint selected turn its segment over (angle and bend), figures joined below following; with several joints selected they turn together, with a selected branch everything below them and the figures joined there turns too; `mirrorFigure` on whole figures | yes | range-branch-sheet, range-native, transform-native, range-transforms-sheet |
| The builder's segment styles (`styk-edit/src/builder.rs`): `updateBuilderSegmentStyle(patch, {branch})`, `updateSegmentStyle`, `updateSegmentBranchStyle`, `convertSegment` (a shape or the construction flag written into the definition with the raw flags following; colours, gradient ends and paints recoloured on the figure on show through `editFigureColors`, opacity and thickness keyed with property channels through `addAnimationKeys`, else written into the definition, a branch's polygons included), `setBranchCaps`, `setBranchFill`, `setPolygonOpacity` (keyed with property channels), `moveBuilderOrder` and `setBuilderOrder` (the figure's combined drawing order of segments and polygons, raised, lowered or placed alone or with a branch; keyed at the playhead as held keys after the preview's live event, as the inspector's draw-order gesture, an animation edit of the figure's drawables, does, or written into the definition without property channels; `orderSelection` on one segment of a figure reaches it), `updateFigureStyle` on the definition (a name, or the outline without property channels): one `native-properties` history entry of the paths changed (`applyPatch`), a `figure` entry for the figure's own style; definition edits compared in both editors, not adopted | yes, `changeBranchThickness` too (also with animation origins) | builder-styles-sheet, builder-styles-native, builder-styles-override-native, builder-order-sheet, builder-order-native |
| Rig relationships (`styk-edit/src/rig_behavior.rs`): `setRigBehavior` (stretch, follow, response, attachment, angle locks, angle paths, weighted joints and connectors merged into a joint; removing a driver's stretch releases its parts), `enableSmartStretch` (from the length on show, a connector from the span it is drawn across, the branch below following), `setAngleLock` and `setSecondaryAngleReference` (measured on the figure on show, a parent lock walking past static parents, the authored angle for an authored lock), `bindStretchParts`: each validated as `rigConstraintPlan` validates a rig (`validate_rig`, every relationship's references and ranges and no joint depending on itself) and refusing to derive a joint an enabled IK controller drives; one `native-properties` history entry of the `_stykRig` fields changed; compared in both editors, not adopted | yes | rig-behavior-sheet, rig-behavior-native, rig-behavior-ik-sheet |
| The figure's topology (`styk-edit/src/topology.rs`, `_topologyEdit`): `addSegment`, `addSegments` (a stroke from the selected joint, each segment taking its parent's colour and width as shown), `deleteSingleSegment` and `unsplitSegment` (the children taken by the parent; Ctrl+Delete refits them to the joints they reached, `fit` and `mergedBend` on `styk-math`), `deleteSegment` (with branches), `mirrorSegment`, `mirrorSegmentBranch`, `moveBuilderSegment` (every pose repacked in the new order), `splitBuilderSegments`, `splitSegment`, `splitSegmentBranch` (polygons gaining the midpoints, the pieces taking consecutive draw-order places), `duplicateSegment`, `duplicateSegmentBranch` (with the branch's polygons and renamed rig relationships), `addConnector`, `addWeightedJoint`, `replaceFigureDefinition` (the text editor's apply: each pose keeps its handles' offsets from the old definition). Every pose of the figure in the keyframes and pose sources follows; figures joined to a removed handle stay where they were drawn and those joined below a reshaped segment are placed again on its handle (`componentGeometry`, `canonicalizeChildren`); IK controllers (chains, followers, across the figures joined to the edited one: `topology/joined_ik.rs`), 3D shapes, style overlays, Stick Nodes shapes, effect owners and the imported animation's channels (`topology/channels.rs`: moved to the handle, copied to the pieces of a split with fresh keys, endpoints swapped or fills reversed with a reversed gradient) follow their handles (`repairIKTopology`, `repairTopologyStyles`); a stroke drawn into a rigged figure is stored in the space the rig draws its parent's children in (`authored_rig_target`, `RigJoint::child_space`); a joint a 3D mesh is bound to stays, and a duplicated 3D joint renames the joints its rig names; the result is validated as `validateScene` validates what a topology edit can break (handles, numbers, hierarchy, rig, pose choices, 3D mesh, surfaces, poses, joins) and rolled back on a refusal; one `topology` history entry keeps the definition and the poses it touched, by identity, before and after; compared in both editors, not adopted | yes, animation-origin cases below; without frame drafts and drawing a new figure | topology-sheet, topology-native, topology-joined-sheet, topology-joined-native, topology-ik-sheet, topology-followers-sheet, topology-rig-sheet, topology-vfx-sheet, topology-sticknodes-sheet, replace-definition-sheet, replace-definition-joined-native |
| Disconnect segment (`styk-edit/src/disconnect.rs`): `disconnectSegment` makes a figure of the selected segment and the branch below it in every pose of the figure (keyframes and pose sources): the new figure is posed as displayed (the solution of pinned limbs baked, joined parents placed), inserted beside the instance in the drawing order (behind it when the part mostly sat under the rest), a definition other instances share is forked first, fills move with the part (one that joins both sides is refused), figures joined to the part stay on the same joint of the new figure, and the part keeps only the followers of the figures joined to it; one `movieclip-batch` entry of a `disconnect` history entry (poses and definitions, `CommandKind::Disconnect`) and the two `topology` edits that trim each definition (IK controllers, styles and effect owners follow their handles); refused as the editor refuses it (no segment of a part, a saved working frame, a locked layer, rig relationships or a 3D mesh, a part that holds the figure's origin or its rotation reference, saved curves of the figure); an animation-origin figure keeps its origin and the part has none | yes; the topology edits' own gaps apply (figures joined with IK) | tests/engine-owner-misc.test.mjs and tests/engine-owner-last-refusals.test.mjs (compared with the editor), `disconnect.rs` unit tests |
| Combine connected figures (`styk-edit/src/combine.rs`): `combineJoinedFigure(uid, {name})` makes one figure of a figure and everything joined to it in the keyframe at the playhead: every segment and fill as the frame draws it (`build_shapes`: angle, bend, length and thickness with the instance's scale and a pinned limb as solved, colour with its override, colour transition and opacity, a second colour mixed with the override), in the paint order of the keyframe (surfaces by their depth guides, faces turned away left out), under the root's identity, and a join to a figure outside the group kept; images and text move into the new figure's media tables (text at one scale for all of it), a rig keeps its relationships on the authored angles and lengths, renamed to the new handles, and surfaces name the new joints; one `figure-splice` history entry (the definition and the keyframe before and after); refused as the editor refuses it (nothing joined, a locked layer, other layers between the figures, effects, a translucent or outlined figure, 3D rigs, too many segments); a group with Stick Nodes shapes, 3D meshes, movieclips, drawings or origins, and a document with saved animation channels (`authored`) stay `Unported` | yes | tests/engine-owner-misc.test.mjs and tests/engine-owner-last-refusals.test.mjs (compared with the editor), `combine.rs` unit tests |
| Rig edits by dragging (`styk-edit/src/rig_drag.rs`): `beginRigDrag({reposition, bend, label})`, `editRigJoint(x, y, {stretch, isolate, reposition})` (a joint repositioned with its children refitted, its branch or the joint alone turned and stretched, through the rig's spaces with `authored_rig_target`; an angle-locked joint stretched along its chord; a connector slid), `bendJoint` during a bend gesture (the branch turned with the joint, static joints included), `commitRigDrag` and `cancelRigDrag` (and `commitDrag`, `cancelDrag`, undo during one): the preview on the frame on show, then one `topology` entry changing the definition and every pose of it by the gesture's deltas (lengths by ratio), joined children placed again; the owner mirrors the gesture on the editor (Rig edits and camera drags, below) | yes, with the topology edits' limits | rig-drag-sheet, rig-drag-native, rig-drag-plain-sheet |
| Animation-origin whole figures (`styk-edit/src/origin.rs`): translation, rotation, scaling, reflection, reset and centre preserve the pivot, local offset and retained ghost support; begin/commit/cancel, returning to the start, fractional seeks and history follow native and authored sheet lifecycles. Stored arithmetic uses `styk-math`. | yes | origin-gestures-layout-native/sheet, origin-gestures-offsets-native/sheet, origin-gestures-support-native/sheet/autokey-sheet |
| Origin joints and handles (`styk-edit/src/origin.rs`, `pose.rs`, `figure_transform.rs`): pose, rotate and bend joints, Handle Edit Mode and whole-figure handle turns/scales synchronize retained ghosts once, preserving captured metadata, cancellation, fractional views and native/sheet history. Rig relationships, IK limbs and pose choices of origin figures are posed by the ordinary owners, whose commit finds the pivots again; a 3D pose, a mesh, a movieclip or a drawing on an origin figure makes the call run in the editor. | yes | origin-pose-layout/offsets/support-native/sheet/autokey-sheet, origin-pose-support-free/pinned-native/sheet |
| Saved origin channels (`styk-edit/src/property_edit.rs`): begin/preview/commit/cancel animation edits and single/batch x/y/scale/rotation keys match both stored documents and the shown frame after every call. Admission inspects the actual target tick and attachment ancestors for a figure's pose properties; every other property, the camera, the scene and layers leave the poses alone, and a figure the frame at the tick does not hold has no pose to move. Malformed joins and rig targets refuse before changing live state. | yes | origin-channels-layout/offsets/support-sheet/autokey-sheet, origin-channels-saved-layout/support-sheet/autokey-sheet, origin-channels-future-sheet |
| Set Origin and recorded origin topology (`styk-edit/src/origin_topology.rs`): rerooting preserves the original animation basis, joined children, local offsets and reversed gradients; split/delete/add/reorder/duplicate/definition replacement remap and compact retained ghosts across all poses. The typed origin compiler validates support before committing a live gesture; malformed descriptors refuse atomically. `setOrigin` is shadowed through the topology facade, with no topology adoption or class flip. | yes, without the topology limits above | origin-reroot-new/layout/offsets/support-native/sheet; origin-topology-layout/offsets/support-native/sheet |
| 3D rig values (`styk-edit/src/spatial_shape.rs`): `setSpatialCamera` (perspective strength, distance and centre), `setSpatialProportions` (size carries the bones below it; length, width, taper), `resetSpatialProportions`; validated as `validateSpatialPose` does, a bone's chain released as `_releaseSpatialChain` does | yes | `tests/spatial_shape.rs` states the results (the editor's JavaScript is not the oracle any more) |
| Scene backgrounds (`styk-edit/src/scene_backgrounds.rs`): `importSceneBackground` (the asset in the table, the chosen frames showing it: one batch), `renameSceneBackground`; a `scene` history entry holds the one asset or its fields, never the table | yes (layer sheets) | `tests/engine-owner-commands.test.mjs` |
| `setFrameDuration` (the exposure under the playhead: `sheetSetDuration`), `addMovieclipToNextKeyframes` on a layer sheet (`extend_sheet_movieclip` with an inline worker context) | yes | movieclip-sheet-extension (the owner tapes and `movieclip_sheet_extension.rs` replay its eight recordings through the session's own call), `session_commands.rs` |
| Layer membership (`styk-edit/src/layer_membership.rs`): `assignFiguresToLayer`, `deleteLayer` plan with `layer_planning::sheet_layer_plan` and publish in one call (`deleteLayer` into a chosen layer is refused) | yes (layer sheets) | layer-sheet-migration (`tests/layer_sheet_commands.rs`) |
| Drawing structure (`styk-edit/src/drawing_structure.rs`): `createDrawingLayer`, `addDrawingFrame`, `nextDrawing`, `extendDrawing`, `drawingKey`, `autoKeyDrawing`; a drawing layer's one-cel rule is the sheet writer's (`Plan::write`). A copied cel is a definition of its own with a draw identity (`cel-<uuid>`); the answer names the cels it copied (`drawingForks`) so that the owner gives the copy the pixels of the cel it copies. A key (`sheetInsertKey`) or a frame after the playhead (`sheetDuplicateFrameAfter`) on a drawing layer is a cel (`drawingKey`, `nextDrawing`). Every copy of a key whose definition owns content (this one, `sheetMoveFrames` with `copy`, the timeline's paste and the figure clipboard's paste) forks it through one helper, `Editor::fork_content` (`styk-edit/src/content.rs`) | yes (layer sheets) | `session_commands.rs` |
| Block layer structure (`styk-edit/src/blocks/`, docs/engine/blocks.md "Commands"): `createBlockLayer` (a layer with its first key showing an empty world: one batch), `setBlockLayer` (cell size, origin, darken, tint: a `layers` entry), `addBlockDefinitions` and `replaceBlockPictures` (a `block-palette` entry holding the palette before and after). A key (`sheetInsertKey`, blank or a copy), a frame after the playhead (`sheetDuplicateFrameAfter`), a moved copy and the timeline's paste on a block layer give each key a world of its own; deleting a block layer takes its worlds. The worlds a `layer-sheet` entry adds or removes ride in it (`SheetBlocks`); a patch names worlds and never carries their cells | yes (layer sheets) | `tests/blocks.rs`, `tests/engine-owner-blocks.test.mjs` |
| Block paint gesture (`styk-edit/src/blocks/gesture.rs`, docs/engine/blocks.md "Editing"): `beginBlockPaint({layer, tick, tool, block})` (Place, Break, Box), `updateBlockPaint({points})` or `({corners})`, `commitBlockPaint`, `cancelBlockPaint`. The session keeps a draft of the world on show that the stage draws (`ShownScene::block_world`); an update stores, publishes and patches nothing and crosses as its arguments alone (`Session::gesture_step`, `EditSession.gesture_step`: no view, no state, its result as the answer); the commit lands it by the layer's rules for keys (Auto key, carried forward) as one entry, adding a block the palette lacks in it; undo and redo drop an open gesture; a call's answer names the gesture (`blockGesture`) | yes (layer sheets) | `tests/blocks_edit.rs`, `tests/engine-owner-block-editing.test.mjs` |
| Block move gesture (`blocks/gesture.rs`): `beginBlockMove({layer, tick, cells, copy, whole, flip})` (or `corners` for `cells`), `updateBlockMove({dx, dy, …})` (scene units, whole cells), `commitBlockMove`, `cancelBlockMove`; begin and update answer the rectangle where it lands. A draft as the paint gesture's, one entry | yes (layer sheets) | `tests/blocks_edit.rs`, `tests/engine-owner-block-editing.test.mjs` |
| `fillBlocks({layer, tick, x, y, block, mode})` (`blocks/commands.rs`): the joined cells of one value, or air only; beyond 65,536 cells refused naming the cap. One entry, landed as a gesture | yes (layer sheets) | `tests/blocks_edit.rs`, `tests/engine-owner-block-editing.test.mjs` |
| `clearBlocks({layer, tick, cells})` (or `corners`, or `all`) (`blocks/commands.rs`): a rectangle or the whole key emptied. One entry, landed as a gesture | yes (layer sheets) | `tests/blocks_edit.rs`, `tests/engine-owner-block-editing.test.mjs` |
| `replaceBlocks({layer, tick, from, to, scope})` (`blocks/commands.rs`): one block by another in the key at the tick (landed as a gesture) or in every key of the layer, one entry | yes (layer sheets) | `tests/blocks_edit.rs`, `tests/engine-owner-block-editing.test.mjs` |
| `importBlockWorld({layer, tick, world, blocks, replace})` (`blocks/commands.rs`): a world built elsewhere, as its stored form or as bytes beside the arguments (`Session::call_with_world`, `EditSession.call_with_world`: the packed form, its limits checked), its own palette turned into the document's; one entry, landed as a gesture | yes (layer sheets) | `tests/blocks_edit.rs`, `tests/engine-owner-block-editing.test.mjs` |
| `addBlockEffect({layer, kind, tick, length, cells, block, cracks, drop, collector, pieces, puff})` (`blocks/effects.rs`, docs/engine/blocks.md "Breaking and placing"): a block layer's Break or Place clips (one a rectangle of at most 8 by 8 cells, from `tick`) and the edit that empties the cells or places `block` in them, landed at `tick + length` with Auto key on (a key there, carried forward), the placed block and the cracks joining the palette: one batch, so one undo takes clips and key together. The clips' other edits are the effects timeline's commands, which take a layer target (`{kind: 'layer', id}`) for these effects only | yes (layer sheets) | `tests/blocks_edit.rs`, `tests/engine-owner-block-editing.test.mjs` |
| Box figures (`styk-edit/src/box_pose.rs`, docs/engine/boxes.md "Commands"): `insertBoxFigure` (a figure made from a box model and its picture through `importFigure`'s insertion: one `layer-sheet` entry keeping its definition), `setBoxFacing`, `setBoxPart`, `stepBoxTurn`, `setBoxSteps` (the pose's `_stykBox` and its angles, each stored angle moved by the change of its part's rest angle: an `objects` entry, or part of the open gesture), `moveBoxPart` (a part's offset moved by a pointer's move, through the figure's roll, mirror and scale; a drag between `beginDrag` and `commitDrag` is one entry) and `resetBoxPart` (a part's offset, view or swing put back, or all three, or every part's: one entry, the swing turned back as a drag of its handle turns it, `rotate_joint_by`), a flip of a box figure (its facing, roll, turns, offsets and swings mirrored, its skin not; upside down a half turn of roll more), every whole-figure rotation (its roll turned with its stored angles, `transform::turn_with_angles`), reset pose (upright, at rest in its views, its offsets taken away), `replaceBoxPicture` (a `movieclip-definition` entry swapping the definition) and `replaceBoxModel` (a topology entry: the definition and every pose of it, `replace_definition_reposing`, which `replaceFigureDefinition` shares); `getBoxPose` is a read. The picture crosses as bytes (`EditSession.call_with_bytes`, `{"@bytes": i}` among the arguments) and is kept as a blob | yes (layer sheets) | `tests/box_pose.rs`, `tests/box-figures.test.mjs` |
| Drawing pixel commits (`styk-edit/src/drawing_pixels.rs`, `src/engine/engine-owner-drawing.mjs`): `commitDrawingPixels` (a stroke, an erase, a fill, a pasted or moved selection; for the first stroke on a blank exposure or on a v1 cel, the cel's definition and key in the same entry) and `resampleDrawing` (a layer sheet entry that adds the cel of the new resolution, answered by its identity). The session never takes tiles: a pixel commit's entry names the cel and the `record` of the drawing store's history that holds the before and after tiles, with the weight the interface measured, and undo/redo change the revision and name the cel in a `history` event with `drawing: true`. The interface applies the tiles around the call (`docs/engine/drawing.md`, "History") | yes (layer sheets) | `drawing_pixels_tests.rs`, `tests/engine-owner-drawing.test.mjs` |
| `bakeCameraMotion` (`styk-edit/src/camera_bake.rs`): the motion sampled with `camera_at_time` / `camera_travel_at`, held keys on the camera track, the clips muted over the range; sampled in the call itself (the editor's worker and its cancellation are gone) | yes (layer sheets) | `session_commands.rs` |
| `pasteFiguresInFrames`: the figure clipboard into every chosen frame (the playhead paste's planner over several frames, `commit_sheet_range`) | yes (layer sheets) | `session_commands.rs` |
| `undo`, `redo` of what those record | yes | all of the above |
| everything else | no: `Unported` | |

Every ported call runs in both of the editor's modes:

- **On a layer sheet** (the app: every document): a gesture drafts the frame on show
  (`styk_eval::records`), changes the draft, and commits through the sheet planner: the
  layers whose figures changed get a key at the playhead (at the key of a held cell,
  unless auto key is on) holding a new pose source captured from the draft; imported
  keys whose span changed are frozen as poses first; one `layer-sheet` history entry
  records the sheet, the layers and the sources, and undo, redo and the collection of
  sources from a dropped redo branch follow the editor. A movieclip instance, which a
  key's frame replacement places, is edited in that replacement (re-captured in place);
  editing other figures of the layer bakes the replacement into the new pose. After a
  commit the draft stays on show until a seek, an edit or history invalidates it, as in
  the editor. Recorded in move-sheet, gestures-sheet, autokey-sheet, layers-sheet (two
  layers, a join across them, a held key, a multi-layer selection), locked-sheet
  (refusals and their cancel events), movieclip-sheet and movieclip-loose-sheet.
- **On a native timeline** (tools and tests): the keyframe at the playhead is edited in place.

Documents with animation origins (a figure definition with `_styk.animationOrigin`, whose poses hold a pivot) run
every command in the session. A command that poses figures ends by finding the pivots of the origin figures it
posed again (`synchronize_origins` in `origin.rs`, as `_synchronizeAnimationOrigins` does): a gesture on commit, a
command's own draft (`transaction`, which also takes the figures it adds, such as a copy), a range plan, a motion-path
write. A property key is composed by the evaluator with the pivots corrected. A pose that did not change keeps the
exact pivot it holds, and a command that only copies, moves in time or lists poses keeps them as they are. Only an
origin figure the pivots cannot follow makes a call run in the editor (`origin_component_gate`): one with a 3D pose, a
mesh, a movieclip or a drawing, a 2D rig that does not validate, or an origin that does not decode or lost its pivot.
`tests/engine-owner-origins.test.mjs` runs each family on an editor the engine owns and compares the documents, the
history labels and undo and redo with the recorded references of an editor it does not own.

A call answers `Unported`, and changes nothing, on documents with property channels on a
native timeline (a layer sheet's `legacyAnimation`, which every document opened in the app
has instead, is edited) or a movieclip source on a native timeline (the app opens none). Also refused: posing a joined 3D IK target and
configuring or turning IK targets across joined figures;
for poses on a drawing layer; for a replaced figure joined to one
outside its movieclip frame; and wherever the engine does not evaluate the frame as
records yet ([evaluation.md](evaluation.md)).

Inverse-kinematics controllers (`_stykIK`) are gated per call on the frame on show
(`styk-edit/src/ik.rs`). Controller targets move with their figure (`translateIKTargets`:
`moveSelection` with `movePins`, a duplicate's targets offset with it), and selection,
seeking and history run anywhere. Dragging the end of a limb moves a pinned target, or
solves an unpinned limb with `styk_eval::ik::solve_object` and bakes it (`poseIKTarget`).
Around pinned limbs, gestures read the solution geometry draws (`ik::solve_local`): a
pose edit bakes it first, turning a follower changes its offset, and every change
remembers the bend the limb is now solved with. Joined figures with IK are compiled into
one temporary skeleton (`styk_eval::ik::joined::Assembly`, which geometry uses too): a
gesture takes in the whole assembly, and followers in other figures are kept by their
identity (`joinedFollowers`). All of it matches the editor bit for bit. A call answers
`Unported` on a frame with a 3D controller and when posing a target of a figure in
perspective. Recorded in startup-sheet and startup-join-sheet (the document the app
starts with, alone and with a copy joined to a hand), ik-unpinned-sheet (a foot whose
branches follow the target, a three-bone chain that stretches, drags, a cancel, undo),
pinned-ik-sheet, ik-followers-sheet and ik-chains-sheet (pinned two-bone limbs, a foot
with followers, four-bone chains on Both and on one side), ik-joined-sheet and
ik-joined-unpinned-sheet (a shin's controller driving another figure's thigh, pinned and
free) and ik-joined-late-sheet (a foot joined after the controller was set).

What the facade must still account for before it calls the engine (none of it is a
document difference the harness can see):

- **Counters and settings the document does not carry**: the layer revision named by
  events, the number of the next pose source, the next figure identity, auto key, and
  the layer hints of the last published poses. The engine keeps them across its own
  calls; the facade hands them over when it starts from the editor's state
  (`set_counters`, `Options::auto_key`).
- **How many poses hold each figure** (`_layerUidCounts`, `_layerSeenUids`) decides
  whether a command adds one more layer revision (a figure appears or disappears
  altogether). The engine counts them from the document when first needed; the editor's
  set of figures *ever seen* can be larger after figures were deleted and collected.
- **Layer focus** (view-only or with locks) is runtime state of the JavaScript editor (`src/editor-layer-focus.mjs`,
  [LAYER-FOCUS.md](../LAYER-FOCUS.md)), never part of the document or its history. With Focus and lock the owner sends the
  focused layers with the view of every call (`layerFocusLock`; absent otherwise), and the session locks every other layer, Scene
  and Camera too, for that call (`styk-edit/src/layer_focus.rs`): each check that refuses an edit of a locked layer holds a
  focus-locked layer the same way, with the same message (the timeline planners, moving figures between layers, parallax, camera
  motion, recoloring, effects, tweening, movieclip and IK edits). The scene background check reads the saved lock only, as the
  editor's did. A layer a call creates is free for that call, and the owner adds it to the focus the editor holds (a layer Draw
  makes can be drawn on under Focus and lock). Focus changes count in `layerFocusRevision` and never in `layerRevision`,
  which is the session's alone; a cache of what the layers look like keys on `layerViewKey`, the two together.
- **Frame ranges**: on a layer sheet the app passes a timeline range as an array carrying the
  chosen ticks (`rangeFrames()`, `sheetTicks`), which JSON drops; the facade sends such arrays
  as `{"@array": [...], "sheetTicks": [...]}`, and recorded steps may spell them the same way. Found while porting the range commands: owned
  `setSceneColor` with a timeline range selected had keyed the playhead only.
- **A selected fill, several selected segments, a selected branch** (`_polygonSelection`, `_segmentSelection`,
  `_branchSelection`; `selectPolygon`, `toggleSegment`, `selectBranch`): the session keeps them with the
  selection (`styk-edit/src/select.rs`, history entries restore them) and they change what a call does only where the
  editor's command reads them: a style edit and `bindStretchParts` act on the joints chosen, a flip turns the
  joints chosen over (with a branch, everything below them and the figures joined there), `orderSelection` moves a
  branch in the figure's own drawing order, `deleteSelection` deletes the branch as segments (`deleteSegment`, whose
  list of handles the app sends as a `Set`, serialized as a list). A fill is read by no command: the app passes its
  index. Copying a selected branch (`copySelection`, `cutSelection`, `duplicateSelection`) extracts it as a definition of its own,
  with the posed angles, bends and lengths of its segments (`figure_clipboard.rs`, as `copyBranchSelection` does); the
  limb controllers of joints it does not hold are left out of the copy. A command that makes a figure the whole selection (`duplicateFigure`, drawing a figure) drops
  all three; one that selects figures (`addFigure`, a paste) drops the branch only, as `_selectIds` does.
- **Records the editor changes in place** (a topology edit rewrites the figure and every
  pose of it, drawing edits name their figures): the owner sees changes by identity, so the
  facade notes what the change events name (a definition edit: every figure; one that
  changes structure outside a sheet publication: every figure, keyframe and pose source)
  and resends it before the next session starts (measured: after deleting a branch in the
  editor, engine sessions posed the old pose arrays and adopting them failed the editor's
  validation).
- **The timeline's layer selection** (`_sheetSelection`, `styk-edit/src/select.rs`): the
  facade hands it over with every call, and the engine follows it as the editor does
  (`selectSheetLayer`, seeks selecting the layer's figures on show, `keepSelectionOnSeek`,
  any other selection dropping it, history restoring it with the selection).
- **`runtime_segments`** of legacy Pivot poses are read by the range operations (lengths and
  bends materialized before a transform, and by geometry): the facade keeps those calls in the
  editor for documents whose keyframes carry them.
- **The history byte budget** (`historyBytes`) is not ported; the engine's history trims
  by count (80 entries) only. Phase 1 keeps the app's history in JavaScript.
- **Validation**: a published sheet is checked as `validateLayerSheet` checks it
  (keys in order inside their layer's length, valid easing, poses that exist, the key
  counter), with the editor's errors; movieclip replacement records, the million-key
  limits and `validateLayerState` are not ported.
- **Audio ripple** (`editor.audioRipple`): inserting or removing frames on every track
  also shifts audio. Ported with the audio commands (`audio.rs`; see Phase 3).

## Values the editor draws at random (D18)

Commands that draw identities or seeds draw them through `src/editor-draws.mjs`. The tapes' recorder
(deleted with the JavaScript editor's recording) drew a fixed sequence (identities `d0d0d0d0-0000-4000-8000-…`)
and stores each step's draws as `draws: [[kind, value], …]`; the replay hands them to the
engine before the step (`Editor::set_draws`), and a port takes them in order and by kind
(`draw_uuid`, `draw_seed`, `draw_random`), answering `Unported` when it would draw what it was
not handed. In the app the owner hands the session a few fresh values of each kind with every
call (`pool` in `src/engine/engine-owner.mjs`) and keeps the ones the call did not take.

## What a gesture costs in the engine

`styk edit-bench <report.json> <uid> <tick>` times a gesture in `styk-edit` on a loaded
report. Native build, one run each while the machine was busy with other work
(2026-10-03), on Pivot imports of about 100 MB of JSON:

| | hitoshi vs suzu tomiee ssj (256 keys, 75 figures on show) | AyameDemo (617 keys, 2 figures on show) |
| --- | --- | --- |
| First call on a document (typed views of all of it) | 102 ms | 68 ms |
| Begin a gesture (evaluate the frame as records) | 2.5–6.2 ms | 2.6–6.0 ms |
| A move step | 0.01 ms | under 0.01 ms |
| A joint-pose step (geometry of the draft) | 0.56 ms | 0.03 ms |
| Commit (planner, capture, history) | 1.8–2.7 ms | 7.3–7.5 ms |
| Undo | 6.1 ms | 5.2 ms |

The same tool on AyameDemo as the app holds it after import (its layer sheet, 105 figures
on show, uid 9043 with 515 segments at tick 734): a joint-pose step median 0.39 ms (8.42 ms
before the drag cached its rotation targets, as the editor's `_drag.rotationTargets`, and built
the geometry of the posed figure and those it hangs from only, `geometry::build_only`), a move
step 0.02 ms, commits 5.0–9.0 ms, undo 2.1 ms.

Not measured: WebAssembly, and the boundary (arguments in, changed records out).

A stroke's undo in the app (directional): in a dev build the session call of the first undo took 5.4 ms against 0.66 ms for the second, and the
same editor call is about 0.09 ms natively on 80 entries of history; a release build shows no such penalty (19.7, 26.4 and 19.9 ms for the
first undo against 21.0, 26.4 and 21.3 for later ones), so the cost is a development-build effect (a function compiled on its first call)
and nothing warms it. Copying the history stacks into the call's snapshot is not the cost: taking them out of the snapshot changed nothing.

## Arithmetic

A ported command must round every stored result as the editor does. The platform's
maths library does not: against V8 on two million inputs, Rust's `f64::sin` differed in
the last bit 2.7 % of the time and `f64::atan2` 17 %; even the `libm` crate (musl)
differed for 0.8 % of sines and 0.7 % of cosines, in fdlibm's cosine kernel, and for `atan2` beyond
|y/x| = 2^60. `styk-math` ports V8's fdlibm 5.3 `sin`, `cos` and `atan2` and its
`hypot`; on 2.8 million inputs (random angles, tiny and huge values up to 1e308, every
n·π/2 up to 64 and its neighbours, special values) it returned V8's bits every time.
`engine/tools/math-fixtures.mjs` records the regression set its tests use.

`Math.pow` and `**` are `styk_math::pow`, V8's own fdlibm-based `pow`. Node 24 computes
them with the platform's by default (Windows and Linux differ for 0.05 % of inputs), so
every JavaScript test that loads the editor imports `engine/tools/v8-pin.mjs` first, which starts
V8's own (`--no-use-std-math-pow`) and fails if Node does not run it. It must come before anything
else, and so must it in a child process the test starts.

## Phase 2: queries from the engine

The frame on show, its geometry and the timeline come from the engine's session
(`EditSession.query`, [evaluation.md](evaluation.md#the-interfaces-frame)), and the stage draws
the session's frame itself (`Stage::edit_session`). Handle positions, picking, snapping and
motion paths still read those groups in JavaScript (`canvas-interactions.mjs`, the pickers);
the engine's own queries for them (`styk_eval::picking`) are not wired in yet. When they are, the
JavaScript evaluation, geometry, IK, rig, movieclip and effect-model modules have no callers and
are deleted.

## Phase 3: the engine owns the document

Decision [D19](decisions/0019-engine-owns-the-document.md). One `styk-edit` session per
open document holds the document and its history; `src/engine/engine-owner.mjs` installs
it on the editor, for every document.

- **Calls.** The editor's calls that change the document, its history or a gesture run in the session. The list of them
  (`SESSION_COMMANDS`, `src/engine/engine-commands.mjs`) is held to the session's own dispatch by
  `tests/engine-owner-command-list.test.mjs`, and the owner installs each on the editor itself: the editor holds no body of them (they were deleted with the cutover). The calls that only move the view (selecting, seeking),
  the queries and the lifecycle stay the editor's. Its answer (`patch: true`) carries the document patch
  (`styk_edit::patch`, copy-on-write identity diff), the state, the gesture and its draft,
  the retained frame and the change events; it carries nothing else of what a command published (the sheet, its tracks, the
  layers and the frame sources, which the patch already holds: a commit that keys a pose is the pose once, not three times). A call
  that keeps the frame on show says so instead of sending it: `retainedKept` for the frame a commit retains, `shownKept` for a gesture
  that ended changing nothing (a press that moved nothing), whose frame on show is again the one it was composed on and the view holds
  (`tests/engine-shown.test.mjs`). The owner applies the patch to `editor.report`
  copy-on-write (`src/engine/engine-patch.mjs`), refreshes what the editor derives from the
  records (layer index, frame index, caches), sets selection and counters, mirrors the
  gesture into `_drag`/`_authoredPoseEdit` and re-emits the events.
- **Reads.** The editor's getters for the frame on show (`evaluatedFrame`, `geometry`, `timeline`, `totalTicks`)
  and its reads `animationValue`, `vfxEffects`, `segmentAnimationTarget` and `getIKSettings` ask the session
  (`src/engine/engine-shown.mjs`; the owner gives the playhead, or the whole view for the named reads). They are the
  editor's own for a document the session answers `unported: …` for. A movieclip being edited is a document like any other (**Movieclips**, below). A detached owner (the rig test's own
  editor) has a session that leaves the project the engine's document.
- **Property and effect-clip edits.** `beginAnimationEdit`…`cancelAnimationEdit` and
  `beginVfxClipEdit`…`cancelVfxClipEdit` run in the session. Every answer carries `vfxEdit`
  (whether an effect-clip edit is open) and `animationEdit` (`null`, or the open edit's
  `changed` and, on a layer sheet, its `value`; the call that opens it adds its target,
  property, tick and initial value). The owner shows them as the editor's own records
  (`_vfxClipEdit`, `_animationEdit`, marked `engine`), so the interface reads the same
  fields as before. The frame a layer sheet's edit previews is the answer's `previewChanges`
  (figures, order and fields that differ from the frame the edit began on) laid over the
  edit's frame, as `_sheetPropertyPreview`. Ending an edit that is not open answers false
  without asking the session.
  `beginAnimationEdit([targets], property, {exactTarget})` begins one edit of a property on several targets (a
  branch's segments and enclosed polygons, the drawables of a figure's draw order; layer sheets only): the call
  answers `targets` for `target`, and `initialValue` and `value` hold one number for each. `previewAnimationEdit`
  takes one number for every target or a list with one for each, composes them on the frame the edit began on, and
  `commitAnimationEdit` keys every target at the playhead as one `Edit layer pose` entry (draw orders hold: the key
  they are written in is constant, whatever easing it had, and a bezier key written over keeps no curve; the
  other keys keep theirs, `Plan::write`). The branch and draw-order gestures of `native-property-edit.mjs` are these calls.
- **Motion-path edits.** `beginMotionPathEdit`…`setMotionPathFalloff` run in the session. Every
  answer carries `motionPath` (`null`, or how the open edit stands: whether it has moved and the
  ticks its trail changes, `range`, and a falloff's writes that moved). The call that opens it adds
  what stays fixed (the target, the tick, the falloff and its writes, and the pinned figures of
  the grabbed frame), and a pointer move that changed the trail adds `report`: the operations
  that turn the document into the report the gesture shows (a sheet plan's changed tracks and
  pose sources; the posed native frames). The owner shows them as the editor's own `_drag`
  (marked `engine`, with `motionPath`, `target`, `falloff`, `range`, and `report` and
  `display` built when read: the document with those operations, and the playhead's pose under
  it, which the stage draws), so the trails (the open gesture's `report`), the arc
  (`motionPathFalloff()`), the stage and the pinned-origin modifier read what they read from the
  editor's session. Ending the gesture is the session's too (`commitDrag`,
  `cancelDrag` and a seek end it). A pointer move that is rejected (a pointer that is not finite,
  a stretch the editor refuses) raises the error and leaves the edit open, as in the editor.
- **Figure-handle, Handle Edit Mode and segment-value gestures.** `beginFigureHandleDrag`…`cancelFigureHandleDrag`,
  `beginHandleEditDrag`…`cancelHandleEditDrag`, `beginSegmentValueEdit` and `setSegmentValues` run in the
  session, as drags the owner already mirrors (`gesture`: the draft, `_drag` with the figures it took).
  Every answer of an open one carries `handleGesture` (`null` between gestures): `figureHandle` (the figure,
  the toolbar's `rotate` and `scale` it began with, the pivot `origin`, the `distance` the scale is measured
  from, and where the turns stand: `lastAngle` and `rotation`, summed across half turns), `handleEdit` (the figure
  and handle being edited, where it began, whether a bend is edited) and `segmentValueOptions`. The owner shows
  them as `_drag.figureHandle`, `_drag.handleEdit` and `_drag.segmentValueOptions`: the stage's pivot marker reads
  `figureHandle.transform.origin`, and the segment-values dialog keeps the gesture it began (`_drag` stays one
  object) and reads the segment's values from the draft. Ctrl and Shift come with each move and are not
  gesture state.
- **Rig edits and camera drags.** `beginRigDrag`…`cancelRigDrag` and `beginCameraDrag`…`cancelCameraDrag`
  run in the session. A rig edit is a pose gesture to the interface: it reads the `_drag` the owner
  mirrors (`gesture`: the figures it took, the draft on a layer sheet, the keyframe itself on a native
  timeline), and the answer's `drag` says `rig: true`. A camera drag takes no figure (`camera: true`);
  the frame it shows is the frame it began on with the camera it moves, so a pointer move answers only
  that camera (`cameraPreview`, not the frame) and the owner lays it over the frame on show as
  `_sheetPropertyPreview`. A joint position that is not finite, or any call the session answers with an
  error that leaves the gesture open, raises the error and the gesture stays open.
- **Duplicate drag and the tweener.** `beginDuplicateDrag` duplicates the selected figures whole and
  begins a translation gesture on the copies (`styk-edit/src/duplicate_drag.rs`): the copies are recorded
  into the gesture, not into history; `commitDrag` (or `finishDuplicateDrag(true)`) records them and the
  move as one `movieclip-batch` entry labelled `Duplicate figures`, `cancelDrag` undoes the copies and
  records nothing. `beginTween` plans a pose gesture between the keys either side of the playhead
  (`tweener.rs`: a two-pose document per blend, sampled with the evaluator's native interval) and
  `updateTween(amount, mode)` poses the draft from it; the gesture keys the playhead on the layers it posed
  when it ends (`Authored.key_at_playhead`), even where nothing changed; `push` reflects the perspective and
  proportions of a 3D figure around the pose it began with as it does its root and angles. Both show on the editor as an
  ordinary mirrored pose gesture, and both run on documents with animation origins (`origin::gesture_call`): a
  tweened figure keeps its pivot with its pose and a copy finds its pivot again where it stands (the figures must have
  an origin the typed owner decodes).
- **One gesture after another.** Every gesture the session opens has a `serial` (`drag.serial`, which the owner keeps
  on `_drag`). A call that ends one gesture and begins the next (`beginDuplicateDrag` over a duplicate drag,
  `beginRigDrag` over a move) answers `draftBase`: the new draft as its difference from the draft on show, because
  figures the gestures did not take (joined ones the commit moved) changed with the first. The owner builds the new
  `_drag` and draft from it instead of carrying the old ones on.
- **Grouped edits.** `movieclipBatch(label, operation)` is the owner's: it asks the session to begin a
  batch (`beginBatch`), runs `operation` (whose calls the session runs one by one into the batch), and ends
  it (`endBatch`: one history entry) or, if `operation` throws, aborts it (`abortBatch`: what it did is
  undone, the error raised). The batch calls are not gated by the document's features.
- **Movieclips.** Entering a movieclip (`enterMovieclip`) loads the clip's own document into the editor, which the engine
  opens like any other: the clip gets a session of its own and the session of the document it was entered from stays
  parked with its history. Inside the clip every call, read and undo is the clip session's (its own undo stack and unsaved
  state; the frame on show, the onion skins, the trails and the stage are the engine's), and a clip entered from a clip is
  a third session. Leaving it frees the clip's session and the parent's takes the edit as one `Edit movieclip` entry
  (`publishMovieclipEdit(typeId, document, duration)`: the definition of the clip takes the document edited and its duration,
  one `movieclip-definition` entry), which undoes and redoes with the parent's other entries; a clip left without saving or
  unchanged leaves none. The document crosses as the tree the clip's session holds (`EditSession.call_with_document`: the owner leaves
  the argument's place empty), not as JSON the interface reads out of its view: leaving a clip of 590 frames of 150 figures took 233 ms
  that way (dev build) and reads none of the clip's records now. The tree is taken as text would give it (`Value::unshared`): the clip's records share the pose arrays they have in common, and the file writer stores an array of 32 numbers or more that two places share once, so the shared tree would save to other bytes than the same document read from text (`tests/lazy-table.test.mjs`, saved bytes after leaving). A clip with a stored frame draft still crosses as JSON. The clip's document keeps the source its figures were captured from (`movieclipSource`): the poses
  of a figure in that source, and the animation it retains, are edited with the figure (`Place::Retained`: a rig edit
  inside the clip changes them as it changes the clip's own poses, in the same `topology` entry). A clip on a native
  timeline (tools and tests) is edited by the editor. A project closed ends the sessions it holds, those of its clips too.
  **Making a clip** (`createMovieclip`, `createEmptyMovieclip`): the definition a creation makes holds the scene it was made from, as
  large as the project for a clip of every figure (196 MB of JSON for one measured project), so the call's answer carries the figure's row
  (`styk_edit::figure_row`) and not the record, and the owner returns a handle (`madeFigure`) that reads the definition from the document
  only when something asks for more than `figure_type_id` and `name`. Selecting the new instance reads none of it either
  (`applyAnswer` reads the selected figure only for a selection of several segments). A clip's figures are replaced a layer's key at a
  time (`Editor::replace_each_at`: the key's patches written together, the layer's membership worked out once from all of them) and the
  frame record of a layer whose key replaces many figures is sampled from the two keys round the tick (`Records::sample`); both were
  quadratic in the figures. `replace_each_at` of a list is `replace_at` called for each in turn (the last patch of a figure named twice wins).
  **Where a clip's memory went** (traced natively with a counting allocator, `styk-engine/tests/clip_memory.rs`, on a clip of every figure of
  a large project, 122,402 figure records and 18,141 distinct figures): the copied records were 80 MiB and the typed views of the clip 50 MiB, but
  the views of the project once the clip was placed took 905 MiB, because `Prepared::new` made a replacement track for each replaced figure on its
  layer (18,141 tracks of 590 keys, about 50 KB each) and a redo made them again. The tracks are made when a tweened sample asks for one
  (`Prepared::patch_track`), from an index of the keys that replace each figure, and figures replaced the same way share one (`patch_seqs`):
  that clip took 1,173 MiB to make and now 270 MiB, and its redo 1,035 MiB and now 131 MiB (24 frames: 1,357 MiB and now 468 MiB).
  **Refusal, not a trap.** The module is limited to 2 GiB (`MAX_MEMORY` in `scripts/engine-build.mjs`: one shared memory for every thread, fixed
  when it links), and an allocation past it traps the module and loses the open project. A command that copies much of the document asks the host
  first (`Editor::admit`, the `memory_gate` the binding sets to the allocator's headroom): `createMovieclip` asks for 2 KiB for each record it
  copies and 512 bytes for each replacement it writes (a figure at the clip's first frame and at each key of its layer inside the clip), and a
  refusal is `errors.engine.outOfMemory` with nothing changed. A clip of every figure for the whole length of a project is refused: it is a
  record for each of 18,141 figures at each of 589 keys, 10.7 million, which the layer sheet stores and the engine cannot hold. The session
  remembers what the call that made each history entry took (`EntryCosts`) and a redo asks for that much before it begins, so it is
  refused rather than run the module out of memory; what each kind of call may need is learned by the call's name, not as one number for all
  of them (one big clip made every later edit wait for as much room). Entering a clip is refused when the open cannot be reserved, and
  leaving it when the project cannot take its edit keeps the clip open with the edit (the editor puts the clip back before it raises).
  **Entering** (`openMovieclipNow`, `EngineHandle::open_movieclip`): the engine opens the clip from the tree the project's session holds
  (`OpenSource::Tree`), not from text the page read from a record of the project and wrote out again; the open is reserved at three times the
  clip's text (`open_tree_estimate`), not sixteen. The clip's pose arrays are unshared as its text would have given them (the saved bytes are
  those of the project opened from text). Reading the definition to enter fetched a record as large as the project into the page.
  Entering a clip hands the open the clip's document as the project holds it; the open reserves its memory (`open_tree_estimate`) and only then makes
  the copy that gives the text's arrays (`OpenSource::Tree`), so a clip the engine cannot take is refused and not trapped. The replacement tracks are
  caches that the page's thread and the workers both fill: each is taken with one attempt (`styk_doc::lock::once`) and built with no lock held (D7).
  An entry's cost (what redoing it needs) follows the entry, also when a full history displaces its oldest to take it (`HistoryMarks`: the newest
  revision tells a new entry from a displaced one). A retained scene's replacements keep naming only figures their cut pose still holds (`prune_patches`).
  The copy a call is given of another session's document (leaving a clip) and the copy the open of a tree makes are sized from what they allocate
  (`Value::unshared_cost`: every packed array, the containers that hold one, and the list of copies every container allocates while it looks), not from the text, which says little of a tree of many small arrays or strings.
  A figure that is not a drawing cel pasted or imported while a drawing layer is active is placed on it, as it has always been; the repair opening makes
  of a figure assigned to a drawing layer moves only one that a frame the layer keys shows beside its cel (what opening refuses), so a save opens as written.
  Freeing a session starts the engine's drain of closed documents where it has no worker threads (`engine.pump`).
  A drawing cel is one image segment that carries its pixels. A topology edit that would leave it with another segment, a split one, none, or an image segment of
  another kind is refused after it is made and undone (`errors.editorDrawing.aDrawingKeepsItsOneImage`, `validate_topology`); mirroring or flipping it and
  changing the length or the angle of its image segment keep it a cel and are allowed, as they always were. Every definition a command adds (an import, a paste, a
  foreign clipboard) must keep its image too, checked where definitions are committed (`publish`). A project written by a build that let a segment be added to a cel
  is mended when it opens (`drawings::repair_cels`): the cel keeps its image segment and its picture, the other segments, the polygons and the poses and controllers
  of what went are dropped, in the project and in every movieclip it holds, one repair for each definition. Copying a drawing's key forks only the cels the frame shows,
  not the figure a cel is joined to.
  The fuzz that keeps this honest: `node scripts/fuzz-movieclips-docs.mjs --regression` runs a fixed set of seeds (each refused save found so far, and
  a few more starts) in about a minute; `scripts/fuzz-movieclips.mjs <seed> --doc=<fixture>` is the same idea for one editor and any number of seeds.
  A movieclip made inside a clip retains the scene the outer clip retains cut down to its own figures (`prune_retained`: poses,
  effect clips and imported animation, down the chain of `movieclipSource` documents). An older retained scene numbers its figures on its own, and shares
  the definitions of the clip that holds it, so only objects of a definition the new clip holds stay in it (a figure of the older scene with the
  number of one of the clip's was kept, and the file was refused as an unknown figure).
- **Working frames.** The interface never starts one on a layer sheet. `disableFrameDrafts` (the
  timeline mounting in Advanced mode) commits what is open and converts a draft a file was saved with when
  it is an Update (`frame_draft.rs`); `beginFrameDraftPreview` and `endFrameDraftPreview` answer false.
  Starting, adding, updating and discarding a working frame, the editor's low-level API for native timelines, is
  refused.
- **Audio.** Adding tracks, importing, splitting, duplicating, copying, cutting and pasting clips take
  their identities from the draws (a call that makes more than the pool holds is asked again with more) and
  `rippleAudio` cuts through clips; the `audioRipple` option travels with the view, and frame inserts and
  removals of every layer then ripple the audio inside one entry. The interface asks only whether an
  audio clip was copied (`editor._audioClipboard`), which the owner marks; the recording (megabytes) stays in the
  session that copied it and is read from it (`clipboard`) when the session of another project pastes it. A session that
  ends (its project is closed, its movieclip is left) hands the recording to the clipboard first (`surrender`), which
  keeps it until a session pastes it: every session is freed through one owner path, and no clipboard names a freed session.
- **Clipboards.** The session keeps what the editor's copy commands copied; the interface reads the same clipboards
  (the Paste buttons, the shared clipboard that writes them to the system's) and hands it others, so the editor's
  clipboard fields are a mirror the owner keeps (`src/engine/engine-clipboards.mjs`). A copy's answer carries the
  clipboard in the shape the editor held it (`clipboard: {kind, data}`, built by `styk-edit/src/clipboards.rs`:
  `sheet` for `_sheetClipboard`, `figures` for `_selectionClipboard`, `cameraMotion`, `camera`, `segmentValues`
  and `vfxClip`) and the owner shows it in the field, stamped with the document it was copied in; `pasteSelection`
  asks for the paste counter (`figureClipboardPastes`) to keep `pastes` in step. A field the interface writes (a
  clipboard restored from another window or the system's, the segment values dialog, a cleared field) marks the mirror;
  the next call that pastes it (`sheetPasteFrames`, `pasteSelection`, `pasteFiguresInFrames`, `pasteCameraMotion`,
  `pasteCamera`, `pasteSegmentValues`, `pasteVfxClip`) hands it to the session first (`@setClipboard(kind, data,
  foreign)`, `null` empties it), as a clipboard copied in another document when its document is not the one on show. The
  same hand-over moves a clipboard between the sessions of the projects open in the tabs. The drawing pixels the Draw
  tool copies (`_drawingPixelClipboard`) are the interface's alone and never reach the session; an audio clip's
  recording is not mirrored (the field marks that a clip was copied). The copy a call the editor
  runs makes fills the mirror through its fields and reaches the session the same way.
- **Errors.** A session error carries its message key and, when the message names values (`Unlock {name}
  before editing it`, `{label} must be finite`), their JSON (`errorParams`; `invalid_with` in Rust: a text,
  `{"@label": text}` for a field label, `{"@motionParameter": …}`, `{"@vfxParameter": …}`). The owner raises
  the editor's own error from them. A message that needs a value the engine does not name yet says that a value is
  not valid (`errors.engineOwner.invalidValue`).
- **Refusals.** A call the session refuses for this document or selection (`Unported`), or has no command for (it answers
  `unported` with the call's own name), raises `errors.engineOwner.notSupported` with the call's name and the reason on
  `error.reason`, and changes nothing: the editor never runs it, and `report.refused` counts it. The editor has no bodies for the keyframe commands of a
  native timeline: the app never calls them, and a call raises a `TypeError`. The app gives every document a layer sheet, so none of these is reached from it ("Refusals" below lists what is refused on a sheet). Nothing but the session's
  answers writes to the editor's read view: code that changed a record in place would leave it apart from the session's
  document, which the tests' `verify` mode (the session's document compared with the read view after every call) reports.
- **Arguments.** JSON drops an object member set to `undefined` and turns `NaN` into `null`, so the owner encodes both
  (`sessionPayload`, `styk-edit/src/args.rs`): a member that is `undefined` is `{"@undefined": true}`, a number that is not
  finite `{"@number": "NaN"}`, and the call's view says `encoded: true`. The session decodes the numbers wherever they sit, so the
  editor's own finite checks refuse them with the editor's own message, and drops the `undefined` members for every command but
  the three whose editor body assigned a patch over a record, where a member set to `undefined` removed the old one: every member of
  `setRigBehavior` (and the members of a merged one: the rig inspector takes a path's pitch away that way), and the fields of
  `updateObject` and `updateSelection` (the inspector takes a figure's stacking number away with `_stykZIndex: undefined`). Those
  decode the marker themselves; `tests/engine-owner-undefined.test.mjs` sends it to every command and checks that none stores it.
- **Names of entries.** `setFPS`, `updateProject` and `scaleSelection` take a `{label}` option, the name the inspector gives the
  entry (`Frame rate`, `Canvas width`, `Selection height`, ...); without one they name it themselves (`Change frame rate`,
  `Project settings`, `Scale figures`).
- **Bookkeeping.** Besides the calls, the owner tells the session what is not an edit (`styk-edit/src/owner.rs`): the limits of
  history and the numbering of revisions it starts from, `@markSaved`, `@touch` (the project marked changed outside a
  command: a new revision, no entry), `@publishCel(celId, definition)` (the encoded tiles, bounds and revision the interface's
  drawing store attaches to a cel once it has published its pixels: a derived publication, the revision does not move),
  `@celState(celId, {revision, bounds})` (the two members a commit or a replay changes in a cel's definition, without
  the encoded tiles that `@publishCel` sends again) and the weights of drawing commits (`@drawingBytes`, `@retractDrawing`).
- **Previews.** The sliders of a camera-motion clip and of a layer's parallax show their value while they move
  (`previewCameraMotion(id, patch)`, `previewLayerParallax(id, patch)`, `styk-edit/src/preview.rs`): the field is set in the
  session's document without an entry, and put back by `cancelDocumentPreview()` or by the next call that is not a preview or a
  view call, so the `setCameraMotion` or `setLayerParallax` that commits records the field as it was.
- **History.** Undo/redo are the session's. Undo ends a gesture that is open first; redo does too for a motion-path edit,
  a rig edit or a camera drag (the session does not redo under them) and leaves any other gesture open under the entry
  it applies, as the editor does. The editor's stacks
  mirror the session's (`depths`) with placeholders, so code that reads the depth of the stacks keeps working. An entry that names pixel commits (`drawingReplay`) waits for
  the drawing store before the session's undo or redo runs (loading cold records, preparing large replacements) and
  applies its tiles with it; a replay that fails or is cancelled changes neither (`docs/engine/drawing.md`, "History").
- **Start.** The session starts when the document opens, on the tree and typed views the engine
  opened it with (`OpenedDocument.start_session`), the same tree the editor's read view was built
  from, so there is no history to take over and nothing to bring to the read view. It becomes the
  engine's document when the editor publishes it (`EditSession.activate`); the engine publishes each
  change it makes ([document.md](document.md#opening-a-document)). Sessions of documents open in other
  tabs are kept.
- **Legacy pose caches.** Pivot imports carry `runtime_segments` on every pose; the range
  operations materialize lengths and bends from it before dropping it, as the editor does.

Checks: `tests/engine-owner.test.mjs` replays every recorded tape (511 of the 515 scenarios the editor ran on its own
views; the four with `@native` token steps are left out, and the JavaScript editor no longer replays them) on an owned
editor, as the app has it (the document opened on the engine), against `engine/tests/edit/*.reference.json`, and with the
legacy pose cache on every pose (where only the session's document is compared with the read view): the
document, selection, history labels and flags, counters, change events (without the playhead fields and the
flags that are off), the message of every error and the probes the tapes take of the editor's own views (the
frame on show, the motion-path display, the selection state) after every step, with the session's document
compared to the read view after every call. The editor used to run 302 steps of the tapes itself (the calls the session
refuses on a native timeline with property channels, and what followed on its open gesture): 17 of them are refused now.
Seven changed nothing in the recording and the tape goes on; ten end their tape (`expectedFrontiers`: a bounds callback
other than the app's, native documents with property channels). `tests/engine-owner-gestures.test.mjs` states what the
interface reads of the duplicate drag, the tweener, grouped edits, working frames and audio,
`tests/engine-owner-command-list.test.mjs` holds the list of the session's commands to its dispatch, and
`tests/engine-owner-arguments.test.mjs` the encoded arguments.
The other owner tests that compare an owned editor with an editor alone
(`engine-owner-{clipboard-ports,clipboards,drawing,misc,movieclip-ports,movieclip-scope,origins,topology}`,
the gesture and edit pairs of `engine-owner.test.mjs`, `engine-edit-selection-metadata`, and the documents
`camera-motion` and `movieclip-extend` build with a plain editor) compare it with frozen
references: `tests/fixtures/owner-references/<test file>.json`, the documents, history labels, answers, depths and
dirty state each test compares, recorded from the plain editor while it still edited under the owner
(`tests/support/owner-references.mjs`: a test takes each reference in order with `take(label)`). They are an oracle as the
tapes are, and are not recorded again: the JavaScript editor is not the oracle any more.
Known differences: the frame on show may lack the derived `object_count` the editor's
caches sometimes keep, the internal `layerRevision` cache key can differ by one around
source pruning, and the display frame of a saved origin motion on a native document differs from the editor's
by an ulp; none is visible. A redo under an open motion-path edit, rig edit or camera drag ends the gesture first (the editor left it open). A
message for an error whose values the engine does not name yet is the generic one.

Still to come: the frame on show, handles and picking as engine queries (phase 2), and saving through `styk-formats` and
`styk-piv` directly.

### Refusals (2026-10-25)

A call the session refuses for a document or a selection is refused by the owner (`errors.engineOwner.notSupported`):
nothing runs in the editor and nothing is changed. An audit of every refusal in `styk-edit` found 409 sites: 146 guard input
the interface never sends, 214 cannot be reached from the app, and 49 could; `report.refused` counts them. Copying a selected
branch, disconnecting a segment of an animation-origin figure, combining figures with media, a rig, surfaces, colour
transitions or pinned limbs, and breaking apart movieclips of 3D meshes or turning drawings are the session's now
(`tests/engine-owner-last-refusals.test.mjs` compares each with the editor alone). What is left is rare, or cannot be
made from the app:

| Refusal | Calls | Why it stays |
| --- | --- | --- |
| an animation-origin figure with a 3D pose, a mesh, a movieclip or a drawing (`origin_component_gate`: the pivots are not read for them) | the pose, handle, rig and pose-choice calls, joins, range edits and pose-property keys whose component holds one | Set Origin refuses a figure that has rig relationships, no movieclip or drawing cel is a figure with an origin, and no recorded document holds such a pose |
| a box figure's joints (`topology_edit_of`, `set_origin`, `disconnect`, a segment's shape) and a branch of one copied on its own | the Build commands, `setOrigin`, `disconnectSegment`, `convertSegment`, `copySelection` of a branch | its parts are its shape's (`errors.boxFigures.aBoxFiguresJointsComeFromItsShape`, `copyTheWholeBoxFigure`): a part changed or taken away would be a part of no box figure; a whole new definition (`replaceFigureDefinition`, `replaceBoxModel`) is not refused |
| combining a box figure with other figures | combineJoinedFigure | its parts would hang from no shape (`errors.boxFigures.boxFiguresCannotBeCombined`); Join keeps them together |
| combining a group with Stick Nodes shapes, 3D meshes, movieclips, drawings or origins | combineJoinedFigure | the editor's own result is not defined for them: it drops the mesh or clip, and a Stick Nodes shape names handles of the old figures (every recorded document with one fails its validation) |
| combining in a document with saved animation channels (`authored`) | combineJoinedFigure | native timelines only: the app gives every document a layer sheet (a working frame open is the editor's error, `disconnectSegment` answers it) |
| the keyframe commands of a native timeline, working frames | `addFrame`, `deleteFrame`, `duplicateFrame`, `reverseFrames`, `insertBlankFrame`, `enableFrameDrafts` and the rest of the working frame API | native timelines only: the app gives every document a layer sheet and never starts a working frame |
| the definition of a figure and the fields of a frame through the inspector's token | `outline_*`, `thickness`, `segment_*` opacity and the project's `duration` on a document without property channels | native timelines only: with property channels these are keys of the figure's channels |

The editor's other calls the session has no command for (the animation key commands of a native timeline and the like) were not called from the interface and are deleted with their bodies.

### A pose at one value in several keys, and a discarded figure (2026-10-25)

`setPoseProperty(key, value, indices, {label})` (`pose_value.rs`) is the inspector's "Edit together": with several keys chosen on the
timeline, a number typed for `root_x`, `root_y`, `group_x`, `group_y`, `group_width`, `group_height`, `scale`, `rotation`, `figure_opacity`,
`figure_z_order` or `joint_angle`, `joint_length`, `joint_bend` is set in every chosen key, each brought to the value from where it
stands. It plans like any figure operation across frames (`range_plan.rs`, `Kind::Pose`) and commits as one entry named `{label} in N
frames`, N the keys that changed. The token (`native-property-edit.mjs`) previews on the frame on show with the gestures of the session
(`beginDrag`, `moveSelection`, `updateObject`, ...), cancels that gesture when the edit ends, and makes the one call; a cancelled edit
leaves nothing. The selection's bounds (`group_*`) are the app's own (`bounds.rs`), so the number typed is the number the inspector shows. The
stacking number of several figures or of a movieclip is `updateObject({_stykZIndex})` in a single key (zero takes it away) and the same
command across keys; a single figure's is the `zIndex` channel.

`discardNewFigure(typeId, {label})` (`figure_discard.rs`) is the builder session's repair when history eviction dropped the entries
that created a figure: the definition leaves the library and every instance leaves every keyframe and pose source that holds one (figures
joined to an instance stay where they were drawn, and the joins of the figures that remain follow their targets to the slots they take), as one `figure-discard` entry
whose undo brings all of it back. A document the discard would leave unable to be saved or reopened is refused before anything changes.

`bakeMovieclip()` is the owner's composition of three session calls (`movieclip_bake.rs`): `bakeMovieclipBegin` checks the clip and opens a
job, `bakeMovieclipSample(ticks)` samples some more of its frames, and `bakeMovieclipPublish` publishes them as one `Bake animation` entry
(`bakeMovieclipCancel` ends a job). The owner sizes each slice to about 6 ms and returns to the event loop between slices
(`yield-task.mjs`), so the sampling never stalls the interface thread (D7); an edit between slices ends the job ("the scene changed while
baking"). The calls of the tools and the tests (`call_movieclip_timeline_worker("bakeMovieclip")`, `Editor::call("bakeMovieclip")`) run the
same three steps at once.

Measured on three private documents with the development WebAssembly build in Node (a clip of one layer's figures, baked over the whole
scene; the PC was busy with builds, so read the numbers as an order of magnitude): the single call took 0.8 s on 735 frames of 28 figures
(6,854 segments), 0.56 s on 589 frames of 53 figures and 3.4 s on 1,872 frames of 202 figures, about 1 to 2 ms a frame. In slices, a slice takes
1 to 15 ms after the first, which pays the cold evaluation of the revision (135 to 280 ms, as the first frame the stage draws after any edit
does). Publication remains one synchronous step of 0.35 s, 0.57 s and 2.6 s on those documents: its planning is one transaction that cannot be
resumed (making it slices means a resumable sheet planner, or a worker, which D19 removed with the worker-hosted session).

## Invariants

- No commit leaves a command half-ported: a facade method calls the engine only
  when its replay scenarios pass.
- The JavaScript document and the engine's are identical after every command
  in phases 1 and 2 (checked in development builds by comparing the records a
  command touched).
- Interactive commands never send the whole document; a gesture's updates are
  the records it changes.

Recorded JSON is loaded by tests at runtime. Regeneration may rewrite byte-identical
files; embedding those files in test binaries made Cargo relink them needlessly. The
origin atomic-refusal tests now follow the same runtime-fixture policy as replays.

The remaining recorded origin range/join and 2D rig families now use the existing
range, pose and history owners. Sixty-three additional recordings match all 9,764
steps, including fractional shown frames, live commit/cancel and undo/redo; their
63 evaluated-record groups cover 647 ticks. Saved pose/handle/connector operations
admit only the recorded rig combinations. Unrecorded 3D, pose-choice and attachment
combinations remain explicit atomic refusals; recorded spatial choices are described below. `slideConnector` has a native command
entry but is not added to the app facade by this milestone.

Raw nested rig metadata is validated through `styk_eval::rig::validate_2d` before
origin commands can commit a live gesture. The compiler and editor record 102
malformed refusals and 27 accepted boundaries/unknown-field cases; inactive null,
false and zero connector metadata retain JavaScript truthiness. The native-frame
history carrier is `CommandKind::Frame {index, before, after, structural}`.

The recorded origin angle-lock definition lifecycle admits world, figure, parent,
off and secondary reference patches through the same raw validator, before a live
translation commits. Invalid proposed definitions retain the editor's recorded
commit-before-error behavior. Angle posing still uses the narrower world-only
gate; definition support does not admit figure/parent posing. Thirteen tapes match
2,158 steps, with 42 atomic malformed/complex guards and three actual-source mutants.

Spatial origin choices use the same typed basis, pose-choice and history owners.
Twenty-four tapes match 2,724 steps, covering visibility, channel presets, mixed
choices, six joined cases, retained support, a non-first origin handle, mirrors and
fractional reads. Admission permits one selected typed origin instance and ordinary
joined ancestors/followers; another spatial instance, native property channels,
saved/projection/IK/mechanical/mesh/skin/optional-metadata cases remain refused.
Raw definition validation is factored from the existing topology owner, retaining
the shared VFX owner remapper. Schema evidence covers five accepted and 26 rejected
editor loads; 57 command refusals are atomic and three source mutants are caught.
These tapes compare existing history flags/labels/undo-redo and shown frames at
every step, without claiming full enumerable command carriers or new full returns.
The 37 derived record groups cover 357 exact ticks; all 186 affected JSON were
recorded twice byte-stable. No public crate API, app adoption or class gate changes.

Inspector `animationValue` reads accept finite fractional playhead ticks and use
the existing shown-frame/channel sampler, including exact target scope. Stored key
times and property-edit begins still require whole ticks. The affected 93 command
recordings matched all 12,050 steps when recorded. Native scalar-channel
authoring, canonical worker readiness and document-class adoption remain separate
prerequisites.

Remaining effect commands use the existing stack/clip/history owners. Twelve recorded
scenarios / 392 exact steps cover all 13 built-in presets of then (the recorded catalogue), saved-preset key identities
and timing, attached-scope depth 16 and refused depth 17, strict raw paint validation
and interpolated solid/gradient layouts. The facade shadows `applyVfxPreset`,
`setVfxScope`, `addVfxGroup` and `addVfxUserPreset`, handing over the editor's identity
and seed draws (D18). These methods retain their existing ownership policy. Focused
app comparison is 19/19 exact; existing paint-parameter adoption plus history/full
undo matches the editor. Command-class cost/readiness gates stay separate.

`Session::call_values(method, args, view)` is the platform-neutral typed entry to the
same response builder used by `Session::call`; it does not introduce another editor
or serializer. Tests compare 830 actual full/compact and malformed calls across 14
families. Worker publication and durable Session ownership remain separate work.

The geometry the pose commands read of one figure (`geometry::build_only_for_shape`, for the 3D commands) resolves the figures asked for and
the figures they are joined to; callers neither render the returned Scene nor read the others. Figure resolution, warnings and
original draw-order publication remain; omitted slots stay unresolved and repeated slots publish once.

The frame on show is typed and built once for every reader (`ShownScene`, [evaluation.md](evaluation.md#the-interfaces-frame)): the
pose commands read where a joint is from the scene the interface and the stage read, not from a geometry of their own. The
pair below follows a publication of the document (a commit, an undo, a redo) to its new views when every object's figure is the
definition it was made against (`Cache::follow_views`), so the frame that stays on show after the publication is not converted again.

The Cache retains one coherent raw/typed frame pair. `Loader::edit_frame_reusing_ik`
reuses immutable parsed IK and warning-free effect tables only when their raw nodes,
slot UID/figure and Prepared lineage agree. Effect owner/entry and stack/effect counts,
plus the existing 16-effect limit, exclude every warning-producing parser path;
malformed or ambiguous effects reparse with the original ordered diagnostics.
Ordinary Object records with at most 64 fields may retain parsed nonpose fields
when the exact Shape and every raw nonpose node agree. Only angles, root coordinates
and scale may differ; changed fields use their original numeric/default conversion.
Rich or diagnostic-producing records keep full conversion. The unchanged wrapper
assigns sample/style metadata, and duplicate pose keys keep the existing lookup.
A failed conversion installs no new pair. The caller must supply the complete raw record represented by the
predecessor Frame from the current Loader/document lineage. These portable APIs do
not change stored fields, arithmetic or the Session response schema.

Active unpinned IK target edits retain the current call’s all-joint numeric geometry
through the existing `build_only_for_shape` owner. Context, capture and the complete
solved map read the same coordinates and angles; ordinary render items are omitted.
The default context route remains full, as do one-shot and pinned calls. Needed rich
figures and ancestors retain the shape owner’s full-output fallback, and joined graph
callbacks keep their separate complete scene. This private route changes no public
API, command admission, cache, stored arithmetic or response field.

The native document host temporarily moves its sole session into `WorkerSession::call_native_long`
for complete movieclip timeline commands. It reuses the timeline worker and publication rollback heads
without changing history accounting or constructing another editor. Its commit callback linearizes
host cancellation; rollback and displaced resources stay on the worker. Native clipboard calls return
opaque `RetiredClipboard` storage for worker reclamation rather than dropping outgoing typed data.
See [native documents](../native/documents.md) for the command list and borrowed-query busy contract.
