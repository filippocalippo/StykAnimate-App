# The Android app's interface

The Android app (`android/app`, application id `com.stykanimate.app`) is a Kotlin interface written with Jetpack Compose
over the application core: the same engine and the same `styk-core` the native front ends run, reached through the library
`android/styk` ([ANDROID.md](ANDROID.md), "The Kotlin API"). This page is the contract for the interface: its structure,
the one rule that keeps a single codebase, how state reaches a screen, the components, how to add a screen and how to
prove one. The original Android mockup informed the visual tokens. The native workspace and routing rules below
describe the current mobile editor.

## The rule: Kotlin computes nothing about the document

The interface **reads facts** (the binding's sections, typed Kotlin values generated from the schema) and shows them, and
**sends** commands by registry id, input for the stage and the system's lifecycle. It computes no pose, no picking, no
selection rule, no undo grouping, no frame or key arithmetic, no export logic, and validates no value beyond what a text
field needs to be typed in. It keeps only presentation state: which sheet is open, a scroll position, an unsent text, an
animation in progress.

When a screen needs something the core does not offer, that is a gap in the core: close it there (the model in `styk-core`
with its test, a part of the binding's schema with its encoder, the generated Kotlin regenerated; [ANDROID.md](ANDROID.md),
"Adding to the API"), never by computing it in Kotlin. `features.tsv` of the Android audit says for each feature of the
desktop app whether the core has it and where.

## Where things are

| Package (`android/app/src/main/kotlin/com/stykanimate/app/`) | What | Owner |
| --- | --- | --- |
| `core/` | The connection to the core: sections as Compose state, commands, input, lifecycle, the system's file pickers, texts | foundation |
| `design/` | Tokens, theme, type, and every component more than one screen uses | foundation; additions in commits titled `Design system: …` |
| `shell/` | The app's root, the layouts by window size, the stage/timeline split, the overlays and Back, hints | foundation |
| `stage/` | The stage's surface, its bands, the selection's pill, the gesture label | the stage task |
| `timeline/` | The frames strip and the layers' rows, the ruler, the playhead | the timeline task |
| `panels/` | The panel sheet: Properties, Effects, Layers, Camera, Library | the panels task |
| `draw/`, `build/` | The Draw and Build workspaces | the Draw and Build task |
| `home/`, `export/` | Home, files, sharing and export | the Home, files and export task |
| `tools/`, `settings/` | All tools, Settings and the desk | the All tools and settings task |

A component a screen needs and `design/` lacks is added to `design/` (look first), in a commit of its own titled
`Design system: …`. An area never reaches into another's files: it opens another area's sheet through the overlays
(below) by its key.

## The core

`StykApplication` holds the process's one core (`core/CoreHolder.kt`): started on a thread of its own when the process
starts, kept across activities and rotations. `MainActivity` passes the lifecycle on: `onStart` → `foreground()`, `onStop`
→ `background()` (unsaved work gets its recovery copy), `onTrimMemory` → `trimMemory(level)`. The activity keeps itself
across rotations and resizes (`configChanges` in the manifest), so the stage's surface is resized, not made again. It is
single-task: a file another app opens StykAnimate with (a file manager's Open with, a share) reaches the running activity
(`onCreate`, `onNewIntent` → `home/IncomingFiles.kt`, opened by its content address once the core runs). The root
(`shell/AppRoot.kt`) shows Home while the `home` facts say it shows (no project open, or the person went Home over the
open ones: Back from Animate runs `home`, Continue sends `HomeShow(false)`) and the editor otherwise.

**Home** (`home/`) is the core's project list (F9's part `home`, block 15) as the mockup draws it: Continue (the project
in front, else the last one opened), New animation on Start's canvases (`HomeNew`) and Open a file (the registry's
`open`, through the system's picker), the projects with the search, the scopes and the order (the `homeSort` setting), a
card's menu on a hold and a hold-and-drag that files it on the tray of folders, the core's asks for a folder's name, the
samples (the app's assets, copied into its storage), the recovery offer (`recovery`, block 41, until the safety agent's
block 33 offers it) and All tools. A card's picture is the PNG the core keeps on the device, decoded off the main thread.
**+** (`home/AddSheet.kt`) is the core's Add menu as tiles (registry commands, the panels' tabs, the text sheet); the text
sheet's sending is one call (`sendText`) until the text model (F7, block 17) lands. **Share** (`export/Share.kt`) is a sheet
over the editor (the stage stays in view and plays there): the ways, a video's quality and sound, the summary, then the
export (`share`, block 40: `ShareExport` into the app's `exports` folder) with its progress, time left and Cancel, the
export service's notification while it runs, and the finished file sent to the share sheet or saved to the gallery; the
export's whole model (types by what the phone encodes, presets, size, range) is F7's block 13.

`CoreConnection` (`LocalCore.current` in a composable) is the only way to the core:

| What | How |
| --- | --- |
| A section of facts | `core.registry`, `documents`, `playhead`, `selection`, `timeline`, `notices`, `dialogs`, `jobs`, `stage`, `editor` (Undo and Redo, the gesture label, the frame box), `strip` (the Simple timeline's cards in the window of frames), `settings`, `tools`, `properties`, `effects`, `build`, `home` (whether Home shows, the projects as arranged, Start's canvases, the asks), `share` (Share's export and the file it made), `recovery` (the recovery offer and its copies): each a `Section<T>`, Compose state holding the generated value |
| A command's state | `val undo by rememberCommand("undo")`: its label, icon, enabled, why not (`reason`), toggle and checked; recomposes only when that command changes |
| Running a command | `core.run("add-frame")`, `core.run(id, number)`, `core.run(id, text)` |
| Any message | `core.send { seek(12.0); timelineWindow(0, 12, 0, 48) }` (the generated writers) |
| The stage's input | `core.motion(event)` (a whole `MotionEvent` with its history), `cancel(event)`, `zoom`, `pan`, `pointer`, `modifier(DockModifier, Press, time)` |
| The window | `core.device(coarse, widthDp, heightDp)` and `setDensity` (the root sends them on every layout change) |
| Files | `open(file)`, `open(address, name)`, `newDocument()`; the core's file pickers (`dialogs`) are shown by `SystemPickers` and answered with the document chosen |
| Work in progress | `jobs` (label, progress, cancellable), `cancelJob(id)` |
| Messages | `notices` (the band above the artboard shows the first), `dismissNotice(id)` |
| Interface text | `text("key", "name" to value)` reads the core's catalogue in the interface's language |

### The state rule

Each section is **one holder that changes only when the section's revision changes**. The core tells the connection when
it published facts; the connection's thread (`styk-facts`) takes them (the binding decodes only the sections that changed:
an unchanged section is the very same object). A single pending UI callback holds the newest complete snapshot. If the
window is busy, the next version replaces it, so there is no backlog. Only the main thread publishes the new section
references and stage events in Compose; the JNI read and decoding never move onto that thread. This keeps layout and
composition on one owner thread even when the test clock executes an invalidation synchronously. So:

- a composable recomposes only for the sections it reads, and only when they change: read the section you show, as close
  to where you show it as you can (a playhead read in a draw lambda redraws without recomposing);
- a frame never shows half of a change, and the main thread never decodes;
- nothing polls: a screen never loops on `facts()`.

Decoding a large section (the timeline's window) costs its size, which is the window the screen asked for, never the
document. A screen that draws many cells can read a section in place (`facts.buffer(...)` with the generated `…View`
readers) and allocate nothing.

### Adding a section of facts

1. Write the part in the binding ([ANDROID.md](ANDROID.md), "Adding to the API"): `schema/<part>.rs`, its encoder and its
   handler, the generated Kotlin (`cargo xtask android generate` from `engine/`), in a commit of its own (the binding's
   owner merges it).
2. Add a `Section` for it to `CoreConnection` and publish it in `pull()`, one line each.
3. Read it where it is shown.

## Layouts

The interface follows the usable window, not a device name. `shell/WindowLayout.kt` treats a short edge below
600 dp as a phone. A square window is upright. System bars and cutouts are reserved around the editor; sheets also
avoid the keyboard. The underlying stage does not shrink to a strip every time a search field gets focus.

| Form | Arrangement (`shell/EditorShell.kt`; sizes in dp) |
| --- | --- |
| `PHONE_UPRIGHT` | 56 project bar; 60 workspace band, surface, 76 context band; timeline; 64 transport |
| `PHONE_SIDE` | 72 app rail; full-height surface with workspace and context controls in the margins above a single frame strip; 72 transport rail |
| `TABLET` | 60 project bar with timing readout where it fits; stage and timeline; 84 transport rail. |
| `TABLET_UPRIGHT` | 60 project bar; stage and timeline; 72 centred transport |

**Inspect while editing.** Landscape windows keep 360 dp beside the stage for a live inspector when at least
760 usable dp (side phone) or 792 dp (tablet) remain after system insets and cutouts. Narrower windows float the
inspector and move feedback out from under it. Five ordinary inspector tabs share measured space; translated or
larger labels and the six-tab drawing workspace can scroll, without shrinking a hit target below 48 dp.

**The project menu.** Tap the project title (folder on a side rail) to save, save as, switch projects, go Home,
or open Layers, All tools or Settings. The status comes from the active document: never call a pristine, untitled
document saved merely because its dirty flag is clear. The plain plus inserts an object. The framed plus under the
thumb adds a frame to the active layer in Advanced, or to the whole scene in Simple. Share opens the export sheet.

**The stage.** Animate, Draw and Build use `CoreConnection.setWorkspace`, never a second workspace state. The
selected tab spells out its name where space allows. Hold it to open that workspace's panel. Selection actions give
way to the Draw and Build tools in those spaces. The selection name opens Properties; More keeps the actions that
do not fit. The stage shows the selected figure's real joints (`Stage.handles`) over the current picture. A
connector is a diamond, a blue ring marks IK and a centre dot identifies the origin. Draw and Build guides
share the same surface coordinates. None of the overlays intercepts a pose. `setPasteboard` uses the theme's
stage colour, not the document background. Focus hides the chrome without moving the project into another
screen. Its return button and Back remain available.

**The modifier strip.** The Shift glyph beside the selection opens the current tool's modifiers in the same space;
it never resizes the stage. Tap a key such as Stretch to latch it, tap again to release, or hold it while working
with a second finger for one action. A folded strip shows a latched key's glyph. Rust supplies the keys, icons,
labels, explanations and states. A scroll or an interrupted hold sends Cancel, not a tap. Assistive activation
sends Toggle. Back folds an open strip before leaving the workspace.

**The transport.** The 48 dp targets for Undo, Redo, Previous, Play, Next and Add frame stay put as commands enable
and disable. Extra room exposes Onion and Layers; narrow freeform windows can scroll the row rather than squeezing
buttons. Left hand moves Add frame to the other thumb or swaps the two rails. The order of Previous, Play and Next
and the direction of the timeline stay the same.

**The split** (`Split`). The timeline is a ruler and whole rows (52 dp, 44 on a phone on its side). The pinned
frame strip is always first. Simple mode, the Frames only preference and a phone on its side use one row. In
Advanced with Fit, the available room below the artboard can reveal up to four additional layer rows; the ruler's
vertical drag snaps to a whole row. A horizontal drag scrubs. The frame button or a hold on a card opens that
frame's actions.

**Overlays and Back.** Menus, sheets and modes use the keyed stack in `shell/Overlays.kt`, for example
`overlays.show(Overlay.Sheet("panels", "properties"))`. Back closes the topmost overlay, exits focus, folds modifiers, returns
Draw or Build to Animate through the core (allowing it to ask about changes), then goes Home. On Home with no
overlay, Back belongs to the system.

### Tools, gestures and settings

- All tools uses `showTools` and `hideTools` while the surface is visible. The core supplies the localized sections,
  recent commands, ranking and reasons a command cannot run. A result can run a tool, open a native panel or a
  settings row, or seek a frame. Go to frame, FPS and Playback range open the native frame controls. The query's
  frame numbers start at one; the playback clock starts at zero.
- Settings opens from Home or the project menu. The core supplies the controls, ranges and options through
  `showSettings`; changes use `setSetting` and `resetSetting`. Closing the sheet clears the list of rows, not
  the applied theme, language, UI scale, handedness or haptics. Dimming changes the dark chrome, never the canvas
  colours or the device's brightness. The UI scale slider is offered only after choosing Custom.
- `StageView` forwards each native event with its complete history. `shell/StageTaps.kt` observes down on the
  initial pass, then reads the final pass without consuming it. Two fingers beyond tap slop navigate empty space;
  the engine vetoes pan and zoom during a two-finger pose. Double tap fits the stage or selection; four fingers toggle
  focus. Touch-and-hold opens Properties on a selection or Add elsewhere. The engine retains two-finger Undo and
  three-finger Redo. A one-time hint after pressing a history button respects Teaching hints and the gesture
  preference. With joint cycling on, a repeated tap on a visible joint is reserved for the core, not also a Fit.
  The bounded pick worker checks all eligible joints across figures; Compose never chooses a target.

## The design system

**Tokens** (`design/Tokens.kt`): the mockup's `tokens.css`, light and dark, which follows the app's Islands tokens
(`src/styles/tokens.css`, `styk-design`'s). Where they differ the mockup wins on the phone: its field, surface and well
greys are a step lighter in the light theme and its dark surfaces a step deeper, its accent text is `#006DD1` light and
`#45B0FF` dark, and it adds the timeline's colours (`hold`, `card`, `cardLine`, `tick`), the onion, effect, camera, sound
and drawing colours and the gesture label's ink. Radii, sizes (every touch target at least 48 dp), spacing and motion
(`StykMotion`: 120 ms for a press, 160 for a label or message, 200 for a sheet, 140 out; the mockup's
`cubic-bezier(0.2, 0.8, 0.2, 1)`) are named there. **Type** (`StykType`): Inter for text, Inter Tight for titles and
buttons, the files `styk-design` holds, copied into the app's font resources at build time.

**Theme**: `StykTheme { … }` gives `StykTheme.colors`; Material 3's colour scheme is set from the same tokens for the few
Material parts used (text fields, ripple). The look is the app's own, not Material's defaults.

**Icons**: `StykIcon(name)` draws the design system's glyph by the name a command's `icon` carries (`StykIcons.drawable`,
generated from `styk-design`'s table into the library's resources).

### Components

| Component | Parameters | Use it for | In the mockup |
| --- | --- | --- | --- |
| `BarButton` | `icon, label, onClick, style (PLAIN, PLAY, PRIMARY), enabled, checked, onLongClick` | a button of the bar or the tool rail | `.bb` |
| `CommandBarButton` | `command, style, icon, onLongClick, onClick` | a bar button that runs a registry command: its label, glyph, enabled and checked come from the facts | Undo, onion, play, Add frame |
| `IconButton` | `icon, label, onClick, enabled, checked, onLongClick, shape, tint` | a round 48 dp icon button of a top bar, a pill, a sheet's head | `.ib` |
| `CommandIconButton` | `command, shape, icon` | the same, running a registry command | the pill's quick tools |
| `RailButton` | `icon, label, onClick, selected, enabled, onLongClick` | a glyph with its word, in a rail | `.ws-col .wsb` |
| `WordButton` | `text, onClick, icon, ink, enabled` | a wide button with words; `ink` for a screen's one main action | `.pill-btn`, `.primary` |
| `WorkspaceSwitch` | `workspaces, current, onSelect, vertical, compact, onLongPress` | Animate, Draw and Build; falls back to one menu in short windows | `.ws`, `.ws-col` |
| `SelectionPill` | `name, onName, tools (QuickTool ids), onMore, dot, vertical, segments, onLongPress` | the selection's name, its quick tools and ⋯ | `.pill` |
| `ValueChip` | `label, text, value, onEdit (ValueEdit: Begin, Preview, Commit, Cancel), onTap, step, compact, onLongPress, leading` | every number: drag sideways (finer as the finger rises: ×½, ×⅕, ×1/20), tap for the pad, hold for reset, copy, paste | `.vchip` |
| `NumberPad` | `label, initial, onDone, okLabel, unit, presets, allowNegative` | a value typed | `.keypad` |
| `ColorEntry`, `Swatch` | `label, color, text, onOpen, onLongPress, compact` | the colour picker's entry point (the picker is the panels task's) | `.vchip.swatch` |
| `TextEntry` | `value, onValueChange, label, placeholder, icon, singleLine, maxLength, imeAction, onDone, focus, trailing` | a name, a search, a text figure's words: only what typing needs is checked | `.tinput` |
| `Segmented` | `label, options (id to words), selected, onSelect, enabled` | one choice of a few, side by side (a size, a quality, a font) | `.seg` |
| `SwitchRow` | `label, checked, onChange, icon, enabled, detail` | a setting that is on or off, the whole row its target | `.vtoggle` |
| `StykSheet` | `visible, title, onDismiss, placement (BOTTOM, END, START), veil, height, sideWidth, actions, tabs, content` | a sheet at the bottom, or a side panel beside the stage; drag the grip down to close | `.sheet` |
| `PanelSheet`, `PanelTabs` | `visible, title, tabs (PanelTab), selected, onSelect, onDismiss, placement, body(tab)` | the tabbed panel sheet | `.ptabs` |
| `CommandMenu`, `CommandMenuList` | `visible, anchor, items (MenuItem.Command, Action (with `checked` for one choice of several), Separator), onDismiss, title` | the long-press menu where the finger pressed, built from command ids; the lines alone for a sheet's list | `.menu` |
| `GestureLabel` | `text, at` | what a gesture does and by how much, beside the fingers | `.hud` |
| `MessageBand` | `text, tone, action, onAction, onDismiss` | a message, with Undo where it offers one, in the band above the artboard | `.toast` |
| `Hint` | `text, at, side` | a one-time hint beside its control (`shell/Hints.kt` decides when: one at a time, gone at the next touch, never twice) | `.tip` |
| `Haptics` | `LocalHaptics.current.longPress()`, `tick()`, `confirm()`, `reject()` | the one way the phone ticks, respecting the setting | `haptic.*` |
| `Modifier.elevated`, `Modifier.lifted` | `shape` | what floats over the stage, what rests on the field | `--elev`, `--lift` |

Give every control a spoken label from its command or text. Preserve 48 dp targets, keep the same commands reachable
at large type, and expose an alternative to any gesture-only shortcut.

## Texts

Every text comes from the core's catalogue: labels arrive translated in the facts, and a screen's own texts are read with
`text(key)`. A text only the phone interface has gets a key under `native.phone.` in
`engine/crates/styk-core/messages/en.json` (the native front ends' additions to the catalogue, docs/LOCALIZATION.md);
`strings.xml` holds only the app's name.
Native translations live alongside English in optional `messages/<id>.json`. The build rejects unknown keys,
duplicate entries, changed argument names or a plain label replacing a plural. Missing translations fall back
per key. The Italian file covers the 235 native additions at this checkpoint, separately from the generated
desktop catalogues. Test both a compact phone and a landscape sheet after changing a translation.

## Speed and feel

- Nothing on the main thread grows with the document: no file, engine or graphics work there, no decoding (the connection's
  thread decodes), no loop over a whole sheet (the timeline crosses as the window the screen asked for).
- No allocation per frame on the Kotlin side during a drag, a scrub or playback: a drag's events go to the core as they come
  (`StageView` keeps a copy of an event only when the set of fingers changes); the strip and the playhead redraw in their
  draw lambdas, without recomposing.
- What a finger steers follows it in the same frame, never animated; everything else may animate, briefly
  (`StykMotion`).
- Recomposition is scoped: a moving playhead redraws the playhead; a command's change recomposes its button
  (`rememberCommand`); a section's change recomposes only its readers.

## Testing

A screen is done when three levels hold. Each has one command (from the repository's root) and an example to copy.

| Level | Command | Where | Example |
| --- | --- | --- | --- |
| 1. On the computer, the real core | `npm run android:ui-test` (`-- --tests '*FirstFlowTest*'` for some) | `android/app/src/test/kotlin/…/core`, `…/flow` | `CoreConnectionTest` (a presenter test), `FirstFlowTest` (a flow) |
| 2. On the computer, pictures | `npm run android:shots`; `-- --record` keeps them as the recorded pictures, `-- --compare` compares with those | `android/app/src/test/kotlin/…/shots`; PNGs in `android/app/build/shots/` | `FirstFlowShots` |
| 3. On the phone | `npm run android:app-test -- --serial SERIAL` (the options of `android:test`; through `perf/device.sh` on the shared machine) | `android/app/src/androidTest` | `FirstFlowTest` |

`npm run android:jvm` and `npm run android:build` (and so CI) run every JVM test but the screenshots; the screenshots take
about a minute and a half and run on a computer.

**Level 1.** `TestCore.start()` (`testing/TestCore.kt`) starts the real core through the binding built for this computer
(`StykCore.Platform.TEST`: in-memory services, a clock that moves only when the test says, the CPU for the stage) and
connects to it with the same `CoreConnection` the app uses; a test skips, saying so, when the binding is not built. Send
what the screen sends, wait with `core.testing.await { facts -> … }` (it publishes the facts to the sections on the test's
thread, and fails with the facts as they last were), and assert what the screen reads. Helpers: `openSample()`,
`fingers(phase, points…)` (fingers on the stage, as a `MotionEvent` brings them), `multiTap(count)`, `stageAt(width,
height, density)` (the stage given a surface in memory of that size, fitted, its picture as ARGB words), `strokesIn` and
`poseAStick(…)` (a figure found in the picture as a person finds it, tapped and dragged until a joint poses; the finger
stays down until `release`).

**Level 2.** `shots()` is the Paparazzi rule (layoutlib on the JVM, beside the real core); `paparazzi.shoot(name, size,
dark, core) { AppScreens(core) }` renders the real screens from the core's facts at a `ShotSize` (`PHONE` 1080 × 2340 at
420 dpi, the owner's Galaxy A26; `PHONE_SIDE`; `TABLET` 2560 × 1600 at 320 dpi; `TABLET_UPRIGHT`), light or dark, as
`<name>-<size>-<theme>.png`. The stage's place is the core's own CPU picture at the stage's size (`LocalStagePicture`).
Open the PNGs and look at them against the mockup's shots: a screen nobody looked at is not done. A recorded picture
differs when more than 0.1 % of its pixels are more than 16 levels off; the recorded pictures stay on the computer that
recorded them (fonts render a level or two differently elsewhere), so compare before and after a change on one machine.
The bare CPU picture contains the frame, not its joint marks. Compose renders the projected marks over the
picture in screenshots, as on a device. `MobileDeskShots` opens Home's `src/main/assets/lessons/Sprint.json`, an editable
twelve-key, two-figure scene, and checks both hands, a tablet, the project menu, tools, settings and a 320 × 568 dp
window at 165% font scale. Still images cannot verify animation timing, gesture response, the device GPU or
the system's own windows (file pickers).

**Level 3.** `createAndroidComposeRule<MainActivity>()` runs the app on the phone. Helpers (`Phone.kt`): `rule.core()`,
`rule.onStage { down(…); moveTo(…); up() }` (real multi-touch injected in the app's process by the Compose test rule, never
`adb shell input`), `rule.stagePixels()` (the surface as the system shows it, `PixelCopy`), `rule.findJoint()`,
`rule.timeFrames(what) { … }` (the window's frame metrics during a gesture: count, median, 95th percentile, frames over the
refresh, logged as `StykMeasure` lines that the script prints), `rule.shot(name)` (the whole screen, kept in the app's
storage and taken back to `android/app/build/device-shots-N/`). The stage carries the test tag `stage`, the frames strip
`frames-strip`.

**Editable first project.** Home offers Morning sprint first, with a vector thumbnail of its opening pose.
The original six-key practice sample keeps its own name and file. `SprintSampleTest` opens the app asset,
checks 12 real keys, movable joints and PixelCopy output, and captures Home and the live editor.

**Mobile regressions.** `flow/MobileDeskTest` checks transport geometry, both hands, tap timing, save states,
native destinations, preferences and a real-core numeric search. `shots/MobileDeskShots` renders the editor in both
orientations, a 320 × 568 dp window with 1.65× type, and its Project, All tools and Settings surfaces. The instrumented
`MobileDeskTest` also verifies that Focus retains the same SurfaceView and that searching for 2 lands on the second
frame. Inspect its `mobile-focus`, `mobile-search` and `mobile-seek` captures in addition to the Paparazzi renders.

## What the area tasks can rely on, and what they must not do

- **Rely on:** the module, its versions and its three testing levels; `CoreConnection` and its sections, `rememberCommand`,
  `text`; the theme, the tokens and the components above with these names and parameters; `WindowLayout` and its forms;
  `EditorShell`'s slots, `Split` and `boundaryDrag`; `Overlays` (open a sheet or a menu by key) and Back; `Hints`;
  `Haptics`; the stage's surface with its touches going to the core and the gesture label from the `editor` facts; the
  frames strip's window of frames; Home's sample.
- **Must not:** compute anything about the document in Kotlin; write interface text in Kotlin or `strings.xml`; add a
  component outside `design/` (or change one there without a `Design system: …` commit); allocate per frame in a drag or a
  scrub; block the main thread; read `facts()` in a loop; add a dependency to the stack without saying why.

## What the core does not tell the interface yet

Gaps found while building the first flow, for the binding (`android/styk`, `styk-android`) and the core:

- The stage publishes the active figure's marks, not the handles for every unselected figure in the scene.
- A failed save can offer **Save As** only while its affected document is active. The action is keyed to the
  failed operation and disappears on a successful retry. Other notices do not provide generic Edit actions.
- The library's main-thread guard (`Threads.isMainThread`) is internal, so a JVM test of another module replaces it by
  reflection (`TestCore`).
