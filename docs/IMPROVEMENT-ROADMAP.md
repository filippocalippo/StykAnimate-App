# StykAnimate: Areas for Further Improvement

Follow-up engineering brief based on the full codebase audit and v1.3.1 engine/runtime benchmarks (following the v1.3.1 stability and performance hardening pass).

## 1. Big-scene evaluation & geometry throughput (largest remaining perf wall)

- **Current baseline**: Single-frame evaluation on the `stress` workload (2,000 figures / 200,000 segments per frame) takes **~31 ms/frame** (`25.7 fps` single-threaded) and **~141 ms** to open, while materializing full geometry across the WASM boundary for JS (`geometry.engine`) takes **~39 ms**.
- **Root causes & targets**:
  - Frame evaluation currently rebuilds transforms and draw lists across every figure/segment even when only one figure changed during an edit or only a subset moved between ticks. Adding incremental / dirty-figure evaluation and persistent per-figure draw-list caching across ticks targets a **5×–20×** speedup on dense scenes.
  - JS-side `editor.geometry` materializes large object graphs across the WASM boundary for canvas overlays and picking. Moving hit-testing (`pickCanvasHandle`, `pickCanvasSegment`, marquee intersection) and handle coordinate projection into Rust—returning compact `Float32Array` buffers of visible handles instead of full geometry graphs—will make hovering, selecting, and posing dense scenes near-instant.

## 2. Finishing the JS → Rust engine migration (`engine/inventory.tsv`)

- The engine inventory currently stands at **54% covered by Rust, 18% partial, 27% deleted**, leaving ~82 JS engine modules and ~61 partial modules with duplicated logic.
- Highest-value targets to port and delete from JS:
  - Remaining partial origin-motion / support-graph editing paths (`src/animation-origin*.mjs` → `styk-eval::origin` / `styk-edit`).
  - Remaining pure-JS compression/deflate path (`src/zlib-sync.mjs` → `styk-formats::container`).
  - High-frequency scene/geometry helpers that still cross the JS↔WASM boundary repeatedly.

## 3. Further decomposing `src/app.mjs` & large UI modules

- After extracting `src/app-menus.mjs`, `src/app-recovery.mjs`, and `src/app-color-pickers.mjs`, `src/app.mjs` is **5,844 LOC** (ratchet capped at 5,900).
- Remaining cohesive slices to extract (targeting `< 2,500 LOC` in `src/app.mjs`):
  - Canvas pointer & drag controller (~650 LOC)
  - Keyboard & hotkey command dispatch (~350 LOC)
  - `actions` command registry (~700 LOC)
  - Project open/save/import orchestration (~550 LOC), which will also let `tests/document-save.test.mjs` import `saveNative` directly without `vm.runInContext` source slicing.
- Secondary UI cleanup: trimming `src/shell/dock-host.mjs` (1,434 LOC) and retiring legacy v2 layout normalization in `src/shell/layout-schema.mjs` (~900 LOC) once migration data is no longer needed.

## 4. WASM binary size & startup load time

- `src/engine/pkg/styk_engine_bg.wasm` is currently **~12.4 MiB** uncompressed (`wgpu` + `naga` + full codec/eval/edit/raster/render in one binary).
- Opportunities to cut download size, WASM compilation time, and startup memory (especially for the web build):
  - Audit and trim unused `wgpu` / `naga` backend features and export-only or rare code paths.
  - Reduce generic monomorphization and duplicate formatting/serialization code across `styk-edit`, `styk-eval`, and `styk-wasm`.
  - Evaluate lazy-splitting cold/rare subsystems where appropriate without hurting worker startup latency.

## 5. Codec worker crash recovery & cross-backend GPU determinism

- In `src/codec-web-host.mjs` and `src/codec-request.mjs`, an unexpected Pivot codec worker crash leaves requests waiting on transferred `MessagePort`s until timeout; wiring worker exit/failure propagation into pending port requests will make crashes fail immediately with a clear error.
- Investigate the 2-pixel D3D12 FXC vs. Vulkan subpixel difference in `engine/crates/styk-render/tests/clip_position.rs` observed on Intel UHD integrated GPUs for tighter cross-backend determinism.

## 6. Automated real-GPU & Windows test coverage

- Full `npm run test:browser` and `scripts/smoke-*.mjs` desktop tests currently run locally only because CI runners lack GPUs and display servers.
- Make `tests/desktop-samples.test.mjs` pass cleanly on non-admin Windows machines (where `fs.symlink` throws `EPERM`) by using directory junctions or gracefully skipping symlink-only assertions when symlink privilege is unavailable.

---

## Prompt:

```text
go ahead with big scene evaluation, the biggest perf wall, then finish the rust engine migration for the most important files that will benefit a lot from being ported to rust. Also do the wasm binary size and startup load time.
```
