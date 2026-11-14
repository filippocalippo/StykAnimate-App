# Timeline core, part 1

The timeline views are a later chunk. This implements the navigation and transport contract in
the approved plan (`plans/K-timeline-core.md` on the `native-next` branch), including its Settings and geometry amendments.

## Ownership and API

- Read `Core::timeline().model()`: document/lineage/revision identity, readiness, session tick,
  duration/FPS, Simple cards, Advanced rows and visible exposures, canonical selections, geometry,
  playback range/state/readout and the requested parameter editor. Names use `Label`; refusals use `Msg`.
- Send `Command::Timeline(Event::Action { id, payload, now })` through `Core::dispatch`.
  The registry owns thirteen existing navigation/transport actions and ten new parameter/input IDs.
  Geometry events carry viewport and scroll positions. Cell/scrub payloads carry logical
  coordinates and modifiers; core calculates hits, visibility, reveal and scrub edge scrolling.
- A projection is accepted only for its complete document/lineage/revision key. Document-sized
  rows, key unions and audio metadata are derived on one worker; refresh copies visible slices.
  Immutable sparse selections share storage; contiguous selections stay spans. The existing
  Inspector range adapter expands them only when an actual range edit begins.
  Advanced spans derive Edit together targets on a separate single-flight worker: the first tick
  plus existing key times in selected layers. A revision/selection stamp rejects stale results;
  pending targets disable edits. The highlighted span never inserts a key at every held tick.
- The session remains the sole playhead, active layer, figure selection, document and history owner.
  Native `@timeline` batches (at most four whitelisted existing calls) run on Documents' exclusive
  worker, including seek/selection evaluation. `Core::poll_document()` consumes each answer through
  the existing answers adapter before requesting the accepted stage tick. FPS is one `setFPS` edit;
  navigation creates no history. Ready reads include the session's borrowed sheet selection.
- The shared lifecycle finishes Inspector previews, pauses transport, and retains a scrub's final
  target before history, editing, mode/tab/scope changes or document requests. Busy retains identity
  and payload. One deferred Core intent plus K-cmd's existing gesture queue have visible overflow
  refusals. Release/cancel events are retained; there is no second history or focus owner.

## Playback and host wiring

K-frames prepares lookahead. K-stage owns candidate pictures and acknowledges an encoded picture
at the following post-submit observation; readiness alone cannot advance playback. Tokens reject
superseded acknowledgements. No public timeline event lets a view claim submission.

Transport uses injected application time, half-open ranges, the reference startup runway, looping,
final-frame duration, no skipped frames and no catch-up burst. S4 supplies the heard audio position.
Preparation and device startup hold playback; sound starts/reanchors when the first, looped or
buffered picture is submitted. Delayed submission rechecks the audio clock. Device failure produces
a notice and uses silent pacing; decode/preparation failure stops playback, as today's app does.
Raster export pauses and gates playback. Fit and quality use loaded
settings; Automatic keeps today's thresholds and 50% floor. Executable app.mjs uses a **250 ms**
FPS readout interval (the original plan said 200 ms).

The app shares one coalesced Progress stream among document, timeline, settings, facts, audio and
stage workers. Core exposes deadlines; idle transport has none. Raw keys pass through K-cmd with
field/IME/overlay gates; Space release plays only when it did not pan. Existing stage widget input
keeps global frame navigation distinct from focused timeline cell navigation: global Advanced
actions clamp at the document end and preserve the timeline selection; cell navigation may pass
the end. Ctrl-toggle retains one layer and activates the last remaining selected member.
Stop and Cancel pass pending-work gates. They stop transport immediately and retain preview
cleanup on the existing session call queue until an in-flight seek completes. That seek cannot
restart playback or acknowledge an obsolete transport demand.
Pending workers wake through Progress, independently of automation readiness. Continuous frames
are subscribed for playback and shell animation; automation requests its finite settling frames
only when ready, never while waiting for a worker. Existing stage widget input
and automation FPS edits use the same command path. App close first settles panel work through the
existing lifecycle barrier, retaining a busy quit intent until its session completes. The recovery
owner then obtains document clearance. After `QuitReady`, Settings and layout drain together while
input remains fenced until window teardown. Session end cancels and detaches both preference lanes.
Document save/close/quit requests share the lifecycle barrier; recovery's confirmation and shutdown
policy remain authoritative. See [recovery.md](recovery.md), “Quit order”.

## Persistence and verification

See [Settings](settings.md). Document serialization retains today's session/format path with no
new timeline fields. A native session retains the single saved active-layer scalar until the next
document command: today's browser view selection is imported at that command boundary, while an
immediate export snapshots the previous session metadata. This compatibility normalization runs
on the save worker; the live playhead and selection still have one owner. Advanced mode also runs
the existing `disableFrameDrafts` command on the document lane.
The explicit save oracle first runs today's source twice, then compares every
byte of native startup/channel/drawing/Pivot saves across initial, edit, undo and redo, and reopens
them, including saves immediately after camera selection (32 native comparisons). No fields are
excluded. Public fixtures and frozen tapes remain untouched.

Tests: `timeline_core` (session edits, geometry, modes/ranges, timing and executable JS policies),
`settings_storage` (real transactional platform storage), `stage_surface` (real renderer ACK and
accepted session ticks), and the app's mounted-stage keyboard/production wake test. The latter
mounts the existing widget; it does not claim timeline views have been delivered. Wiring mutations
remove Core timeline/settings routing, physical-key translation, the production progress handler
and submission acknowledgement: each corresponding test must fail.

## The timeline's second wave (2026-11-10, branch `port/timeline-2`)

What the core owns now, beside the sheet and the cards (`timeline/panel/more.rs`, `timeline/audio.rs`,
`timeline/easing.rs`, `timeline/thumbnails.rs`, `timeline/sync.rs`):

- **Frame clipboard.** `Edit::Copy`, `Cut`, `Paste` (and the registry's Copy/Cut/Paste while the timeline has the
  keyboard) run `sheetCopyFrames`, `sheetRemoveFrames` and `sheetPasteFrames` on the chosen frames, or on Simple mode's
  chosen cards over every row. The clipboard is the documents', shared by every open project: frames copied in
  another project are pasted onto the chosen layer and the ones below it, the missing layers made in the same history
  entry (`pasteSheetClipboard`). There is no operating-system clipboard service yet, so frames do not travel between two
  running copies of the app.
- **Easing.** Each exposure carries its key's easing; the model gives the chosen keys' shared easing (`None` when they
  differ). `Edit::Easing` applies one to every chosen layer as one entry. The easing popover and Simple mode's Easing
  select draw `easing::Easing::curve`.
- **An exposure's end** (`Model::grip`, `Edit::Resize`: `sheetSetDuration`), **a layer's copy** (`Edit::DuplicateLayer`:
  a new layer above it and `sheetTransferFrames`, one entry; today's app offers it in the Draw layer menu, here in the
  layer menu's Organize), and **edge scrolling**: the view reports the pointer of a range or key drag
  (`Event::EdgeDrag`), the core scrolls at today's 28-point edges and grows the range under the pointer.
- **Sound.** `Model::audio` is the lane: tracks (name, volume, mute, solo), clips with waveform bars made on a worker
  from the recording's stored peaks (`audio::waveform::Lane`, cached by everything that changes the bars, the last
  bars kept while new ones are made), the chosen clip and track. Import audio asks the file picker
  (`file_actions::Pickers::audio`), reads the file on its own lane (WAV only: other formats need the decoder, not wired
  here) and adds it with `importAudio`; the other edits are the session's audio commands. Calls that make sound
  identities hand the session a small pool of fresh ones (`D18` draws). Scrubbing plays snippets unless the lane's
  Options turn it off. With sound in the project and no output open (no device, a run kept off the desktop) the
  picture plays in silence instead of waiting.
- **Pictures of frames** (`thumbnails::Lane`): a frame scheduler of its own (one worker, `Consumer::Thumbnail` slots)
  for the published revision, drawn on the CPU at 200 × 120 with the document's pictures, kept by document and frame
  under 12 MB; an older revision's picture stays until the new one lands; nothing is asked while playing or scrubbing.
  The stage's scheduler is never asked.
- **Onion settings** (`Onion`): opacity, figures, tint, fade, markers, sampling, drawn on top, joined figures, the
  camera outline and both colours, with today's defaults. They live for the run: the settings records do not carry
  them yet, and the stage does not draw onion skins yet.
- **Nothing says Preparing or busy.** A refusal the timeline would have shown for a press on nothing, or for a busy
  document, is silent; an edit the document cannot take yet waits in the queue (re-queued when a save takes the
  session under it). `tests/timeline_finish.rs` fires the sheet's inputs back to back, during a save and during an
  export, and finds neither message.

Measured on this branch (release, headless, a loaded machine): the timeline's view on a 300-layer, 10,000-frame
project builds in 0.04 to 0.06 ms (median) for the sheet, as before; 0.10 ms with the sound lane and a 60-second clip
on show; 0.04 ms for Simple cards with their pictures; the header 0.05 to 0.07 ms. Over a 60-second playback of a
24 fps project with a click track on the real output (`STYK_AUDIO_SYNC=1`), the frame chosen sat 10 ms behind the
audio clock on average (p95 19 ms), and the drift between the first and last ten seconds was 0.6 ms.
