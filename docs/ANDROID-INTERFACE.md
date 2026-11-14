# The Android app's interface

The Android app (`android/app`, application id `com.stykanimate.app`) is a Kotlin interface written with Jetpack Compose
over the application core: the same engine and the same `styk-core` the native front ends run, reached through the library
`android/styk` ([ANDROID.md](ANDROID.md), "The Kotlin API"). This page is the contract for the interface: its structure,
the one rule that keeps a single codebase, how state reaches a screen, the components, how to add a screen and how to
prove one. The design it builds is the mockup the owner steered (`design/mockups/android/`, not in the repository; its
`README.md` and `DESIGN-NOTES.md` are the reference): build it, do not redesign it.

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
open ones: the editor's Back runs `home`, Continue sends `HomeShow(false)`) and the editor otherwise.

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
| A section of facts | `core.registry`, `documents`, `playhead`, `selection`, `timeline`, `notices`, `dialogs`, `jobs`, `stage`, `editor` (Undo and Redo, the gesture label, the frame box), `strip` (the Simple timeline's cards in the window of frames), `home` (whether Home shows, the projects as arranged, Start's canvases, the asks), `share` (Share's export and the file it made), `recovery` (the recovery offer and its copies): each a `Section<T>`, Compose state holding the generated value |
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
an unchanged section is the very same object) and publishes every changed section in one Compose snapshot, by reference. So:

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

`shell/WindowLayout.kt` chooses the arrangement by the window's size, never by the device's name: a window whose shorter
side is under 600 dp is a phone (the core's `stage::touch::PHONE_MAX` too), and one at least as tall as wide is upright.

| Form | Arrangement (`shell/EditorShell.kt`) |
| --- | --- |
| `PHONE_UPRIGHT` (the main case) | top bar 56 · stage (message band 44, surface, pill band 76) · timeline · bar 64 |
| `PHONE_SIDE` | app rail 72 (≡, the switch as a column, Panels, +, Share) · stage at full height over the timeline (the frames strip alone) · tool rail 72 on the thumb side; the pill stands in the artboard's side margin |
| `TABLET` | top bar 60 with words, the switch centred and the frame readout · stage (its two bands) over the timeline · tool rail 84 on the thumb side; panels open beside the stage |
| `TABLET_UPRIGHT` | top bar 60 (the switch beside the title, glyph buttons) · stage · timeline · bar 72 with its tools centred |

**The left hand** (`WindowLayout.leftHand`) mirrors every rail and row; time still reads forward (the interface never
mirrors with the layout direction for it). **Edge to edge**: the activity draws behind the system bars; the shell pads the
chrome with the safe-drawing insets, so the field colour runs under the bars.

**The split** (`Split`): the timeline's height is its ruler and a whole number of rows. At rest the stage gets the room the
artboard needs at the full width with its two bands (`stagePreferredHeight`) and the timeline takes all the rest (rows are
52 dp, 44 on a phone on its side; the frames strip is its ruler and one row); the timeline puts `Modifier.boundaryDrag` on
its ruler, so dragging the ruler up or down moves the boundary with the finger, and letting go snaps it to a row.

**Overlays and Back** (`shell/Overlays.kt`): menus, sheets and modes stand in a stack (`LocalOverlays.current`). An area
opens one by its key (`overlays.show(Overlay.Sheet("panels", "properties"))`, `Overlay.Menu(key, anchor, items)`) and
draws it when it is open. Back closes the topmost; with nothing open, Back in the editor goes Home; on Home the system takes
Back (predictive back to the launcher; `enableOnBackInvokedCallback` is on).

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
| `WorkspaceSwitch` | `workspaces, current, onSelect, vertical, compact, onLongPress` | Animate · Draw · Build, always on screen | `.ws`, `.ws-col` |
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

Every control has a content description from its command's label or its text, works at a font scale of 1.3, and answers a
long press (a menu, or a drag that moves the thing): a long press always does something.

## Texts

Every text comes from the core's catalogue: labels arrive translated in the facts, and a screen's own texts are read with
`text(key)`. A text only the phone interface has gets a key under `native.phone.` in
`engine/crates/styk-core/messages/en.json` (the native front ends' additions to the catalogue, docs/LOCALIZATION.md);
`strings.xml` holds only the app's name.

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
What a screenshot cannot show: the stage's overlays (joint handles, origins, onion skins: the CPU picture is the frame
alone), what moves (animations show their first frame), and the system's own windows (the file pickers).

**Level 3.** `createAndroidComposeRule<MainActivity>()` runs the app on the phone. Helpers (`Phone.kt`): `rule.core()`,
`rule.onStage { down(…); moveTo(…); up() }` (real multi-touch injected in the app's process by the Compose test rule, never
`adb shell input`), `rule.stagePixels()` (the surface as the system shows it, `PixelCopy`), `rule.findJoint()`,
`rule.timeFrames(what) { … }` (the window's frame metrics during a gesture: count, median, 95th percentile, frames over the
refresh, logged as `StykMeasure` lines that the script prints), `rule.shot(name)` (the whole screen, kept in the app's
storage and taken back to `android/app/build/device-shots-N/`). The stage carries the test tag `stage`, the frames strip
`frames-strip`.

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

- The stage's pasteboard (the ground around the artboard) is one dark grey in both themes: the light theme needs its own.
- The core's CPU picture is the frame without the stage's overlays (joint handles, origins): screenshots and the JVM tests
  cannot see them.
- A notice carries no action (the mockup's "Deleted frame 3 · Undo").
- The workspace switch has no message (Draw and Build are their task's).
- The library's main-thread guard (`Threads.isMainThread`) is internal, so a JVM test of another module replaces it by
  reflection (`TestCore`).
