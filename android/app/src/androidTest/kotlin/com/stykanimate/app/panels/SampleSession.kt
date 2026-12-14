package com.stykanimate.app.panels

import com.stykanimate.app.sampleCard
import androidx.compose.ui.test.*
import com.stykanimate.app.AppRule
import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.homeCore
import com.stykanimate.app.shot
import com.stykanimate.engine.StykText
import com.stykanimate.engine.Workspace
import org.junit.Assert.assertFalse

// ActivityScenario starts a fresh Activity for each case, but the application keeps the
// same native core. The sample tile itself can move below the fold when Continue appears.
internal fun AppRule.openTestSample(): CoreConnection {
    val core = homeCore()
    sampleCard(StykText.get("native.phone.sampleName")).performClick()
    try {
        waitUntil(20_000) {
            val docs = core.documents.value
            !core.home.value.shown && !docs.opening && docs.active != 0L && core.playhead.value.document == docs.active &&
                core.playhead.value.stageReady && core.editor.value.frames == 6
        }
        core.setWorkspace(Workspace.ANIMATE)
        waitUntil(12_000) {
            core.stage.value.ready && core.stage.value.workspace == 0 && core.timeline.value.ready && !core.selection.value.pending
        }
        waitForIdle()
    } catch (timeout: ComposeTimeoutException) {
        shot("panels-sample-not-ready")
        throw AssertionError("home=${core.home.value.shown}, docs=${core.documents.value}, playhead=${core.playhead.value}, " +
            "editor=${core.editor.value}, stage=${core.stage.value.ready}/${core.stage.value.workspace}, " +
            "timeline=${core.timeline.value.ready}, selection pending=${core.selection.value.pending}, notices=${core.notices.value}", timeout)
    }
    return core
}

internal fun AppRule.closeTestSample(core: CoreConnection) {
    core.setWorkspace(Workspace.ANIMATE)
    waitUntil(10_000) { core.stage.value.workspace == 0 && !core.build.value.active && !core.editor.value.undo }
    val docs = core.documents.value
    val sample = docs.projects.single { it.id == docs.active }
    assertFalse("the sample must be clean after undo", sample.unsaved)
    val lineage = core.timeline.value.lineage
    core.run("close-project")
    waitUntil(10_000) {
        val after = core.documents.value
        val successor = after.projects.singleOrNull { it.id == sample.id }
        // A final Close replaces the one tab with a clean startup document. The slot id
        // survives, the project lineage does not. Any other Close removes that slot.
        !after.opening && (successor == null || docs.projects.size == 1 &&
            core.timeline.value.let { it.ready && it.document == sample.id && it.lineage != lineage } &&
            successor.file.isEmpty() && !successor.unsaved)
    }
    // The Rust acknowledgement precedes the Compose frame which replaces the old UI.
    // Wait for that frame before ActivityScenario disposes the screen.
    waitForIdle()
}
