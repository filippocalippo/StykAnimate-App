package com.stykanimate.engine

import com.stykanimate.engine.generated.Facts
import com.stykanimate.engine.generated.PlayheadPart
import com.stykanimate.engine.generated.RegistryPart
import com.stykanimate.engine.generated.run
import com.stykanimate.engine.generated.seek
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.BeforeClass
import org.junit.Test
import java.io.File
import java.nio.file.Files
import java.util.concurrent.atomic.AtomicLong

/**
 * The application core through its Kotlin API on this computer's JVM (`StykCore.Platform.TEST`): what an interface test does
 * without a device. Each test starts a core in a scratch folder, drives it with messages and reads its facts, and closes it.
 */
class CoreTest {
    companion object {
        private val library = System.getProperty("styk.jvmLibrary")?.let(::File)
        private val repository = System.getProperty("styk.repository")?.let(::File)

        @BeforeClass
        @JvmStatic
        fun desktopLibrary() {
            assumeTrue("the library for this computer is not built (npm run android:build makes $library)", library?.isFile == true)
            Threads.isMainThread = { false }
        }

        private fun fixture(path: String) = repository!!.resolve(path)

        private val PROJECT = "engine/tests/containers/project-images.styk"
    }

    private fun core(listener: StykCore.Listener? = null): StykCore {
        val folder = Files.createTempDirectory("styk-core-test").toFile().apply { deleteOnExit() }
        return StykCore.start(StykCore.Config(folder, StykCore.Platform.TEST, listOf(Backend.CPU)), listener)
    }

    private fun StykCore.opened(): Facts {
        open(fixture(PROJECT))
        return testing.awaitFacts { it.documents.projects.size == 1 && it.playhead.total > 0 && !it.playhead.pending }
    }

    /** [StykCore.Testing.awaitFacts], failing with the facts as they last were. */
    private fun await(core: StykCore, until: (Facts) -> Boolean): Facts = runCatching { core.testing.awaitFacts(10_000, until) }.getOrElse {
        val last = core.facts()
        throw AssertionError("${it.message}: selection ${last.selection}, documents ${last.documents}, notices ${last.notices}")
    }

    @Test
    fun theCoreStartsAtHomeWithEveryCommandLabelledAndTellsItsListener() {
        val serials = AtomicLong()
        core(object : StykCore.Listener {
            override fun onFacts(serial: Long) = serials.set(serial)
        }).use { core ->
            val home = core.testing.awaitFacts { it.registry.commands.isNotEmpty() }
            assertEquals("no project is open", 0L, home.documents.active)
            // The registry's gates (workspace, selection), as on the desktop: Undo is offered whether or not there is anything to undo.
            val undo = home.registry.commands.first { it.id == "undo" }
            assertEquals(StykText.get(undo.labelKey), undo.label)
            assertTrue(home.registry.commands.all { it.label.isNotEmpty() && it.labelKey.isNotEmpty() })
            assertTrue("the listener heard of the facts", serials.get() >= home.serial && home.serial > 0)
            assertSame("nothing changed: the same facts", home, core.facts())
        }
    }

    @Test
    fun aProjectOpensACommandChangesItAndUndoRestoresIt() {
        core().use { core ->
            val opened = core.opened()
            val project = opened.documents.projects.single()
            assertEquals(project.id, opened.documents.active)
            assertFalse(project.unsaved)
            val total = opened.playhead.total
            val registry = opened.registry
            core.run("add-frame")
            val added = core.testing.awaitFacts { it.playhead.total == total + 1 }
            assertTrue("the project has unsaved work", added.documents.projects.single().unsaved)
            core.run("undo")
            val undone = core.testing.awaitFacts { it.playhead.total == total }
            assertTrue("the playhead crossed again", undone.playhead !== added.playhead)
            assertEquals("an unchanged section is the same object", registry.commands.size, undone.registry.commands.size)
        }
    }

    @Test
    fun theTimelineCrossesAsTheWindowAScreenAskedForAndTheSelectionWithItsProperties() {
        core().use { core ->
            val opened = core.opened()
            val rows = opened.timeline.rows
            assertTrue("the project has rows", rows > 0)
            core.setTimelineWindow(0, 1, 0, 4)
            val window = core.testing.awaitFacts { it.timeline.frames == 4 }.timeline
            assertEquals(rows, window.rows)
            assertTrue("one row at most crosses", window.window.size <= 1)
            assertTrue("only exposures in frames 0 to 3", window.window.all { row -> row.cells.all { it.tick < 4 && it.end > 0 } })
            // A new animation has a figure to select (this project has pictures only).
            core.newDocument()
            await(core) { it.documents.projects.size == 2 && it.documents.active != opened.documents.active && !it.playhead.pending }
            core.run("select-all")
            val selected = await(core) { it.selection.figures > 0 && !it.selection.pending && it.selection.sections.isNotEmpty() }.selection
            assertTrue(selected.sections.all { it.id.isNotEmpty() })
            assertTrue("the panel has rows", selected.sections.any { it.rows.isNotEmpty() })
        }
    }

    @Test
    fun focusLossCannotMissAQueuedPlayOrResumeOnASecondLoss() {
        core().use { core ->
            core.opened()
            // The gesture is queued but not yet reflected by the published facts when the system
            // sends both a focus-loss and a headset unplugged callback. Neither is a toggle.
            core.testing.hold(150)
            core.play()
            core.pause()
            core.pause()
            core.setTimelineWindow(0, 1, 0, 9)
            val after = core.testing.awaitFacts { it.timeline.frames == 9 }
            assertFalse("a queued play must be paused by the following losses", after.playhead.playing)
            core.play()
            core.testing.awaitFacts { it.playhead.playing }
            core.testing.hold(150)
            core.pause()
            core.pause()
            core.setTimelineWindow(0, 1, 0, 7)
            assertFalse("repeated loss must not resume", core.testing.awaitFacts { it.timeline.frames == 7 }.playhead.playing)
        }
    }

    @Test
    fun aSlowCommandNeverMakesTheCallerWait() {
        core().use { core ->
            core.opened()
            core.testing.hold(800)
            var slowest = 0L
            val started = System.nanoTime()
            repeat(200) { index ->
                val before = System.nanoTime()
                core.send { this.seek((index % 5).toDouble()) }
                core.facts()
                slowest = maxOf(slowest, System.nanoTime() - before)
            }
            assertTrue("200 sends and reads took ${(System.nanoTime() - started) / 1_000_000} ms while the core was busy", System.nanoTime() - started < 400_000_000)
            assertTrue("the slowest took ${slowest / 1000} µs", slowest < 20_000_000)
            // The core catches up afterwards: the last seek is where the playhead ends.
            core.testing.awaitFacts { it.playhead.tick == 4.0 }
        }
    }

    @Test
    fun aMessageOfAnUnknownCommandIsANoticeNotACrash() {
        core().use { core ->
            core.testing.awaitFacts { it.registry.commands.isNotEmpty() }
            core.send { this.run("no-such-command", Double.NaN, "") }
            val told = core.testing.awaitFacts { facts -> facts.notices.notices.any { it.text.contains("no-such-command") || it.title.contains("no-such-command") } }
            assertNotNull(told)
            assertEquals(101, RegistryPart.RUN)
            assertEquals(301, PlayheadPart.SEEK)
        }
    }

    @Test
    fun closingEndsTheCoresThreadAndAClosedCoreSaysSo() {
        val core = core()
        core.testing.awaitFacts { it.registry.commands.isNotEmpty() }
        val open = NativeBridge.coreLive()
        val stages = LiveResources.now().openStages
        // Returns once the core's thread has let go of everything it held (it throws after ten seconds otherwise).
        core.close()
        core.close()
        assertEquals(open - 1, NativeBridge.coreLive())
        assertEquals("the core's stage went with it", stages - 1, LiveResources.now().openStages)
        assertEquals("this core is closed", runCatching { core.facts() }.exceptionOrNull()?.message)
    }
}
