package com.stykanimate.engine

import com.stykanimate.engine.generated.DesignTokens
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The generated design tokens read on the JVM as an interface reads them (no device, no library). */
class DesignTokensTest {
    @Test
    fun aPhoneAndATabletHaveTheTouchRulesTargets() {
        assertEquals(44f, DesignTokens.PHONE.touchTarget)
        assertEquals(40f, DesignTokens.TABLET.touchTarget)
        assertEquals(44f, DesignTokens.PHONE.controlMd)
        assertEquals(40f, DesignTokens.TABLET.controlMd)
        // The tablet keeps the touch rule's type step; the words read a step up on both.
        assertEquals(14f, DesignTokens.PHONE.typeUi.size)
        assertEquals(DesignTokens.PHONE.typeUi.size, DesignTokens.TABLET.typeUi.size)
        assertEquals("Inter Tight", DesignTokens.PHONE.typeButton.family)
        assertEquals(52f, DesignTokens.PHONE.topbarH)
    }

    @Test
    fun coloursAreArgbAndBothThemesDiffer() {
        assertEquals(0xFFFFFFFFL, DesignTokens.Primitives.PAPER)
        assertEquals(0xFF, (DesignTokens.LIGHT.surface ushr 24).toInt())
        assertTrue(DesignTokens.LIGHT.surface != DesignTokens.DARK.surface)
        assertTrue(DesignTokens.LIGHT.elevation1.isNotEmpty())
    }

    @Test
    fun theSafeAreasAreThePlatformsNotConstants() {
        assertEquals("safe-area-inset-bottom", DesignTokens.FROM_PLATFORM["--safe-bottom"])
    }
}
