package com.stykanimate.engine

import android.os.Build
import android.view.MotionEvent
import com.stykanimate.engine.generated.MotionSampleBatch

/**
 * A `MotionEvent` as the core's samples (`StykCore.motion`): every historical sample of every pointer, then the current
 * ones, each with its tool, phase, buttons, position in the view's physical pixels, pressure, tilt, orientation and time
 * on the monotonic clock. Nothing is allocated: the samples go into the core's batch, which crosses in one call.
 */
internal object Motion {
    // The schema's codes (StageWire.kt, MotionSample).
    private const val HOVER = 0
    private const val DOWN = 1
    private const val MOVE = 2
    private const val UP = 3
    private const val CANCELLED = 4

    fun write(event: MotionEvent, into: MotionSampleBatch) {
        val action = event.actionMasked
        val index = event.actionIndex
        val hover = action == MotionEvent.ACTION_HOVER_ENTER || action == MotionEvent.ACTION_HOVER_MOVE || action == MotionEvent.ACTION_HOVER_EXIT
        // A pointer the system took back (a palm it rejected, a gesture it claimed): its contact leaves nothing.
        val cancelled = action == MotionEvent.ACTION_CANCEL || (event.flags and MotionEvent.FLAG_CANCELED) != 0
        val buttons = buttons(event.buttonState)
        for (h in 0 until event.historySize) {
            val time = if (Build.VERSION.SDK_INT >= 34) event.getHistoricalEventTimeNanos(h) else event.getHistoricalEventTime(h) * 1_000_000
            for (p in 0 until event.pointerCount) {
                into.add(
                    time, event.getPointerId(p), tool(event.getToolType(p)), if (hover) HOVER else MOVE, buttons,
                    event.getHistoricalX(p, h), event.getHistoricalY(p, h), event.getHistoricalPressure(p, h),
                    event.getHistoricalAxisValue(MotionEvent.AXIS_TILT, p, h), event.getHistoricalAxisValue(MotionEvent.AXIS_ORIENTATION, p, h),
                )
            }
        }
        val time = if (Build.VERSION.SDK_INT >= 34) event.eventTimeNanos else event.eventTime * 1_000_000
        for (p in 0 until event.pointerCount) {
            val acting = p == index
            val phase = when {
                cancelled && (action == MotionEvent.ACTION_CANCEL || acting) -> CANCELLED
                hover -> HOVER
                action == MotionEvent.ACTION_DOWN -> DOWN
                action == MotionEvent.ACTION_POINTER_DOWN && acting -> DOWN
                action == MotionEvent.ACTION_UP -> UP
                action == MotionEvent.ACTION_POINTER_UP && acting -> UP
                else -> MOVE
            }
            into.add(
                time, event.getPointerId(p), tool(event.getToolType(p)), phase, buttons,
                event.getX(p), event.getY(p), event.getPressure(p),
                event.getAxisValue(MotionEvent.AXIS_TILT, p), event.getAxisValue(MotionEvent.AXIS_ORIENTATION, p),
            )
        }
    }

    private fun tool(type: Int): Int = when (type) {
        MotionEvent.TOOL_TYPE_STYLUS -> 1
        MotionEvent.TOOL_TYPE_ERASER -> 2
        MotionEvent.TOOL_TYPE_MOUSE -> 3
        else -> 0
    }

    private fun buttons(state: Int): Int {
        var out = 0
        if (state and MotionEvent.BUTTON_STYLUS_PRIMARY != 0) out = out or 1
        if (state and MotionEvent.BUTTON_STYLUS_SECONDARY != 0) out = out or 2
        return out
    }
}
