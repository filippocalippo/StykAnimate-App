# Android verification: desktop files, live phone app, desktop again

The editor unit tests use an in-memory platform. They cannot prove that a saved project survived a process death or arrived back on a PC. This suite uses the real desktop save command and the Android app's production core, private files and render surface. It only uses synthetic documents. See also [Android](ANDROID.md), [app tests](ANDROID-INTERFACE.md) and [the image rule](engine/decisions/0013-app-parity-rule.md).

## Reproduce

Use the repository's pinned Node, Rust, WASM and Android toolchains, a disposable phone-sized AVD and a debug APK + matching test APK from the **same checkout**. Use **no personal device, account or profile**. During a run keep other tests and adb clients off this emulator. The driver requires the serial, the AVD name, the server port, the emulator kernel flag, debug `run-as` and the target instrumentation. It never uses an implicit adb device or clears app data. For clean repeats, start a fresh disposable image. Normal instrumentation runs skip this class.

Desktop oracle: use an unmodified, trusted `v1.3.2` source checkout with its own release-profile WASM build (not `--dev`), not whichever branch happens to be current. The Node package tree and Electron binary must be installed. The following PowerShell example uses an ignored source archive inside this checkout, sharing the parent's installed Node packages. Start with no directory at the chosen path.

```powershell
$desktop = Join-Path $PWD 'tmp/android-qa-desktop-v1.3.2'
if (Test-Path $desktop) { throw 'Choose an empty reference location' }
New-Item $desktop -ItemType Directory | Out-Null
if ((git rev-parse 'v1.3.2^{commit}') -ne 'ec409ece61aa3da6967ff0592428652410eba68f') { throw 'Unexpected desktop tag' }
git archive --format=zip --output="$desktop/source.zip" v1.3.2
if ($LASTEXITCODE) { throw 'Archive failed' }
[IO.Compression.ZipFile]::ExtractToDirectory("$desktop/source.zip", $desktop)
Push-Location $desktop
$previousTarget = $env:CARGO_TARGET_DIR
try {
    $env:CARGO_TARGET_DIR = "$desktop/wasm-target"
    node scripts/engine-build.mjs
    if ($LASTEXITCODE) { throw 'WASM build failed' }
} finally {
    $env:CARGO_TARGET_DIR = $previousTarget
    Pop-Location
}
node scripts/android-qa/desktop.mjs $desktop
```

This first command produces a reusable reference under `tmp/android-qa-<16 hex digits>/`. The app runs offscreen twice, with separate user data and library directories and statistics disabled. The demo walker has a held pose, an unlocked moving figure, static floor, ball and extension metadata. Save As writes both its 24 keys / 48 ticks and 50 cycles (1,200 keys / 2,400 ticks). The second process imports both via the desktop file input and exports all 48 original frames. The native file reader checks format and metadata independently of the already-open editor. The generated `desktop.json` includes the engine hash, input hashes, lengths, save status, repairs and export backend.

Build and install both Android debug APKs as described in the Android docs. Then run, substituting **your** disposable AVD's name, server port, serial and desktop fixture ID:

```powershell
node scripts/android-qa/roundtrip.mjs --desktop $desktop --fixture 0123456789abcdef --adb "$env:ANDROID_HOME/platform-tools/adb.exe" --port 5044 --serial emulator-5584 --avd styk-test
```

Omit `--fixture` for fresh desktop generation in the same run. Use `--phase preferences`, `--phase providers`, `--phase stress`, `--phase graphics` or `--phase edit` to isolate a failure. The default runs all five; a failed stage does not silently count as a pass. Output goes into a **new** run directory; device files are scoped to `files/android-qa/<id>/`. Only the test APK registers the synthetic provider. Its caller is restricted to the signed application under test, and it serves one study file at three fixed source URIs and one new destination for Save As. The underlying application manifest and release package contain no test provider.

Two additional probes run **separately** on clean disposable profiles with the same command line:

- `--phase media` requires `ffprobe` and `ffmpeg` on PATH. It generates an additional 144-tick, 30 fps project, checks real silent H.264 and GIF streams, and compares a newly exported Pivot file in a fresh desktop process. See `decoded.json`, `cadence.json` and `pivot.json`.
- `--phase sound` requires `ffprobe` and `ffmpeg`. Import a generated 440 Hz clip using a test-only Android document
  provider, split, undo and redo, reopen the saved .styk in desktop 1.3.2 and check decoded MP4 audio against
  the intended 0.250–1.000 second window, including silence on both sides. A second export moves the last split
  clip to 1.500 seconds, checks the waveform through 2.000 seconds, and enforces audible energy in the final 10 ms.
  This catches codecs that crop their final packets. A silent video does not exercise either path.
- `--phase formats` requests native frame, figure, project and sequence exports independently from the app's Share UI. It then drives the Share buttons, verifies fresh private directories and compares the ZIP's 48 ordered entries to their corresponding raw exports. Both project copies must include unsaved edits **without marking them saved**; the desktop reader checks the selected figure and the desktop renderer checks the sequence. See `formats.log`, `formats.json` and `format-comparison.json`. This is a gate, not evidence that an untested build passed.

## What a pass means

| Stage | What it checks | What it does not claim |
| --- | --- | --- |
| Preferences | Check clean defaults and startup errors, change hand and haptics, stop, inspect the real settings file, relaunch in another PID, confirm the two values and restore defaults. | This is local storage, not a backup or device-to-device migration test. |
| Providers | Gate the first metadata query in a second process. While held, check main-thread responsiveness, deliver a third file behind a multiple-share, rotate and recreate the single-task activity. Verify three ordered filenames, no duplicated query, correct active tab and a cancelled Save As. Ordinary Save on read-only content must ask for a new file. Accept that destination once, write twice, check source bytes and reopen both saves on desktop. Refuse a third write before open. Verify the last good bytes and dirty edit, cancel the picker, retry and reopen both the safety copy and final destination. | The picker result is intercepted through Android instrumentation. This is not a test of every OEM picker, cloud provider or persisted-grant policy. |
| Stress | Reopen the long desktop animation, observe 25 individual seek-to-ready measurements, followed by 2,005 requests in five bursts. Confirm each burst's final tick, then rotate and recreate three times and inspect actual surface pixels. Record PSS before/open/after bursts/after recreations. | Intermediate seeks may be coalesced. PSS is a process snapshot, not proof of no leaks. The timing includes polling and is not physical touch-to-photon latency. |
| Graphics | Load the repository's native pose VFX fixture. Check the first displayed image at 0, 6, 12, 18 and reverse to 6 against the CPU using PixelCopy and the existing D13 comparator. Exercise the low-memory callback in the middle. | This calls the low-memory callback, it does not force the OS to run out of memory. Check the separate shell SurfaceTest for explicit backend selection and injected device loss. |
| Edit | Confirm SHA-256 after binary handoff. Find the visible figure on the actual SurfaceView, drag via app touch input, use a real two-finger undo and issue redo/save. Assert modified project bytes after a clean badge, export a full PNG sequence, then add a separate unsaved frame and stop the activity. | Uses the production core's PNG sequence command, not the share sheet. Gesture Window FrameMetrics are window duration samples, not proof of renderer FPS. |
| Death and restore | Wait for a nonempty recovery file and a sentinel from the stopped activity. Verify the app PID is live before force-stopping it. Verify the process disappeared. Fresh instrumentation must restore a dirty 49-tick project in a **different PID**, preserving the last manual save. | This checks kill **after** the background write. It does not prove a still-running foreground edit survives loss of power before a recovery write. |
| Desktop return | Reopen the transferred Android save in a new desktop process. Verify metadata, rig hierarchy and per-key object identities and timing, a visible pose change and untouched later frames. Compare each of 48 Android PNGs against the desktop's export from those same bytes. | This fixture alone does not establish parity for arbitrary imported projects, audio, video codecs or classroom cloud sync. |

## Reading failures

- A run passes only with `passed.json` and a successful command exit. Inspect `device.json`, per-stage logs and `comparison.json` first. The interrupted `edit.log` is expected **only** after a verified live-PID handshake. A blank/ignored instrumentation test or app crash cannot produce the matching sentinels.
- Both image paths record exact changed-pixel counts. Cross-renderer acceptance uses D13: the largest per-channel difference per pixel, including alpha; zero 3×3 patches where every pixel differs by more than 32; mean counting only deltas over two levels at most 0.25. It is not a zero-difference claim. The untouched desktop-to-desktop comparison is stricter: no changed pixels after the edited held pose.
- Android app evidence is emulator-only unless explicitly repeated on hardware. Before a phone release, separately verify a physical low-end and flagship device, including a real provider, stylus palm rejection, thermal playback, background/foreground transitions and codec output. Never treat a desktop GPU benchmark as a phone measurement.

### Repeated opens and control regressions

Run `com.stykanimate.app.RepeatedOpenTest` on a fresh, disposable debug emulator profile. It alternates twelve
opens of the two editable bundled projects in one Activity, verifies the active document, projected handles and actual
stage pixels, closes the clean sample and counts remaining tabs. A last-tab Close can retain the startup slot's id:
the replacement must have a different lineage. The test scrolls Home's lazy list when recent files move a sample
below the fold. Each measured visit is logged with the tag `StykRepeat`; the values include app and test overhead.
PSS is for that process on that emulator, not a device budget.

For pose tests, PixelCopy verifies that artwork reached the surface. The actual drag targets a projected,
movable joint, not the median dark pixel in that artwork. The test drives one continuous finger gesture
through the activity, verifies the in-flight response, and checks the same joint's movement after release,
two-finger Undo and Redo. A force-stop in the edit phase is intentional: the runner requires the prior
durability handshake and a new process with a recovered revision before the result can pass.

The Italian interface test switches only the application setting. It locates the translated Sprint card and
opens the project format in the Share sheet without exporting or launching an external app. It restores the
previous application locale. Test fixtures never require the system language or user account to change.

For an instrumented **CPU-only diagnostic**, use `-Pstyk.rasterProbe=true` on an isolated debug build.
Rebuild both app and test APKs without this switch before measuring the normal renderer or delivering a preview.
Run `--phase stress` and `--phase graphics` on both builds. A reduction in submitted frames is acceptable only if
the requested frame was shown and copies after resize, memory pressure and reverse seek still match the reference.

## Evidence boundaries

For the December 2026 verification, the reference was the 1.3.2 tag at `ec409ece`, built with the optimized Cargo WASM profile (no optional `wasm-opt` size pass); it is not the packaged installer. Native Save As followed by another Electron process reopened 2,880-byte and 27,071-byte files without repairs or dirty badges. Repeating the 48-frame desktop export gave zero changed pixels. Giving the comparison harness an unchanged project as the supposed edit failed its visible-change guard as intended.

An independent **Windows JNI** run used the same Kotlin binding and a Windows build of `styk_android` with real files and an offscreen CPU painter, not the fake in-memory platform and not an Android device. The native pointer edit, undo, redo, commit and save changed only the first two ticks (1,431 changed pixels across the two), with the other 46 identical after desktop reopen. All 48 native CPU exports satisfied D13 against the reopened WebGPU project (18,444 changed pixels in total, maximum difference two levels; **not** byte-identical). In a second run an additional unsaved tick survived a JVM exit and a fresh process restored 49 ticks from a 3,318-byte recovery copy without modifying the saved 48-tick file. Check **duration**, not a guessed card count: in Advanced mode, adding a key on a single layer shifts its keys relative to the other layers. The visible cards show the union of layer keys (here 48), not the number of scene edits.


Historical measurements below are from earlier builds. The [preview matrix](ANDROID-PORT.md) has the current test scope and limits.

### First live emulator pass

API 36, x86_64, phone-sized 1080 × 2400 AVD, debug APK. These were isolated phases with a fresh test profile per run, not a complete sign-off. The app ran on a shared development machine concurrently building native code. These are **not phone benchmarks**.

- **Round trip:** the actual 1080 × 1013 stage differed from the CPU reference by at most one channel level. A touch drag changed only the two held ticks (844 and 787 changed pixels on desktop reopen); two-finger Undo, Redo and disk save worked. Android PNGs versus desktop WebGPU: 48/48 passed D13, zero solid differences, 18,480 nonidentical pixels, largest per-channel difference 2/255. All 46 untouched desktop frames were identical. Force-stop after a 3,314-byte recovery copy restored 49 dirty ticks in a new process and left the 48-tick manual save unmodified. Background transition to confirmed file: 940 ms.
- **Timing caveat:** the batched drag in that run yielded just five Window FrameMetrics samples at a 60 Hz refresh (median 57.76 ms, p95 155.29 ms, all five over one refresh). The small sample and emulated/debug environment do not support an FPS claim. The sample-UI test separately targets a projected joint and observes an in-progress gesture, not a dark pixel or an Undo flag as a proxy for a readout.
- **Long clip:** 1,200 keys / 2,400 ticks. Native open to first confirmed stage: 1,094 ms. Twenty-five sequential seek-to-ready samples: median 61.26 ms, p95 92.57 ms. Five bursts (2,005 submitted seeks, intermediate requests coalescible): 1,874 ms total. All five final ticks were confirmed. After each of three rotations plus activity recreation, the same document remained active with 1,200 keys, rendered tick 2,398 and zero solid differences. PSS (KiB): 125,284 before open; 179,453 after open; 186,969 after seeking; 192,753 after recreations.
- **VFX:** five comparisons on the app's live 1080 × 1013 surface all passed; zero solid differences and highest D13 mean 0.05482. Tick 6 had the same statistics before and after critical trim and reverse seek. A standalone app pass is not the separate ordered mesh → VFX backend test.


### Additional emulator results

These are **debug x86_64 AVD** results using host-backed virtual graphics and an emulated display. Not a physical phone, Vulkan device, real ARM performance estimate or release sign-off. The Android emulator's virtual GLES path and native CPU exports are distinct from the desktop WebGPU reference.

- The third app build repeated the 48-frame edited-project pass (18,480 nonidentical pixels), stopping the live process only after 2,084 ms to confirmed recovery and restoring 49 ticks from 3,314 bytes. The five VFX checks again had zero solid differences. A clean-start settings write and fresh PID restored left hand and haptics off. Read-only provider handling passed: main thread responded in 1 ms during the held provider query, all three files arrived in order once, cancelled saves wrote nothing, the granted destination received two writes and desktop reopened them at 49 then 48 ticks with original rig hierarchy and extension data.
- Real platform output: 960 × 540 silent H.264 and GIF, 48/48 frames over 2.000 s at 24 fps. Minimum per-frame dark-ink overlap versus desktop at 240 × 135 was 99.07% (H.264) and 99.58% (GIF). This is foreground intersection-over-union, **not** per-pixel D13. The small 30 fps GIF lasted 4.800 s, 144 frames. The cumulative GIF timing fix kept every boundary within 5 ms (24 fps) or 3.34 ms (30 fps). The checker rejected pre-fix Windows JNI controls lasting 1.920 and 4.320 s. The Android-generated Pivot reopened on Android and desktop: 24 keys, 48 ticks, all 48 desktop comparisons passed D13 (four nonidentical pixels total).
- All three mobile timeline touch tests passed, including duration-grip cancellation without panning, easing, playback range, two-finger zoom, key moves, undo and cancelling an occupied-key replacement. The 12-key Sprint sample, Focus retaining its actual surface, post-pinch joint alignment on drawn pixels and Stretch toggling passed. The separate Add → Undo → Add test exposed stale selection after undo. A GIF share test passed alone but timed out opening the sample after the other Home tests. Both subsequently passed on the updated branch on API 26 and 36.1, including the complete Home class. Neither is covered by the standalone codec checks.
- Two additional runs with Android builds paused: long clip open-to-ready 1,336 / 2,143 ms; median seek-to-ready 95.48 / 122.83 ms and p95 133.65 / 196.80 ms. Bursts of 2,005 requests took 1,665 / 1,765 ms. PSS after three recreations was 185,127 / 193,620 KiB and all six post-recreation checks had zero solid differences. The substantial timing spread needs device profiling, not an FPS conversion.
