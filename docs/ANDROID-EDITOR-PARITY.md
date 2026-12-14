# Android editor: workflows, evidence and limits

This is a map of editing workflows, **not** a claim of desktop equivalence. The native app uses the project's Rust editor and document history. Compose renders projected controls and sends commands; it does not maintain a second editable copy of a project. For setup see [Android](ANDROID.md), for test layers [Android interface](ANDROID-INTERFACE.md), and for desktop save/open/export checks [Android verification](ANDROID-VERIFICATION.md).

## Start with the packaged sample

1. **Animate → Panels → Properties.** Tap a value for a keypad, or scrub it horizontally. A vertical swipe scrolls. A successful adjustment is one edit; Undo should restore the original figure. Open Fill, drag on the saturation/brightness plane and release. A cancelled drag does not change the document. For a precise colour, choose the sliders or enter hex. **Pick a color from the canvas** temporarily hides the chrome; tap a point on the live frame. Done returns to the picker. Undo restores the previous colour.
2. **Panels → Camera.** Opening the tab alone does not silently replace the figure selection. Choose Transform or Motion to select the Camera track. Expand Preview, switch the composition grid on, choose a move and adjust its duration. Undo first restores the duration, then removes the move. The preview is the camera's view, not a rescaled screenshot of the editor.
3. **Build → Structure.** Select a part to edit its joint. In Build, use Split and Undo, or copy its appearance and choose another part. The Whole branch switch sets edit scope; Select branch marks the branch in Structure. The additive selection control selects individual parts. Done asks whether to update the original or add a new figure; Keep editing and Discard are separate choices.
4. **Draw.** Make a stroke, open the Select tool and select the pixels. Copy → Paste creates floating ink. Drag on the stage or use the numeric transform controls, then Apply. Undo should remove the paste, not the original ink. A cancelled contact or a selection gesture must not create an empty drawing layer.
5. **Panels → Library.** Store the selection in the private library, then return to the stage. Adding an asset is not an edit to the current project. To remove an item, select it and confirm. To recover it, open the trash folder, select the item and tap Restore. It returns to the library root with a numbered suffix when another asset has the same name.
6. **Panels → Effects** targets either the selected figure(s) or the entire scene. After adding an effect, edit it and check undo separately from the library.

## What is exercised

| Workflow | Native functionality surfaced | Evidence and remaining checks |
| --- | --- | --- |
| Properties | Grouped inspector rows, exact values, toggles, choices, gradients, HSV plane, frame eyedropper and project/clip prompts. Layout grouping retains the engine's original row indices. | `PanelEditTest` verifies an exact transform edit and undo, a 2× density sample and stale colour-picker rejection. `PickerHsvTest` checks hue retention and RGB conversion. `PanelFlowTest` cancels background and movieclip previews without dirtying the scene. The full range of custom rig and nested clip documents still needs device coverage. |
| Build | Joint move/rotate, line, chain, circle, polygon, pan; snapping, aids, rig pick/test, paged tree, reparenting, fold, segment/branch actions and exit confirmation. | `PanelFlowTest` verifies that leaving an empty Build session is not an edit. `BuildPanelTest` covers command gates, split → undo, appearance, rename, keep editing → commit → undo, branch highlighting and paging. The selection metadata for a branch remains distinct from additive selection. Test final large-rig handling and complex connected picks on a phone. |
| Draw | Brush/eraser presets, colours, shape and fill, mask creation/combination, fill/delete, masked filters, copy/cut/paste, transform, flips and interpolation. The native worker owns masks, full-resolution pixels and edits. | `pixel_selection` in the Android Rust tests covers tool/sample ordering, cancelled ink/shape/fill, unrelated contacts, stale masks and an undoable floating clipboard. `drawing::pixels` in the core exercises cross-tile edits, colour selection, filled shapes, sparse previews, filtered pixels and resource limits. A simulated pen is not a physical stylus. |
| Effects | Search effects and presets; choose a figure or scene; edit fields and keys, enable, duplicate, order, copy/paste and remove. | `PanelFlowTest` adds an actual scene effect and undoes it. `PanelEditTest` checks that closing a pending catalogue cannot reopen it. Exhaustive preset-by-preset and export equivalence are not established by these checks. |
| Layers | Paged timeline rows; select, show/hide, lock/unlock, create, rename, duplicate, colour, move, remove, folders and fold. Protected scene/camera rows have fewer actions. Draw highlights only its active cel; returning to Animate restores range highlighting. | `PanelFlowTest` creates and renames a drawing layer, undoes and redoes. `PanelValuesTest` guards protected rows, stale pages, numeric inputs, scroll direction and colour validation. Folder operations use what the shared timeline supports, not a new group editor. |
| Camera | Direct track selection, Transform, six Motion presets, clip controls, live preview and composition grid. | `CameraPanelTest` verifies that moving the camera changes both preview token and pixels, closing releases access, and a motion clip and its duration undo separately. `PanelShots` renders phone upright/side and tablet previews. |
| Library | App-private figure/movieclip storage, search/filter, breadcrumbs, folders, thumbnails, recycle and non-replacing restore. | `PanelEditTest` creates a private folder, stores a selection and reads only live, correctly typed thumbnails. `PanelFlowTest` checks closing the panel drops the listing. `PrivateLibraryTest` exercises cancellation, duplicate-name recovery, preserved thumbnails, reserved paths, and an ordinary folder with the same translated name as the system bin. This is not a hosted community gallery or classroom sync. |

## Latency and correctness boundaries

- Drawing input is ordered with tool changes. A revoked mobile contact discards its samples, unlike ordinary desktop capture loss. Pixel operations target a specific document, layer, tick, revision and selection token. The projected transform is a ghost over the unchanged source until Apply, not a live replacement of all pixels underneath it.
- Pixel copy is internal to the app, not Android's global clipboard. Its captured tiles are capped at 32 MiB. The visible preview is downsampled to at most 256 pixels per side. The graphic used for preview is **not** used to save or apply the edit.
- The panel requests 12 library items per page. Closing the page turns off its thumbnail demand. Camera preview requests a 384-pixel width while open; the worker bounds the longer edge to 512. The preview reader validates kind, identity, dimensions and byte length. PNG decoding or full scene pixels are not sent in the normal control stream.
- The app-private bin is identified by the storage service, not by comparing translated labels. Android file creation flushes the temporary file and commits without replacing a pre-existing name. The Android no-replace kernel primitive was exercised on API 26 and 36 emulators. If a filesystem refuses both atomic no-replace and the hard-link fallback, the operation must report failure rather than overwrite artwork. No system trash or permanent delete is invoked from the mobile bin.
- Availability is not inferred from a button label. Build commands must be supported by the native handler and still pass mode/selection requirements. Unsupported commands such as attaching a sprite as a new Build segment are not offered as working edits.
- Both monitor and mask rendering are bounded previews. A green host test does not certify playback latency, very large documents, GPU driver variations or stylus behaviour on ARM hardware.

## Reproduce

From the repository root, with the prerequisites in [Android](ANDROID.md):

```sh
npm run android:jvm
npm run android:ui-test -- --tests 'com.stykanimate.app.panels.*'
npm run android:shots
npm run android:app-test -- --serial SERIAL --tests com.stykanimate.app.panels.EditorPanelsTouchTest
```

Use a dedicated emulator with an empty test profile for the last command, not a personal device. `EditorPanelsTouchTest` drives the packaged sample through the visible UI: private asset → camera motion and grid → drawing → floating paste → history; colour plane → sample the stage → undo; and Build branch → split → undo → effect → undo. A test skipped because its desktop JNI library is missing is **not** a pass. Inspect the PNGs in `android/app/build/shots/` and the test XML as well as Gradle's exit status.

From `engine/` for the focused host checks:

```sh
cargo test -p styk-android --lib --features jni pixel_selection
cargo test -p styk-core --lib --features engine drawing::
cargo test -p styk-core --lib --features engine command_states
cargo test -p styk-platform --lib library_write_tests
```

## Validation status

- Host Android Rust: the four pressure/selection workflows passed in the 58-test host suite. The platform file-writing checks passed all three non-destructive tests, including no-replace and temporary-file cleanup. The machine’s real Recycle Bin test is ignored by design.
- Desktop JVM: 28 editor tests passed without skips, including two Build tests, two camera tests, two private library tests and two picker mathematics tests. The Draw highlight follows the active layer independently of stale Animate selections.
- Layout: 191/191 app-wide captures passed a nonblank-image scan. Inspected upright and landscape phone previews, the layer inspector, tablet effects, the colour plane and the fullscreen eyedropper. This guard catches blank captures, not all rendering defects.
- Emulator: the packaged sample completed private-library add, camera motion and grid, drawing and floating paste, including undo, on the Android x86_64 emulator. The colour picker also passed touch-based cancel and scene sampling. Temporary file collision/restore was checked on both API 26 and 36. See the [preview matrix](ANDROID-PORT.md) for limitations.
- Not verified by this matrix: physical stylus feel and palm rejection, on-device ARM64 GPU performance, vendor storage compatibility across supported OS versions and exhaustive desktop project parity.
