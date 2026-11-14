package com.stykanimate.shell

import android.annotation.SuppressLint
import android.app.Activity
import android.content.res.Configuration
import android.graphics.PixelFormat
import android.os.Bundle
import android.view.SurfaceHolder
import android.view.SurfaceView
import com.stykanimate.engine.StykCore

/**
 * The application core's test host: a `SurfaceView` a [StykCore]'s stage draws on, wired as an interface wires it
 * (docs/ANDROID.md, "The Kotlin API"): the surface through `surfaceCallback`, every touch of the view through `motion`, the
 * lifecycle through `foreground`, `background` and `trimMemory`, the configuration through `configurationChanged`. The
 * instrumented tests start the core themselves (on their own thread, as an app's view model would) and hand it over with
 * [attach]. Not the product's interface (README.md).
 */
class CoreActivity : Activity() {
    lateinit var surfaceView: SurfaceView
        private set

    @Volatile
    var core: StykCore? = null
        private set

    @SuppressLint("ClickableViewAccessibility")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        surfaceView = SurfaceView(this).apply {
            holder.setFormat(PixelFormat.RGBA_8888)
            setOnTouchListener { _, event ->
                core?.motion(event)
                true
            }
            setOnGenericMotionListener { _, event ->
                core?.motion(event)
                true
            }
        }
        setContentView(surfaceView)
    }

    /** Hands the view's surface to [core]'s stage: now if the surface exists, and whenever it is made again. On the main thread. */
    fun attach(core: StykCore) {
        this.core = core
        core.setDensity(resources.displayMetrics.density)
        core.device(true, resources.displayMetrics.widthPixels / resources.displayMetrics.density, resources.displayMetrics.heightPixels / resources.displayMetrics.density)
        val holder = surfaceView.holder
        holder.addCallback(core.surfaceCallback)
        if (holder.surface.isValid) {
            val frame = holder.surfaceFrame
            core.surfaceCallback.surfaceChanged(holder, PixelFormat.RGBA_8888, frame.width(), frame.height())
        }
    }

    /** Lets go of the surface before the test closes the core. On the main thread. */
    fun detach() {
        val core = core ?: return
        surfaceView.holder.removeCallback(core.surfaceCallback)
        core.surfaceCallback.surfaceDestroyed(surfaceView.holder)
        this.core = null
    }

    override fun onStart() {
        super.onStart()
        core?.foreground()
    }

    override fun onResume() {
        super.onResume()
        core?.setActivity(this)
    }

    override fun onPause() {
        core?.setActivity(null)
        super.onPause()
    }

    override fun onStop() {
        core?.background()
        super.onStop()
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        core?.trimMemory(level)
    }

    override fun onConfigurationChanged(configuration: Configuration) {
        super.onConfigurationChanged(configuration)
        core?.configurationChanged(configuration)
    }

    override fun onDestroy() {
        core?.let { surfaceView.holder.removeCallback(it.surfaceCallback as SurfaceHolder.Callback) }
        super.onDestroy()
    }
}
