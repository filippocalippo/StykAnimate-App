# Stick Nodes import in StykAnimate

Implemented and verified on 10 September 2026. The importer converts supported
Stick Nodes assets into editable native StykAnimate documents and movie clips.
It does not promise identical output from every Stick Nodes version or reproduce
all of the original application's procedural behavior.

## Opening files

Use Open, drag a file onto the workspace, or use the desktop Open dialog.

| File | Result |
| --- | --- |
| `.nodes` | Inserts an editable figure into the current scene. |
| `.nodemc` | Inserts one native movie-clip container with a shared editable timeline. |
| `.stknds` | Opens a complete project, including its figure library, movie clips, stored poses, sprites, text, backgrounds and camera keys. |
| `.zip` | Lists supported assets in the archive; selecting an entry imports it using the same path. |

Select a clip and use **Edit movieclip** to edit its contents. **Done** returns to
the parent scene. Clip instances use the existing StykAnimate playback engine,
including independent source FPS, saved frame offsets, single-frame, hold and
loop playback. Editing a definition updates its instances; the importer does not
expand every instance into a separate copy of its animation.

Save projects as `.styk`, reusable figures as `.stkz`, and movie clips as
`.stykmov` (the existing `.stkz` container also retains clips). These formats
preserve import metadata and shape extensions. Importing never overwrites the
source Stick Nodes file. PIV/STK export rejects imported shape/sprite extensions
that those formats cannot represent, instead of silently changing their artwork.
The extensions render through the shared GPU, Canvas and SVG geometry path.

## Supported layouts and differences

The inspected full-project loader covers version/build **431/117**, and
additional real-corpus profiles for figures and movie clips extend through
**434/121**. These are evidence boundaries, not import cutoffs.

**Untested versions and profile combinations are attempted automatically**, using
the existing version-based field rules. Future files that retain the known
structure can therefore import, including raw/compressed figures, movie clips,
full projects, ZIP entries and independently versioned embedded figures. The
original version/build and source SHA-256 remain intact. Import notes identify
best-effort decoding, and `_styk.sticknodes.layoutGuesses` records each untested
profile and the assumption used. Inserted assets preserve these notes too.

An unfamiliar version number alone does not reject a file. The attempt can still
fail if its records no longer fit the reader: exact end-of-file consumption,
valid references, finite numbers, checksums and resource budgets are still
required. Even a structurally valid guess may have different visual or behavioral
semantics, so review the imported result. This is not universal compatibility.

Stored figure geometry, per-pose styles, ordering, sprites, delays, available
tween settings, source FPS and clip cursors are converted. Source IDs become
native editable handles. Basic movement, pose edits, duplication, deletion,
Set Origin, undo/redo and editing inside clips use native editor operations.
Custom shape metadata follows physical handles when topology changes.

Import notes explicitly identify remaining differences:

- Smart stretch, floaty motion, locks/connectors and other native solvers retain
  their stored poses; their procedural dynamics are not recreated.
- Blur, glow, motion blur, pixelation and other effects can differ. Source effect
  settings are recorded for future support.
- Sprite corner distortion is retained as metadata; rendering uses the affine
  sprite transform, including separate X/Y scale, flips and pivot.
- Text is editable using bundled Noto Sans outlines. Font metrics may differ;
  missing glyphs use `?`, with original text retained in metadata.
- Audio names are preserved as external references. Audio files are not supplied
  by the project container and must be added separately.
- Camera wobble/tracking and repeat-loop control flow are not simulated.
- Attachments with matching joint positions become native joins. Offset joins
  retain stored poses and source join metadata, with a note to reattach them for
  new authored attachment motion.
- Embedded legacy bitmap backgrounds are retained. Native background fitting
  can differ from the original fit settings, which remain in metadata.

The converted document carries source profile, filename, SHA-256, project
settings and warnings under `_styk.sticknodes`. Inserted standalone assets carry
the same provenance under `_styk.sticknodesImport`. Keep the original source
file when exact native behavior or future reconversion matters.

## Integration and resource behavior

`src/import-worker.mjs` routes the four extensions into
`src/sticknodes/adapter.mjs`, which decodes them with the engine's Stick Nodes
decoder (below), compiled into the codec module the import worker already loads
for StykAnimate's own files (`styk-codec-wasm`, the instance it shares with
`src/native-file-codec.mjs`). It uses the existing ImportClient request protocol,
progress reporting and acknowledged document chunks. The decode is one call in
the worker, never on the interface thread; a cancel message cannot reach it
while it runs, so the import client gives each request a shared flag (on the
cross-origin isolated desktop app and web build) that the decoder polls between
steps. In a browser without isolation a cancelled decode runs to its end and its
result is dropped. The module returns the document's JSON; texts are the one
thing it asks the worker for, whose figures the text tool's compiler makes from
the bundled Noto Sans (loaded the first time a text needs it, after which that
decode runs again). Definitions, PNG assets and clip timelines are shared. Shape
metadata contains active fields only, and per-pose overrides are sparse.

The adapter returns the existing `{kind, document, warnings, timings}` contract:
`stkz` for figure insertion, `stykmov` for movie-clip insertion, `styk` for project loading, and
`sticknodes-archive` for archive selection. Native file dialogs, drag/drop,
desktop file opening, recent files and packaged extension associations are wired.
Packaged resources already include `src/**/*` and the engine's modules, so no new
runtime dependency or network service is required for Stick Nodes decoding.

Decoder limits include 256 MiB project input, 512 MiB expanded project payload,
20,000 assets, 100,000 frames, one million instances, five million poses and
64 million pixels per image. ZIPs have a separate 64 MiB expanded budget.
The application file-open boundary additionally limits non-native files to
128 MiB. These are rejection ceilings, not a promise that documents near the limits fit
comfortably in memory. Native editor validation imposes additional constraints.
Very large imports and native save/reopen still take time and substantial memory.
`timings.document_bytes` is a transport-size estimate, not a measured JSON size.

## Verification evidence

The initial integration regression suite passed **1,256/1,256 tests**, including
11 new integration tests. The syntax check passed for all 576 JavaScript files.

The private corpus audit converted **626/626 real files**: 547 figures, 74 movie
clips and 5 full projects. Every result passed recursive native document
validation and geometry checks for all root and direct clip keys. An independent
source-layout comparison checked **259,624 joints**, with a maximum discrepancy
of **0.006736 pixels**. This is geometry evidence, not a native pixel-perfect
render comparison or a guarantee for unseen files.

Browser checks invoked the production file-import API with real File objects,
used the actual import/export workers and native backend codec, and verified
figure edits, undo/redo, clip editing, timeline playback, ZIP entry selection,
SVG export, `.styk` save/reopen and imported clip `.stykmov` export/reopen. The full-project screenshot and clip controls
were inspected. The operating-system file picker and a freshly packaged Electron
installer were not exercised in this run; their filters and dispatch paths were
checked in code and relevant existing tests.

The largest tested project opened with **1,503 native definitions, including 116
movie clips**, and saved/reopened as a **35,166,594-byte `.styk`** with all those
definitions and clips retained. Imports measured approximately 30–48 seconds
in earlier browser runs; one run overlapped the corpus audit. The sparse metadata
optimization reduced transport from 1,176 to 701 chunks. This is a reduction in
transferred document data, not a controlled claim about overall import speed.
The final optimized run without a concurrent test suite took **39.36 seconds**
(33.83 seconds decoding and 2.32 seconds chunk transfer; 705 chunks). A 50 ms
browser timer continued throughout, with a maximum observed delay of 427 ms.
This is a single-machine responsiveness observation, not a frame-rate guarantee.

Reproducible integration checks ship in `tests/sticknodes-import.test.mjs` and
`tests/sticknodes-synthetic.json`, and run through the engine's decoder. They cover conversion, rejection/cancellation,
transport, native normalization, clips, sprites/text, shape rendering, SVG,
topology edits and legacy backgrounds. The synthetic fixtures exercise format
branches and do not replace real-file evidence.

The best-effort extension adds tests for unfamiliar version/build headers in raw
and compressed figures, full projects and movie clips, plus unknown embedded
figure versions inside known projects. Those tests check retained provenance and
unchanged geometry for compatible bodies, and rejection of genuinely malformed
counts, references, node types, truncated data and unexplained trailing bytes.
The future-version cases are synthetic relabelings, not native future exports.
After this change, all **1,262 application tests** passed, including the 15
integration tests, and the **626-file real corpus** passed the conversion and
geometry audit again with the same maximum joint discrepancy.

Run from this application directory:

```powershell
node --test tests/sticknodes-import.test.mjs tests/movieclips.test.mjs
node --test tests/*.test.mjs
node scripts/check.mjs
```

The private corpus audit and browser harnesses remain in the separate
`sticknodes-project-lab` workspace. Original application binaries, decompiled
sources and downloaded creative assets are not shipped in this integration.
The decoder's upstream MIT notices are in
`engine/crates/styk-sticknodes/THIRD_PARTY_NOTICES.md`.

## The Rust decoder

The decoder is the engine crate `engine/crates/styk-sticknodes`: the desktop app
and the web build run it in the codec module, and a build without JavaScript (the
Android app) calls it directly. It replaced the JavaScript decoder
(`src/sticknodes/decoder/`, removed) after giving, for every file, what that
decoder gave: the same document JSON byte for
byte, the same warnings, and the same refusals with the same messages (the figure
and archive readers keep their Italian messages, the project reader its English
ones).

- **Entry point.** `styk_sticknodes::import(bytes, filename, Options { entry,
  text, cancelled, progress })` returns `Imported::Document { kind, filename,
  document, warnings, document_bytes }` (`kind` is `stkz`, `stykmov` or `styk`,
  as above), `Imported::Archive { filename, entries }` for a ZIP without an
  `entry`, or a `Refusal` (`Decode` with code, message, offset and path; a
  catalogue `Message`; another JavaScript `Error`; or `Cancelled`). It is bytes in,
  a result out: no files, threads or clocks. `cancelled` is asked between steps.
- **Modules.** They follow the JavaScript's: `nodes` (`parseNodes`), `container`
  (`unwrapContainer`, `decodeFile`), `archive`, `binary` and `layout`
  (`project-layout.mjs`), `project` (`project.mjs`), `geometry` (`layoutFigure`),
  `png` and `adapter` (with the picture and movie-clip definitions of
  `media-authoring.mjs` and `movieclips.mjs`). What only the SVG preview used
  (`renderSVG`, curve sample points) is not ported.
- **Exact numbers.** Geometry uses `styk-math` for `Math.cos`, `sin`, `atan2` and
  `hypot`, in the JavaScript's operation order; numbers and key order are written by
  `styk_doc::json`.
- **Pictures.** Sprite pixels and legacy backgrounds become PNGs compressed as
  `CompressionStream('deflate')` compresses them in Node, Chrome and Electron. Their
  zlib is Chromium's fork, which hashes four bytes with a multiply where canonical
  zlib rolls a hash of three, so it writes different bytes for most pictures;
  `styk_zlib::compress_chromium` reproduces it. Inflating (containers, ZIP entries)
  reports zlib's own messages and Node's `unexpected end of file` and `Cannot create
  a Buffer larger than N bytes`, at the points Node reports them.
- **Text.** Texts become figures of vector outlines compiled from the bundled Noto
  Sans. The crate holds no font and no compiler: the caller passes a `TextFigures`
  (`has_glyph`, and the figure `createTextFigure` makes), which on Android is the
  application core's port of `src/text-authoring.mjs`. `PlaceholderText` stands in
  for tools. A text whose fiftieth UTF-16 unit is the first half of a surrogate pair
  gets U+FFFD in its name, because the document tree cannot hold half a pair (the
  engine reads the JavaScript's JSON the same way).
- **Limits.** The JavaScript's: 32 MiB figures and archives, 256 MiB projects,
  64 MiB expanded figures and archives, 512 MiB expanded projects, 20,000 assets,
  100,000 frames, one million instances, five million poses, 64 million pixels per
  picture. Counts and sizes are checked before memory is spent on them, and
  inflating never holds more than the limit and one 16 KiB chunk.

`styk sticknodes <file> [--entry N] [--out <document.json>]` (the engine's `styk`
tool) imports a file as the app does and prints the document, for checking a file
someone reports; texts are placeholders there.

### Fixtures

`engine/crates/styk-sticknodes/tests/fixtures/` holds what `main`'s JavaScript
importer returned (commit 6ae56bdb, Node v24.11.0) for every input the JavaScript
tests use, with their relabellings, wrappings and damage, plus archives, byte
orders, wrappers and hostile files: 72 files, recorded once by a script kept
outside the repository and frozen since. `cargo test -p styk-sticknodes` decodes
each and compares the document, the archive listing or the refusal byte for byte.
It also compares the inflate wrapper with 879 recorded Node answers for damaged,
cut, padded and multi-member streams, checks that hostile files are refused before
memory is spent on them (with a counting allocator), and, when
`STYK_STICKNODES_CORPUS` names a folder of real files (the private
`sticknodes-project-lab` corpus), that each of them imports; without it that test
says so and skips. The recorded text figures stand in for the text compiler,
whose own tests are the core's.

### The switch (14 November 2026)

The app replaced the JavaScript decoder with this one once the two gave the same
results. Through the switched importer (the codec module and the app's own text
compiler) all 72 recorded files still give the recorded results, and a 3000-frame
project built from the synthetic one gives main's document byte for byte. In the
desktop app that project opened in 10.9 s before and in 3.3 s after (median of
three fresh launches each, on one machine). The codec module grew by 337 KB
(about 115 KB compressed); it is loaded by the import worker when a file is
imported, not when the app starts.

Pictures are the same bytes as before: Chrome's and Electron's
`CompressionStream`, which the JavaScript importer used, write what Node writes
for every size tested (`styk-zlib`'s `tests/chromium.rs`), and the browser test
`tests/sticknodes-import.browser.mjs` and the desktop smoke
`npm run test:native-formats` check each imported picture against the browser's
own compressor and against the file's pixels. The pictures carry no colour profile
and their alpha is not premultiplied, so no browser decoding enters the import.
`tests/sticknodes-import.test.mjs` cancels an import of the 3000-frame project
halfway on a thread of its own and checks that it stops within tens of
milliseconds and gives no document.
