package com.stykanimate.app.timeline

import androidx.compose.runtime.CompositionLocalProvider
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.LocalLanguage
import com.stykanimate.app.shell.Editor
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.WindowLayout
import com.stykanimate.app.testing.ShotSize
import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.openSample
import com.stykanimate.app.testing.shoot
import com.stykanimate.app.testing.shots
import com.stykanimate.engine.generated.timelineCellAction
import org.junit.Rule
import org.junit.Test

/** Real CPU stage, active card and cell, in the same shell and overlays the phone uses. */
class TimelineShots {
    @get:Rule val paparazzi = shots()

    @Test
    fun portraitAndLandscapeActionsAndAdvancedTrack() {
        TestCore.start().use { core ->
            core.device(true, 412f, 915f)
            core.openSample()
            core.run("timeline-advanced")
            val facts = core.testing.await { it.timeline.ready && it.timeline.advanced && it.timeline.window.any { row -> row.kind == 0 } }
            val pose = FrameTarget.from(facts.timeline, facts.editor)
            paparazzi.shoot("timeline-frame-options", ShotSize.PHONE, false, core) {
                CompositionLocalProvider(LocalCore provides core, LocalWindowLayout provides WindowLayout.PHONE, LocalLanguage provides "it") {
                    Editor { pose.show(this) }
                }
            }
            paparazzi.shoot("timeline-frame-confirm", ShotSize.PHONE_SIDE, true, core) {
                CompositionLocalProvider(LocalCore provides core, LocalWindowLayout provides WindowLayout.PHONE_ON_ITS_SIDE) {
                    Editor { pose.show(this, confirmDelete = true) }
                }
            }
            check(pose.preview(core, 4, 12))
            core.testing.await { it.timeline.playbackStart == 4 && it.timeline.playbackEnd == 12 }
            paparazzi.shoot("timeline-preview", ShotSize.PHONE, true, core) {
                CompositionLocalProvider(LocalCore provides core, LocalWindowLayout provides WindowLayout.PHONE) {
                    Editor { check(openTimelineTool(core, this, "timeline-playback-range")) }
                }
            }
            val sheet = facts.timeline
            val row = sheet.window.first { it.kind == 0 }
            core.send { timelineCellAction(sheet.document, sheet.lineage, sheet.revision, row.id, 0, 0, 0, 0) }
            val active = core.testing.await { it.timeline.ready && it.timeline.selectionStart == 0 && it.timeline.window.any { r -> r.id == row.id && r.selected } }
            val selected = active.timeline
            val key = CellTarget(selected.document, selected.lineage, selected.revision, row.id, 0)
            paparazzi.shoot("timeline-key-options", ShotSize.TABLET, true, core) {
                CompositionLocalProvider(LocalCore provides core, LocalWindowLayout provides WindowLayout.TABLET_ON_ITS_SIDE) {
                    Editor { key.show(this) }
                }
            }
        }
    }
}
