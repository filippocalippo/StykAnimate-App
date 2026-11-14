package com.stykanimate.app

import android.graphics.Bitmap
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import android.view.FrameMetrics
import android.view.PixelCopy
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import android.view.Window
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.TouchInjectionScope
import androidx.compose.ui.test.junit4.AndroidComposeTestRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTouchInput
import androidx.test.platform.app.InstrumentationRegistry
import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.stage.STAGE_TAG
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * What the app's instrumented tests share (docs/ANDROID-INTERFACE.md, "Testing", level 3): real touches injected in the
 * app's own process by the Compose test rule (never `adb shell input`), the stage's pixels as the system shows them, the
 * frame timing of a gesture, and screenshots kept in the app's own storage (`scripts/android.mjs app-test` takes them back).
 */
typealias AppRule = AndroidComposeTestRule<*, MainActivity>

/** The running core of the app under test, once it has started. */
fun AppRule.core(timeoutMillis: Long = 20_000): CoreConnection {
    var core: CoreConnection? = null
    waitUntil(timeoutMillis) { core = (activity.application as StykApplication).core.connection; core != null }
    return core!!
}

/** Injects touches on the stage, in its own pixels: one finger, several, a hold, a drag (the rule's real multi-touch). */
fun AppRule.onStage(block: TouchInjectionScope.() -> Unit) {
    onNodeWithTag(STAGE_TAG).performTouchInput(block)
}

/** The stage's surface view (the engine's picture). */
fun AppRule.stageView(): SurfaceView = runOnUiThreadReturning { find(activity.window.decorView) ?: error("no stage on screen") }

private fun find(view: View): SurfaceView? = when (view) {
    is SurfaceView -> view
    is ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { find(view.getChildAt(it)) }
    else -> null
}

private fun <T> AppRule.runOnUiThreadReturning(block: () -> T): T {
    var result: Result<T>? = null
    runOnUiThread { result = runCatching(block) }
    return result!!.getOrThrow()
}

/** The stage's pixels as the system shows them (`PixelCopy` reads the buffer last queued to the surface). Off the main thread. */
fun AppRule.stagePixels(): Bitmap {
    val view = stageView()
    val bitmap = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888)
    val thread = HandlerThread("styk-pixel-copy").apply { start() }
    val done = CountDownLatch(1)
    var status = -1
    PixelCopy.request(view, bitmap, { result -> status = result; done.countDown() }, Handler(thread.looper))
    check(done.await(5, TimeUnit.SECONDS)) { "PixelCopy did not answer" }
    thread.quitSafely()
    check(status == PixelCopy.SUCCESS) { "PixelCopy failed: $status" }
    return bitmap
}

/**
 * Where a figure can be taken on the stage, as a person finds it (in the stage's own pixels): a red joint handle of the
 * selection, else a figure's stroke (a dark pixel with the white artboard close on both sides: pressing a segment's body
 * poses its joint), or null.
 */
fun AppRule.findJoint(): Offset? {
    val picture = stagePixels()
    val width = picture.width
    val pixels = IntArray(width * picture.height)
    picture.getPixels(pixels, 0, width, 0, 0, width, picture.height)
    val handle = pixels.indexOfFirst { pixel -> (pixel shr 16 and 0xff) > 200 && (pixel shr 8 and 0xff) < 60 && (pixel and 0xff) < 60 }
    if (handle >= 0) return Offset((handle % width).toFloat(), (handle / width).toFloat())
    fun white(index: Int) = index in pixels.indices && pixels[index] and 0xffffff == 0xffffff
    val reach = 12
    // The middle of the strokes found: a stick's body (a figure's very end is its artwork, which moves the figure).
    val strokes = pixels.indices.filter { index ->
        val pixel = pixels[index]
        val x = index % width
        x >= reach && x < width - reach && (pixel shr 16 and 0xff) < 90 && (pixel shr 8 and 0xff) < 90 && (pixel and 0xff) < 90 && white(index - reach) && white(index + reach)
    }
    val middle = strokes.getOrNull(strokes.size / 2) ?: return null
    return Offset((middle % width).toFloat(), (middle / width).toFloat())
}

/**
 * The frames the window drew while [block] ran, from the system's own frame metrics: how many, their median and 95th
 * percentile durations, and how many missed the display's refresh. Written to logcat (tag `StykMeasure`) as one line.
 */
fun AppRule.timeFrames(what: String, block: () -> Unit): FrameTimes {
    val durations = mutableListOf<Long>()
    val thread = HandlerThread("styk-frame-metrics").apply { start() }
    val window: Window = activity.window
    val listener = Window.OnFrameMetricsAvailableListener { _, metrics, _ -> synchronized(durations) { durations += metrics.getMetric(FrameMetrics.TOTAL_DURATION) } }
    runOnUiThread { window.addOnFrameMetricsAvailableListener(listener, Handler(thread.looper)) }
    try {
        block()
        waitForIdle()
    } finally {
        runOnUiThread { window.removeOnFrameMetricsAvailableListener(listener) }
        thread.quitSafely()
    }
    val refresh = activity.display?.refreshRate ?: 60f
    val budget = (1_000_000_000L / refresh).toLong()
    val sorted = synchronized(durations) { durations.sorted() }
    val times = FrameTimes(what, sorted.size, sorted.getOrElse(sorted.size / 2) { 0 } / 1e6, sorted.getOrElse((sorted.size * 95) / 100) { 0 } / 1e6, sorted.count { it > budget }, refresh)
    Log.i("StykMeasure", times.toString())
    return times
}

data class FrameTimes(val what: String, val frames: Int, val medianMillis: Double, val p95Millis: Double, val missed: Int, val refreshHz: Float) {
    override fun toString() = "$what: $frames frames at ${"%.0f".format(refreshHz)} Hz, median ${"%.1f".format(medianMillis)} ms, 95th ${"%.1f".format(p95Millis)} ms, $missed over the refresh"
}

/** The whole screen as the person sees it (the stage's surface included), kept as `shots/<name>.png` in the app's storage. */
fun AppRule.shot(name: String) {
    waitForIdle()
    val screen = InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot() ?: return
    val folder = File(activity.getExternalFilesDir(null), "shots").apply { mkdirs() }
    File(folder, "$name.png").outputStream().use { screen.compress(Bitmap.CompressFormat.PNG, 100, it) }
}
