# Android editor preview

This is a **private test build**, not a mobile release or a claim that every desktop command is available. The Android app
runs the Rust editor, renderer, history, file formats and export pipeline. Compose is the phone interface, not a WebView
and not a second project format. The desktop reference used here is the signed-off **v1.3.2** source tag. The separately
developed Blocks branch is not part of that tag.

## Start with a copy

1. The phone APK targets **64-bit ARM, Android 8.0 (API 26) or newer**. The emulator build is x86_64. The app ID
   is `com.stykanimate.app`, version `0.1.0`, code 1. Its debug signing certificate is not a store release identity.
   If a build with another signature is already installed, **do not uninstall it before exporting your work**:
   uninstalling or clearing storage removes local recovery, the private library and unexported files.
2. Open **Sprint** on Home. Move one joint, briefly play, undo, move a different pose and save through the system picker.
   Close it and open the saved copy, rather than relying on the card in Home.
3. For an existing desktop project, keep the original and a backup on the PC. Test with a separate copy. A writable
   destination can be replaced by Save; a read-only document needs a new destination. A provider can revoke access,
   disappear or reject a write. If saving fails, keep the tab open and choose **Save As** on its notice.
   Select a different location. Recovery is a crash safeguard, not a version archive or cloud sync.
   The export service can request notifications. The legacy gallery path declares storage access only up to API 28.
   These are not needed to open and save a project through Android's document picker.
4. Save the edited file, transfer it back, open it in desktop StykAnimate and inspect the animation before adopting it.
   A phone-rendered GIF or movie alone cannot prove that the project remains editable.

## What has been exercised

Evidence below is scoped to the named fixtures and workflows. A green check in one row says nothing about a different
rig, vendor encoder, external file provider or unmeasured device. See [the screen guide](ANDROID-INTERFACE.md),
[panel evidence](ANDROID-EDITOR-PARITY.md) and [the verification driver](ANDROID-VERIFICATION.md).

| Area | Available and checked | Still to qualify |
| --- | --- | --- |
| Home and projects | New, starting examples, switching, import, editing, save, reopen, Save As, back/dismiss, preferences and background recovery. Repeated opens check a real stage image and the live document identity. | Untrusted, unavailable or quota-limited third-party providers, large private libraries, and device low-storage behavior. There is no native Classroom login or automatic online sync. |
| Stage | Touch joints, fit, pan, two-finger pinch, Undo/Redo, selective modifiers, settings and orientation changes. Desktop worker picking and touch tests cover ambiguity between a selected joint and empty-canvas pinch. | Real multi-touch controllers, pens and palm rejection. Check battery, sustained interaction and OS interruptions on hardware. |
| Animation | Simple cards, Advanced rows, exposure duration, frame/range controls, key moves, easing, playback range, cancellation and Undo. The advanced sheet shows the union of keys across tracks: inserting on one layer need not add just one visible card. | Unusual nested movie clips, very large selections, exotic rigs and every desktop shortcut or command. |
| Artwork | Shared edit commands for Draw, selection, floating pixels, masks, colour sampling, Build, effects, camera and the app-private Library. See the [editor matrix](ANDROID-EDITOR-PARITY.md) for what each test actually edits. | Full device parity for heavy effects, complex branches, every imported style and long drawing sessions. Clipboard and trash are app-local. |
| Sound | Picker import of a generated WAV, gain, split, waveform, editable project round-trip, and decoded H.264/AAC timing. | Different vendor codecs, audio focus interruptions and real speaker latency. |
| Output | Native project, selected rig, a single transparent PNG, a 48-frame ordered ZIP, GIF, MP4 and Pivot. The automated test validates the exported bytes, not just completion of a progress bar. | Other codecs offered by individual devices, odd dimensions beyond the tested corpus, gallery permission behavior, external share recipients and large destinations. |

## Evidence by execution environment

- **Windows host, not a phone.** The JavaScript regression suite passed 2,955 tests, with 21 skipped. The Android Rust
  crate passed 62 host tests including surface recovery, transport wakeups and scrub ordering. The binding and app passed 39 and 84 JVM flow tests
  respectively. A host GPU comparison on Vulkan and GLES passed all 16 image comparisons, with three forced device
  losses per backend. These results do not demonstrate that a physical phone accepts a particular GPU or codec.
- **Desktop → live Android app → desktop.** The desktop editor saved a 24-key / 48-tick animation. On the x86_64
  emulator, a drag, Undo and Redo changed the first pose. After saving, a further unsaved change produced 49 ticks.
  A forced stop and a new process recovered the unsaved revision; the manually saved file still contained 48 ticks.
  A fresh desktop process reopened the edited file; 46 unaffected ticks were identical, and all 48 phone-exported
  frames passed the [image comparison](ANDROID-VERIFICATION.md). In a second test the read-only source survived a
  cancelled Save As and two writes to a new provider URI. The desktop reopened that destination at 49 then 48 ticks.
  Refusing the next write before open preserved the 48-tick destination and left the edit dirty. The attempted
  49-tick copy and the eventual retry both reopened on desktop. This does not guarantee that a remote provider
  which truncates before failing will preserve its old version.
- **Android x86_64 emulators.** Tests cover Android 8.0 and Android 16 (API 36; the primary image is 36.1).
  They use dedicated virtual profiles, debug apps and synthetic fixtures. An instrumented slow provider, test-only
  process switches and forced memory pressure are not physical-device measurements. The primary image checked the
  effect fixture at 0, 6, 12, 18 and back to 6 after a critical trim; all five checks had zero solid-pixel errors.
  Both systems passed 19 interaction tests in 13 classes, including twelve alternating project opens, playback
  without further input, phone timeline gestures, Build, effects, paint, camera and Library operations.
  The legacy AAC test checks the final 10 ms of an audio clip that ends at the video boundary, not just its start.
  GIF cadence at 24 and 30 frames/s now spans exactly 2.000 and 4.800 seconds respectively. The 48-frame H.264
  export covered 2.000 seconds. A genuine Pivot round-trip was reopened and compared by the desktop.
- **Italian interface.** Both emulator images switched the app language, opened the translated running example,
  navigated to project sharing and verified the pluralized count and enabled action. The 193 layout captures
  include compact Italian Home and the landscape editor. These are nonblank-image checks, not usability testing.
  On API 26 one earlier panel test timed out during AndroidX Activity teardown after capturing the committed
  edit. The complete three-test panel class passed in a fresh test process; keep the lifecycle issue on the
  device checklist rather than treating a passing rerun as an explanation.
- **ARM64 build only.** Check the APK signature, package, native ABI, ELF and ZIP alignment before handing it to a
  tester. Matching the JVM code with the x86_64 build is useful, but it does not execute the ARM library. No result
  here establishes a successful install or runtime on physical ARM64 hardware.

## Performance: compare like with like

The large fixture has 1,200 keys and 2,400 ticks. Measurements below use the driver’s submit-to-confirmed-stage
signal for **25 independent seeks**, not touch-to-photon timing or an FPS claim. The 2,005-command burst also exercises
coalescing: not every command is expected to produce a separate presented frame.

| Environment | Median | p95 | Interpretation |
| --- | ---: | ---: | --- |
| Forced CPU, before retaining an unchanged window | 168.35 ms | 290.66 ms | 50 presentations for 25 samples. |
| Forced CPU after retention | 51.92 ms | 83.49 ms | 25 presentations; three recreated stages passed comparison. |
| Fresh emulator, normal virtual GLES | 36.69 ms | 57.87 ms | Cold-start example, not a minimum guarantee. |
| Earlier quiet, longer-lived emulator runs | 95–123 ms | 134–197 ms | Configuration, renderer age and host load matter. |

A separate comparison used the same five seek bursts before and after the render queue began retaining
only the last **consecutive absolute** seek. The 2,005 requests took 1,505 then 336 ms on the API 26 CPU
emulator, and 2,512 then 677 ms on the API 36.1 GLES emulator. The corresponding later independent seek
medians / p95s were 39.28 / 75.52 ms and 68.59 / 97.23 ms. Each of the three recreated windows still
showed the correct frame. These are individual runs, not controlled hardware speedups: host load, how long the
emulator has been running and GPU scheduling vary. Serialized host tests cover barriers around edits,
queries, surface changes, compound batches and invalid records.

Under severe virtual GPU stalls the median has exceeded 300 ms. An overloaded emulator also reported a surface
configuration failure while resizing. A failed configuration must leave the target unavailable; acquiring a frame on
that target is invalid. The native regression injects the failure, checks that the renderer refuses the invalid target
and exercises bounded recovery. Never infer physical-device performance from host JNI costs or simply hide a skipped GPU
backend. The emulator's excluded virtual Vulkan driver is not the phone's Vulkan driver.

## Before any release decision

1. On at least one lower-end ARM phone and one current device, verify cold install, update in place, an existing
   project and a dirty document with the OS reclaiming the process. Use a provider outside the app, plus a revoked
   grant, a cancelled picker and near-full storage. Verify the original, recovery and destination independently.
2. Re-run the stage corpus on real Vulkan and GLES devices, including a Mali device. Record the actual backend,
   wrong/blank frames, cold and warm latency distributions, PSS and thermal behavior under sustained playback,
   pinch, scrub, animation and rotation. Exercise GPU or surface loss and application backgrounding.
3. Check pen pressure, palm cancellation, text input, large type, handedness, accessibility, a small phone and tablet.
   Reopen saved copies of complex rigs and effects on desktop before extending any compatibility claim.
4. Inspect the first and final decoded audio samples, full video duration and frame count on vendor encoders. Verify
   the final gallery or document-provider result, not only the staged bytes. Repeat long exports with cancellation.
5. Audit unsupported commands, localization, signing, data migration and crash handling. Keep release credentials,
   personal source files and generated test data out of the repository.

Build instructions are in [Android](ANDROID.md). The fixture commands and diagnostics are in
[Android verification](ANDROID-VERIFICATION.md). Do not point the diagnostic runner at a personal profile.
