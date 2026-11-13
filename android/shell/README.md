# The engine's test host

**This is not StykAnimate's app and not its interface.** It is one activity with a `SurfaceView` that the engine's stage
(`:styk`) draws on: the instrumented tests run in it, and it shows a project on a device for a look at the engine. Its
application id, `com.stykanimate.shell`, is never released. The product's Kotlin interface is a later module.

- Build: `npm run android:build` from the repository root. Tests: `npm run android:test` (docs/ANDROID.md, "Running the tests").
- Look at a project on a device: `adb install android/shell/build/outputs/apk/debug/shell-debug.apk`, push a file into the
  app's own folder, which it reads without a permission (`adb push scene.styk /sdcard/Android/data/com.stykanimate.shell/files/`),
  then `adb shell am start -n com.stykanimate.shell/.ShellActivity -d file:///sdcard/Android/data/com.stykanimate.shell/files/scene.styk`. It plays in a loop;
  `adb logcat -s styk StykShell` shows which backend draws and what the engine reports.
- The tests choose the stage's backends with the intent extra `com.stykanimate.shell.BACKENDS` (names: `VULKAN`, `GLES`, `CPU`).

Debug signing only: there is no keystore, signing configuration or secret here, and there must not be.
