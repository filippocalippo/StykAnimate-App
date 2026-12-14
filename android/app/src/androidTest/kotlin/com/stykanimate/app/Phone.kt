package com.stykanimate.app

import android.app.Activity
import android.app.Application
import android.content.Intent
import android.graphics.Bitmap
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.util.Log
import android.view.FrameMetrics
import android.view.InputDevice
import android.view.MotionEvent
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
import kotlin.math.hypot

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

/**
 * Start a real singleTask VIEW/SEND just like another app. MainActivity.setIntent() correctly adopts
 * the handoff; ActivityScenario incorrectly stops observing the same Activity when its launch intent
 * changes. Restore only the test runner's launch identity, *after* the app dispatched the new intent
 * and *before* the test runner inspects RESUMED. A missing or misdelivered handoff is a test failure.
 */
fun AppRule.deliverDocument(intent: Intent) {
    val target = activity
    val original = target.intent
    val answered = CountDownLatch(1)
    val observer = object : Application.ActivityLifecycleCallbacks {
        override fun onActivityResumed(activity: Activity) {
            if (activity !== target || !intent.filterEquals(activity.intent)) return
            activity.intent = original
            answered.countDown()
        }
        override fun onActivityCreated(activity: Activity, state: Bundle?) = Unit
        override fun onActivityStarted(activity: Activity) = Unit
        override fun onActivityPaused(activity: Activity) = Unit
        override fun onActivityStopped(activity: Activity) = Unit
        override fun onActivitySaveInstanceState(activity: Activity, state: Bundle) = Unit
        override fun onActivityDestroyed(activity: Activity) = Unit
    }
    target.application.registerActivityLifecycleCallbacks(observer)
    try {
        runOnUiThread { target.startActivity(intent) }
        check(answered.await(10, TimeUnit.SECONDS)) { "No single-task delivery of ${intent.action}" }
        waitForIdle()
    } finally {
        target.application.unregisterActivityLifecycleCallbacks(observer)
        runOnUiThread { target.intent = original }
    }
}

/** Instrumentation reuses the process and its documents when JUnit recreates the Activity between tests. */
fun AppRule.homeCore(): CoreConnection {
    val core = core()
    waitUntil(10_000) { core.registry.value.commands.isNotEmpty() && (core.home.value.shown || core.documents.value.active != 0L) }
    if (!core.home.value.shown) core.run("home")
    waitUntil(10_000) { core.home.value.shown && core.home.value.canvases.isNotEmpty() }
    waitForIdle()
    return core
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
    try {
        PixelCopy.request(view, bitmap, { result -> status = result; done.countDown() }, Handler(thread.looper))
        check(done.await(5, TimeUnit.SECONDS)) { "PixelCopy did not answer" }
        check(status == PixelCopy.SUCCESS) { "PixelCopy failed: $status" }
        return bitmap
    } finally {
        thread.quitSafely()
    }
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
    try {
        picture.getPixels(pixels, 0, width, 0, 0, width, picture.height)
    } finally {
        picture.recycle()
    }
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

/** Keep the same projected target for the commit and the subsequent two-finger Undo. */
internal data class PoseDrag(val timing: FrameTimes, val displacement: () -> Double?)

internal fun AppRule.dragProjectedJoint(core: CoreConnection, label: String): PoseDrag {
    val rule = this
    // PixelCopy above proves the surface isn't blank; Compose draws handles separately. Target the
    // most isolated *movable joint*, not the median dark pixel (often a crossing of several figures).
    rule.waitUntil(10_000) { core.stage.value.ready && core.stage.value.handles.isNotEmpty() }
    val marks = core.stage.value.handles
    val joint = checkNotNull(marks.filter { !it.root && !it.fixed && !it.connector && it.radius > 0.0 }
        .maxByOrNull { candidate ->
            marks.filter { it != candidate }.minOfOrNull { hypot(it.x - candidate.x, it.y - candidate.y) } ?: 0.0
        }) { "No projected movable joint: $marks" }
    fun displacement() = core.stage.value.handles.firstOrNull { it.uid == joint.uid && it.joint == joint.joint }
        ?.let { hypot(it.x - joint.x, it.y - joint.y) }

    // Dispatch at real display cadence through the window, not a series of performTouchInput
    // blocks. Re-querying Compose semantics during an in-flight pose caused SnapshotStateObserver
    // to cross threads on API 36.1. The input still traverses the actual nested Android stage.
    val stage = rule.stageView()
    val location = IntArray(2)
    rule.runOnUiThread { stage.getLocationInWindow(location) }
    val point = Offset(joint.x.toFloat(), joint.y.toFloat()) * stage.resources.displayMetrics.density
    check(point.x in 0f..stage.width.toFloat() && point.y in 0f..stage.height.toFloat())
    val delta = Offset(if (point.x < stage.width * .7f) stage.width * .17f else -stage.width * .17f,
        if (point.y > stage.height * .3f) -stage.height * .12f else stage.height * .12f)
    val start = SystemClock.uptimeMillis()
    fun finger(action: Int, progress: Float) {
        val at = point + delta * progress + Offset(location[0].toFloat(), location[1].toFloat())
        rule.runOnUiThread {
            val props = MotionEvent.PointerProperties().apply {
                id = 0
                toolType = MotionEvent.TOOL_TYPE_FINGER
            }
            val coords = MotionEvent.PointerCoords().apply { x = at.x; y = at.y; pressure = 1f; size = .2f }
            val event = MotionEvent.obtain(start, SystemClock.uptimeMillis(), action, 1, arrayOf(props),
                arrayOf(coords), 0, 0, 1f, 1f, 0, 0, InputDevice.SOURCE_TOUCHSCREEN, 0)
            try {
                check(rule.activity.dispatchTouchEvent(event)) { "Stage did not handle touch at $at" }
            } finally {
                event.recycle()
            }
        }
    }
    val pose = rule.timeFrames(label) {
        try {
            finger(MotionEvent.ACTION_DOWN, 0f)
            for (step in 1..36) {
                SystemClock.sleep(16) // model a 60 Hz finger, including intermediate rendered motion
                finger(MotionEvent.ACTION_MOVE, step / 36f)
                if (step == 18) rule.waitUntil(5_000) { core.editor.value.gesture.isNotEmpty() }
            }
            finger(MotionEvent.ACTION_UP, 1f)
            rule.waitUntil(5_000) {
                core.editor.value.undo && core.stage.value.ready && (displacement() ?: 0.0) > 1.0
            }
        } catch (failure: Throwable) {
            rule.shot("pose-diagnostic")
            throw AssertionError("Target $joint; editor ${core.editor.value}; stage ${core.stage.value}", failure)
        }
    }
    return PoseDrag(pose, ::displacement)
}

/**
 * The frames the window drew while [block] ran, from the system's own frame metrics: how many, their median and 95th
 * percentile durations, and how many missed the display's refresh. Written to logcat (tag `StykMeasure`) as one line.
 */
fun AppRule.timeFrames(what: String, block: () -> Unit): FrameTimes {
    val durations = mutableListOf<Long>()
    val thread = HandlerThread("styk-frame-metrics").apply { start() }
    val window: Window = activity.window
    val handler = Handler(thread.looper)
    val listener = Window.OnFrameMetricsAvailableListener { _, metrics, _ ->
        val duration = metrics.getMetric(FrameMetrics.TOTAL_DURATION)
        if (duration >= 0L) synchronized(durations) { durations += duration }
    }
    runOnUiThread { window.addOnFrameMetricsAvailableListener(listener, handler) }
    try {
        block()
        waitForIdle()
    } finally {
        runOnUiThread { window.removeOnFrameMetricsAvailableListener(listener) }
        val drained = CountDownLatch(1)
        handler.post { drained.countDown() }
        thread.quitSafely()
        check(drained.await(5, TimeUnit.SECONDS)) { "FrameMetrics callbacks stalled" }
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
    try {
        File(folder, "$name.png").outputStream().use { check(screen.compress(Bitmap.CompressFormat.PNG, 100, it)) }
    } finally {
        screen.recycle()
    }
}
