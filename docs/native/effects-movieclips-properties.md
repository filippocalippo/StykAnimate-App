# Effects, movieclips and Properties in the core

What a front end with no JavaScript (the Android app) has of three areas of today's desktop app, and how its screens reach
it. The desktop and browser app keep their own JavaScript for these screens; the core does what that JavaScript does, with
the same results, messages and undo steps.

## Effect lanes (`styk-core/src/timeline/effects.rs`)

Today's `src/vfx-clip-timeline.mjs`. Every effect clip is a block under the row of what it is on: a figure's clips under
the figure's layer, the scene's under the Scene row. Clips of one row that overlap stack in lanes, packed as
`appendVfxRows` packs them (by first frame, each in the first lane it fits after). `Filter::All` shows every layer's
effects (the phone's timeline); `Filter::Target` only those of what the effects panel is on (today's desktop).

`Core::effect_lanes()` is the model: per clip its frames, offset, fades, the particles' tail after its end
(`clip_tail`), a beam's charge-up and the scene frames of its keys (only its visible channels). It is made again when the
document, its revision, the filter, the panel's target, the choice or a held drag changes, never per frame.

The front end reports presses in frames (`Event::Press`: the lane, the frame under the finger, how many frames a finger's
tolerance spans at its zoom, whether the press is on the key strip or on a fade handle it drew for the chosen clip). The
core picks as `pickClip`, `trimEdge` and `pickKey` do. A drag changes nothing until it is released (the model shows
its preview); the release is one session call, one undo step:

| Part pressed | Drag | Release |
| --- | --- | --- |
| The block | moves it, never before frame 0 | `setVfxClip({start})` |
| Its first frame | trims the start, the end stays, at least one frame | `trimVfxClipStart(start)` |
| Its end | longer or shorter, at least one frame | `setVfxClip({duration})` |
| A fade handle | the fade, inside the clip | `setVfxClip({fadeIn})` or `{fadeOut}` |
| A key (key strip) | every visible channel's key there | `moveVfxClipKeys`; the playhead goes to it |

A press beside the clips moves the playhead. Choosing a clip selects its figure, turns the effects panel to it (the scene,
the figure or its connected group) and opens its values there once the panel projects them (`Panel::adopt`). Delete takes
the chosen key, else the chosen clip. Copy, duplicate, paste, turn off and delete run the effects panel's own recipes on
the clip (`Panel::clip_command`): the same calls, the same randomness for new ids, whatever the panel shows.

## The Effects tab (`styk-core/src/vfx/panel/overview.rs`)

`Panel::overview()`: every clip of the document grouped by where it is, the picture's first (always, so a screen can
offer Add to the picture), then each layer's in the layer list's order, each clip with its name, glyph, category, what it is
on (a figure, a figure's joint, the scene), whether it is on, its frames and whether it can move up or down among the
clips of what it is on. Effects kept in a frame's old effect stack (files from before effect clips) are the effects panel's
alone; they are not timed and have no lane.

## Movieclips (`styk-core/src/movieclips.rs`, `Owner::Movieclip`)

Today's `src/movieclip-ui.mjs`.

- `movieclip-new`, `movieclip-create`, `movieclip-range` open the dialog (`Core::movieclips().dialog()`) with today's
  defaults: the name "<selected figure> clip" or "Movieclip" (at most 120 characters), the selected figures when there are
  any, Replace on, and for a range the frames chosen on the timeline or the frame on show. Create is offered only with a
  name and frames in order inside the animation; a document changed under the open dialog is refused with today's
  message, and the engine's refusals stay in the dialog. New movieclip enters the empty one at once.
- `movieclip-extend` adds the selected movieclip to its count of next keyframes ("Next keys", a Properties field kept by
  the panel as today's `inspectorState`); its message (added, already present, none later) shows in Extend until the
  frame, the selection or the document changes.
- `movieclip-break`, `movieclip-bake` and `movieclip-extend` run on the session's worker (the session refuses them on the
  interface thread), one job and one undo step each; a refusal is told when the job ends.
- `movieclip-export` is `export-stykmov` (the export's owner answers it). Edit, Done and Cancel are the routing table's
  `movieclip` claim; `Core::movieclip_path()` names the movieclips the stage is inside.
- Properties of a movieclip rename the movieclip itself (`renameMovieclip`) and show its frame, the scene's frame and its
  length, as today.

## Properties (`styk-core/src/inspector/`)

- **Branch-wide width and opacity.** In Build with the whole-branch aid on (one part chosen), or with several parts chosen
  together, a width, opacity or second-colour opacity edit is one animation edit of every part it names (and, for the
  opacity of one chosen part, the fills its parts enclose): today's `branchOpacityPlan` and `branchAnimation`.
- **Open sections are remembered** in today's `inspectorSections` setting (its view section), per kind, and taken back
  when the settings load.
- **The Background dialog** (`background-style`, `Owner::Properties`, `Panel::background()`): White and the document's
  backgrounds with a search, Use selected, Rename and Apply fill, one undo step each over Edit together's frames; a document
  changed under it is refused with today's message (its own rename keeps it usable).
- The buttons Properties shows have owners, except those of other areas still landing: Edit text (the text tool), Import
  background (imports) and the camera's Guides, Fit view and Match previous and next (the camera).

## The Kotlin API

Three parts of the binding (`engine/crates/styk-android/src/schema/`), their documentation comments the screens' brief:

| Part | Block | What crosses | What a screen sends |
| --- | --- | --- | --- |
| `selection` | 4 | the Properties panel: every row with its options, buttons, unit and limits, the sections' title buttons and switch | `EditProperty` (numbers, switches, choices, texts), `ToggleSection` |
| `effects` | 19 | the lanes under the rows of the timeline's window, cut to its frames; the Effects tab's groups; the chosen effect's values; the Add sheet's catalogue | `EffectPress`, `EffectDrag`, `EffectRelease`, `EffectCancel`, `EffectChoose`, `EffectRun`, `EffectEdit`, `EffectCatalogue`, `EffectAdd`… |
| `properties` | 24 | movieclips and what Properties adds: the movieclip dialog and the scope path; the Properties header's rename and scope line; the Background dialog | the movieclip dialog's fields, `MovieclipCreate`, `MovieclipDialogCancel` (it opens with the registry's `movieclip-*` commands); `PressButton`, `SwitchSection`, `RenameTarget`, the `Background…` messages |

`android/styk/src/test/kotlin/com/stykanimate/engine/EffectsTest.kt` drives each of them on this computer's JVM.
