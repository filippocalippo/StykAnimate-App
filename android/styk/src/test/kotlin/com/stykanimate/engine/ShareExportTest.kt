package com.stykanimate.engine

import com.stykanimate.engine.generated.Facts
import com.stykanimate.engine.generated.shareExport
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.BeforeClass
import org.junit.Test
import java.io.File
import java.nio.file.Files

/**
 * Share's export through the Kotlin API (the part `share`, block 26): the project in front exported into a folder of the
 * app's storage, and the ending told once with the file it made and its type, for the share sheet or the gallery.
 */
class ShareExportTest {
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

    private fun StykCore.await(what: String, until: (Facts) -> Boolean): Facts = runCatching { testing.awaitFacts(20_000, until) }.getOrElse {
        val last = facts()
        throw AssertionError("$what: ${it.message}: share ${last.share}, jobs ${last.jobs}, notices ${last.notices}")
    }

    @Test
    fun aGifOfTheProjectInFrontLandsInTheAppsStorageAndItsEndingNamesTheFile() {
        val folder = Files.createTempDirectory("styk-share-test").toFile().apply { deleteOnExit() }
        StykCore.start(StykCore.Config(folder, StykCore.Platform.TEST, listOf(Backend.CPU))).use { core ->
            core.open(repository!!.resolve("engine/tests/containers/project-images.styk"))
            core.await("the project opens") { it.documents.active != 0L && !it.playhead.pending }
            val exports = folder.resolve("exports").path
            core.send { shareExport(1, "recommended", false, exports) }
            val ended = core.await("the export ends") { it.share.ended == 1 }.share
            assertEquals("done", 0, ended.outcome)
            assertEquals(1, ended.kind)
            assertEquals("image/gif", ended.mime)
            assertEquals("project-images.gif", ended.name)
            assertTrue(ended.file, ended.file.endsWith("project-images.gif") && ended.file.startsWith(exports))
            assertTrue(ended.message.isEmpty())
            assertTrue("nothing runs any more", !ended.running)
        }
    }
}
