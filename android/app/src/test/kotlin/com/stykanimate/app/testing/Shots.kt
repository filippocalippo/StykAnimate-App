package com.stykanimate.app.testing

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.toArgb
import android.graphics.Bitmap
import app.cash.paparazzi.DeviceConfig
import app.cash.paparazzi.Paparazzi
import app.cash.paparazzi.Snapshot
import app.cash.paparazzi.SnapshotHandler
import com.android.resources.Density
import com.android.resources.NightMode
import com.android.resources.ScreenOrientation
import com.android.resources.ScreenRatio
import com.android.resources.ScreenSize
import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykColors
import com.stykanimate.app.stage.LocalStagePicture
import java.awt.image.BufferedImage
import java.io.File
import javax.imageio.ImageIO
import kotlin.math.abs

/**
 * The sizes every screen is shot at (docs/ANDROID-INTERFACE.md, "Testing", level 2), by their size in pixels and density,
 * never a device's name: a phone upright (1080 × 2340 at 420 dpi: 411 × 891 dp, the owner's Galaxy A26), the same phone on
 * its side, and a tablet on its side and upright (2560 × 1600 at 320 dpi: 1280 × 800 dp).
 */
enum class ShotSize(val id: String, val config: DeviceConfig) {
    PHONE("phone", device(1080, 2340, 420, ScreenOrientation.PORTRAIT, ScreenSize.NORMAL)),
    PHONE_SIDE("phone-side", device(2340, 1080, 420, ScreenOrientation.LANDSCAPE, ScreenSize.NORMAL)),
    TABLET("tablet", device(2560, 1600, 320, ScreenOrientation.LANDSCAPE, ScreenSize.XLARGE)),
    TABLET_UPRIGHT("tablet-upright", device(1600, 2560, 320, ScreenOrientation.PORTRAIT, ScreenSize.XLARGE)),
}

private fun device(width: Int, height: Int, dpi: Int, orientation: ScreenOrientation, size: ScreenSize, night: Boolean = false) = DeviceConfig(
    screenWidth = width,
    screenHeight = height,
    xdpi = dpi,
    ydpi = dpi,
    orientation = orientation,
    density = Density.create(dpi),
    ratio = ScreenRatio.LONG,
    size = size,
    nightMode = if (night) NightMode.NIGHT else NightMode.NOTNIGHT,
    released = "2026",
)

/** Physical pixels per logical pixel at this size. */
val ShotSize.density: Float get() = config.density.dpiValue / 160f

/** The stage's size in pixels at each size, as the last screenshot there laid it out: where a test's fingers go. */
val stageSizes = mutableMapOf<ShotSize, Pair<Int, Int>>()

/** [ShotSize] in the dark theme. */
fun ShotSize.dark(): DeviceConfig = config.let { device(it.screenWidth, it.screenHeight, it.xdpi, it.orientation, it.size, night = true) }

/**
 * Where the pictures go (`-Pstyk.shots=…`): `write` (the default) writes each to `android/app/build/shots/<name>.png`;
 * `record` also keeps it as the recorded picture (`build/shots-recorded/`); `compare` compares each with the recorded one
 * and fails for a difference, writing what differs to `build/shots-diff/`. A compared pixel differs when a channel is more
 * than 16 levels off; a picture differs when more than 0.1 % of its pixels do (text drawn by the computer's font stack
 * moves by a level or two between runs, never by a pixel's worth).
 */
class ShotWriter : SnapshotHandler {
    private val mode = System.getProperty("styk.shots", "write")
    private val out = File(System.getProperty("styk.shotsDir") ?: "build/shots")
    private val recorded = File(System.getProperty("styk.shotsRecorded") ?: "build/shots-recorded")
    private val failures = mutableListOf<String>()

    override fun newFrameHandler(snapshot: Snapshot, frameCount: Int, fps: Int): SnapshotHandler.FrameHandler = object : SnapshotHandler.FrameHandler {
        override fun handle(image: BufferedImage) {
            val name = snapshot.name ?: snapshot.testName.methodName
            write(image, out.resolve("$name.png"))
            // Layoutlib can log a composition exception, hand us a solid Activity background and
            // still report success. Keep the failed frame for diagnosis, never record it as golden.
            if (!hasVisibleContent(image)) {
                failures += "$name: blank capture, check the test XML for a layout or composition failure"
                return
            }
            when (mode) {
                "record" -> write(image, recorded.resolve("$name.png"))
                "compare" -> compare(name, image)
            }
        }

        override fun close() = Unit
    }

    private fun write(image: BufferedImage, file: File) {
        file.parentFile?.mkdirs()
        ImageIO.write(image, "png", file)
    }

    private fun compare(name: String, image: BufferedImage) {
        val file = recorded.resolve("$name.png")
        if (!file.isFile) {
            failures += "$name: no recorded picture (record them first with -Pstyk.shots=record)"
            return
        }
        val expected = ImageIO.read(file)
        if (expected.width != image.width || expected.height != image.height) {
            failures += "$name: ${image.width}×${image.height}, recorded ${expected.width}×${expected.height}"
            return
        }
        val diff = BufferedImage(image.width, image.height, BufferedImage.TYPE_INT_ARGB)
        var differing = 0
        for (y in 0 until image.height) for (x in 0 until image.width) {
            val a = image.getRGB(x, y)
            val b = expected.getRGB(x, y)
            val off = (0..3).maxOf { shift -> abs(((a ushr (shift * 8)) and 0xff) - ((b ushr (shift * 8)) and 0xff)) }
            if (off > 16) {
                differing++
                diff.setRGB(x, y, 0xffff0000.toInt())
            } else {
                diff.setRGB(x, y, (b and 0x00ffffff) or 0x30000000)
            }
        }
        if (differing > image.width * image.height / 1000) {
            write(diff, out.resolveSibling("shots-diff/$name.png"))
            failures += "$name: $differing pixels differ"
        }
    }

    override fun close() {
        check(failures.isEmpty()) { "screenshot verification failed:\n" + failures.joinToString("\n") }
    }
}

/** Coarse, bounded smoke check, independent of resolution. The reference diff remains pixel-exact. */
internal fun hasVisibleContent(image: BufferedImage): Boolean {
    var reference = 0
    var differing = 0
    for (y in 0 until image.height step (image.height / 48).coerceAtLeast(1)) {
        for (x in 0 until image.width step (image.width / 48).coerceAtLeast(1)) {
            val color = image.getRGB(x, y)
            if (color ushr 24 < 32) continue
            if (reference == 0) reference = color
            if ((0..2).any { channel ->
                    val shift = channel * 8
                    abs(((color ushr shift) and 255) - ((reference ushr shift) and 255)) > 16
                } && ++differing >= 3) return true
        }
    }
    return false
}

/** A Paparazzi rule that writes the pictures where [ShotWriter] says, at [size]. */
fun shots(size: ShotSize = ShotSize.PHONE): Paparazzi = Paparazzi(
    deviceConfig = size.config,
    theme = "android:Theme.Material.Light.NoActionBar",
    snapshotHandler = ShotWriter(),
    maxPercentDifference = 0.0,
)

/**
 * Shoots [content] at [size] in [dark] or light, named `<name>-<size>-<theme>`, with the stage's place painted from
 * [core]'s frame on show by the core's CPU painter.
 */
fun Paparazzi.shoot(name: String, size: ShotSize, dark: Boolean, core: CoreConnection?, content: @Composable () -> Unit) {
    // The test surface paints synchronously during composition, before StageArea’s theme effect runs.
    core?.setPasteboard((if (dark) StykColors.Dark else StykColors.Light).stage.toArgb())
    unsafeUpdateConfig(deviceConfig = if (dark) size.dark() else size.config)
    snapshot("$name-${size.id}-${if (dark) "dark" else "light"}") {
        CompositionLocalProvider(LocalStagePicture provides core?.let { stagePicture(it, size.density, size) }) {
            StykTheme(dark = dark) { content() }
        }
    }
}

/**
 * The stage's picture at a size in pixels, painted by the core's CPU painter: the stage gets a surface in memory of that
 * size and density (as the phone's surface view gives it), fits the artboard to it, and paints the frame it shows.
 */
fun stagePicture(core: CoreConnection, density: Float, size: ShotSize? = null): (Int, Int) -> ImageBitmap = { width, height ->
    if (size != null) stageSizes[size] = width to height
    val pixels = core.stageAt(width, height, density, publish = false)
    Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888).apply { setPixels(pixels, 0, width, 0, 0, width, height) }.asImageBitmap()
}
