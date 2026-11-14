package com.stykanimate.app.core

import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.openSample
import com.stykanimate.engine.generated.PlayheadPart
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The connection's state rule, against the real core (an example of a presenter test: send what a screen sends, assert
 * what the screen reads). docs/ANDROID-INTERFACE.md, "The state rule".
 */
class CoreConnectionTest {
    @Test
    fun aSectionChangesOnlyWhenItsRevisionDoesAndCommandsCarryTheirLabels() {
        TestCore.start().use { core ->
            core.openSample()
            val dialogs = core.dialogs.value
            val documents = core.documents.value
            val before = core.playhead.value
            val facts = core.testing.await { it.revision(PlayheadPart.SECTION) > 0 }
            core.seek(before.tick + 1)
            core.testing.await { it.playhead.tick == before.tick + 1 && it.serial > facts.serial }
            assertNotSame("the playhead moved: its section is a new value", before, core.playhead.value)
            assertSame("a section that did not change is the same object, so nothing reading it recomposes", documents, core.documents.value)
            assertSame(dialogs, core.dialogs.value)
            // A button reads its command's label, glyph and state from the registry, never from Kotlin.
            val undo = core.command("undo")
            assertEquals("Undo", undo.label)
            assertEquals("undo", undo.icon)
            assertTrue(core.command("add-frame").label.isNotEmpty())
            assertFalse("an id the registry does not know is a disabled stand-in", core.command("no-such-command").enabled)
        }
    }
}
