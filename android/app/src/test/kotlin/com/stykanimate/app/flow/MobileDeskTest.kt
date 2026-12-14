package com.stykanimate.app.flow

import androidx.compose.ui.unit.dp
import androidx.compose.ui.geometry.Offset
import com.stykanimate.app.design.inspectorTabs
import com.stykanimate.app.shell.WindowLayout
import com.stykanimate.app.shell.panelReserve
import com.stykanimate.app.shell.TapPair
import com.stykanimate.app.shell.jointControlAt
import com.stykanimate.engine.generated.StageHandle
import com.stykanimate.app.shell.ViewPinch
import com.stykanimate.app.settings.displayPreferences
import com.stykanimate.app.settings.parseSwatch
import com.stykanimate.app.settings.visibleRows
import com.stykanimate.app.shell.Overlay
import com.stykanimate.app.shell.Overlays
import com.stykanimate.app.shell.saveStatus
import com.stykanimate.app.shell.transport
import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.openSample
import com.stykanimate.app.testing.stageAt
import com.stykanimate.app.stage.dockModifier
import com.stykanimate.engine.DockModifier
import com.stykanimate.engine.Press
import com.stykanimate.engine.StykText
import com.stykanimate.app.tools.destination
import com.stykanimate.engine.generated.Preferences
import com.stykanimate.engine.generated.SettingValue
import com.stykanimate.engine.generated.Settings
import com.stykanimate.engine.generated.hideSettings
import com.stykanimate.engine.generated.hideTools
import com.stykanimate.engine.generated.set
import com.stykanimate.engine.generated.setSetting
import com.stykanimate.engine.generated.showSettings
import com.stykanimate.engine.generated.showTools
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MobileDeskTest {
    @Test
    fun everyPhoneEdgeFitsWithStableTargetsForBothHands() {
        for (vertical in listOf(false, true)) for (left in listOf(false, true)) for (edge in 288..1440) {
            val controls = transport(edge.dp, vertical, left)
            assertTrue("overflow at " + edge, controls.length.value <= edge + .001f)
            assertTrue(controls.play >= 48.dp && controls.add >= 48.dp)
            val ids = controls.ids
            assertEquals(ids.size, ids.distinct().size)
            assertTrue(ids.containsAll(listOf("undo", "redo", "add-frame")))
            assertEquals("add-frame", if (left && !vertical) ids.first() else ids.last())
            val at = ids.indexOf("play")
            assertEquals("previous-frame", ids[at - 1])
            assertEquals("next-frame", ids[at + 1])
        }
    }

    @Test
    fun fiveVisibleInspectorTargetsAndNoTruncatedTranslations() {
        val widths = listOf(64, 39, 38, 42, 40).map { it.dp }
        for (size in 320..420) {
            val fit = inspectorTabs(size.dp, widths)
            assertTrue(fit.all { it >= 48.dp })
            assertTrue(fit.fold(28.dp) { total, w -> total + w } <= size.dp + .01.dp)
            assertTrue(widths.indices.all { fit[it] >= widths[it] + 4.dp })
        }
        val wide = inspectorTabs(360.dp, widths + 138.dp)
        assertTrue(wide.last() >= 142.dp && wide.all { it >= 48.dp })
        assertTrue(wide.fold(30.dp) { total, w -> total + w } > 360.dp)
    }

    @Test
    fun rotatedLiveInspectorNeedsRealRoomAfterSystemInsets() {
        for (left in listOf(false, true)) {
            val side = WindowLayout.of(796.dp, 360.dp, left)
            assertEquals(360.dp, side.panelReserve(760.dp))
            assertEquals(0.dp, side.panelReserve(759.dp))
            val upright = WindowLayout.of(800.dp, 1024.dp, left)
            assertEquals(0.dp, upright.panelReserve(800.dp))
        }
    }

    @Test
    fun repeatedTapOnTheVisibleJointNeverAlsoInvokesFit() {
        val marks = listOf(StageHandle.EMPTY.copy(x = 84.0, y = 110.0, radius = 3.0))
        assertTrue(jointControlAt(marks, 94f, 124f))
        assertFalse(jointControlAt(marks, 108f, 110f))
        assertFalse(jointControlAt(emptyList(), 84f, 110f))
    }

    @Test
    fun aDoubleTapRequiresSpaceAndTimeAndConsumesOnlyPairs() {
        val pair = TapPair(300, 30, 20f)
        assertFalse(pair.accept(Offset.Zero, 0, 40))
        assertTrue(pair.accept(Offset(10f, 4f), 150, 210))
        assertFalse(pair.accept(Offset.Zero, 320, 340))
        assertFalse(pair.accept(Offset(160f, 80f), 440, 500))
        assertFalse(pair.accept(Offset(160f, 80f), 950, 1000))
        pair.reset()
        assertFalse(pair.accept(Offset(160f, 80f), 1120, 1160))
    }

    @Test
    fun twoFingersNavigateOnlyAfterTapSlopAndNeverDivideByZero() {
        val view = ViewPinch(15f)
        assertFalse(view.move(Offset(40f, 0f), Offset(80f, 0f)))
        assertFalse(view.move(Offset(42f, 2f), Offset(76f, -2f)))
        assertTrue(view.move(Offset(20f, 0f), Offset(100f, 0f)))
        assertEquals(Offset(60f, 0f), view.center)
        assertEquals(Offset.Zero, view.delta)
        assertEquals(2f, view.factor, .001f)
        assertTrue(view.move(Offset(28f, 11f), Offset(108f, 11f)))
        assertEquals(Offset(8f, 11f), view.delta)
        assertEquals(1f, view.factor, .001f)
        assertFalse(view.move(Offset(19f, 19f), Offset(19f, 19f)))
        assertFalse(view.move(Offset(39f, 19f), Offset(19f, 19f)))
        view.reset()
        assertFalse(view.move(Offset(300f, 120f), Offset(350f, 120f)))
    }

    @Test
    fun shortFreeformWindowsScrollInsteadOfCrushingTargets() {
        assertTrue(transport(238.dp, true, false).length > 238.dp)
        assertFalse("layers" in transport(320.dp, false, false).ids)
        assertTrue("layers" in transport(412.dp, false, false).ids)
    }

    @Test
    fun pristineUntitledDocumentsAreNeverCalledSaved() {
        assertEquals("native.home.unsaved", saveStatus(false, false, ""))
        assertEquals("native.home.unsaved", saveStatus(false, true, "Existing.styk"))
        assertEquals("common.saving", saveStatus(true, true, "Existing.styk"))
        assertEquals("native.home.saved", saveStatus(false, false, "Existing.styk"))
    }

    @Test
    fun preferenceDefaultsAndAppliedSettingsAreIndependentFromSearchResults() {
        assertEquals(com.stykanimate.app.settings.Preferences(), Settings.EMPTY.displayPreferences())
        val prefs = Settings.EMPTY.copy(
            preferences = listOf(SettingValue("hand", "left"), SettingValue("haptics", "false")),
            applied = listOf(SettingValue("theme", "dark"), SettingValue("locale", "it"),
                SettingValue("uiScaleMode", "manual"), SettingValue("uiScale", "125")),
        ).displayPreferences()
        assertTrue(prefs.leftHand)
        assertFalse(prefs.haptics)
        assertEquals(true, prefs.dark)
        assertEquals("it", prefs.locale)
        assertEquals(1.25f, prefs.scale, .001f)
    }

    @Test
    fun colourEntryIsOpaqueAndNeedsExactlySixDigits() {
        assertEquals(0xff00aaff.toInt(), parseSwatch("#00AaFf"))
        assertEquals(0xff000000.toInt(), parseSwatch("000000"))
        for (invalid in listOf("", "#xyz", "#0000000", "#-0f100", "#12FF..", "00aaaj")) assertNull(parseSwatch(invalid))
    }

    @Test
    fun nativeDestinationsReplaceTheFinderAndBackCannotReopenIt() {
        val overlays = Overlays()
        overlays.show(Overlay.Sheet("all-tools"))
        overlays.dismiss("all-tools")
        overlays.show(requireNotNull(destination("panel-toggle-library")))
        assertEquals(Overlay.Sheet("panels", "library"), overlays.top)
        assertTrue(overlays.back())
        assertFalse(overlays.back())
        assertNull(destination("delete"))
    }

    @Test
    fun projectedHandlesAndDockFollowTheRealTool() {
        assertEquals(DockModifier.entries.toList(), (0..10).map(::dockModifier))
        assertNull(dockModifier(-1))
        assertNull(dockModifier(11))
        TestCore.start().use { core ->
            core.device(true, 390f, 824f)
            core.openSample()
            core.stageAt(780, 720, 2f)
            val stage = core.testing.await { it.stage.handles.isNotEmpty() && it.stage.modifiers.isNotEmpty() }.stage
            assertTrue(stage.handles.all { it.radius > 0.0 && it.x.isFinite() && it.y.isFinite() })
            assertTrue(stage.handles.any { !it.root && it.x in 0.0..390.0 && it.y in 0.0..360.0 })
            val button = stage.modifiers.first { dockModifier(it.id) == DockModifier.STRETCH }
            assertTrue(button.label.isNotBlank() && button.icon.isNotBlank() && !button.active)
            core.modifier(DockModifier.STRETCH, Press.TOGGLE, 1_000L)
            core.testing.await { it.stage.modifiers.any { b -> b.id == button.id && b.active } }
            core.modifier(DockModifier.STRETCH, Press.TOGGLE, 1_100L)
            core.testing.await { it.stage.modifiers.any { b -> b.id == button.id && !b.active } }
            core.modifier(DockModifier.STRETCH, Press.DOWN, 1_300L)
            core.testing.await { it.stage.modifiers.any { b -> b.id == button.id && b.active } }
            core.modifier(DockModifier.STRETCH, Press.CANCEL, 1_310L)
            core.testing.await { it.stage.modifiers.any { b -> b.id == button.id && !b.active } }
        }
    }

    @Test
    fun appLocaleControlsBothTheRegistryAndMobilePluralLabels() {
        TestCore.start().use { core ->
            core.send { setSetting("locale", "it") }
            val changed = core.testing.await { it.settings.displayPreferences().locale == "it" }
            assertEquals("Corsa mattutina", StykText.get("native.phone.sprintName", "it"))
            assertTrue(changed.registry.commands.any { it.id == "undo" && it.label == "Annulla" })
            fun summary(n: Int) = StykText.get("native.share.summaryFrames", "it",
                mapOf("frames" to n, "count" to n, "seconds" to 0.5))
            assertEquals("1 fotogramma \u00b7 0,5 s", summary(1))
            assertEquals("3 fotogrammi \u00b7 0,5 s", summary(3))
            core.send { setSetting("locale", "en") }
            val english = core.testing.await { it.settings.displayPreferences().locale == "en" }
            assertTrue(english.registry.commands.any { it.id == "undo" && it.label == "Undo" })
        }
    }

    @Test
    fun realCoreSearchAndPreferencesHaveTheValuesShownByThePhone() {
        TestCore.start().use { core ->
            core.device(true, 390f, 824f)
            core.openSample()
            core.send { showTools("2") }
            val two = core.testing.await { it.tools.shown && it.tools.query == "2" }
            assertTrue(two.tools.results.any { it.kind == 2 && it.frame == 2 })
            core.send { hideTools(); showSettings("interface", "") }
            val settings = core.testing.await { it.settings.shown && !it.tools.shown }
            assertTrue(settings.settings.rows.any { it.key == Preferences.HAND.key })
            assertTrue(settings.settings.visibleRows().any { it.key == "uiScaleMode" })
            assertFalse(settings.settings.visibleRows().any { it.key == "uiScale" })
            core.send { setSetting("uiScaleMode", "manual"); setSetting("uiScale", "125") }
            val manual = core.testing.await { it.settings.displayPreferences().scale == 1.25f }
            assertTrue(manual.settings.visibleRows().any { it.key == "uiScale" })
            core.send { set(Preferences.HAND, "left"); set(Preferences.HAPTICS, false) }
            val changed = core.testing.await { it.settings.displayPreferences().let { p -> p.leftHand && !p.haptics } }
            assertTrue(changed.settings.rows.any { it.key == Preferences.HAND.key && it.value == "left" })
            core.send { hideSettings() }
            val closed = core.testing.await { !it.settings.shown && it.settings.rows.isEmpty() }
            assertTrue(closed.settings.displayPreferences().leftHand)
        }
    }
}
