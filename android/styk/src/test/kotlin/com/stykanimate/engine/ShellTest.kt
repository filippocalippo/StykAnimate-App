package com.stykanimate.engine

import com.stykanimate.engine.generated.Facts
import com.stykanimate.engine.generated.answerAsk
import com.stykanimate.engine.generated.askFolder
import com.stykanimate.engine.generated.hideSettings
import com.stykanimate.engine.generated.runTool
import com.stykanimate.engine.generated.setSetting
import com.stykanimate.engine.generated.showSettings
import com.stykanimate.engine.generated.showMenu
import com.stykanimate.engine.generated.showTools
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.BeforeClass
import org.junit.Test
import java.io.File
import java.nio.file.Files

/** The shell's screens through the Kotlin API, as an interface drives them: Settings, All tools, Home (no device). */
class ShellTest {
    companion object {
        private val library = System.getProperty("styk.jvmLibrary")?.let(::File)
        private val repository = System.getProperty("styk.repository")?.let(::File)
        private const val PROJECT = "engine/tests/containers/project-images.styk"

        @BeforeClass
        @JvmStatic
        fun desktopLibrary() {
            assumeTrue("the library for this computer is not built (npm run android:build makes $library)", library?.isFile == true)
            Threads.isMainThread = { false }
        }
    }

    private fun core(): StykCore {
        val folder = Files.createTempDirectory("styk-shell-test").toFile().apply { deleteOnExit() }
        return StykCore.start(StykCore.Config(folder, StykCore.Platform.TEST, listOf(Backend.CPU)), null)
    }

    private fun await(core: StykCore, until: (Facts) -> Boolean): Facts = runCatching { core.testing.awaitFacts(10_000, until) }.getOrElse {
        val last = core.facts()
        throw AssertionError("${it.message}: home ${last.home}, notices ${last.notices}")
    }

    @Test
    fun settingsShowsASectionsRowsAndASearchAndAChangeComesBackInTheRow() {
        core().use { core ->
            assertFalse("closed, the page costs nothing", await(core) { it.registry.commands.isNotEmpty() }.settings.shown)
            core.send { showSettings("", "") }
            val page = await(core) { it.settings.shown && it.settings.rows.isNotEmpty() }
            assertEquals("interface", page.settings.section)
            assertTrue(page.settings.sections.map { it.id }.containsAll(listOf("interface", "canvas", "animation")))
            val theme = page.settings.rows.first { it.key == "theme" }
            assertEquals(listOf("system", "light", "dark"), theme.options.map { it.value })
            assertTrue(theme.default)
            core.send { setSetting("theme", "dark") }
            val dark = await(core) { facts -> facts.settings.rows.any { it.key == "theme" && it.value == "dark" } }
            assertFalse(dark.settings.rows.first { it.key == "theme" }.default)
            core.send { showSettings("", "playback quality") }
            val found = await(core) { it.settings.query.isNotEmpty() }
            assertEquals("playbackQuality", found.settings.rows.first().key)
            core.send { hideSettings() }
            assertTrue(await(core) { !it.settings.shown }.settings.rows.isEmpty())
        }
    }

    @Test
    fun allToolsGroupsTheCommandsSaysWhatAPhoneLacksAndRemembersWhatRan() {
        core().use { core ->
            core.send { showTools("") }
            val page = await(core) { it.tools.shown && it.tools.groups.isNotEmpty() }
            val absent = page.tools.groups.last()
            assertEquals("absent", absent.id)
            assertTrue(absent.tools.all { !it.enabled && it.reason.isNotEmpty() })
            assertTrue(absent.tools.any { it.id == "minimize" })
            val undo = page.tools.groups.flatMap { it.tools }.first { it.id == "undo" }
            assertTrue("Undo says how a phone does it", undo.how.isNotEmpty())
            core.send { runTool("settings") }
            val recent = await(core) { facts -> facts.tools.groups.firstOrNull()?.id == "recent" }
            assertEquals("settings", recent.tools.groups.first().tools.first().id)
            core.send { showTools("flip vert") }
            val search = await(core) { it.tools.query == "flip vert" && it.tools.results.isNotEmpty() }
            assertEquals("mirror-vertical", search.tools.results.first().tool.single().id)
        }
    }

    /**
     * A test core keeps its project list in memory (`available`): Home's cards are tested in Rust (`styk_core::home`,
     * `shell::library`) and by the app's Home tests. Here: Home in front, a tab's menu, and the ask's rules.
     */
    @Test
    fun homeComesToTheFrontATabHasItsMenuAndAFoldersNameIsChecked() {
        core().use { core ->
            core.open(repository!!.resolve(PROJECT))
            val opened = await(core) { it.documents.projects.size == 1 && it.playhead.total > 0 }
            assertFalse("a project in front: Home is not", opened.home.shown)
            // A long press on the project's tab: the tab's menu, from the core.
            core.send { showMenu(2, opened.documents.active) }
            val tab = await(core) { it.tools.menuKind == 2 }.tools.menu
            assertEquals(listOf("save", "save-as", "rename", "", "close-project", "close-saved-projects"), tab.map { it.command })
            assertFalse("one project: nothing else to close", tab.last().enabled)
            core.run("home")
            val home = await(core) { it.home.shown }
            assertTrue("the test core keeps a project list in memory", home.home.available)
            assertTrue(home.home.startsHere)
            assertEquals(listOf("landscape", "portrait", "square"), home.home.canvases.map { it.id })
            assertEquals(StykText.get("home.start.square"), home.home.canvases.last().label)
            core.send { askFolder(0, "") }
            val ask = await(core) { it.home.ask.isNotEmpty() }.home.ask.single()
            assertEquals(StykText.get("home.folder.newTitle"), ask.title)
            core.send { answerAsk(ask.id, "   ", false, false) }
            val refused = await(core) { facts -> facts.home.ask.singleOrNull()?.error?.isNotEmpty() == true }
            assertEquals(StykText.get("desktop.projectLibrary.errors.giveTheFolderAName"), refused.home.ask.single().error)
            core.send { answerAsk(ask.id, "Practice", false, false) }
            assertTrue("an accepted name closes the sheet", await(core) { it.home.ask.isEmpty() }.home.ask.isEmpty())
        }
    }
}
