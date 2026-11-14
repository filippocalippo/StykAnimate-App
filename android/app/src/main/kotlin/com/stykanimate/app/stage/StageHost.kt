package com.stykanimate.app.stage

import android.annotation.SuppressLint
import android.content.Context
import android.view.MotionEvent
import android.view.SurfaceView
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.viewinterop.AndroidView
import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.core.LocalCore

/**
 * Where the stage's picture comes from when there is no surface: a screenshot test on the computer provides the core's
 * CPU painter here (docs/ANDROID-INTERFACE.md, "Testing"), so the screenshot shows the real animation at the stage's size
 * in pixels. Null in the app: the stage is the engine's own surface.
 */
/** The stage's test tag: the instrumented tests put their fingers on it. */
const val STAGE_TAG = "stage"

val LocalStagePicture = staticCompositionLocalOf<((width: Int, height: Int) -> ImageBitmap)?> { null }

/**
 * The stage: the engine's own surface ([StageView]), drawn by the core on its thread, with every touch on it handed to the
 * core as it comes (docs/ANDROID.md, "Following a drag"). The core decides what a finger means (a tap selects, a drag past
 * the slop poses, two fingers lifted together undo, three redo, a long press opens the menu); nothing here interprets a
 * touch, and nothing waits.
 */
@Composable
fun StageHost(modifier: Modifier = Modifier) {
    val picture = LocalStagePicture.current
    if (picture != null) {
        BoxWithConstraints(modifier.testTag(STAGE_TAG)) {
            val density = LocalDensity.current
            val width = with(density) { maxWidth.roundToPx() }
            val height = with(density) { maxHeight.roundToPx() }
            val bitmap = remember(width, height) { picture(width, height) }
            Image(bitmap, null, Modifier.fillMaxSize(), contentScale = ContentScale.FillBounds)
        }
        return
    }
    val core = LocalCore.current
    AndroidView(factory = { context -> StageView(context, core) }, modifier = modifier.testTag(STAGE_TAG))
}

/**
 * The stage's `SurfaceView`: its holder's callback is the core's (the surface handed over, resized, lost), and its touches
 * go to the core whole, with their history (pressure, tilt, the pen's buttons).
 */
@SuppressLint("ViewConstructor")
class StageView(context: Context, private val core: CoreConnection) : SurfaceView(context) {
    init {
        holder.addCallback(core.surfaceCallback)
        // Behind the window, so that Compose draws the bands, the pill and the label over the picture.
        setZOrderOnTop(false)
    }

    /** The last event, to cancel its fingers when the interface takes them (a sheet opening under a finger). */
    private var last: MotionEvent? = null

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        core.motion(event)
        // Kept only when the set of fingers changes, never per move: a drag allocates nothing here.
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_POINTER_UP -> {
                last?.recycle()
                last = MotionEvent.obtain(event)
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                last?.recycle()
                last = null
            }
        }
        return true
    }

    override fun onGenericMotionEvent(event: MotionEvent): Boolean {
        // A pen's hover: Draw's brush outline follows it.
        if (event.isFromSource(android.view.InputDevice.SOURCE_STYLUS)) {
            core.motion(event)
            return true
        }
        return super.onGenericMotionEvent(event)
    }

    /** Ends whatever the stage's fingers began: the interface took the gesture. */
    fun cancelFingers() {
        last?.let { core.cancel(it); it.recycle() }
        last = null
    }

    override fun onDetachedFromWindow() {
        // The surface is destroyed during the detach: the core must hear it (and let go of it) before the callback goes.
        super.onDetachedFromWindow()
        holder.removeCallback(core.surfaceCallback)
        last?.recycle()
        last = null
    }
}
