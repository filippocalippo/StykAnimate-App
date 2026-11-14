package com.stykanimate.engine

import com.stykanimate.engine.generated.Facts
import com.stykanimate.engine.generated.buildAnswer
import com.stykanimate.engine.generated.buildDraft
import com.stykanimate.engine.generated.rigEdit
import com.stykanimate.engine.generated.rigTest
import com.stykanimate.engine.generated.structureSelect
import com.stykanimate.engine.generated.structureWindow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.BeforeClass
import org.junit.Test
import java.io.File
import java.nio.file.Files

/**
 * Build through its Kotlin API on this computer's JVM, as a Build screen drives it: the workspace switch opens it on the
 * selected figure, Structure crosses as the window the screen asked for, a row selects a part and Properties' rig slot gets
 * its rows, a rig control and a rig command act, Test rig opens and closes, and leaving asks because something changed.
 */
class BuildTest {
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

        /** One figure, "Blue", of ten parts (torso, head, two arms of two parts, two legs of two parts). */
        private const val FIGURE = "engine/tests/edit/startup.document.json"
    }

    private fun core(): StykCore {
        val folder = Files.createTempDirectory("styk-build-test").toFile().apply { deleteOnExit() }
        return StykCore.start(StykCore.Config(folder, StykCore.Platform.TEST, listOf(Backend.CPU)), null)
    }

    private fun await(core: StykCore, until: (Facts) -> Boolean): Facts = runCatching { core.testing.awaitFacts(10_000, until) }.getOrElse {
        val last = core.facts()
        throw AssertionError("${it.message}: build ${last.build}, notices ${last.notices}")
    }

    @Test
    fun buildOpensOnTheSelectedFigureAndAScreenDrivesItThroughItsFacts() {
        core().use { core ->
            core.testing.attach(960, 540, 1f)
            core.open(fixture(FIGURE))
            await(core) { it.documents.projects.size == 1 && !it.playhead.pending }
            core.run("select-all")
            await(core) { it.selection.figures > 0 }
            core.setWorkspace(Workspace.BUILD)
            val opened = await(core) { it.build.active }.build
            assertEquals("an edit session on the selected figure", 1, opened.mode)
            assertEquals("Blue", opened.name)
            assertEquals(10, opened.parts)
            assertEquals("Edit joints", 0, opened.tool)

            core.send { structureWindow(0, 4) }
            val window = await(core) { it.build.structure.size == 4 }.build
            assertEquals("the rows asked for, in tree order", listOf(0, 1, 2, 3), window.structure.map { it.index })
            assertEquals("Torso", window.structure[0].label)

            core.send { structureSelect(2, false) }
            val part = await(core) { it.build.selected == 2 && it.build.rig.size == 3 }.build
            assertEquals(listOf("rig-controls", "rig-attachment", "rig-path-keys"), part.rig.map { it.id })
            val stretch = part.rig[0].rows.first { it.id == "rig-stretch-enabled" }
            assertEquals("a switch", 3, stretch.kind)
            assertFalse(stretch.on)
            val link = part.rig[0].rows.first { it.kind == 5 }
            assertEquals("Link's buttons run the rig's commands", listOf("rig-connect", "rig-weighted"), link.options.map { it.value })

            core.send { rigEdit("rig-stretch-enabled", 3, Double.NaN, "", true) }
            val on = await(core) { facts -> facts.build.rig.firstOrNull()?.rows?.any { it.id == "rig-rest" } == true }.build
            assertTrue("a part with a rig opens its section", on.rig[0].open)

            core.run("rig-connect")
            val picking = await(core) { it.build.pick == 1 }.build
            assertTrue("the pick's message has a Cancel", picking.hintCancel && picking.hintTitle.isNotEmpty())
            core.send { buildDraft(1) }
            await(core) { it.build.pick == 0 }

            core.run("rig-test")
            val test = await(core) { it.build.test && it.build.testHandles.isNotEmpty() }.build
            assertEquals("the selected part is the test's joint", 3.0, test.testJoint, 0.0)
            assertEquals(10, test.testJoints.size)
            core.send { rigTest(5, Double.NaN) }
            await(core) { !it.build.test }

            core.setWorkspace(Workspace.ANIMATE)
            await(core) { it.build.question == 1 }
            core.send { buildAnswer(2) }
            await(core) { !it.build.active }
        }
    }
}
