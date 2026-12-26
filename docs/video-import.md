# Reference video import (rotoscoping footage)

Issues #59 and #30 ask for importing MP4/WebM as reference footage a person can
trace or rotoscope against, with the footage synced to the animation timeline.
This document is the concrete design a future implementer works from. It bases
every decision on how the codebase works today (the Rust engine owns the
document, the desktop's bundled FFmpeg does audio/video work, the browser uses
WebCodecs) and does **not** introduce a new architecture.

This is a large feature. The phased plan at the end scopes phase 1 to a
reference-only layer that adds no new import pipeline and no animation coupling.
Only that phase is a candidate for a small first step.

## What this is (and is not)

Reference video is a **drawing aid**, like a camera-monitor ghost or an onion
skin, not a rendered scene element. A person places a video under their stick
figures and traces over it. This deliberately avoids the very large design of a
true "video layer" that renders in export: reference footage is for the editor
only and never appears in a rendered animation or an export. Whether it may later
become exportable is an open decision for the owner (see "Open decisions").

Two distinct models are worth keeping apart, and this design chooses the first:

1. **Background-track reference** — footage lives at document scope, one active
   clip, optionally with a per-frame start/sync offset. This is the natural
   analog of the existing scene `backgrounds` table and the scene track.
2. **Per-layer video figure** — footage is a figure on a layer, with presence,
   transforms, and movieclip-like timing. Much richer, much more invasive.

Phase 1 is model 1. Model 2 can reuse the same decode/cache core later.

## How a video is represented in the document

The document is owned by the engine (`styk-doc` store; the interface holds only a
read view). Reference-video state must live in a **native file field** that
survives open and save exactly as audio state does: `_styk.video` at document
scope, following the pattern of `_styk.audio` (docs/AUDIO.md) and the movieclip
`_styk.movieclip` figure field (docs/movieclips.md).

```js
// report._styk.video, version 1
{
  version: 1,
  assets: {
    "vid-<uuid>": {
      id: "vid-<uuid>",
      name: "walk-cycle.mp4",
      mimeType: "video/mp4",
      width: 1920, height: 1080,
      duration: 4.5,            // seconds
      sourceFps: 25.0,          // the clip's native frame rate (nominal)
      size: 123456,             // original bytes length
      chunks: [ { data_base64: "…" }, … ]   // original file bytes, 192 KiB chunks
    }
  },
  clips: {
    "clip-<uuid>": {
      id: "clip-<uuid>",
      assetId: "vid-…",
      // alignment to the animation timeline, in animation seconds
      start: 0.0,               // where the clip's media time 0 lands on the animation timeline
      enabled: true,
      opacity: 1.0,             // 0..1 drawing-aid fade
      // playback style; defaults match scene
      loop: true, offset: 0.0,
      // fitted placement in scene coordinates (the footage fills the scene by default)
      view: { x: 0, y: 0, scale: 1, angle: 0 }   // deferred to a later phase if needed
    }
  },
  activeClipId: "clip-<uuid>"
}
```

This mirrors `_styk.audio` exactly: an `assets` map keyed by a stable id, each
asset carrying its original file bytes in `data_base64` chunks (AUDIO.md uses
192 KiB base64 chunks; native container v2 already stores such fields in its
existing binary sections). Original bytes are embedded so the project is
portable and never depends on an external file — the same rule AUDIO.md states:
"Audio is portable inside `.styk`; external source files are not needed after
import."

**Validation.** A new `src/video-model.mjs` validates version-1 video state the
way `src/audio-model.mjs` validates audio, yielding during cooperative load. It
checks asset ids, chunk base64, the decoded byte length, dimension/duration
bounds, and clip references. The engine's Rust loader (`styk-eval::load`) reads
the field into a typed view for the stage and the interface; unknown/extra
fields inside `_styk.video` survive open and save unchanged (see "Old files
open" below).

## How the footage is decoded

Two platform paths, both **bounded and local** — nothing is uploaded, matching
the existing audio/video services' "projects are processed on the person's
machine" rule (AGENTS.md).

### Desktop: the bundled FFmpeg, via a new decode service

The desktop already ships a bounded FFmpeg build at
`build/video-encoder/…/ffmpeg` and already runs two token-based services through
it: `desktop/audio-service.cjs` (decode compressed audio to a PCM WAV) and
`desktop/video-export-service.cjs` (encode PNGs to video). A reference-video
decoder is the mirror image of audio-service.cjs: a new `desktop/video-import-service.cjs`
that

- accepts the source file in acknowledged 256 KiB chunks (`MAX_CHUNK = 256*1024`),
  like `begin`/`write` in `desktop/audio-service.cjs`;
- runs FFmpeg to **demux and decode a selected frame (or a bounded frame range)
  to a still image** on demand, using seek by input timestamp so a project does
  not decode the whole clip;
- returns the decoded frame (e.g. an RGBA `ImageBitmap`-ready buffer) in bounded
  chunks, or a sequence of frames for a range.

The service owns a temporary directory per job, bounds input (32 MiB like audio),
bounds decode duration (e.g. `-t` cap), restricts demuxers/protocols, and removes
temp files on success or failure — the exact contract `audio-service.cjs`
documents. The isolated preload (`desktop/preload.cjs`) exposes token-based
methods only (`styk:video-import-begin`, `…-write`, `…-seek-frame`, `…-finish`,
`…-cancel`), never file paths or arbitrary commands, exactly as the audio and
video-export channels are exposed today.

Because FFmpeg seeks by media timestamp, the source clip is re-scanned per
seek; for interactive scrubbing the engine-side frame cache (below) is what
makes this cheap. WebM and MP4 are both supported where the bundled build can
demux/decode them, mirroring the export side (`video-export-service.cjs` accepts
`webm`/`mp4`/`avi`/`wmv` muxers).

### Browser: WebCodecs `VideoDecoder`

The browser build uses WebCodecs on both sides of export today
(`src/video-export.mjs` uses `VideoEncoder`/`VideoFrame`; `src/audio-encode.mjs`
uses `AudioEncoder`/`AudioData`; `docs/WEB.md` lists WebCodecs VP8/VP9/H.264
output). Decoding uses `VideoDecoder`:

- `new Blob([bytes]).stream()` → `VideoDecoder.decode` a bounded window of
  `EncodedVideoChunk`s → `VideoFrame` → `ImageBitmap` via `createImageBitmap`.
- The same `ImageBitmap`/`VideoFrame` → pixel path the export worker already
  uses for stills, so the interface and the stage can both show a frame.

WebCodecs is widely available in Chromium/Firefox/Safari; the build already
gates export features on it (`src/video-export.mjs` throws when
`VideoEncoder`/`VideoFrame` are undefined, and similarly `src/audio-encode.mjs`
for `AudioEncoder`/`AudioData`). If a browser lacks `VideoDecoder` or refuses a
codec, the feature reports an explicit unsupported reason (as `getExportCapabilities`
reports `reason`) rather than failing silently.

## Seeking and frame decoding (shared core)

Regardless of platform, the **stage draws the reference frame from the engine's
frame cache**, the same way it draws onion skins and ghosts. The engine already
keeps a bounded frame cache with generation/epoch invalidation
(`styk-engine` frame scheduler, docs/engine/threading.md: "a frame drawn while
some picture it shows is still on its way is drawn again once it can be shown").
Reference-video frames are cached as `Engine::spawn_idle` or worker jobs that
decode a needed media time and store the resulting pixels, keyed by the
document generation so any edit drops stale footage.

The mapping from an **animation tick to a media time** is pure arithmetic in the
interface and the engine:

```
mediaSeconds = (tick / animationFps) - clip.start
mediaTime    = clip.offset + (loop ? wrap(mediaSeconds, asset.duration) : clamp(mediaSeconds, 0, asset.duration))
```

This is identical in spirit to how movieclip clocks map source frames to scene
frames (docs/movieclips.md: "Held exposures advance the internal animation on
every output frame … Source duration determines looping"). Fractional ticks are
already supported (`FrameData::tick` is `f64`, docs/engine/threading.md), so a
media time is `f64` seconds; the platform decoder seeks to the nearest real
video frame at that time.

## Timeline synchronization

- **Source FPS vs scene FPS.** The clip reports its own nominal `sourceFps`. The
  animation's FPS comes from `report.frame_delay_ms` / `report.fps`
  (`audioFps` in `audio-model.mjs` shows the idiom). Alignment is in **seconds**
  (the same decision AUDIO.md makes: "Times are seconds, never frame indices"),
  so a change to scene FPS does not desync the footage. The per-frame mapping
  above turns animation seconds back into media frames.
- **Sync offset.** `clip.start` places the footage's first frame on the
  animation timeline. Because everything is in seconds, a user typing "start at
  scene frame 24" at 24 fps just sets `start = 24/24`. This makes the animation
  timeline and the video timeline agree by construction and avoids a second
  "video timeline" concept.
- **Playback.** During transport playback, the engine requests the reference
  frame for each prepared tick exactly as it prepares onion skins/ghosts; the
  stage composites it under the scene. Scrubbing (docs/TIMELINE.md) shows the
  newest ready frame; the frame cache's playhead-protection and bounded retention
  already cover this.

## The bounded frame cache (AGENTS.md "Heavy work has limits")

- **Budget.** Reference frames share the engine's existing frame-cache memory
  budget (`Budgets::for_device`, 48–384 MiB by `deviceMemory`, docs/engine/memory.md),
  not a new unbounded pool. Phase 1 keeps at most a small number of decoded
  reference frames resident (e.g. the playhead frame plus the frames within a few
  seconds of it), evicted by the same logical eviction target as onion skins and
  pictures.
- **Released with the document.** The cache is keyed by document generation
  (`Generation`, docs/engine/threading.md). When the document or a revision goes
  away, `Engine` retires queued decodes of the replaced lineage and drops the
  pixels. This is exactly "released when a document or a revision goes away".
- **Cancellable and stale-dropped.** A seek while a decode is in flight either
  cancels it (the FFmpeg service kills the job; the WebCodecs decoder flushes)
  or drops the stale result when it lands, following the rule "Work that can be
  cancelled stays cancellable, and a stale result is dropped."
- **Decoded source bytes stay bounded.** The embedded original file is limited to
  audio's 32 MiB-per-asset and 96 MiB-per-project style caps (AUDIO.md's explicit
  limits: 32 MiB per original, 96 MiB embedded per project). A project over the
  cap reports an explicit limit error, as audio does.

## Cross-platform, codec and licensing notes

| Concern | Desktop | Browser |
| --- | --- | --- |
| Decoder | Bundled FFmpeg (`build/video-encoder/…/ffmpeg`), already shipped | WebCodecs `VideoDecoder`, gated on availability |
| Formats | Anything the bundled build demuxes (MP4 H.264, WebM VP8/VP9, more) | Whatever the browser's `VideoDecoder` supports (typically H.264/VP8/VP9) |
| Alpha | Preserved via decoded RGBA | Preserved via `VideoFrame` alpha where the source has it |
| IPC/security | Token-based preload channels, no paths/commands (as audio) | n/a — runs in the worker/page |

- **Licensing.** FFmpeg is already shipped and accounted for on the desktop
  (`build/video-encoder`, `docs/DESKTOP-RELEASE.md`); decoding through the same
  binary adds no new dependency. WebCodecs is a browser-provided API, no new
  dependency. No new font, figure, sound, or codec is imported. If a new helper
  binary were ever needed it would require a licence review and a
  `THIRD_PARTY_NOTICES.md` entry — raise before doing that.
- **Codecs.** Desktop decode is limited to what the bundled FFmpeg can decode;
  the service probes and reports capability, like `video-export-service.cjs`
  `capabilities()` and `getExportCapabilities`. The browser reports an explicit
  unsupported reason for a codec it cannot decode.

## Old-file compatibility ("old files open, and what the app cannot read survives")

- A `.styk` made by an older build has no `_styk.video`; `_styk.video` simply
  reads as absent (`videoState(report)` defaults to empty, the way
  `audioState(report)` returns `EMPTY_AUDIO`). Such a file opens unchanged.
- A `.styk` with `_styk.video` opened by an older build: the field is an ordinary
  JSON/container field, so the older reader either keeps it in its store or, if
  it does not know it, **preserves the unknown field through open and save** — the
  native container already does this (unknown fields survive in the store, and
  `styk-formats` retains sections; docs/IMPORT-PIPELINE.md "unknown fields and
  numeric values remain intact"). The footage is therefore not destroyed by an
  older build round-trip.
- **Pivot export.** Like audio (`docs/AUDIO.md`: "Figure/Pivot/image/GIF exports
  contain no soundtrack"), reference video is a `.styk`-native aid and is not
  written into `.piv`. A `.piv` round-trip drops the footage as it drops audio —
  documented behavior, not data corruption. This keeps the `.piv` format and its
  23-fixture oracle untouched.
- **Native container v2.** `_styk.video`'s `data_base64` chunks store in the
  existing binary sections (`styk-formats`, as `_styk.audio` does), so the bytes
  are not base64-in-JSON in the saved `.styk`.

## What the interface reads, and how editing commands route through the engine

- **Interface reads.** `src/video-owner.mjs` (or `video-model.mjs` + a small owner)
  exposes the typed read view: assets, clips, active clip, and the computed
  media time for the current tick. The stage reads the decoded reference frame
  from the engine's frame cache. No interface code mutates the read view; every
  edit is a session call through `src/engine/engine-owner.mjs`, exactly as
  AGENTS.md requires ("every edit is a session call through
  `src/engine/engine-owner.mjs`").
- **Engine commands.** Add the editing commands in `styk-edit` and list them in
  `src/engine/engine-commands.mjs` (the `SESSION_COMMANDS` array), following
  `importAudio`/`importSceneBackground`/`renameSceneBackground`. Concretely:
  - `importReferenceVideo(asset, {start})` — add the asset and a clip, one
    history entry (mirror `import_scene_background` in
    `engine/crates/styk-edit/src/scene_backgrounds.rs`).
  - `setReferenceVideoClip({start, loop, opacity, enabled})` and
    `deleteReferenceVideo(clipId)` / `renameReferenceVideo(clipId, name)`.
  - Each records a small edit command with undo/redo via the existing history
    (`CommandKind`, `history.rs`), like `record_scene` records a `Scene` change.
  - Interface text follows docs/LOCALIZATION.md (the `src/locales/` message index;
    moving/adding interface text requires `npm run locales:build`).
- **Undo/redo.** Because video state lives in the engine's document and every
  change is a recorded command, undo and redo work for every video edit exactly
  as they do for audio and scene backgrounds. The bounded frame cache is keyed by
  revision, so an undo that changes the offset re-seeks automatically.

## The UI entry point

The rail's Animate **+** Add menu already offers "an image, figures from a file"
(docs/ARCHITECTURE.md). Phase 1 adds a **Reference video** entry there (and to
File → Import), and a small stage toggle to show/hide the footage (alongside the
existing view toggles in `src/shell/stage-head.mjs`). The scene track's
visibility/lock governs it, exactly as it governs scene backgrounds
(`scene_editable()` in `scene_backgrounds.rs` checks the scene track is shown and
unlocked).

## Phased breakdown

### Phase 1 — reference-only footage (bounded, shipped first)

The **only** phase that is a candidate for a genuinely small first step.

- Document field `_styk.video` (assets + one active clip), validation in
  `video-model.mjs`, engine typed view in `styk-eval::load`, commands in
  `styk-edit` listed in `engine-commands.mjs`.
- Desktop `video-import-service.cjs` (FFmpeg seek-to-frame decode) and browser
  WebCodecs `VideoDecoder` decode, both bounded; preload token channels on
  desktop.
- Timeline sync (seconds-based), stage composites the reference frame under the
  scene from the engine's bounded frame cache.
- UI: Add → Reference video, stage show/hide toggle, opacity.

**Tests phase 1**
- Rust: `styk-edit`/`styk-eval` tests (add a file to `tests/suite.rs`) for
  importing an asset, the media-time mapping (loop/clamp), and undo/redo.
- `video-model.test.mjs` for validation and open of a `_styk.video` document,
  and that an old document without the field opens unchanged.
- `engine-parity`: the new field does not disturb the frozen `.piv` fixtures.
- `tests/video-import.desktop.mjs` — import a real MP4, decode a frame, cancel,
  then atomic save/reload; `tests/video-import.browser.mjs` for the WebCodecs
  path. Both need real media; files that are not in the repo skip and name them.
- `npm run check`, `npm run lint`.

### Phase 2 — per-layer placement and transforms

Footage can be positioned/scaled/rotated in the scene (`view` field), placed on
a layer with presence (movieclip-style clock), and more than one clip.

**Tests phase 2**: transform persistence through save/reload; per-layer presence
and looping (reuse movieclip clock tests); opacity/order.

### Phase 3 — export as video layer (only on an explicit owner decision)

If the owner decides reference footage becomes exportable, composite it into
`engine-export.mjs`'s render path and the native/browser encoders, with alpha
handling. This is where rotoscoping would be rendered. **Do not build this
without the owner's explicit product decision** (AGENTS.md: "sending one anywhere
needs an explicit product decision").

**Tests phase 3**: exported MP4/WebM include the footage at the right sync;
alpha/transparency matches the encoder table; cancel still stops the job.

## Risks and open decisions for the owner

1. **Should reference video ever render in export?** Phase 1 treats it as a
   drawing aid only. If it must appear in exports, phase 3's composite path is
   required and the codec/alpha table (`EXPORT-FORMATS.md`) must be revisited.
2. **Pivot compatibility.** `.piv` round-trips drop the footage (as they drop
   audio). If users expect `.piv` to keep footage, that is a much larger format
   change; needs an owner decision.
3. **Storage limits.** 32 MiB per clip / 96 MiB per project (audio's numbers)
   may be too small for long HD footage. Raising them changes the embedded-byte
   budget and the container; owner decides the cap.
4. **Seek performance.** FFmpeg demux-per-seek is the desktop cost. If scrubbing
   is too slow, options are a persistent demux handle or a bounded pre-decoded
   frame index — both add complexity; the frame cache may suffice.
5. **WebCodecs availability floor.** Older browsers without `VideoDecoder`
   cannot show footage in the web build. Whether to ship a wasm decoder fallback
   (a dependency/licence review) or report unsupported is an owner call.
6. **Many-video scenes.** Phase 1 caps to one active clip; a project wanting
   several simultaneous reference clips must grow the cache budget and is a
   phase-2 concern.

## Files this touches (for the implementer)

- New: `src/video-model.mjs`, `src/video-owner.mjs`, `desktop/video-import-service.cjs`,
  `src/video-decode.mjs` (platform split), `docs/video-import.md` (this file).
- New engine: `engine/crates/styk-edit/src/video.rs` (+ tests in `tests/suite.rs`),
  a `_styk.video` read in `engine/crates/styk-eval/src/load.rs`.
- Edited: `src/engine/engine-commands.mjs` (list the new commands),
  `src/engine/engine-owner.mjs` (route them), `desktop/preload.cjs` + `desktop/main.cjs`
  (token channels), `src/shell/stage-head.mjs` (view toggle), the rail Add menu,
  `src/engine/inventory.tsv` (rows for new source modules — `node scripts/engine-inventory.mjs --render`
  rewrites the document from it), `src/locales/` (+ `npm run locales:build`).
