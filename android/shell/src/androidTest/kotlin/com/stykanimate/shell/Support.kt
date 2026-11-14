package com.stykanimate.shell

import android.content.Intent
import android.graphics.Bitmap
import android.os.Debug
import android.os.HandlerThread
import android.os.Handler
import android.util.Log
import android.view.PixelCopy
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import com.stykanimate.engine.Backend
import com.stykanimate.engine.LiveResources
import com.stykanimate.engine.Parity
import com.stykanimate.engine.StageStatus
import com.stykanimate.engine.StykDocument
import com.stykanimate.engine.StykStage
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** How long a frame may take on a slow emulator (software graphics, a busy computer). */
const val FRAME_TIMEOUT_MILLIS = 120_000L

/** The measurement lines `npm run android:test` collects from logcat. */
fun measure(line: String) {
    Log.i("StykMeasure", line)
}

/** A file of the instrumented tests' assets: `fixtures/` (the repository's) or the generated workloads. */
fun asset(path: String): ByteArray = InstrumentationRegistry.getInstrumentation().context.assets.open(path).use { it.readBytes() }

fun assetExists(path: String): Boolean = runCatching { InstrumentationRegistry.getInstrumentation().context.assets.open(path).close() }.isSuccess

/** Opens a repository fixture by its file name. */
fun fixture(name: String, threads: Int = StykDocument.DEFAULT_THREADS): StykDocument =
    StykDocument.open(asset("fixtures/$name"), name.substringAfterLast('.'), name.substringBeforeLast('.'), threads)

/** The test host, its stage drawing with `backends` (all three, in order, when null). */
fun launch(backends: List<Backend>? = null, refuse: Backend? = null): ActivityScenario<ShellActivity> {
    val context = InstrumentationRegistry.getInstrumentation().targetContext
    val intent = Intent(context, ShellActivity::class.java)
    if (backends != null) intent.putExtra(ShellActivity.EXTRA_BACKENDS, backends.map { it.name }.toTypedArray())
    if (refuse != null) intent.putExtra(ShellActivity.EXTRA_REFUSE_BACKEND, refuse.name)
    return ActivityScenario.launch(intent)
}

fun ActivityScenario<ShellActivity>.stage(): StykStage {
    var stage: StykStage? = null
    onActivity { stage = it.held.stage }
    return stage!!
}

/** Polls the stage until `until` holds (the status changes on the render thread); a stage that fails fails the test unless `allowFailure`. */
fun StykStage.waitFor(what: String, timeoutMillis: Long = FRAME_TIMEOUT_MILLIS, allowFailure: Boolean = false, until: (StageStatus) -> Boolean): StageStatus {
    val deadline = System.nanoTime() + timeoutMillis * 1_000_000
    while (true) {
        val status = status
        if (until(status)) return status
        if (status.failed) {
            if (allowFailure) return status
            fail("$what: the stage failed: $failure")
        }
        if (System.nanoTime() > deadline) fail("$what: not within $timeoutMillis ms: $status")
        Thread.sleep(10)
    }
}

/** Shows `tick` of `document` and waits until the frame is presented. */
fun StykStage.showAndWait(document: StykDocument?, tick: Int): StageStatus {
    val before = status.presented
    show(document, tick)
    return awaitPresented(before, FRAME_TIMEOUT_MILLIS)
}

/**
 * Reads the stage's surface back as the system shows it (PixelCopy reads the buffer last queued to the SurfaceView's surface)
 * and compares it with the CPU rasterizer's picture of the frame the stage drew.
 */
fun ActivityScenario<ShellActivity>.surfaceAgainstCpu(stage: StykStage, name: String? = null): Parity {
    val status = stage.status
    val bitmap = Bitmap.createBitmap(status.width, status.height, Bitmap.Config.ARGB_8888)
    val thread = HandlerThread("pixel-copy").apply { start() }
    try {
        // A frame just presented on a new surface may not have reached the surface's queue yet ("no data"): ask again.
        var result = PixelCopy.ERROR_UNKNOWN
        for (attempt in 0 until 40) {
            val done = CountDownLatch(1)
            onActivity { activity ->
                PixelCopy.request(activity.surfaceView, bitmap, { code -> result = code; done.countDown() }, Handler(thread.looper))
            }
            assertTrue("the surface was read back", done.await(30, TimeUnit.SECONDS))
            if (result != PixelCopy.ERROR_SOURCE_NO_DATA) break
            Thread.sleep(50)
        }
        assertEquals("PixelCopy's result", PixelCopy.SUCCESS, result)
    } finally {
        thread.quitSafely()
    }
    val pixels = IntArray(bitmap.width * bitmap.height)
    bitmap.getPixels(pixels, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height)
    bitmap.recycle()
    return stage.compareWithCpu(pixels, status.width, status.height, name?.let(::dumpPath))
}

/** Where a failing comparison leaves its two pictures: the test app's own storage (`adb pull` it, then uninstall). */
fun dumpPath(name: String): String {
    val folder = InstrumentationRegistry.getInstrumentation().targetContext.getExternalFilesDir("parity")!!
    folder.mkdirs()
    return folder.resolve(name.replace(Regex("[^A-Za-z0-9._-]"), "_")).absolutePath
}

/** Polls the process's resources until `until` holds: a closed stage releases its own on its render thread, soon after. */
fun waitForLive(what: String, until: (LiveResources) -> Boolean): LiveResources {
    val deadline = System.nanoTime() + 30_000_000_000
    while (true) {
        val live = LiveResources.now()
        if (until(live)) return live
        if (System.nanoTime() > deadline) fail("$what: $live")
        Thread.sleep(20)
    }
}

fun assertPasses(what: String, parity: Parity) {
    measure("parity $what: solid ${parity.solid}, mean ${"%.4f".format(parity.mean)}, raw ${"%.4f".format(parity.raw)}, max ${parity.max}")
    assertTrue("$what: $parity", parity.passes)
}

/** The process's memory, as the lifecycle test compares it. */
data class Memory(val nativeHeap: Long, val pssKib: Long, val graphicsKib: Long) {
    companion object {
        fun now(): Memory {
            // Freed memory reaches the counters after a collection (Java objects holding native handles) and a moment.
            Runtime.getRuntime().gc()
            Thread.sleep(200)
            val info = Debug.MemoryInfo()
            Debug.getMemoryInfo(info)
            return Memory(Debug.getNativeHeapAllocatedSize(), info.totalPss.toLong(), info.getMemoryStat("summary.graphics")?.toLongOrNull() ?: -1)
        }
    }
}
