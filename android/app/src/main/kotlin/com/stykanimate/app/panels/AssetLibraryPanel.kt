package com.stykanimate.app.panels

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.rememberCommand
import com.stykanimate.app.core.text
import com.stykanimate.app.design.*
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.Overlay
import com.stykanimate.engine.generated.*

private const val ASSET_PAGE = 12

@Composable
internal fun LibraryPanel() {
    val core = LocalCore.current
    val library = core.properties.value.library.firstOrNull()
    val overlays = LocalOverlays.current
    fun page(first: Int) { core.send { assetWindow(first, ASSET_PAGE) } }
    fun action(id: Int, index: Int = 0, value: String = "") { core.send { assetAction(id, index, value) } }
    DisposableEffect(core) {
        page(0)
        onDispose { core.send { assetWindow(0, 0) } }
    }
    if (library == null) {
        Hint(text("common.loading"))
        return
    }
    if (!library.available) {
        Hint(library.status.ifEmpty { text("common.loading") }, error = library.error)
        if (library.error) RegistryRow("library-refresh")
        RegistryRow("import", close = true)
        return
    }
    val insideBin = library.crumbs.getOrNull(1)?.isBin == true
    val crumb = library.crumbs.lastOrNull()?.label
    key(crumb) {
        var search by remember { mutableStateOf(library.search) }
        TextEntry(search, { search = it; action(0, value = it) }, text("userLibrary.searchLibrary"),
            maxLength = 256, icon = "search", placeholder = text("userLibrary.searchLibrary"),
            trailing = { if (search.isNotEmpty()) IconButton("close", text("common.clear"), { search = ""; action(0) }) })
    }
    ChoiceStrip(listOf(text("userLibrary.all"), text("userLibrary.figures"), text("userLibrary.movieclips")), library.filter) { action(1, it) }
    if (library.crumbs.size > 1) ActionStrip {
        library.crumbs.forEachIndexed { index, folder ->
            WordButton(folder.label, { action(2, index); page(0) }, icon = if (index == 0) "library" else if (folder.isBin) "trash" else "folder", ink = folder.current)
        }
    }
    ActionStrip {
        if (!insideBin) WordButton(library.add.ifBlank { text("app.addToLibrary") }, { core.run("add-to-library") },
            icon = "plus", enabled = library.canAdd && !library.busy, ink = true)
        val new by rememberCommand("library-new-folder")
        val refresh by rememberCommand("library-refresh")
        if (!insideBin) IconButton("folder-plus", text("userLibrary.newFolder"), { core.run("library-new-folder") }, enabled = new.enabled && !library.busy)
        IconButton("reset", text("userLibrary.refresh"), { core.run("library-refresh") }, enabled = refresh.enabled && !library.busy)
    }
    Hint(library.status, error = library.error)
    if (library.busy) Hint(text("common.loading"))
    if (library.cards.isEmpty()) {
        Heading(library.empty)
        Hint(library.detail)
        if (insideBin) return
        RegistryRow("import", close = true)
        RegistryRow("import-sprite", close = true)
        RegistryRow("movieclip-create")
        return
    }
    PageBar(library.first, ASSET_PAGE, library.total, ::page)
    library.cards.forEach { card -> key(card.id) {
        val folder = card.kind == 3
        val bin = card.isBin
        val icon = if (bin) "trash" else when (card.kind) { 0 -> "person"; 1 -> "layers"; 2 -> "timeline"; else -> "folder" }
        fun activate() {
            action(4, value = card.id)
            if (folder) page(0) else overlays.dismiss(PANELS)
        }
        val poster = workerPicture(1, card.picture)
        ActionRow(card.label, card.detail, icon = icon, checked = card.selected, enabled = !library.busy, leading =
            if (poster == null) null else ({
                Image(poster, contentDescription = null, modifier = Modifier.size(42.dp).clip(RoundedCornerShape(StykRadius.md))
                    .background(swatchColor(card.matte)))
            }), trailing = {
            IconButton(if (folder) "chevron-right" else "plus", text(if (folder) "userLibrary.open" else "userLibrary.insert") + " · " + card.label,
                ::activate, enabled = !library.busy)
        }) { if (bin || folder && card.selected) activate() else action(3, value = card.id) }
        if (card.renaming) {
            var name by remember { mutableStateOf(card.name) }
            fun commit() { if (name.isNotBlank()) action(5, value = name.trim()) }
            TextEntry(name, { name = it }, text("common.rename"), maxLength = 120, focus = true, onDone = ::commit,
                trailing = { IconButton("check", text("common.apply"), ::commit, enabled = name.isNotBlank()) })
            WordButton(text("common.cancel"), { action(6) })
        } else if (card.selected && !bin) {
            PanelGroup {
                if (insideBin && library.crumbs.size == 2) {
                    ActionRow(text("app.restore"), library.crumbs.first().label, "undo", enabled = !library.busy) {
                        action(11, value = card.id)
                    }
                }
                RegistryRow("library-rename")
                RegistryRow("library-move")
                // The bin only supports Restore or Move. This app never permanently erases the person's asset.
                if (!insideBin) {
                    val remove by rememberCommand("library-remove")
                    ActionRow(remove.label.ifBlank { text("common.remove") }, icon = "trash", destructive = true,
                        enabled = remove.enabled && !library.busy) { core.run("library-remove") }
                }
            }
        }
    } }
    if (library.total > ASSET_PAGE) PageBar(library.first, ASSET_PAGE, library.total, ::page)
}

@Composable
internal fun AssetPrompt(dialog: AssetDialog) {
    val core = LocalCore.current
    fun action(id: Int, index: Int = 0, value: String = "") { if (!dialog.busy) core.send { assetAction(id, index, value) } }
    val close = { action(10) }
    EditorDialog(dialog.title, close) {
        Hint(dialog.detail)
        var name by remember { mutableStateOf(dialog.name) }
        fun submit() {
            if (dialog.busy || dialog.kind == 0 && name.isBlank()) return
            core.send {
                if (dialog.kind == 0) assetAction(7, 0, name.trim())
                assetAction(9, 0, "")
            }
        }
        if (dialog.kind == 0) {
            TextEntry(name, { name = it }, text("userLibrary.folderName"), maxLength = 120, onDone = ::submit, focus = true)
        }
        if (dialog.kind == 1) dialog.rows.forEachIndexed { index, folder ->
            ActionRow(folder.label, icon = if (folder.current) "arrow-up" else "folder", enabled = !dialog.busy) { action(8, index) }
        }
        Hint(dialog.error, error = true)
        if (dialog.kind == 2) ActionRow(dialog.button, icon = "trash", destructive = true, enabled = !dialog.busy, onClick = ::submit)
        else WordButton(dialog.button, ::submit, Modifier.fillMaxWidth(), enabled = !dialog.busy && (dialog.kind != 0 || name.isNotBlank()), ink = true)
        WordButton(text("common.cancel"), close, Modifier.fillMaxWidth(), enabled = !dialog.busy)
    }
}
