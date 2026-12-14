package com.stykanimate.app.panels

import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.openSample
import com.stykanimate.engine.generated.*
import org.junit.Assert.*
import org.junit.Test

/** The real sample's camera track, frame renderer, motion clips and history, through the public JNI surface. */
class CameraPanelTest {
    private fun CoreConnection.camera(): Facts {
        openSample()
        send { timelineRows(0, 16) }
        val timeline = testing.await { f -> f.timeline.ready && f.timeline.window.any { it.kind == 3 } }.timeline
        val row = timeline.window.first { it.kind == 3 }
        send(requireNotNull(layerCommand(timeline, row, 0)))
        return testing.await { !it.selection.pending && it.selection.kind == "camera" &&
            it.selection.sections.any { sec -> sec.id == "transform" } }
    }

    private fun Facts.number(section: String, index: Int) = if (selection.pending) null else
        selection.sections.firstOrNull { it.id == section }?.rows?.getOrNull(index)?.number

    @Test fun cameraMonitorFollowsEditsAndHidesAllPictureDataWhenClosed() {
        TestCore.start().use { core ->
            val start = core.camera()
            assertEquals(0L, start.selection.cameraPicture)
            core.send { cameraMonitor(384) }
            val shown = core.testing.await { !it.selection.cameraPending && it.selection.cameraPicture > 0L }
            val id = shown.selection.cameraPicture
            val pixels = requireNotNull(core.preview(2, id))
            assertTrue(validPicture(pixels))
            assertEquals(384, pixels[0])
            assertEquals(216, pixels[1])
            assertNull(core.preview(0, id))
            val oldX = requireNotNull(shown.number("transform", 1))
            val x = oldX + 25.0
            core.send {
                editProperty("transform", 1, 0, Double.NaN, "", false)
                editProperty("transform", 1, 2, x, "", false)
            }
            val moved = core.testing.await { it.editor.undo && it.number("transform", 1) == x &&
                !it.selection.cameraPending && it.selection.cameraPicture > id }
            val newer = moved.selection.cameraPicture
            assertNull(core.preview(2, id))
            assertFalse(pixels.contentEquals(requireNotNull(core.preview(2, newer))))
            core.send { cameraMonitor(0) }
            core.testing.await { it.selection.cameraPicture == 0L && !it.selection.cameraPending }
            assertNull(core.preview(2, newer))
            core.run("undo")
            core.testing.await { !it.editor.undo && it.editor.redo && it.number("transform", 1) == oldX }
        }
    }

    @Test fun motionGalleryAddsOneClipAndLengthAndClipUndoSeparately() {
        TestCore.start().use { core ->
            core.camera()
            core.send { editProperty("tabs", 0, 2, Double.NaN, "motion", false) }
            val ready = core.testing.await { !it.selection.pending && it.selection.sections.any { sec -> sec.id == "motion" } }
            val gallery = ready.selection.sections.first { it.id == "motion" }
            assertEquals(6, gallery.rows.count { it.kind == 11 })
            core.send { pressButton("motion", gallery.rows.indexOfFirst { it.kind == 11 }, 0) }
            val added = core.testing.await { it.editor.undo && it.number("motion-card", 3) != null }
            val duration = requireNotNull(added.number("motion-card", 3))
            val changed = duration + 9.0
            core.send {
                editProperty("motion-card", 3, 0, Double.NaN, "", false)
                editProperty("motion-card", 3, 2, changed, "", false)
            }
            core.testing.await { it.number("motion-card", 3) == changed }
            core.run("undo")
            core.testing.await { it.editor.redo && it.editor.undo && it.number("motion-card", 3) == duration }
            core.run("undo")
            core.testing.await { f -> f.editor.redo && !f.editor.undo && f.selection.sections.any { it.id == "motion" } }
        }
    }
}
