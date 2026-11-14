# Third-party notices

StykAnimate is licensed under the GNU GPL, version 3 or later (see [LICENSE](LICENSE)). It includes or distributes the following third-party components under their own licenses. Each license text is kept next to the component.

## Included in this repository

| Component | Use | License | License text |
| --- | --- | --- | --- |
| [resvg](https://github.com/RazrFalcon/resvg) (WebAssembly build) | Rendering SVG to images | MPL-2.0 | [vendor/resvg/LICENSE](vendor/resvg/LICENSE), [NOTICE](vendor/resvg/NOTICE.md) |
| [opentype.js](https://github.com/opentypejs/opentype.js) | Font outlines for text | MIT | [vendor/text/opentype.LICENSE](vendor/text/opentype.LICENSE) |
| [Noto Sans](https://fonts.google.com/noto) | Default text font | SIL OFL 1.1 | [vendor/text/OFL.txt](vendor/text/OFL.txt) |
| [Zstandard](https://github.com/facebook/zstd) (compiled into the engine's WebAssembly modules and its Android library through the [zstd](https://github.com/gyscos/zstd-rs) crate, MIT) | Compressed project sections | BSD-3-Clause | [engine/licenses/zstd.LICENSE](engine/licenses/zstd.LICENSE) |
| [Gradle wrapper](https://gradle.org) (`android/gradle/wrapper/gradle-wrapper.jar`, `android/gradlew`) | Runs the Android project's pinned Gradle | Apache-2.0 | [gradle.org/license](https://github.com/gradle/gradle/blob/master/LICENSE) |
| [Inter and Inter Tight](https://rsms.me/inter/) | Interface fonts and the logo wordmark | SIL OFL 1.1 | [assets/fonts/OFL-Inter.txt](assets/fonts/OFL-Inter.txt), [assets/fonts/OFL-InterTight.txt](assets/fonts/OFL-InterTight.txt), [assets/brand/Inter-LICENSE.txt](assets/brand/Inter-LICENSE.txt) |
| [sticknodes-rs](https://github.com/vinceTheProgrammer/sticknodes-rs) | Adapted Stick Nodes format-reading logic (the engine's Stick Nodes importer) | MIT | [engine/crates/styk-sticknodes/THIRD_PARTY_NOTICES.md](engine/crates/styk-sticknodes/THIRD_PARTY_NOTICES.md) |

## Compiled into native front ends

The application core for native front ends (`engine/crates/styk-core` and the crates beside it, [docs/native/README.md](docs/native/README.md)) is not part of the desktop or browser app. An app built on it, such as the Android app, includes these besides the engine's:

| Component | Use | License | License text |
| --- | --- | --- | --- |
| [ICU4X](https://github.com/unicode-org/icu4x) 1.4 (`icu_decimal`, `icu_plurals`, `icu_collator`, `icu_locid`, `icu_provider` and their data crates, with `fixed_decimal`, `tinystr`, `writeable`, `zerovec`, `yoke`, `zerofrom`, `litemap`) | Plural rules, number formats and sorting in the interface's languages (CLDR data) | Unicode-3.0 | [engine/licenses/icu4x.LICENSE](engine/licenses/icu4x.LICENSE) |
| [unicode-normalization](https://github.com/unicode-rs/unicode-normalization), with `tinyvec` | Normalising text as the text tool's fonts expect it | MIT or Apache-2.0 (`tinyvec`: Zlib, Apache-2.0 or MIT) | In each crate's sources |
| [ring](https://github.com/briansmith/ring) | Random numbers from the operating system; on Windows also the updater's checks of the feed's signature and the installer's hash | ISC and Apache-2.0 (code from BoringSSL) | [engine/licenses/ring.LICENSE](engine/licenses/ring.LICENSE) |
| [rustls](https://github.com/rustls/rustls), `rustls-webpki`, `rustls-pki-types`, [ureq](https://github.com/algesten/ureq), `ureq-proto`, `http`, `httparse`, `bytes`, `base64`, `percent-encoding`, `utf8-zero`, `subtle`, `untrusted`, `zeroize` | The Windows updater's HTTPS downloads (Windows builds only) | Apache-2.0, ISC, MIT or BSD-3-Clause, as each crate states | In each crate's sources |
| [webpki-roots](https://github.com/rustls/webpki-roots) | The root certificates the Windows updater trusts (Windows builds only) | CDLA-Permissive-2.0 | [engine/licenses/webpki-roots.LICENSE](engine/licenses/webpki-roots.LICENSE) |
| `getrandom`, `ryu`, `itoa`, `stable_deref_trait`, `utf8_iter`, `utf16_iter`, `write16`, `utf_types`, and on Windows `windows-sys` 0.52 with `windows-targets` | Small helpers of the crates above | MIT or Apache-2.0 (`ryu`: Apache-2.0 or BSL-1.0) | In each crate's sources |
| [libc](https://github.com/rust-lang/libc) (Linux and Android builds) | The system calls of the files, settings and recovery services: `flock`, `renameat2` | MIT or Apache-2.0 | In the crate's sources |
| [Lucide](https://lucide.dev) icons (`engine/crates/styk-design/icons/`, the same set as `src/icons.mjs`) | Interface icons | ISC (some icons from Feather, MIT) | [engine/licenses/lucide.LICENSE](engine/licenses/lucide.LICENSE) |
| [Inter and Inter Tight](https://rsms.me/inter/) as TrueType (`engine/crates/styk-design/fonts/`) | Interface fonts | SIL OFL 1.1 | [assets/fonts/OFL-Inter.txt](assets/fonts/OFL-Inter.txt), [assets/fonts/OFL-InterTight.txt](assets/fonts/OFL-InterTight.txt) |

## Bundled in desktop releases

| Component | Use | License | License text |
| --- | --- | --- | --- |
| [FFmpeg](https://ffmpeg.org) (via imageio-ffmpeg) | Video encoding, run as a separate program | GPL-3.0 | [scripts/licenses/ffmpeg/COPYING.GPLv3](scripts/licenses/ffmpeg/COPYING.GPLv3) |
| [imageio-ffmpeg](https://github.com/imageio/imageio-ffmpeg) | Supplies the FFmpeg binary | BSD-2-Clause | [scripts/licenses/ffmpeg/IMAGEIO-FFMPEG-LICENSE.txt](scripts/licenses/ffmpeg/IMAGEIO-FFMPEG-LICENSE.txt) |
| [Electron](https://www.electronjs.org) and Chromium | Desktop runtime | MIT and Chromium's licenses | Shipped as `LICENSE.electron.txt` and `LICENSES.chromium.html` in every desktop build |
| Python and the packages in [`backend/requirements-fast.txt`](backend/requirements-fast.txt) | The local codec service, packaged with PyInstaller | PSF and each package's license | Included in the packaged codec service |

## Bundled in the Android app, its library and its test host

| Component | Use | License | License text |
| --- | --- | --- | --- |
| [jni](https://github.com/jni-rs/jni-rs) and jni-sys (Rust crates), with what jni uses: cesu8 (MIT or Apache-2.0), combine, bytes (MIT), memchr (MIT or Unlicense), thiserror 1 (MIT or Apache-2.0) | The JNI binding of `libstyk_android.so` | MIT or Apache-2.0 | In each crate's package |
| [ndk-sys](https://github.com/rust-mobile/ndk) (Rust crate) | The NDK's window functions (`ANativeWindow`) | MIT or Apache-2.0 | In the crate's package |
| [log](https://github.com/rust-lang/log) (Rust crate) | wgpu's warnings sent to logcat | MIT or Apache-2.0 | In the crate's package |
| [Kotlin standard library](https://kotlinlang.org) | The Kotlin library module, the app and the test host | Apache-2.0 | [kotlinlang.org](https://github.com/JetBrains/kotlin/blob/master/license/LICENSE.txt) |
| [Jetpack Compose](https://developer.android.com/jetpack/compose) (`androidx.compose` runtime, ui, foundation, animation, material3 and what they use: AndroidX collection, annotation, emoji2, profileinstaller, savedstate, graphics) | The app's interface (`android/app`) | Apache-2.0 | [android.googlesource.com](https://android.googlesource.com/platform/frameworks/support/+/androidx-main/LICENSE.txt) |
| AndroidX [Activity](https://developer.android.com/jetpack/androidx/releases/activity) (activity-compose), [Lifecycle](https://developer.android.com/jetpack/androidx/releases/lifecycle) (runtime, runtime-compose, viewmodel), [Core](https://developer.android.com/jetpack/androidx/releases/core) (core-ktx) | The app's activity, its lifecycle and back handling | Apache-2.0 | [android.googlesource.com](https://android.googlesource.com/platform/frameworks/support/+/androidx-main/LICENSE.txt) |
| [kotlinx.coroutines](https://github.com/Kotlin/kotlinx.coroutines) | Compose's and the app's work off the main thread | Apache-2.0 | [github.com](https://github.com/Kotlin/kotlinx.coroutines/blob/master/LICENSE.txt) |
| [Inter and Inter Tight](https://rsms.me/inter/) (`engine/crates/styk-design/fonts/`, copied into the app's font resources at build time) | The app's interface fonts | SIL OFL 1.1 | [assets/fonts/OFL-Inter.txt](assets/fonts/OFL-Inter.txt), [assets/fonts/OFL-InterTight.txt](assets/fonts/OFL-InterTight.txt) |

The other Rust crates compiled into `libstyk_android.so` are the engine's own dependencies, those of the WebAssembly modules (`engine/Cargo.lock`, MIT, Apache-2.0 and compatible licenses). The instrumented tests' packages also hold AndroidX Test, Compose's test libraries and JUnit (Apache-2.0, EPL-1.0), and the app's tests on the computer use [Paparazzi](https://github.com/cashapp/paparazzi) and the layout library it runs (Apache-2.0); none of them is shipped.

npm dependencies are listed with their licenses in [package-lock.json](package-lock.json).

## Compatibility

Pivot Animator and Stick Nodes are the property of their respective owners. StykAnimate reads and writes their file formats for interoperability and is not affiliated with or endorsed by them.
