package com.stykanimate.shell

import android.app.Activity
import android.content.ComponentCallbacks2
import android.graphics.PixelFormat
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.SurfaceView
import com.stykanimate.engine.Backend
import com.stykanimate.engine.StykDocument
import com.stykanimate.engine.StykStage
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/**
 * The engine's test host: a SurfaceView the engine's stage draws on, for the instrumented tests and for looking at the engine
 * on a device. Not the product's interface (README.md).
 *
 * The stage and the document outlive a rotation (the activity is made again; they are handed over), as a real app's would
 * live in its view model, so a rotation exercises the surface going and coming back without the device being made again.
 *
 * Launched with a project file as its data (`adb shell am start -n com.stykanimate.shell/.ShellActivity -d <uri>`) it opens it
 * on a background thread and plays it in a loop. The tests choose the stage's backends with [EXTRA_BACKENDS] and drive it
 * themselves.
 */
class ShellActivity : Activity() {
    /** What survives a rotation. */
    class Held(val stage: StykStage) {
        val background: ExecutorService = Executors.newSingleThreadExecutor { Thread(it, "shell-open") }

        @Volatile
        var document: StykDocument? = null

        fun close() {
            background.shutdownNow()
            stage.close()
            document?.close()
        }
    }

    lateinit var held: Held
        private set
    lateinit var surfaceView: SurfaceView
        private set

    private val main = Handler(Looper.getMainLooper())
    private var tick = 0
    private val play = object : Runnable {
        override fun run() {
            val document = held.document ?: return
            held.stage.show(document, tick)
            tick = (tick + 1) % document.info.frames.coerceAtLeast(1)
            main.postDelayed(this, (1000.0 / document.info.fps.coerceIn(1.0, 120.0)).toLong())
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        @Suppress("DEPRECATION")
        held = lastNonConfigurationInstance as? Held ?: Held(StykStage(backends(), ::onStageEvent)).also { held ->
            // A test's driver that refuses a backend: the stage falls through to the next one before its first frame.
            intent.getStringExtra(EXTRA_REFUSE_BACKEND)?.let { held.stage.refuseBackendForTest(Backend.valueOf(it)) }
            open(held, intent.data)
        }
        surfaceView = SurfaceView(this).apply {
            // RGBA, so that what the engine draws reaches the screen, and a read-back, unchanged.
            holder.setFormat(PixelFormat.RGBA_8888)
            holder.addCallback(held.stage)
        }
        setContentView(surfaceView)
    }

    private fun backends(): List<Backend> {
        val names = intent.getStringArrayExtra(EXTRA_BACKENDS) ?: return Backend.AUTO
        return names.map { Backend.valueOf(it) }
    }

    private fun onStageEvent(event: com.stykanimate.engine.StageEvent) {
        // The render thread: logged here, nothing waits for the main thread.
        Log.i(TAG, event.toString())
    }

    private fun open(held: Held, uri: Uri?) {
        if (uri == null) return
        held.background.execute {
            try {
                val bytes = contentResolver.openInputStream(uri)?.use { it.readBytes() } ?: return@execute
                val extension = uri.lastPathSegment?.substringAfterLast('.', "styk") ?: "styk"
                val document = StykDocument.open(bytes, extension, uri.lastPathSegment ?: "document")
                held.document = document
                main.post { main.removeCallbacks(play); play.run() }
            } catch (error: Exception) {
                Log.e(TAG, "could not open $uri", error)
            }
        }
    }

    override fun onStart() {
        super.onStart()
        if (held.document != null) main.post(play)
    }

    override fun onStop() {
        main.removeCallbacks(play)
        super.onStop()
    }

    @Deprecated("The platform's own hand-over of objects across a rotation; this host has no view model to keep them in.")
    override fun onRetainNonConfigurationInstance(): Any = held

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        // The surface is gone by now when the app is in the background: the stage gives its graphics device back.
        if (level >= ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN) held.stage.trimMemory()
    }

    override fun onDestroy() {
        surfaceView.holder.removeCallback(held.stage)
        if (!isChangingConfigurations) held.close()
        super.onDestroy()
    }

    companion object {
        /** The stage's backends, in order, as `Backend` names (VULKAN, GLES, CPU); all three when absent. */
        const val EXTRA_BACKENDS = "com.stykanimate.shell.BACKENDS"

        /** A `Backend` name the stage is made to fail to open, as a refusing driver would (tests). */
        const val EXTRA_REFUSE_BACKEND = "com.stykanimate.shell.REFUSE_BACKEND"
        private const val TAG = "StykShell"
    }
}
