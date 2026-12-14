package com.stykanimate.app.timeline

import com.stykanimate.engine.generated.StripCard
import com.stykanimate.engine.generated.Timeline
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.ceil

class TimelineGeometryTest {
    @Test
    fun portraitLandscapeAndTabletRevealAndPanClampToTheContent() {
        for (dp in listOf(160f, 288f, 620f, 1100f)) {
            for (density in listOf(1f, 2.625f, 3f)) {
                val view = StripView(dp * density, 10_000_000, density)
                assertEquals(0f, view.pan(100f), 0f)
                val page = ceil(view.width / view.pixelsPerFrame).toInt()
                for (tick in listOf(0, 1, 200, 1_234_567, 9_999_998, 9_999_999, 2, 0)) {
                    view.reveal(tick)
                    assertTrue(view.x(tick) >= -0.01f)
                    assertTrue(view.x(tick + 1) <= view.width + 0.01f)
                    assertEquals(tick, view.tickAt(view.x(tick + 0.5)))
                    val range = view.window()
                    assertTrue(tick in range)
                    assertTrue(range.count() <= 4 * page)
                    assertTrue(range.first >= 0 && range.last < view.total)
                }
                view.pan(-Float.MAX_VALUE)
                assertTrue(view.onPlus(view.width - 1f))
                assertEquals(0f, view.pan(-4f), 0.0001f)
                assertEquals(9_999_999, view.seekTick(view.width))
                assertEquals(1f, view.pan(1f), 0.0001f)
                val before = view.scroll
                assertEquals(0f, view.pan(Float.NaN), 0f)
                assertEquals(before, view.scroll, 0.0)
            }
        }
    }

    @Test
    fun prefetchChangesByPageNotPixelAndNeverScrollsAnEmptyStrip() {
        val view = StripView(280f, 1000, 1f)
        val window = view.window()
        repeat(150) { view.pan(-1f); assertSame(window, view.window()) }
        view.pan(-500f)
        assertTrue(window != view.window())
        assertTrue(StripView(0f, 1000, 1f).window().isEmpty())
        assertTrue(StripView(280f, 0, 1f).window().isEmpty())
        val short = StripView(380f, 3, 1f)
        assertEquals(0f, short.pan(-15f), 0f)
        assertFalse(short.onPlus(short.x(3) - 0.1f))
        assertTrue(short.onPlus(short.x(3)))
        assertFalse(short.onPlus(short.x(3) + short.plusWidth))
    }

    @Test
    fun hitTestingUsesHalfOpenExposuresAndNotAnIndexIntoTheWindow() {
        val cards = (5000..20_000).map { StripCard(it, it * 3, it * 3 + 3) }
        assertNull(cards.atTick(14999))
        assertEquals(5000, cards.atTick(15000)?.index)
        assertEquals(5000, cards.atTick(15002)?.index)
        assertEquals(5001, cards.atTick(15003)?.index)
        assertEquals(20_000, cards.atTick(60002)?.index)
        assertNull(cards.atTick(60003))
        assertNull(emptyList<StripCard>().atTick(0))
    }

    @Test
    fun aPinchKeepsItsFrameUnderTheFingersAndClampsTheScale() {
        val view = StripView(288f, 10_000_000, 1f)
        view.reveal(6_445_000)
        val tick = view.tickAt(100f)
        assertTrue(view.zoom(2f, 100f, 140f))
        assertEquals(tick, view.tickAt(140f))
        assertTrue(view.zoom(100f))
        assertEquals(96f, view.pixelsPerFrame, 0f)
        assertTrue(view.zoom(0.0001f))
        assertEquals(12f, view.pixelsPerFrame, 0f)
        assertFalse(view.zoom(Float.NaN))
        assertFalse(view.zoom(-1f))
        assertTrue(view.resetZoom(tick))
        assertEquals(38f, view.pixelsPerFrame, 0f)
        assertTrue(tick in view.window())
    }

    @Test
    fun holdSnapsClampsAndThePreviewNeverMovesTheScrollOrigin() {
        assertEquals(4, proposedHold(4, 18f, 38f))
        assertEquals(5, proposedHold(4, 20f, 38f))
        assertEquals(1, proposedHold(4, -400f, 38f))
        assertEquals(MAX_HOLD, proposedHold(4, Float.MAX_VALUE, 38f))
        assertEquals(4, proposedHold(4, Float.NaN, 38f))
        val view = StripView(200f, 100, 1f)
        view.preview = HoldPreview(FrameTarget(1, 2, 3, 0, 0, 4), 6)
        view.reveal(75)
        assertEquals(0.0, view.scroll, 0.0)
        view.preview = null
        view.reveal(75)
        assertTrue(view.scroll > 0.0)
    }

    @Test
    fun onlyAQuickVerticalThrowMatchesAndOnlyWhenTheSettingIsEnabled() {
        assertEquals(CardAction.Duplicate, flickAction(true, 5f, -45f, 90))
        assertEquals(CardAction.Delete, flickAction(true, 2f, 64f, 160))
        assertNull(flickAction(false, 0f, -100f, 100))
        assertNull(flickAction(true, 0f, 30f, 100))
        assertNull(flickAction(true, 40f, 42f, 100))
        assertNull(flickAction(true, 2f, 95f, 400))
        assertNull(flickAction(true, 0f, Float.NaN, 180))
    }

    @Test
    fun pendingAndWrongVersionsAreNotTargetsEvenAfterSheetRoundTrip() {
        val sheet = Timeline.EMPTY.copy(document = 49L, lineage = 81L, revision = 12L, ready = true, total = 90)
        val target = FrameTarget.from(sheet, StripCard(1, 40, 50))
        assertEquals(target, FrameTarget.decode(target.encode()))
        assertNull(FrameTarget.decode("49:81:12:1:40"))
        assertNull(FrameTarget.decode("49:81:12:1:40:invalid"))
        assertTrue(target.current(sheet))
        assertFalse(target.current(sheet.copy(document = 50L)))
        assertFalse(target.current(sheet.copy(revision = 11L)))
        assertFalse(target.current(sheet.copy(lineage = 82L)))
        assertFalse(target.current(sheet.copy(ready = false)))
        assertFalse(target.current(sheet.copy(total = 49)))
    }
}
