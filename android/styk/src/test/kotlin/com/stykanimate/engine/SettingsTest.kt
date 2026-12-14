package com.stykanimate.engine

import com.stykanimate.engine.generated.Preferences
import com.stykanimate.engine.generated.addWord
import com.stykanimate.engine.generated.reset
import com.stykanimate.engine.generated.set
import com.stykanimate.engine.generated.setSetting
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.BeforeClass
import org.junit.Test
import java.io.File
import java.nio.file.Files

/** Settings and the front-end preferences through the Kotlin API, as an interface reads and writes them (no device). */
class SettingsTest {
    companion object {
        private val library = System.getProperty("styk.jvmLibrary")?.let(::File)

        @BeforeClass
        @JvmStatic
        fun desktopLibrary() {
            assumeTrue("the library for this computer is not built (npm run android:build makes $library)", library?.isFile == true)
            Threads.isMainThread = { false }
        }
    }

    private fun core(): StykCore {
        val folder = Files.createTempDirectory("styk-settings-test").toFile().apply { deleteOnExit() }
        return StykCore.start(StykCore.Config(folder, StykCore.Platform.TEST, listOf(Backend.CPU)), null)
    }

    @Test
    fun everyPreferenceCrossesWithItsDefaultAndTypedKeysWriteThem() {
        core().use { core ->
            val start = core.testing.awaitFacts { it.settings.preferences.isNotEmpty() }
            assertEquals(Preferences.ALL.map { it.key }, start.settings.preferences.map { it.key })
            assertEquals("right", Preferences.HAND.of(start.settings))
            assertEquals(Preferences.BAR.default, Preferences.BAR.of(start.settings))
            assertEquals(true, Preferences.GESTURE_MULTI_TAP.of(start.settings))

            core.send {
                set(Preferences.HAND, "left")
                set(Preferences.QUICK_FIGURE, listOf("mirror", "copy"))
                set(Preferences.HAPTICS, false)
                addWord(Preferences.HINTS_SEEN, "pose")
                addWord(Preferences.HINTS_SEEN, "pose")
            }
            val changed = core.testing.awaitFacts { Preferences.HAND.of(it.settings) == "left" && Preferences.HINTS_SEEN.of(it.settings).isNotEmpty() }
            assertEquals(listOf("mirror", "copy"), Preferences.QUICK_FIGURE.of(changed.settings))
            assertEquals(false, Preferences.HAPTICS.of(changed.settings))
            assertEquals("a hint is seen once", listOf("pose"), Preferences.HINTS_SEEN.of(changed.settings))
            // The settings the interface applies itself cross always.
            assertEquals(listOf("theme", "uiScale", "uiScaleMode", "locale", "outlineHandles"), changed.settings.applied.map { it.key })
            assertEquals("true", changed.settings.applied.single { it.key == "outlineHandles" }.value)
            core.send { setSetting("outlineHandles", "false") }
            core.testing.awaitFacts { facts -> facts.settings.applied.any { it.key == "outlineHandles" && it.value == "false" } }
            core.send { setSetting("uiScale", "120") }
            core.testing.awaitFacts { facts -> facts.settings.applied.any { it.key == "uiScale" && it.value == "120" } }

            // A value the key cannot hold is refused with a notice, and the value stays.
            core.send { setSetting("hand", "middle") }
            val refused = core.testing.awaitFacts { it.notices.notices.isNotEmpty() }
            assertEquals("left", Preferences.HAND.of(refused.settings))

            core.send { reset(Preferences.HAND) }
            val reset = core.testing.awaitFacts { Preferences.HAND.of(it.settings) == "right" }
            assertTrue(reset.serial > refused.serial)
        }
    }
}
