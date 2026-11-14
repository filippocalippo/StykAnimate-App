package com.stykanimate.engine

import com.stykanimate.engine.generated.Facts
import com.stykanimate.engine.generated.backgroundChoose
import com.stykanimate.engine.generated.backgroundUse
import com.stykanimate.engine.generated.editProperty
import com.stykanimate.engine.generated.effectChoose
import com.stykanimate.engine.generated.effectDrag
import com.stykanimate.engine.generated.effectEdit
import com.stykanimate.engine.generated.effectPress
import com.stykanimate.engine.generated.effectRelease
import com.stykanimate.engine.generated.effectRun
import com.stykanimate.engine.generated.movieclipCreate
import com.stykanimate.engine.generated.movieclipName
import com.stykanimate.engine.generated.pressButton
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.BeforeClass
import org.junit.Test
import java.io.File
import java.nio.file.Files

/**
 * Effects, movieclips and Properties through the Kotlin API on this computer's JVM, as their screens use them: the effect
 * lanes and the Effects tab read back and a lane dragged, an effect's value edited, a movieclip made through its dialog, a
 * Properties number edited and its button pressed, the Background dialog used. Each edit is one undo step.
 */
class EffectsTest {
    companion object {
        private val library = System.getProperty("styk.jvmLibrary")?.let(::File)
        private val repository = System.getProperty("styk.repository")?.let(::File)

        @BeforeClass
        @JvmStatic
        fun desktopLibrary() {
            assumeTrue("the library for this computer is not built (npm run android:build makes $library)", library?.isFile == true)
            Threads.isMainThread = { false }
        }
    }

    private fun core(): StykCore {
        val folder = Files.createTempDirectory("styk-effects-test").toFile().apply { deleteOnExit() }
        return StykCore.start(StykCore.Config(folder, StykCore.Platform.TEST, listOf(Backend.CPU)), null)
    }

    /** A repository document (JSON) opened as a project of its own. */
    private fun StykCore.openDocument(path: String): Facts {
        val copy = Files.createTempDirectory("styk-effects-doc").resolve(File(path).name.replace(".document.json", ".styk")).toFile().apply { deleteOnExit() }
        repository!!.resolve(path).copyTo(copy)
        open(copy)
        return await(this) { it.documents.projects.size == 1 && it.playhead.total > 0 && !it.playhead.pending }
    }

    private fun await(core: StykCore, until: (Facts) -> Boolean): Facts = runCatching { core.testing.awaitFacts(15_000, until) }.getOrElse {
        val last = core.facts()
        throw AssertionError("${it.message}: effects ${last.effects}, selection ${last.selection}, properties ${last.properties}, notices ${last.notices}")
    }

    @Test
    fun theEffectLanesAndTheEffectsTabReadBackAndADragIsOneEdit() {
        core().use { core ->
            core.openDocument("engine/tests/edit/vfx-clips.document.json")
            core.setTimelineWindow(0, 8, 0, 20)
            val shown = await(core) { facts -> facts.effects.lanes.count { it.layer == "layer-1" } == 3 }.effects
            // Each effect under its layer, in lanes that do not overlap; the scene's under the Scene row.
            assertEquals(listOf("clip-scene"), shown.lanes.single { it.layer == "scene" }.clips.map { it.id })
            val glow = shown.lanes.flatMap { it.clips }.single { it.id == "clip-glow" }
            assertEquals(2, glow.start)
            assertEquals(8, glow.end)
            assertEquals(listOf(2, 6), glow.keys.map { it.frame })
            assertTrue("an effect that plays always", shown.lanes.flatMap { it.clips }.single { it.id == "clip-tint" }.always)
            // The Effects tab: the picture first, then the layer with its figure's effects.
            assertTrue(shown.groups.first().picture)
            assertEquals(listOf("clip-scene"), shown.groups.first().items.map { it.id })
            assertEquals(3, shown.groups.single { it.layer == "layer-1" }.items.size)

            // A drag of the block two frames later: one edit, the lane shows it moved.
            core.send { effectPress("layer-1", 2, 4.5, 0.25, false, 0) }
            await(core) { it.effects.chosen == "clip-glow" }
            core.send { effectDrag(6.5) }
            core.send { effectRelease() }
            val moved = await(core) { facts -> facts.effects.lanes.flatMap { it.clips }.any { it.id == "clip-glow" && it.start == 4 } && !facts.effects.dragging }
            assertEquals(10, moved.effects.lanes.flatMap { it.clips }.single { it.id == "clip-glow" }.end)
            // The chosen effect's values are open; turning it off is the effects panel's own command.
            val open = await(core) { it.effects.open.isNotEmpty() }.effects.open.single()
            assertEquals("clip-glow", open.id)
            assertTrue("it has values", open.fields.isNotEmpty())
            core.send { effectRun("", "vfx-enable") }
            await(core) { facts -> facts.effects.groups.flatMap { it.items }.any { it.id == "clip-glow" && !it.enabled } }
            core.run("undo")
            await(core) { facts -> facts.effects.groups.flatMap { it.items }.any { it.id == "clip-glow" && it.enabled } }
            core.run("undo")
            await(core) { facts -> facts.effects.lanes.flatMap { it.clips }.any { it.id == "clip-glow" && it.start == 2 } }
        }
    }

    @Test
    fun anEffectsNumberIsEditedFromItsOpenValues() {
        core().use { core ->
            core.openDocument("engine/tests/edit/vfx-clips.document.json")
            core.send { effectChoose("clip-scene") }
            val open = await(core) { facts -> facts.effects.open.firstOrNull()?.id == "clip-scene" }.effects.open.single()
            val index = open.fields.indexOfFirst { it.kind == 1 && it.enabled }
            assertTrue("the vignette has a number", index >= 0)
            val field = open.fields[index]
            val wanted = if (field.value + field.step <= field.max) field.value + field.step else field.value - field.step
            core.send { effectEdit(index, 0, Double.NaN, false, false) }
            core.send { effectEdit(index, 2, wanted, false, false) }
            await(core) { facts -> facts.effects.open.firstOrNull()?.fields?.getOrNull(index)?.value == wanted }
        }
    }

    @Test
    fun aMovieclipIsMadeThroughItsDialog() {
        core().use { core ->
            core.newDocument()
            await(core) { it.documents.projects.size == 1 && !it.playhead.pending }
            core.run("select-all")
            await(core) { it.selection.figures > 0 }
            core.run("movieclip-create")
            val dialog = await(core) { it.properties.dialog.isNotEmpty() }.properties.dialog.single()
            assertEquals(1, dialog.mode)
            assertTrue("today's defaults can be made at once", dialog.canCreate)
            core.send { movieclipName("Wave") }
            core.send { movieclipCreate() }
            val made = await(core) { it.properties.dialog.isEmpty() && it.selection.kind == "figure" && it.selection.name == "Wave" }
            assertTrue(made.selection.sections.any { it.id == "extend" })
        }
    }

    @Test
    fun aPropertyIsEditedAndItsButtonsPressedAndTheBackgroundDialogUsed() {
        core().use { core ->
            core.newDocument()
            await(core) { it.documents.projects.size == 1 && !it.playhead.pending }
            core.run("select-all")
            val selected = await(core) { it.selection.figures > 0 && !it.selection.pending && it.selection.sections.isNotEmpty() }.selection
            // A number of the core section: typed and committed.
            val section = selected.sections.first { section -> section.rows.any { it.kind == 1 && it.enabled } }
            val row = section.rows.indexOfFirst { it.kind == 1 && it.enabled }
            val before = section.rows[row].number
            core.send { editProperty(section.id, row, 0, Double.NaN, "", false) }
            core.send { editProperty(section.id, row, 2, before + 7.0, "", false) }
            await(core) { facts -> facts.selection.sections.firstOrNull { it.id == section.id }?.rows?.getOrNull(row)?.number == before + 7.0 }
            core.run("undo")
            await(core) { facts -> facts.selection.sections.firstOrNull { it.id == section.id }?.rows?.getOrNull(row)?.number == before }
            // A button of an actions row runs its command.
            val actions = core.facts().selection.sections.flatMap { s -> s.rows.mapIndexed { index, r -> Triple(s.id, index, r) } }
                .firstOrNull { (_, _, r) -> r.kind == 7 && r.buttons.any { it.command.isNotEmpty() && it.enabled } }
            if (actions != null) {
                val (id, index, r) = actions
                val button = r.buttons.indexOfFirst { it.command.isNotEmpty() && it.enabled }
                core.send { pressButton(id, index, button) }
            }
            // The Background dialog: open, choose White, use it.
            core.run("background-style")
            val dialog = await(core) { it.properties.background.isNotEmpty() }.properties.background.single()
            assertEquals("White", dialog.choices.first().name)
            core.send { backgroundChoose(0) }
            core.send { backgroundUse() }
            await(core) { it.properties.background.isEmpty() }
            assertFalse("no failure was told", core.facts().notices.toString().contains("not wired"))
        }
    }
}
