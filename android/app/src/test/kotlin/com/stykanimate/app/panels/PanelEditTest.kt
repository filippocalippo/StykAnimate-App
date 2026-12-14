package com.stykanimate.app.panels

import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.openSample
import com.stykanimate.app.testing.fingers
import com.stykanimate.app.testing.stageAt
import com.stykanimate.engine.PointerPhase
import com.stykanimate.engine.generated.*
import org.junit.Assert.*
import org.junit.Test

/** Editing through public Android messages must have the same undo boundaries as desktop. */
class PanelEditTest {
    private fun Facts.row(section: String, kind: Int): PropertyRow? =
        if (selection.pending) null else selection.sections.firstOrNull { it.id == section }
            ?.rows?.firstOrNull { it.kind == kind && it.enabled }

    @Test fun transformEditsTheExactNestedRowOnceAndUndoRestoresIt() {
        TestCore.start().use { core ->
            core.openSample()
            val original = core.testing.await { it.row("transform", 1) != null }
            val row = requireNotNull(original.row("transform", 1))
            val index = original.selection.sections.first { it.id == "transform" }.rows.indexOf(row)
            assertTrue("the grid marker is part of the row walk", index > 0)
            val desired = row.number + 12.0
            core.send {
                editProperty("transform", index, 0, Double.NaN, "", false)
                editProperty("transform", index, 2, desired, "", false)
            }
            val changed = core.testing.await { it.editor.undo && it.row("transform", 1)?.number == desired }
            assertEquals(original.selection.figure, changed.selection.figure)
            core.run("undo")
            core.testing.await { !it.editor.undo && it.editor.redo && it.row("transform", 1)?.number == row.number }
        }
    }

    @Test fun staleColourPickerCannotChangeOrCloseTheCurrentOne() {
        TestCore.start().use { core ->
            core.openSample()
            val original = core.testing.await { it.row("appearance", 6) != null }
            val color = requireNotNull(original.row("appearance", 6))
            val index = original.selection.sections.first { it.id == "appearance" }.rows.indexOf(color)
            core.send { editProperty("appearance", index, 2, Double.NaN, "", false) }
            val before = core.testing.await { it.selection.picker.isNotEmpty() }.selection.picker.single()
            core.send {
                paintControl(before.id, 1, "#3567EF")
                paintControl("-1", 1, "#001122")
                paintControl("-1", 0, "")
            }
            val pick = core.testing.await { f -> f.selection.picker.any { it.hex.endsWith("3567EF", true) } }
            assertEquals(before.id, pick.selection.picker.single().id)
            core.send { paintControl(before.id, 0, "") }
            core.testing.await { it.selection.picker.isEmpty() && it.editor.undo }
            core.run("undo")
            core.testing.await { !it.editor.undo && it.editor.redo && it.row("appearance", 6)?.color == color.color }
        }
    }

    @Test fun eyedropperConsumesThePressAndCommitsOnlyTheSampledPixel() {
        TestCore.start().use { core ->
            core.openSample()
            val width = 960
            val pixels = core.stageAt(width, 540, 2f)
            // A white patch in the central area of the sample's actual artboard, in physical pixels.
            val i = pixels.indices.first { index ->
                index % width in 270..690 && index / width in 180..360 &&
                    (-6..6).all { d -> pixels[index + d] and 0xffffff == 0xffffff &&
                        pixels[index + d * width] and 0xffffff == 0xffffff }
            }
            val at = (i % width) / 2f to (i / width) / 2f
            val original = core.testing.await { it.row("appearance", 6) != null }
            val color = requireNotNull(original.row("appearance", 6))
            val index = original.selection.sections.first { it.id == "appearance" }.rows.indexOf(color)
            core.send { editProperty("appearance", index, 2, Double.NaN, "", false) }
            val picker = core.testing.await { f -> f.selection.picker.any { it.eyedropper == 1 } }.selection.picker.single()
            assertFalse(picker.hex.endsWith("ffffff", true))
            core.send {
                paintControl(picker.id, 15, "1")
                paintControl(picker.id, 15, "1")
                paintControl("-1", 15, "0")
            }
            core.testing.await { f -> f.selection.picker.any { it.eyedropper == 2 } && !f.editor.undo }
            core.fingers(PointerPhase.DOWN, at, afterMillis = 600)
            core.fingers(PointerPhase.UP, at, afterMillis = 70)
            val picked = core.testing.await { f -> f.editor.undo &&
                f.selection.picker.any { it.id == picker.id && it.eyedropper == 2 && it.hex.endsWith("ffffff", true) } }
            assertEquals(original.selection.figure, picked.selection.figure)
            core.send { paintControl(picker.id, 15, "0") }
            core.testing.await { f -> f.selection.picker.any { it.eyedropper == 1 } }
            core.send { paintControl(picker.id, 0, "") }
            core.testing.await { it.selection.picker.isEmpty() }
            core.run("undo")
            core.testing.await { !it.editor.undo && it.editor.redo && it.row("appearance", 6)?.color == color.color }
        }
    }

    @Test fun privateLibrarySavesFolderAndSelectionWithoutDirtyingTheProject() {
        TestCore.start().use { core ->
            core.openSample()
            core.send { assetWindow(0, 12) }
            core.testing.await { f -> f.properties.library.any { it.available && !it.busy } }
            core.run("library-new-folder")
            core.testing.await { f -> f.properties.libraryDialog.any { it.kind == 0 } }
            core.send { assetAction(7, 0, "Reusable poses"); assetAction(9, 0, "") }
            val folder = core.testing.await { f -> f.properties.library.any { page ->
                !page.busy && page.cards.any { it.kind == 3 && it.label == "Reusable poses" }
            } }.properties.library.single().cards.single()
            core.send { assetAction(4, 0, folder.id) }
            core.testing.await { f -> f.properties.library.any { it.crumbs.size == 2 && it.cards.isEmpty() && it.canAdd } }
            core.run("add-to-library")
            val saved = core.testing.await { f -> f.properties.library.any { page ->
                !page.busy && page.cards.any { it.kind == 0 && it.label.isNotBlank() }
            } }
            assertFalse(saved.editor.undo)
            core.send { assetAction(2, 0, "") }
            val home = core.testing.await { f -> f.properties.library.any { page ->
                page.crumbs.size == 1 && page.cards.any { it.label == "Reusable poses" }
            } }
            assertFalse(home.editor.undo)
            assertTrue(home.properties.library.single().cards.all { it.kind == 3 })
        }
    }

    @Test fun thumbnailReaderOnlyAcceptsCurrentPicturesOfTheRightKind() {
        assertFalse(validPicture(intArrayOf(512, 513, -1)))
        assertFalse(validPicture(intArrayOf(Int.MAX_VALUE, Int.MAX_VALUE, 0)))
        assertFalse(validPicture(intArrayOf(2, 1, 0)))
        assertTrue(validPicture(intArrayOf(1, 1, 0x7fabcdef)))
        TestCore.start().use { core ->
            core.openSample()
            assertNull(core.preview(-1, 1L))
            assertNull(core.preview(1, -1L))
            assertNull(core.preview(0, Long.MAX_VALUE))
            core.send { assetWindow(0, 12) }
            core.testing.await { f -> f.properties.library.any { it.canAdd && !it.busy } }
            core.run("add-to-library")
            val page = core.testing.await { f -> f.properties.library.any { p -> p.cards.any { it.picture > 0L } } }
            val id = page.properties.library.single().cards.first { it.picture > 0L }.picture
            val pixels = requireNotNull(core.preview(1, id))
            assertTrue(validPicture(pixels))
            assertTrue((2 until pixels.size).any { pixels[it] ushr 24 != 0 })
            assertNull(core.preview(0, id))
            core.send { assetWindow(0, 0) }
            core.testing.await { it.properties.library.isEmpty() }
            assertNull(core.preview(1, id))
        }
    }

    @Test fun closingAnEffectCatalogueBeforeTheScopeProjectsCannotReopenIt() {
        TestCore.start().use { core ->
            core.openSample()
            core.send {
                effectCatalogue(true, false)
                effectCatalogueClose()
                assetWindow(0, 8)
            }
            val later = core.testing.await { f -> f.properties.library.any { it.available } }
            assertFalse(later.effects.catalogueOpen)
            assertFalse(later.editor.undo)
            core.send { assetWindow(0, 0); effectCatalogue(false, true) }
            val presets = core.testing.await { it.effects.catalogueOpen && it.effects.presets }
            assertTrue(presets.effects.catalogue.isNotEmpty())
            core.send { effectCatalogueClose() }
            assertFalse(core.testing.await { !it.effects.catalogueOpen }.editor.undo)
        }
    }
}
