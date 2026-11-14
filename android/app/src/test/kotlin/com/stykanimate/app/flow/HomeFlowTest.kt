package com.stykanimate.app.flow

import com.stykanimate.app.testing.TestCore
import com.stykanimate.engine.generated.homeNew
import com.stykanimate.engine.generated.openProject
import com.stykanimate.engine.generated.homeShow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Home's flows on the real core (docs/ANDROID-INTERFACE.md, "Testing", level 1), sending what Home and the editor send and
 * reading what they show: the root shows Home while `home.shown` holds; Back in the editor goes Home with the project kept
 * open behind it; Continue goes back to it; a listed card opens its project; a canvas tile starts a new animation in front.
 */
class HomeFlowTest {
    @Test
    fun homeAndTheEditorTakeTurnsWithTheProjectsKept() {
        TestCore.start().use { core ->
            val first = core.testing.await { it.home.shown && it.home.scopes.isNotEmpty() }
            assertEquals("a first run lists nothing", 0, first.home.total)

            // A project with a file of its own (a .styk): the list knows it is the one open.
            core.open(TestCore.file("engine/tests/containers/project-images.styk"))
            val opened = core.testing.await { it.documents.active != 0L && !it.playhead.pending }
            val sample = opened.documents.active
            core.testing.await { !it.home.shown }

            // The editor's Back runs `home`: Home shows over the project, which stays open.
            core.run("home")
            val home = core.testing.await { it.home.shown && it.home.projects.size == 1 }
            assertEquals(sample, home.documents.active)
            assertEquals("the card is the project in front", sample, home.home.projects.single().open)

            // Continue: back to it.
            core.send { homeShow(false) }
            core.testing.await { !it.home.shown && it.documents.active == sample }

            // A canvas tile: a new square animation in front, the sample still open and listed.
            core.run("home")
            core.testing.await { it.home.shown }
            core.send { homeNew("square") }
            val square = core.testing.await { it.documents.projects.size == 2 && !it.home.shown && it.stage.canvasWidth == 720 }
            assertNotEquals(sample, square.documents.active)
            assertEquals(720, square.stage.canvasHeight)

            // A card of the list: its project comes to front, Home goes.
            core.run("home")
            val listed = core.testing.await { it.home.shown && it.home.projects.isNotEmpty() }.home.projects.first { it.open == sample }
            core.send { openProject(listed.id) }
            val back = core.testing.await { it.documents.active == sample && !it.home.shown }
            assertFalse(back.home.shown)
            assertTrue("both projects stay open", back.documents.projects.size == 2)
        }
    }
}
