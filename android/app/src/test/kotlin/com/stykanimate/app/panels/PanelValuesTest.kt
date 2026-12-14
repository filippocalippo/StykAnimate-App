package com.stykanimate.app.panels

import com.stykanimate.app.design.chipShouldScrub
import com.stykanimate.engine.generated.Timeline
import com.stykanimate.engine.generated.PropertyRow
import com.stykanimate.engine.generated.TimelineRow
import org.junit.Assert.*
import org.junit.Test

class PanelValuesTest {
    @Test fun screenshotGuardRejectsAnEmptyOrUniformFrameButAcceptsAVisibleSheet() {
        val frame = java.awt.image.BufferedImage(120, 240, java.awt.image.BufferedImage.TYPE_INT_ARGB)
        assertFalse(com.stykanimate.app.testing.hasVisibleContent(frame))
        val paper = IntArray(120 * 240) { 0xfffafafa.toInt() }
        frame.setRGB(0, 0, 120, 240, paper, 0, 120)
        assertFalse(com.stykanimate.app.testing.hasVisibleContent(frame))
        frame.setRGB(0, 120, 120, 120, IntArray(120 * 120) { 0xff1a1b22.toInt() }, 0, 120)
        assertTrue(com.stykanimate.app.testing.hasVisibleContent(frame))
    }

    @Test fun compactPropertyGridsKeepOriginalWireIndicesAndRespectSectionBoundaries() {
        val grid = PropertyRow.EMPTY.copy(kind = 17)
        val number = PropertyRow.EMPTY.copy(kind = 1, depth = 1, label = "X")
        val rows = listOf(grid, number, number, number, number.copy(depth = 0), grid, number, number.copy(label = "Long translated property"))
        assertEquals(listOf(1..2, 3..3, 4..4, 6..6, 7..7), inspectorLines(rows, true))
        assertEquals(listOf(1..1, 2..2, 3..3, 4..4, 6..6, 7..7), inspectorLines(rows, false))
    }

    @Test fun verticalScrollAndDiagonalSwipeNeverStartScrubbing() {
        assertFalse(chipShouldScrub(0f, -60f))
        assertFalse(chipShouldScrub(14f, 20f))
        assertFalse(chipShouldScrub(12f, -12f))
        assertTrue(chipShouldScrub(-22f, 8f))
        assertTrue(chipShouldScrub(22f, -8f))
    }

    @Test fun keypadAndScrubbingShareFiniteBoundsAndLocaleIndependentPrecision() {
        val none = Double.NaN
        assertNull(safeValue(none, none, none, 2))
        assertNull(safeValue(Double.POSITIVE_INFINITY, 0.0, 100.0, 2))
        assertNull(safeValue(11.0, 90.0, 20.0, 2))
        assertEquals(42.0, safeValue(42.000001, none, none, 2)!!, 0.0)
        assertEquals(0.0, safeValue(-40.0, 0.0, 100.0, 0)!!, 0.0)
        assertEquals(100.0, safeValue(114.9, 0.0, 100.0, 2)!!, 0.0)
        assertEquals("-1.26", decimal(safeValue(-1.255, none, none, 2)!!))
        assertEquals("0.00005", decimal(5e-5))
    }

    @Test fun rgbRoundTripRejectsPartialOrSignedHex() {
        listOf(0, 0xff00cc, 0x0001fe, 0xffffff).forEach { assertEquals(it, parseHex(hex(it))) }
        assertEquals(0x33aacc, parseHex(" #3aC "))
        listOf("", "#", "1", "f00a", "##000", "-ab", "cat", "fffffff", "ffffff00").forEach { assertNull(it, parseHex(it)) }
    }

    @Test fun pageDoesNotDriftPastTheLastVisibleRow() {
        assertEquals(0, pageBefore(0, 12))
        assertEquals(0, pageBefore(7, 12))
        assertEquals(0, pageAfter(0, 12, 12))
        assertEquals(12, pageAfter(0, 12, 13))
        assertEquals(12, pageAfter(12, 12, 23))
    }

    @Test fun drawHighlightsOnlyTheLiveCelEvenWhenAnimateStillHasARangeSelected() {
        val figure = TimelineRow.EMPTY.copy(id = "figure", selected = true)
        val ink = TimelineRow.EMPTY.copy(id = "ink", drawing = true)
        val doc = Timeline.EMPTY.copy(activeLayer = ink.id, window = listOf(figure, ink))
        assertEquals(listOf(ink), doc.window.filter { layerMarked(doc, it, drawing = true) })
        assertEquals(listOf(figure), doc.window.filter { layerMarked(doc, it, drawing = false) })
        val noRange = doc.copy(window = listOf(figure.copy(selected = false), ink))
        assertEquals(listOf(ink), noRange.window.filter { layerMarked(noRange, it, drawing = false) })
    }

    @Test fun protectedTracksAndStaleLayerWindowsCannotIssueDestructiveCommands() {
        val layer = TimelineRow.EMPTY.copy(id = "ink", kind = 0)
        val folder = TimelineRow.EMPTY.copy(id = "folder", kind = 1)
        val scene = TimelineRow.EMPTY.copy(id = "scene", kind = 2)
        val camera = TimelineRow.EMPTY.copy(id = "camera", kind = 3)
        val doc = Timeline.EMPTY.copy(document = 10L, ready = true, rows = 4, window = listOf(camera, scene, folder, layer))
        assertNull(layerCommand(doc.copy(ready = false), layer, 4))
        assertNull(layerCommand(doc.copy(document = 0L), layer, 4))
        assertNull(layerCommand(doc, layer.copy(id = "old"), 4))
        assertNull(layerCommand(doc, layer, 5, name = "  "))
        assertNull(layerCommand(doc, layer, 11, 1))
        assertNull(layerCommand(doc, folder, 2, 1))
        assertNotNull(layerCommand(doc, folder, 9))
        assertNotNull(layerCommand(doc, null, 3, 1))
        assertNotNull(layerCommand(doc, layer, 4))
        for (fixed in listOf(scene, camera)) {
            listOf(4, 5, 6, 7, 9, 10, 11).forEach { assertNull(layerCommand(doc, fixed, it)) }
            listOf(0, 1, 2).forEach { assertNotNull(layerCommand(doc, fixed, it)) }
        }
    }
}
