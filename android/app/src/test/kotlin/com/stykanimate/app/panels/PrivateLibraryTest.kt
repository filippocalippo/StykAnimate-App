package com.stykanimate.app.panels

import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.openSample
import com.stykanimate.engine.generated.*
import org.junit.Assert.*
import org.junit.Test

class PrivateLibraryTest {
    @Test fun anOrdinaryFolderWithTheSameLabelAsTheBinNeverBecomesASystemFolder() {
        TestCore.start().use { core ->
            core.openSample()
            fun page(ready: (AssetLibrary) -> Boolean): AssetLibrary =
                core.testing.await { facts -> facts.properties.library.any { it.available && !it.busy && ready(it) } }
                    .properties.library.single()
            fun folder(name: String) {
                core.run("library-new-folder")
                core.testing.await { f -> f.properties.libraryDialog.any { it.kind == 0 } }
                core.send { assetAction(7, 0, name); assetAction(9, 0, "") }
            }
            core.send { assetWindow(0, 12) }
            page { it.canAdd }
            folder(".styk-recycle-v1")
            core.testing.await { f -> f.properties.libraryDialog.any { !it.busy && it.error.isNotBlank() } }
            core.send { assetAction(10, 0, "") }
            core.testing.await { it.properties.libraryDialog.isEmpty() }
            assertTrue(page { true }.cards.isEmpty())

            core.run("add-to-library")
            page { it.cards.singleOrNull()?.selected == true }
            core.run("library-remove")
            core.testing.await { f -> f.properties.libraryDialog.any { it.kind == 2 } }
            core.send { assetAction(9, 0, "") }
            val system = page { it.cards.singleOrNull()?.isBin == true }.cards.single()
            assertFalse(system.label.startsWith("."))
            folder(system.label)
            val both = page { it.cards.size == 2 && it.cards.all { card -> card.label == system.label } }
            assertEquals(1, both.cards.count { it.isBin })
            val ordinary = both.cards.single { !it.isBin }
            core.send { assetAction(4, 0, ordinary.id) }
            val destination = page { it.crumbs.size == 2 }
            assertFalse(destination.crumbs.last().isBin)
            assertTrue(destination.cards.isEmpty())
            core.run("add-to-library")
            val copy = page { it.cards.singleOrNull()?.picture?.let { token -> token > 0L } == true }
            assertFalse(copy.cards.single().isBin)
            core.send { assetAction(2, 0, "") }
            val bin = page { it.crumbs.size == 1 && it.cards.size == 2 }.cards.single { it.isBin }
            core.send { assetAction(4, 0, bin.id) }
            page { it.crumbs.size == 2 && it.crumbs.last().isBin && it.cards.size == 1 }
            assertFalse(core.editor.value.undo)
        }
    }

    @Test fun recycleKeepsPosterAndRestoreDoesNotReplaceNewArtworkWithTheSameName() {
        TestCore.start().use { core ->
            core.openSample()
            fun page(ready: (AssetLibrary) -> Boolean): AssetLibrary =
                core.testing.await { facts -> facts.properties.library.any { it.available && !it.busy && ready(it) } }
                    .properties.library.single()

            core.send { assetWindow(0, 12) }
            page { it.canAdd }
            core.run("add-to-library")
            val original = page { it.cards.singleOrNull()?.picture?.let { token -> token > 0L } == true }.cards.single()
            val pixels = requireNotNull(core.preview(1, original.picture))
            core.run("library-remove")
            core.testing.await { f -> f.properties.libraryDialog.any { it.kind == 2 } }
            core.send { assetAction(10, 0, "") }
            core.testing.await { it.properties.libraryDialog.isEmpty() }
            assertEquals(original.id, page { it.cards.size == 1 }.cards.single().id)
            core.run("library-remove")
            core.testing.await { f -> f.properties.libraryDialog.any { it.kind == 2 } }
            core.send { assetAction(9, 0, "") }
            val folder = page { it.cards.singleOrNull()?.let { card -> card.kind == 3 && card.isBin && card.label.isNotBlank() } == true }
                .cards.single()
            assertNull(core.preview(1, original.picture))

            // A replacement appeared with the same name while the first file was in the bin.
            core.run("add-to-library")
            val replacement = page { it.cards.size == 2 && it.cards.any { card -> card.label == original.label && card.picture > 0L } }
                .cards.single { it.kind == original.kind }
            core.send { assetAction(4, 0, folder.id) }
            val kept = page { it.crumbs.size == 2 && it.crumbs.last().isBin && it.cards.singleOrNull()?.picture?.let { token -> token > 0L } == true }
                .cards.single()
            assertTrue(pixels.contentEquals(requireNotNull(core.preview(1, kept.picture))))
            core.send { assetAction(3, 0, kept.id) }
            page { it.cards.singleOrNull()?.selected == true }
            core.send { assetAction(11, 0, kept.id) }
            page { it.crumbs.size == 2 && it.cards.isEmpty() }
            core.send { assetAction(2, 0, "") }
            val restored = page { it.crumbs.size == 1 && it.cards.size == 3 && it.cards.count { card -> card.picture > 0L } == 2 }
            val names = restored.cards.filter { it.kind == original.kind }.map { it.label }.toSet()
            assertEquals(setOf(replacement.label, replacement.label + " (2)"), names)
            assertFalse(core.editor.value.undo)
        }
    }
}
