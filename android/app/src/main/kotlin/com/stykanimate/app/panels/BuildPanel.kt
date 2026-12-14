package com.stykanimate.app.panels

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

import com.stykanimate.app.draw.buildTools
import com.stykanimate.engine.Workspace

private const val STRUCTURE_PAGE = 18

@Composable
internal fun BuildPanel() {
    val core = LocalCore.current
    val build = core.build.value
    val overlays = LocalOverlays.current
    if (!build.active) {
        ActionRow(text("chrome.build"), icon = "ws-build") { core.setWorkspace(Workspace.BUILD) }
        return
    }
    if (build.test) {
        TestControls(build)
        return
    }
    Heading(buildTools.getOrNull(build.tool)?.let { text(it.label) } ?: text("chrome.build"), build.draftCount)
    ToolStrip(buildTools.size) {
        buildTools.forEachIndexed { index, tool ->
            IconButton(tool.icon, text(tool.label), onClick = {
                core.send { buildTool(index) }
                overlays.dismiss(PANELS)
            }, checked = index == build.tool, enabled = build.draft == 0)
        }
    }
    if (build.tool == 0) {
        ChoiceStrip(listOf(text("app.move"), text("app.rotate")), build.rigMode) { mode -> core.send { buildRigMode(mode) } }
    }
    Hint(listOf(build.hintTitle, build.hintMessage).filter { it.isNotBlank() }.joinToString(" "))
    if (build.draft != 0 || build.hintCancel) ActionStrip {
        if (build.draft != 0) {
            WordButton(text("chrome.finish"), { core.send { buildDraft(0) } }, enabled = build.draftCanFinish, ink = true)
            IconButton("undo", text("builderSurfaceUi.back"), { core.send { buildDraft(2) } })
        }
        WordButton(text("common.cancel"), { core.send { buildDraft(1) } })
    }
    PanelGroup {
        ActionRow(text("chrome.structure"), build.name, icon = "structure") { overlays.show(Overlay.Sheet(PANELS, "structure")) }
        RegistryRow("rig-test", close = true)
        SwitchRow(text("builderOutliner.snap"), build.snap, { core.send { buildToggle(0) } }, icon = "magnet")
        SwitchRow(text("chrome.wholeBranch"), build.branch, { core.send { buildToggle(1) } }, icon = "builder-branch")
        var expanded by remember { mutableStateOf(false) }
        ActionRow(text("native.phone.more"), icon = if (expanded) "chevron-up" else "chevron-down") { expanded = !expanded }
        if (expanded) {
            SwitchRow(text("hotkeyCaptions.command.builderStaticHandles"), build.staticHandles, { core.send { buildToggle(2) } })
            SwitchRow(text("chrome.highlightPart"), build.highlight, { core.send { buildToggle(3) } })
            SwitchRow(text("chrome.constructionBackground"), build.construction, { core.send { buildToggle(4) } })
            SwitchRow(text("chrome.timeline"), build.timeline, { core.send { buildToggle(5) } })
        }
    }
    RigSections(build)
    if (build.selected >= 0) key(build.selected, build.branch, build.selectedParts) { PartActions(build) }
    if (core.command("add-sprite-segment").enabled) RegistryRow("add-sprite-segment", close = true)
    WordButton(text("common.done"), { overlays.dismiss(PANELS); core.setWorkspace(Workspace.ANIMATE) },
        Modifier.fillMaxWidth(), icon = "check", ink = true)
}

/** A compact route to each contextual edit, including Arrange when no long press is possible. */
@Composable
private fun PartActions(build: Build) {
    val core = LocalCore.current
    val multiple = build.selectedParts > 1
    val whole = build.branch
    Heading(text("chrome.edit"), build.structure.firstOrNull { it.index == build.selected }?.label.orEmpty())
    if (!multiple) {
        PanelGroup {
            RegistryRow("split-segment", label = if (whole) text("builderContextMenu.splitBranchParts") else null)
            RegistryRow(if (whole) "duplicate-branch" else "duplicate-segment", close = true)
            RegistryRow(if (whole) "mirror-branch" else "mirror-segment")
            RegistryRow(if (whole) "mirror-branch-vertical" else "mirror-segment-vertical")
        }
        Heading(text("builderContextMenu.arrange"))
        ActionStrip {
            for (id in listOf("segment-order-front", "segment-order-up", "segment-order-down", "segment-order-back")) {
                val command by rememberCommand(id)
                if (command.enabled) IconButton(command.icon, command.label, { core.run(id) })
            }
        }
        RegistryRow("origin-segment")
        RegistryRow("unsplit-segment")
    }
    RegistryRow("copy-builder-appearance")
    if (build.canPaste) RegistryRow("paste-builder-appearance",
        label = if (whole) text("builderContextMenu.pasteAppearanceToBranch") else null)
    if (!whole) RegistryRow("delete-single-segment")
    if (whole || !multiple) RegistryRow("delete-segment")
}

@Composable
internal fun RigSections(build: Build) {
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    build.rig.filterNot { it.hidden }.forEach { section -> key(build.rigPart, section.id) {
        var open by remember { mutableStateOf(section.open) }
        ActionRow(section.title, icon = if (open) "chevron-down" else "chevron-right") { open = !open }
        if (open) PanelGroup {
            section.rows.forEachIndexed { index, row -> key(index, row.id, row.kind) {
                fun change(number: Double = 0.0, choice: String = "", on: Boolean = false) {
                    core.send { rigEdit(row.id, row.kind, number, choice, on) }
                }
                Column(Modifier.fillMaxWidth().padding(start = (row.depth.coerceIn(0, 3) * 7).dp)) {
                    when (row.kind) {
                        1 -> NumberControl(row.label, row.number, row.min, row.max, unit = row.unit) { change(number = it) }
                        2 -> {
                            Heading(row.label)
                            ChoiceStrip(row.options.map { it.label }, row.options.indexOfFirst { it.value == row.text }) {
                                change(choice = row.options[it].value)
                            }
                        }
                        3 -> SwitchRow(row.label, row.on, { change(on = it) }, detail = row.description)
                        4 -> {
                            val command by rememberCommand(row.id)
                            ActionRow(row.label, detail = row.text, icon = command.icon.ifBlank { "cursor" }, enabled = command.enabled) {
                                core.run(row.id)
                                overlays.dismiss(PANELS)
                            }
                        }
                        5 -> {
                            Heading(row.label)
                            row.options.forEach { action -> RegistryRow(action.value, close = action.value.startsWith("rig-pick-")) }
                        }
                        6 -> Hint(row.text)
                        7 -> Heading(row.label)
                    }
                }
            } }
        }
    } }
}

@Composable
internal fun StructurePanel() {
    val core = LocalCore.current
    val b = core.build.value
    val overlays = LocalOverlays.current
    fun page(first: Int) { core.send { structureWindow(first, STRUCTURE_PAGE) } }
    LaunchedEffect(b.active) { if (b.active) page(0) }
    if (b.name.isNotEmpty() || b.parts > 0) EditorText(text("common.name"), b.name) { name -> core.send { structureRename(name) } }
    Hint(b.empty)
    if (b.structure.isEmpty()) return
    var multiple by remember { mutableStateOf(false) }
    var moving by remember(b.parts, b.selected) { mutableStateOf<Int?>(null) }
    var target by remember(moving) { mutableStateOf<Int?>(null) }
    val source = moving
    if (source == null) {
        SwitchRow(text("drawingView.selection") + " +", multiple, { multiple = it }, icon = "layers")
        if (b.selected >= 0) ActionStrip {
            IconButton("builder-branch", text("builderContextMenu.selectBranch"), { core.send { structureBranch(b.selected) } })
            WordButton(text("app.move"), { moving = b.selected }, icon = "arrows-move")
            WordButton(text("properties.title"), { overlays.show(Overlay.Sheet(PANELS, "properties")) }, icon = "inspector")
        }
    } else ActionRow(text("common.cancel"), text("app.move"), icon = "close") { moving = null }
    PageBar(b.firstRow, STRUCTURE_PAGE, b.rows, ::page)
    b.structure.forEach { part -> key(part.id) {
        ActionRow(part.label, part.badges, part.icon, checked = part.selected || target == part.index,
            enabled = source != part.index, indent = part.depth, trailing = {
                if (part.children) IconButton(if (part.folded) "chevron-right" else "chevron-down",
                    text(if (part.folded) "layerTimeline.expand" else "layerTimeline.collapse") + ": " + part.label,
                    { core.send { structureFold(part.index) } })
            }) {
            if (source == null) core.send { structureSelect(part.index, multiple) } else target = part.index
        }
        if (source != null && target == part.index) {
            ActionStrip {
                val labels = listOf(text("onionFrameField.before"), text("chrome.wholeBranch"), text("onionFrameField.after"))
                labels.forEachIndexed { zone, label ->
                    WordButton(label, { core.send { structureMove(source, part.index, zone) }; moving = null },
                        icon = listOf("arrow-up", "builder-branch", "arrow-down")[zone])
                }
            }
        }
    } }
    if (b.rows > STRUCTURE_PAGE) PageBar(b.firstRow, STRUCTURE_PAGE, b.rows, ::page)
    if (b.fills.isNotEmpty()) {
        Heading(text("colorPicker.fill"))
        ActionStrip {
            b.fills.forEach { fill ->
                PaintDot(fill.color, hex(fill.color), fill.selected) { core.send { structureChooseFill(fill.index) } }
            }
        }
    }
}

@Composable
private fun TestControls(b: Build) {
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    fun test(action: Int, number: Double = 0.0) { core.send { rigTest(action, number) } }
    Heading(b.testName)
    val selected = b.testJoints.indexOfFirst { it.id == b.testJoint }
    if (b.testJoints.isNotEmpty()) {
        ChoiceStrip(b.testJoints.map { it.label }, selected) { test(0, b.testJoints[it].id) }
        key(b.testJoint) {
            NumberControl(text(if (b.testSlide) "rigTestUi.slide" else "rigTestUi.length"),
                b.testValue, 0.0, b.testMax, unit = if (b.testSlide) "%" else "px") { test(1, it) }
            if (b.testAngleEnabled) NumberControl(text("rigTestUi.angle"), b.testAngle, unit = "°") { test(2, it) }
        }
    }
    ActionStrip {
        WordButton(text("common.reset"), { test(3) }, icon = "reset")
        WordButton(text("rigTestUi.fit"), { test(4) }, icon = "fit")
    }
    WordButton(b.testClose.ifBlank { text("common.close") }, { test(5); overlays.dismiss(PANELS) },
        Modifier.fillMaxWidth(), ink = true)
}

@Composable
internal fun BuildExitPrompt(build: Build) {
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    fun answer(code: Int) {
        core.send { buildAnswer(code) }
        if (code != 3) overlays.dismiss(PANELS)
    }
    val editing = build.question == 1
    val title = if (editing) text("builderMode.keepChangesTo", "name" to build.questionName) else text("builderMode.addTheNewFigureToTheScene")
    EditorDialog(title, { answer(3) }) {
        if (editing) {
            ActionRow(text("builderMode.updateFigure"), text("builderMode.applyTheChangesEveryInstanceOfInThe", "name" to build.questionName),
                icon = "check", checked = true) { answer(0) }
            ActionRow(text("builderMode.importAsNewFigure"), text("builderMode.keepUnchangedAndAddTheEditedFigureTo", "name" to build.questionName),
                icon = "duplicate") { answer(1) }
        } else {
            ActionRow(text("builderMode.importIntoScene"), text("builderMode.addTheFigureToTheCurrentFrame"), icon = "plus", checked = true) { answer(0) }
        }
        ActionRow(text("builderMode.discardChanges"), icon = "trash", destructive = true) { answer(2) }
        WordButton(text("builderMode.keepEditing"), { answer(3) }, Modifier.fillMaxWidth())
    }
}

@Composable
internal fun BuildContextPrompt(build: Build) {
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    var visible by remember(build.menuOn, build.menuX, build.menuY) { mutableStateOf(true) }
    if (!visible) return
    var pending by remember(build.menuOn, build.selected) { mutableStateOf<String?>(null) }
    fun invoke(id: String) {
        if (build.menu.none { it.command == id && it.enabled }) return
        visible = false
        overlays.dismiss(PANELS)
        if (id == "segment-values") overlays.show(Overlay.Sheet(PANELS, "properties")) else core.run(id)
    }
    val confirm = build.menu.firstOrNull { it.command == pending && it.enabled }
    if (confirm != null) {
        Decision(confirm.label, build.name, confirm.label, { pending = null }) { invoke(confirm.command) }
        return
    }
    EditorDialog(build.name.ifBlank { text("chrome.build") }, { visible = false }) {
        build.menu.forEach { action ->
            val command by rememberCommand(action.command)
            ActionRow(action.label, icon = action.icon, enabled = action.enabled, destructive = command.danger) {
                if (command.danger) pending = action.command else invoke(action.command)
            }
        }
    }
}
