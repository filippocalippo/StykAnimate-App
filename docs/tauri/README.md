# Tauri port: the decision and the inventory

**Decision (owner, 2026-11-09 evening).** StykAnimate ships on **Tauri 2** with today's web interface and the Rust
engine as it runs today (threaded WebAssembly in the webview). Electron goes. The native iced interface on `native-app`
is paused and kept; its engine-crate fixes are carried here. Brief: `perf/tauri-prompt.md` (outside the repository).
Deadline: 2026-11-10 about 14:00 local, at full parity; docking and developer tools in parallel; the performance audit
right after the port merges.

**Why Tauri, and where it lives.** Tauri 2 keeps today's interface byte for byte (the same pages, CSS and engine
binding), so parity is the interface we already ship rather than a rebuild; WebView2 is the system Chromium, so the
installer and memory drop the bundled Chromium and Node; the backend is Rust beside the engine crates, so file, export
and library services can share code with the engine. The app crate is `engine/crates/styk-desktop`, a member of the
engine workspace (one lockfile, one target folder, the existing queue and checks).

**The renderer keeps its API.** `desktop/preload.cjs` becomes one small bridge module that implements the same names
with Tauri `invoke` and events; Tauri capabilities allow exactly these commands. The pages stay cross-origin isolated
(COOP `same-origin`, COEP `require-corp`, CORP `same-origin`), checked at start with `crossOriginIsolated === true`
and WebGPU; the engine's no-worker fallback never ships.

**Areas** (one Opus owner each, logic and interface together): 0 engine carry-over from `native-app`; 1 shell,
packaging and updater (the crate, the bridge, the web host, window, single instance, associations, protocol, NSIS,
updater); 2 files, library, recovery and user-data migration; 3 export, audio, fonts, localization and the remaining
services; 4 docking; 5 developer tools.

## Paused (owner, 2026-11-09 about 23:00)

All Tauri work is paused, and the pause overrides the 2026-11-10 deadline. Nothing is released or tagged. `main`,
`engine-rust` and PR #17 are untouched. Every branch below is committed and unpushed unless noted. The worktrees
were removed on 2026-11-10 at the owner's request to free the disk: the branches stay, a resumed area starts in a new
worktree of its branch and compiles from nothing, and the few uncommitted files found are kept in
`perf/worktree-cleanup-2026-11-10/`, outside the repository. More detail, including incidents and accepted risks, is in `perf/tauri-handoff.md` and
`perf/tauri-polish.md`, outside the repository.

**Merged and pushed on `tauri`, every merge with a green pass:**

| Merge | What it brought | Pass |
|---|---|---|
| 3c069c9b | the decision and the IPC inventory (this file) | — |
| 4f32197f | area 4: docking | `npm test` 2,704 passed |
| e15ad79b | area 0: the engine-crate fixes from `native-app` | `npm test` 2,727 passed, plus the engine crates' tests |
| f5891b67 | area 1, stage 1: the shell runs the app (WebView2 cross-origin isolated, WebGPU, the IPC fast path, the bridge, a harness on scratch profiles) | `npm test` 2,736 passed |
| b48ee0d3 | the crate compiles on a fresh checkout | the same, plus 20 crate tests |
| 9c04c534 | area 1, stage 2: Setup and Portable (44 MB each), the signed updater, `stykanimate://` registered only by an installed copy | the same |

**Branches not merged:**

| Branch | Head | State |
|---|---|---|
| `t3/tauri-files-library-migration` (area 2: files, library, recovery, migration) | b6d78616 | Sol's save blocker fixed, with a commit gate: per-file sequence numbers, under the lock, registered, not cancelled and newest. Waits for Sol's re-check of it. The library JSON mitigation isn't done (accepted risk). The real-window parity pass of file flows is paused, on local throwaway `t3/parity-files`. Earlier head e741d538 had a green pass. |
| `t3/tauri-services` (area 3: export, audio, fonts, services) | 44d2a426 | Telemetry is native again: consent, the endpoint and validation are in Rust, and the generic get, set and send are removed. Waits for Sol's re-check. Merges after area 2; five shared files to resolve. |
| `t3/tauri-smokes` (area 3's 12 smokes) | ad9da681 | Ported. Three pass. Two fail on a stale engine build. Six fail or have unconfirmed finishes, uninvestigated. `smoke-updates` wasn't run. |
| `t3/tauri-smokes-files` (area 0's 14 smokes) | f2fcb120 | Ported. 9 pass, 2 port bugs, 1 hook gap, 2 stale against today's Electron too. Needs area 1's harness, which is now merged. |
| `t3/tauri-legacy-storage` (Electron localStorage carry-over) | 4cd886d6 | Sol's findings fixed or accepted. Verified, including a kill before Chromium commits. Ready to merge after area 2. |
| `t3/tauri-devtools` (area 5) | 43dbe3fd | Steps 1-2 done: a docked panel in the developer build only, and no tracing cost in shipping. Step 3 (desktop checks of the tools) left. |
| `t3/tauri-devtools-engine-spans` | ec8d9847 | WIP. Needs: shipping `.wasm` byte-identical, no slower `engine:build`, `styk-engine` tests. |
| `t3/tauri-dxc` | eb85898d | The shader-freeze fix, not measured in the app yet. |
| `t3/tauri-audit` (performance audit harness) | 96b704b2 | Harness only. Results are outside the repository in `perf/audit/`. |
| `t3/tauri-shell` | 0edddde7 | Fully merged as 9c04c534. |
| `t3/parity-files`, `t3/tmp-smokes-int` | local | Throwaway integration branches, kept. |

**Open (fix before the owner's hands-on build):**
- **Effects freeze.** WebView2 157's sandboxed GPU process can't load DXC (error 87; it doesn't preload `dxcompiler.dll` the way Chrome 156 does). So shaders compile on FXC, and the first effect draw stalls 7-30 s, against 0.6 s on Electron.
  - **The fix on `t3/tauri-dxc`:** one effects pipeline per operation, plus Dawn's `d3d_skip_shader_optimizations`.
  - **Measured so far, in WebView2 alone:** about 0.1 s per effect, worst 0.37 s, and pixels identical to DXC on 81 of 81 outputs.
  - **To check:** the effect in the app, and playback cost of the stage shaders without optimisation.
  - Turning the GPU sandbox off is ruled out.
- **Partial early audit** (pre-merge developer build, noisy):
  - saving is 4-14x slower (2.3 s becomes 31.8 s on the large document), and the time isn't in the engine;
  - idle CPU is 55-77 % of a core, even with nothing open;
  - large drag has one 76 ms frame;
  - flicker: none;
  - stress-scene interaction: better.

  These need a clean rerun and a root cause.
- **Sol, area 1, data loss:**
  - [blocker] an update restart (`shell/updates.rs:315-354`) can close other windows without asking about their unsaved work (Electron's installer has the same gap);
  - [major] the page stays editable after the last restart checkpoint.
- **Port bugs from the smokes:**
  - Home lists a closed tab as open: Tauri runs commands concurrently, where Electron answered a page's calls in order;
  - Pivot export of an edited 30 MB project never finishes;
  - area 3: `public-library` ("Export needs the version…"), `shared-clipboard` ("Invalid clipboard wire"), `sprite-builder` (timeout).
- **Hook gaps:** a trash hook, recording the close question, holding a save chooser open.
- **Polish:** the hidden native menu (Alt) Electron has; the `URL:stykanimate` description.
- **The before side still to finish:** the third stress run needs the packaged Electron copy, which rewrites the link handler, so the orchestrator must watch the key around it.

**Rules learned (in `perf/briefs/tauri/common.md`):**
- every app run uses a scratch `STYK_USER_DATA_DIR` and `STYK_LIBRARY_DIR`;
- a packaged exe must contain 304907b8 or later, and the agent checks `HKCU\Software\Classes\stykanimate\shell\open\command` after each run;
- never run the installer here;
- the owner's documents are never committed or named in the repository.

**To resume:**
1. Sol re-checks area 2's save gate (b6d78616). Then merge area 2, then legacy storage, then area 3 (after Sol's telemetry re-check), then the two smokes branches, then area 5. Each gets its pass: `perf/tauri-pass.sh <sha> styk-desktop`.
2. Then fix:
   - the update-restart findings;
   - the save slowdown and idle CPU, after a clean audit rerun (`scripts/benchmark-desktop-audit.mjs`, on the guarded integration build);
   - the effects freeze (`t3/tauri-dxc`);
   - the smoke port bugs.
3. Then `perf/tauri-try-build.sh <sha>` writes the Setup and Portable into `perf/try/` for the owner. Never run the installer on this machine.

## The 86 IPC channels in `desktop/main.cjs` (85 invoke, 1 send), by area

| # | Channel | main.cjs line | Kind | Area |
|---|---|---|---|---|
| 1 | `styk:update-state` | 281 | invoke | 1 shell |
| 2 | `styk:update-check` | 282 | invoke | 1 shell |
| 3 | `styk:update-releases` | 283 | invoke | 1 shell |
| 4 | `styk:donate` | 284 | invoke | 1 shell |
| 5 | `styk:release-history` | 285 | invoke | 1 shell |
| 6 | `styk:release-info` | 286 | invoke | 1 shell |
| 7 | `styk:update-restart` | 292 | invoke | 1 shell |
| 8 | `styk:support-context` | 316 | invoke | 3 services |
| 9 | `styk:support-live` | 317 | invoke | 3 services |
| 10 | `styk:support-live-close` | 318 | invoke | 3 services |
| 11 | `styk:support-save-state` | 320 | invoke | 3 services |
| 12 | `styk:support-request` | 321 | invoke | 3 services |
| 13 | `styk:support-copy-access` | 322 | invoke | 3 services |
| 14 | `styk:support-restore` | 323 | invoke | 3 services |
| 15 | `styk:support-download` | 324 | invoke | 3 services |
| 16 | `styk:telemetry-state` | 335 | invoke | 3 services |
| 17 | `styk:telemetry-consent` | 336 | invoke | 3 services |
| 18 | `styk:telemetry-record` | 337 | invoke | 3 services |
| 19 | `styk:telemetry-preview` | 338 | invoke | 3 services |
| 20 | `styk:telemetry-sync` | 339 | invoke | 3 services |
| 21 | `styk:telemetry-delete` | 340 | invoke | 3 services |
| 22 | `styk:telemetry-feedback` | 341 | invoke | 3 services |
| 23 | `styk:telemetry-export` | 342 | invoke | 3 services |
| 24 | `styk:service-page` | 347 | invoke | 3 services |
| 25 | `styk:performance-trace` | 353 | invoke | 3 services |
| 26 | `styk:library-reveal` | 369 | invoke | 2 files |
| 27 | `styk:library-trash` | 370 | invoke | 2 files |
| 28 | `styk:library-thumbnail-cache` | 371 | invoke | 2 files |
| 29 | `styk:public-library-list` | 376 | invoke | 3 services |
| 30 | `styk:public-library-preview` | 377 | invoke | 3 services |
| 31 | `styk:public-library-read` | 378 | invoke | 3 services |
| 32 | `styk:public-library-save` | 382 | invoke | 3 services |
| 33 | `styk:public-library-page` | 388 | invoke | 3 services |
| 34 | `styk:page-listening` | 390 | invoke | 1 shell |
| 35 | `styk:public-library-link` | 391 | invoke | 3 services |
| 36 | `styk:recent-list` | 393 | invoke | 2 files |
| 37 | `styk:recent-open` | 394 | invoke | 2 files |
| 38 | `styk:recent-clear` | 395 | invoke | 2 files |
| 39 | `styk:projects-list` | 398 | invoke | 2 files |
| 40 | `styk:projects-open` | 399 | invoke | 2 files |
| 41 | `styk:projects-update` | 400 | invoke | 2 files |
| 42 | `styk:projects-remove` | 401 | invoke | 2 files |
| 43 | `styk:projects-reveal` | 402 | invoke | 2 files |
| 44 | `styk:projects-preview` | 403 | invoke | 2 files |
| 45 | `styk:projects-preview-set` | 405 | invoke | 2 files |
| 46 | `styk:projects-folder` | 410 | invoke | 2 files |
| 47 | `styk:clipboard-text-read` | 417 | invoke | 3 services |
| 48 | `styk:clipboard-text-write` | 422 | invoke | 3 services |
| 49 | `styk:video-save` | 436 | invoke | 3 services |
| 50 | `styk:vfw-save` | 452 | invoke | 3 services |
| 51 | `styk:vfw-configure` | 462 | invoke | 3 services |
| 52 | `styk:new-window` | 474 | invoke | 1 shell |
| 53 | `styk:fonts-list` | 487 | invoke | 3 services |
| 54 | `styk:fonts-read` | 488 | invoke | 3 services |
| 55 | `styk:workspace-preferences-get` | 492 | invoke | 2 files |
| 56 | `styk:workspace-preferences-set` | 493 | invoke | 2 files |
| 57 | `styk:editor-settings-get` | 494 | invoke | 2 files |
| 58 | `styk:editor-settings-set` | 495 | invoke | 2 files |
| 59 | `styk:vfx-presets-get` | 501 | invoke | 2 files |
| 60 | `styk:vfx-presets-set` | 502 | invoke | 2 files |
| 61 | `styk:document-activate` | 520 | invoke | 2 files |
| 62 | `styk:document-select` | 527 | invoke | 2 files |
| 63 | `styk:document-release` | 533 | invoke | 2 files |
| 64 | `styk:project-write-begin` | 534 | invoke | 2 files |
| 65 | `styk:file-write-begin` | 585 | invoke | 2 files |
| 66 | `styk:recovery-write-begin` | 600 | invoke | 2 files |
| 67 | `styk:file-write-chunk` | 616 | invoke | 2 files |
| 68 | `styk:file-write-patch` | 617 | invoke | 2 files |
| 69 | `styk:file-write-finish` | 618 | invoke | 2 files |
| 70 | `styk:file-write-cancel` | 628 | invoke | 2 files |
| 71 | `styk:recovery-info` | 637 | invoke | 2 files |
| 72 | `styk:recovery-list` | 645 | invoke | 2 files |
| 73 | `styk:recovery-read-begin` | 650 | invoke | 2 files |
| 74 | `styk:file-read-chunk` | 657 | invoke | 2 files |
| 75 | `styk:file-read-close` | 658 | invoke | 2 files |
| 76 | `styk:recovery-save` | 659 | invoke | 2 files |
| 77 | `styk:recovery-get` | 666 | invoke | 2 files |
| 78 | `styk:recovery-delete` | 669 | invoke | 2 files |
| 79 | `styk:open-file` | 681 | invoke | 2 files |
| 80 | `styk:save-file` | 686 | invoke | 2 files |
| 81 | `styk:window` | 713 | invoke | 1 shell |
| 82 | `styk:window-state` | 724 | invoke | 1 shell |
| 83 | `styk:samples-list` | 726 | invoke | 3 services |
| 84 | `styk:sample-read` | 730 | invoke | 3 services |
| 85 | `styk:memory-bytes` | 734 | send | 1 shell |
| 86 | `styk:document-state` | 738 | invoke | 1 shell |

**Main-to-renderer events:** `styk:public-library-link`, `styk:menu-action`, `styk:file-opened`, `styk:support-live-event`, `styk:window-state`, `styk:update-state-changed`, `styk:telemetry-state-changed`
