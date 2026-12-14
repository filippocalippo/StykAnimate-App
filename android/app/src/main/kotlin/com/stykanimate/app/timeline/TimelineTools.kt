package com.stykanimate.app.timeline

import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.shell.Overlay
import com.stykanimate.app.shell.Overlays

/**
 * Registry actions with a numeric/range argument need a native editor. Running the bare command
 * would only open the desktop timeline's field, which has no surface on a phone.
 */
internal fun openTimelineTool(core: CoreConnection, overlays: Overlays, id: String): Boolean {
    if (id != "timeline-go-to-frame" && id != "timeline-set-fps" && id != "timeline-playback-range") return false
    val sheet = core.timeline.value
    val target = FrameTarget.from(sheet, core.editor.value)
    if (target.current(sheet) && core.command(id).enabled) {
        if (core.playhead.value.playing) core.play()
        overlays.show(Overlay.Sheet(FRAME_SHEET, target.encode() + "|" + id))
    }
    return true
}
