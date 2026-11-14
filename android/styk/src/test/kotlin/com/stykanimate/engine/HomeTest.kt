package com.stykanimate.engine

import com.stykanimate.engine.generated.Facts
import com.stykanimate.engine.generated.homeArrange
import com.stykanimate.engine.generated.homeCreateFolder
import com.stykanimate.engine.generated.homeFile
import com.stykanimate.engine.generated.homeNew
import com.stykanimate.engine.generated.homePin
import com.stykanimate.engine.generated.homeRecovery
import com.stykanimate.engine.generated.homeRemove
import com.stykanimate.engine.generated.homeRenameFolder
import com.stykanimate.engine.generated.homeShow
import com.stykanimate.engine.generated.homeZone
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.BeforeClass
import org.junit.Test
import java.io.File
import java.nio.file.Files

/**
 * Home through the Kotlin API (the part `home`, block 15): the projects this device remembers, arranged by the core's rules
 * (search, scope, order, pins first), changed by Home's messages, new animations on Start's canvases, and Home shown over the
 * open projects. A test core keeps the project list in memory as the phone keeps it on its storage.
 */
class HomeTest {
    companion object {
        private val library = System.getProperty("styk.jvmLibrary")?.let(::File)
        private val repository = System.getProperty("styk.repository")?.let(::File)

        @BeforeClass
        @JvmStatic
        fun desktopLibrary() {
            assumeTrue("the library for this computer is not built (npm run android:build makes $library)", library?.isFile == true)
            Threads.isMainThread = { false }
        }

        private const val PROJECT = "engine/tests/containers/project-images.styk"
    }

    private fun core(): StykCore {
        val folder = Files.createTempDirectory("styk-home-test").toFile().apply { deleteOnExit() }
        return StykCore.start(StykCore.Config(folder, StykCore.Platform.TEST, listOf(Backend.CPU)))
    }

    private fun StykCore.await(what: String, until: (Facts) -> Boolean): Facts = runCatching { testing.awaitFacts(10_000, until) }.getOrElse {
        val last = facts()
        throw AssertionError("$what: ${it.message}: home ${last.home}, documents ${last.documents}, notices ${last.notices}")
    }

    @Test
    fun homeListsWhatWasOpenedAsThePersonArrangesIt() {
        core().use { core ->
            val start = core.await("the list is read") { it.home.loaded }
            assertTrue("with no project open, Home shows", start.home.shown)
            assertTrue("the device keeps a project list", start.home.available)
            assertEquals(0, start.home.listed)
            assertEquals(listOf("landscape", "portrait", "square"), start.home.canvases.map { it.id })
            assertEquals(listOf(960 to 540, 540 to 960, 720 to 720), start.home.canvases.map { it.width to it.height })
            assertTrue("each canvas is named", start.home.canvases.all { it.label.isNotEmpty() })

            core.open(repository!!.resolve(PROJECT))
            val editing = core.await("the opened project is listed") { it.documents.active != 0L && it.home.listed == 1 }
            assertFalse("the editor is in front", editing.home.shown)
            assertTrue("the editor's turns encode no cards", editing.home.projects.isEmpty() && editing.home.canvases.isEmpty())

            core.send { homeShow(true) }
            val home = core.await("Home shows over the project") { it.home.shown && it.home.projects.size == 1 }
            val card = home.home.projects.single()
            assertEquals("project-images", card.name)
            assertEquals("project-images.styk", card.file)
            assertEquals("the card knows its open project", home.documents.active, card.open)
            assertFalse(card.missing)
            assertEquals(0, card.origin)
            assertTrue("the line says it is open and when: ${card.meta}", card.meta.startsWith(StykText.get("home.project.open")) && card.meta.endsWith(StykText.get("home.time.now")))

            core.send {
                homeCreateFolder("Fights")
                homeFile(card.id, "Fights")
                homePin(card.id, true)
            }
            val filed = core.await("pinned and filed") { f -> f.home.projects.singleOrNull()?.let { it.pinned && it.folder == "Fights" } == true && f.home.folders.singleOrNull()?.count == 1 }
            assertEquals(1, filed.home.pinned)
            assertTrue("a project's folder is on its line: ${filed.home.projects.single().meta}", "Fights" in filed.home.projects.single().meta)

            core.send { homeArrange("nothing like it", "", false, 0) }
            val none = core.await("nothing matches") { it.home.query == "nothing like it" }
            assertTrue(none.home.projects.isEmpty())
            assertEquals("the list still holds it", 1, none.home.listed)

            // The search ignores case; the folder shown keeps its projects; a folder renamed keeps being shown.
            core.send { homeArrange("IMAGES", "Fights", false, 1) }
            val found = core.await("found in its folder") { it.home.folder == "Fights" && it.home.projects.size == 1 }
            assertEquals(1, found.home.sort)
            assertFalse("the folder shown is not repeated on the line", "Fights" in found.home.projects.single().meta)
            core.send { homeRenameFolder("Fights", "Chases") }
            val renamed = core.await("the folder is renamed") { it.home.folders.singleOrNull()?.name == "Chases" }
            assertEquals("Chases", renamed.home.folder)
            assertEquals("Chases", renamed.home.projects.single().folder)

            core.send {
                homeArrange("", "", true, 0)
                homePin(card.id, false)
            }
            core.await("no pinned project to show") { it.home.pinnedOnly && it.home.pinned == 0 && it.home.projects.isEmpty() }

            core.send {
                homeArrange("", "", false, 0)
                homeRemove(card.id)
            }
            core.await("off the list, its file untouched") { it.home.listed == 0 && it.documents.projects.size == 1 }

            core.send { homeShow(false) }
            core.await("back to the editor") { !it.home.shown }
        }
    }

    @Test
    fun aNewAnimationStartsOnTheCanvasChosenAndLeavesHome() {
        core().use { core ->
            core.await("Home shows") { it.home.shown && it.home.canvases.isNotEmpty() }
            core.send {
                homeZone(60)
                // Nothing is offered on a first run: answering nothing changes nothing.
                homeRecovery(0, "")
                homeNew("portrait")
            }
            val opened = core.await("a new vertical animation") { it.documents.active != 0L && it.stage.canvasWidth == 540 }
            assertEquals(960, opened.stage.canvasHeight)
            assertFalse("the new animation is in front", opened.home.shown)
            assertTrue(opened.home.recoveryTitle.isEmpty())
        }
    }
}
