package com.stykanimate.app.testing

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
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
    private val out = File(System.getProperty("styk.shotsDir", "build/shots"))
    private val recorded = File(System.getProperty("styk.shotsRecorded", "build/shots-recorded"))
    private val failures = mutableListOf<String>()

    override fun newFrameHandler(snapshot: Snapshot, frameCount: Int, fps: Int): SnapshotHandler.FrameHandler = object : SnapshotHandler.FrameHandler {
        override fun handle(image: BufferedImage) {
            val name = snapshot.name ?: snapshot.testName.methodName
            write(image, out.resolve("$name.png"))
            when (mode) {
                "record" -> write(image, recorded.resolve("$name.png"))
                "compare" -> compare(name, image)
            }
        }

        override fun close() = Unit
    }

    private fun write(image: BufferedImage, file: File) {
        file.parentFile.mkdirs()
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
            write(diff, out.parentFile.resolve("shots-diff/$name.png"))
            failures += "$name: $differing pixels differ"
        }
    }

    override fun close() {
        check(failures.isEmpty()) { "the pictures differ from the recorded ones:\n" + failures.joinToString("\n") }
    }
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
 * [core]'s frame on show (the core's CPU painter; until the library paints, a flat artboard of the canvas's shape).
 */
fun Paparazzi.shoot(name: String, size: ShotSize, dark: Boolean, core: CoreConnection?, content: @Composable () -> Unit) {
    unsafeUpdateConfig(deviceConfig = if (dark) size.dark() else size.config)
    snapshot("$name-${size.id}-${if (dark) "dark" else "light"}") {
        CompositionLocalProvider(LocalStagePicture provides core?.let { stagePicture(it, dark, size.config.density.dpiValue / 160f) }) {
            StykTheme(dark = dark) { content() }
        }
    }
}

/**
 * The stage's picture at a size in pixels: the core's CPU painter when the library paints, else a white artboard of the
 * canvas's shape, fitted as the core fits it (its viewport's margins: 28 at the sides, 24 above and below, in dp), on the
 * stage's colour of the theme. Test-only: the interface itself never draws the artboard.
 */
fun stagePicture(core: CoreConnection, dark: Boolean, density: Float): (Int, Int) -> ImageBitmap = { width, height ->
    val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
    val painted = runCatching { core.testing.paint(width, height) }.getOrNull()
    val pixels = painted ?: run {
        val stage = core.stage.value
        val (cw, ch) = if (stage.canvasWidth > 0) stage.canvasWidth to stage.canvasHeight else 960 to 540
        val scale = minOf((width - 56f * density) / cw, (height - 48f * density) / ch)
        val w = (cw * scale).toInt()
        val h = (ch * scale).toInt()
        val x0 = (width - w) / 2
        val y0 = (height - h) / 2
        val ground = if (dark) 0xFF111217.toInt() else 0xFFF5F6F9.toInt()
        IntArray(width * height) { index -> if (index % width - x0 in 0 until w && index / width - y0 in 0 until h) 0xFFFFFFFF.toInt() else ground }
    }
    bitmap.setPixels(pixels, 0, width, 0, 0, width, height)
    bitmap.asImageBitmap()
}
