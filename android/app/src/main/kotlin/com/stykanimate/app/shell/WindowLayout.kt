package com.stykanimate.app.shell

import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.stykanimate.app.design.SheetPlacement

/** The four arrangements of the editor (the mockup's layouts), chosen by the window's size, never by the device's name. */
enum class Form {
    /** The main case: top bar, stage, timeline, bar. */
    PHONE_UPRIGHT,

    /** An app rail and a tool rail; between them the stage at full height and the timeline at full width. */
    PHONE_SIDE,

    /** A tablet on its side: a top bar with words, the tool rail on the thumb side, panels beside the stage. */
    TABLET,

    /** A tablet upright: a top bar with words, the timeline with every layer, the tools in a row under it. */
    TABLET_UPRIGHT,
}

/**
 * The window the interface lays out for: its [form], whether it is mirrored for the left hand ([leftHand]: every rail and
 * row mirrors, time still reads forward), and its size in dp. A screen reads it from [LocalWindowLayout].
 */
@Immutable
data class WindowLayout(val form: Form, val width: Dp, val height: Dp, val leftHand: Boolean = false) {
    val phone: Boolean get() = form == Form.PHONE_UPRIGHT || form == Form.PHONE_SIDE
    val tablet: Boolean get() = !phone
    val upright: Boolean get() = form == Form.PHONE_UPRIGHT || form == Form.TABLET_UPRIGHT

    /** The stage has its message band above the artboard and its pill band below it: everywhere but a phone on its side. */
    val bands: Boolean get() = form != Form.PHONE_SIDE

    /** Where sheets and panels open: at the bottom upright on a phone, beside the stage on the thumb side elsewhere. */
    val sheetPlacement: SheetPlacement
        get() = when {
            form == Form.PHONE_UPRIGHT || form == Form.TABLET_UPRIGHT -> SheetPlacement.BOTTOM
            leftHand -> SheetPlacement.START
            else -> SheetPlacement.END
        }

    companion object {
        /**
         * A window whose shorter side is under 600 dp is a phone (Android's compact width class; the same threshold as the
         * core's `stage::touch::PHONE_MAX`), and a window at least as tall as it is wide is upright.
         */
        val PHONE_MAX: Dp = 600.dp

        fun of(width: Dp, height: Dp, leftHand: Boolean = false): WindowLayout {
            val phone = minOf(width, height) < PHONE_MAX
            val upright = height >= width
            val form = when {
                phone && upright -> Form.PHONE_UPRIGHT
                phone -> Form.PHONE_SIDE
                upright -> Form.TABLET_UPRIGHT
                else -> Form.TABLET
            }
            return WindowLayout(form, width, height, leftHand)
        }

        /** The sizes the screenshot tests and previews use for each form (a Galaxy A26 is 412 × 915 dp upright). */
        val PHONE = of(412.dp, 915.dp)
        val PHONE_ON_ITS_SIDE = of(915.dp, 412.dp)
        val TABLET_ON_ITS_SIDE = of(1280.dp, 800.dp)
        val TABLET_STANDING = of(800.dp, 1280.dp)
    }
}

val LocalWindowLayout = staticCompositionLocalOf { WindowLayout.PHONE }
