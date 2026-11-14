package com.stykanimate.app.shots

import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.home.HomeScreen
import com.stykanimate.app.home.HomeWords
import com.stykanimate.app.home.projectMenu
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.Overlay
import com.stykanimate.app.shell.Overlays
import com.stykanimate.app.shell.WindowLayout
import com.stykanimate.app.testing.ShotSize
import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.shoot
import com.stykanimate.app.testing.shots
import com.stykanimate.app.testing.stageAt
import com.stykanimate.engine.generated.answerAsk
import com.stykanimate.engine.generated.askFolder
import com.stykanimate.engine.generated.createFolder
import com.stykanimate.engine.generated.fileProject
import com.stykanimate.engine.generated.homeView
import com.stykanimate.engine.generated.pinProject
import com.stykanimate.engine.generated.homeShow
import org.junit.AfterClass
import org.junit.BeforeClass
import org.junit.Rule
import org.junit.Test
import android.graphics.Bitmap
import androidx.compose.ui.graphics.asImageBitmap
import com.stykanimate.app.home.PictureCache
import java.io.File

/**
 * Home at every size, light and dark, from the real core's facts (docs/ANDROID-INTERFACE.md, "Testing", level 2): a first
 * run with nothing listed; three projects listed, one pinned and one in a folder, the
 * project in front behind Home; a project's menu; Move to folder; a folder chosen; a search that finds nothing. Written to
 * `android/app/build/shots/home-*`; look at them.
 */
class HomeShots {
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

    private fun everywhere(name: String, prepare: (Overlays.(CoreConnection) -> Unit)? = null) {
        for (size in ShotSize.entries) for (dark in listOf(false, true)) {
            paparazzi.shoot(name, size, dark, null) { Home(core!!, prepare) }
        }
    }

    /** Home as the root shows it: the core, the window's layout, then the screen. */
    @androidx.compose.runtime.Composable
    private fun Home(core: CoreConnection, prepare: (Overlays.(CoreConnection) -> Unit)?) {
        // A preview: the projects' pictures are read before the one frame is drawn (ProjectPicture).
        CompositionLocalProvider(LocalCore provides core, androidx.compose.ui.platform.LocalInspectionMode provides true) {
            BoxWithConstraints(Modifier.fillMaxSize()) {
                val layout = remember(maxWidth, maxHeight) { WindowLayout.of(maxWidth, maxHeight, false) }
                // The projects' pictures, made in the renderer (it decodes no file outside it) and kept where Home looks.
                remember { pictures.forEach { (key, pixels) -> PictureCache.put(key, Bitmap.createBitmap(640, 360, Bitmap.Config.ARGB_8888).apply { setPixels(pixels, 0, 640, 0, 0, 640, 360) }.asImageBitmap()) } }
                CompositionLocalProvider(LocalWindowLayout provides layout) { HomeScreen(prepare) }
            }
        }
    }

    /** The projects' pictures by Home's cache key: the stage's picture of each, as the core's own preview shows it. */
    private val pictures = mutableMapOf<String, IntArray>()

    /**
     * Opens [path] and waits until it is listed with a picture; keeps the stage's picture of it for Home (the test core keeps
     * the one it made in its memory, which the renderer cannot read).
     */
    private fun CoreConnection.openListed(path: String) {
        // Each opens in a tab of its own: wait for it, not for a project in front (the one before already is).
        val tabs = documents.value.projects.size
        open(TestCore.file(path))
        testing.await { it.documents.projects.size == tabs + 1 && !it.documents.opening && !it.playhead.pending }
        send { homeShow(true) }
        val file = File(path).nameWithoutExtension
        runCatching { testing.await(20_000) { f -> f.home.shown && f.home.projects.any { it.name == file } } }.onFailure { failure ->
            val home = testing.core.awaitFacts(1_000) { true }.home
            throw AssertionError("$file is not listed: shown ${home.shown}, scope ${home.scope}, total ${home.total}, first ${home.first}, cards ${home.projects.map { it.name }}, scopes ${home.scopes}", failure)
        }
        // Its picture is made on a worker after it opened: kept for Home when the core has made it in time.
        val card = runCatching { testing.await(10_000) { f -> f.home.projects.any { it.name == file && it.picture.isNotEmpty() } } }.getOrNull()?.home?.projects?.first { it.name == file }
        send { homeShow(false) }
        testing.await { !it.home.shown }
        val pixels = stageAt(640, 360, 1f)
        if (card != null) pictures[PictureCache.key(card.picture, card.pictureStamp)] = pixels
    }

    @Test
    fun home() {
        val core = core!!
        core.testing.await { it.home.shown && it.home.scopes.isNotEmpty() }
        everywhere("home-01-first-run")

        core.openListed("engine/tests/containers/project-drawing.styk")
        core.openListed("engine/tests/containers/project-arrays.styk")
        core.openListed("engine/tests/containers/project-images.styk")
        core.send {
            homeShow(true)
            createFolder("Fights")
        }
        var home = core.testing.await { it.home.shown && it.home.projects.size == 3 && it.home.scopes.any { s -> s.scope == 2 } }.home
        val piv = home.projects.first { it.name == "project-drawing" }
        val sample = home.projects.first { it.name == "project-arrays" }
        core.send {
            pinProject(sample.id, true)
            fileProject(piv.id, "Fights")
        }
        home = core.testing.await { f -> f.home.projects.count { it.pinned } == 1 && f.home.projects.any { it.folder == "Fights" } }.home
        everywhere("home-02-projects")

        val held = home.projects.first { it.name == "project-drawing" }
        everywhere("home-03-project-menu") { core -> projectMenu(core, held, Offset(540f, 1500f), HomeWords("")) }
        everywhere("home-04-move-to-folder") { show(Overlay.Sheet("home-move", held.id)) }
        core.send { askFolder(0, "") }
        core.testing.await { it.home.ask.isNotEmpty() }
        everywhere("home-05-new-folder")
        core.send { answerAsk(core.home.value.ask.single().id, "", false, true) }
        core.testing.await { it.home.ask.isEmpty() }

        core.send { homeView(2, "Fights", "") }
        core.testing.await { it.home.folder == "Fights" && it.home.projects.size == 1 }
        everywhere("home-06-folder")

        core.send { homeView(0, "", "zebra") }
        core.testing.await { it.home.query == "zebra" && it.home.projects.isEmpty() }
        everywhere("home-07-no-match")
        core.send { homeView(0, "", "") }
        core.testing.await { it.home.query.isEmpty() && it.home.projects.size == 3 }
    }
}
