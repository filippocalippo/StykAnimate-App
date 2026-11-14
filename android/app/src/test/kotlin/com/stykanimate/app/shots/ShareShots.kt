package com.stykanimate.app.shots

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.StykSheet
import com.stykanimate.app.export.Progress
import com.stykanimate.app.export.Ready
import com.stykanimate.app.export.SHARE
import com.stykanimate.app.export.ShareHost
import com.stykanimate.app.export.ShareWay
import com.stykanimate.app.home.ADD
import com.stykanimate.app.home.AddHost
import com.stykanimate.app.home.TEXT
import com.stykanimate.app.shell.AppScreens
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.Overlay
import com.stykanimate.app.shell.Overlays
import com.stykanimate.app.shell.WindowLayout
import com.stykanimate.app.testing.ShotSize
import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.shoot
import com.stykanimate.app.testing.shots
import com.stykanimate.engine.generated.Share
import com.stykanimate.engine.generated.shareExport
import org.junit.AfterClass
import org.junit.BeforeClass
import org.junit.Rule
import org.junit.Test
import java.nio.file.Files

/**
 * Share, the + sheet and the text sheet at every size, light and dark, over the real editor and from the real core's facts
 * (docs/ANDROID-INTERFACE.md, "Testing", level 2): Share with a video chosen and with a GIF, an export under way, a finished
 * one, the + sheet, the text sheet. Written to `android/app/build/shots/share-*`, `add-*`, `text-*`; look at them.
 */
class ShareShots {
    @get:Rule
    val paparazzi = shots()

    companion object {
        private var core: CoreConnection? = null

        @BeforeClass
        @JvmStatic
        fun startCore() {
            TestCore.assumeBuilt()
            core = TestCore.start()
        }

        @AfterClass
        @JvmStatic
        fun closeCore() {
            core?.close()
        }
    }

    private fun everywhere(name: String, over: @Composable () -> Unit) {
        for (size in ShotSize.entries) for (dark in listOf(false, true)) {
            paparazzi.shoot(name, size, dark, core) {
                Box(Modifier.fillMaxSize()) {
                    AppScreens(core!!)
                    Over(core!!, over)
                }
            }
        }
    }

    /** What the test draws over the editor, with the core, the window's layout and an overlay stack of its own. */
    @Composable
    private fun Over(core: CoreConnection, content: @Composable () -> Unit) {
        CompositionLocalProvider(LocalCore provides core) {
            BoxWithConstraints(Modifier.fillMaxSize()) {
                val layout = remember(maxWidth, maxHeight) { WindowLayout.of(maxWidth, maxHeight, false) }
                CompositionLocalProvider(LocalWindowLayout provides layout) { content() }
            }
        }
    }

    @Composable
    private fun WithOverlay(overlay: Overlay, content: @Composable () -> Unit) {
        val overlays = remember { Overlays().apply { show(overlay) } }
        CompositionLocalProvider(LocalOverlays provides overlays) { content() }
    }

    @Test
    fun shareAddAndText() {
        val core = core!!
        core.open(TestCore.file("engine/tests/containers/project-images.styk"))
        core.testing.await { it.documents.active != 0L && !it.playhead.pending && it.editor.frames > 0 }

        everywhere("share-01-video") { WithOverlay(Overlay.Sheet(SHARE)) { ShareHost() } }
        everywhere("share-02-gif") { WithOverlay(Overlay.Sheet(SHARE, ShareWay.GIF.id)) { ShareHost() } }

        // An export under way, as its facts say it (an export of a test project ends faster than a picture is taken).
        val running = Share(true, 0.42f, 12_000, 16_000, 0, 0, 0, "", "", "", "")
        everywhere("share-03-exporting") { Sheet { Progress(running) {} } }

        // A real GIF of the project, finished: its file offered to share and to save.
        val exports = Files.createTempDirectory("styk-share-shots").toFile().apply { deleteOnExit() }
        core.send { shareExport(ShareWay.GIF.kind, "recommended", false, exports.path) }
        val ended = core.testing.await(20_000) { it.share.ended > 0 }.share
        everywhere("share-04-ready") { Sheet { Ready(ended, ShareWay.GIF) } }

        everywhere("add-01-sheet") { WithOverlay(Overlay.Sheet(ADD)) { AddHost() } }
        everywhere("text-01-sheet") { WithOverlay(Overlay.Sheet(TEXT)) { AddHost() } }
    }

    /** The Share sheet's frame around one of its states. */
    @Composable
    private fun Sheet(content: @Composable () -> Unit) {
        StykSheet(true, text("native.phone.share"), {}, placement = LocalWindowLayout.current.sheetPlacement) { content() }
    }
}
