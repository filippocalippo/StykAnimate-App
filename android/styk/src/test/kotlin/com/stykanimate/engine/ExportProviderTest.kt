package com.stykanimate.engine

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.nio.file.Files

/** What the export provider serves: files under its folders only, by the media types the export writes (no device). */
class ExportProviderTest {
    @get:Rule
    val temporary = TemporaryFolder()

    private fun roots(): Map<String, File> {
        val exports = temporary.newFolder("files", "exports")
        val shared = temporary.newFolder("cache", "shared")
        File(exports, "Kick combo.mp4").writeText("video")
        File(exports, "sub").mkdirs()
        File(exports, "sub/a.gif").writeText("gif")
        temporary.newFile("files/private.styk").writeText("a project")
        return mapOf("exports" to exports, "shared" to shared)
    }

    @Test
    fun aFileUnderARootIsServed() {
        val roots = roots()
        assertEquals(File(roots["exports"], "Kick combo.mp4").toPath().toRealPath().toFile(), ExportProvider.resolve(roots, listOf("exports", "Kick combo.mp4")))
        assertEquals(File(roots["exports"], "sub/a.gif").toPath().toRealPath().toFile(), ExportProvider.resolve(roots, listOf("exports", "sub", "a.gif")))
        assertNull(ExportProvider.resolve(roots, listOf("exports", "gone.mp4")), "nothing there")
    }

    @Test
    fun anAddressThatLeavesItsRootNamesNothing() {
        val roots = roots()
        assertNull(ExportProvider.resolve(roots, listOf("exports", "..", "private.styk")))
        assertNull(ExportProvider.resolve(roots, listOf("exports", "sub", "..", "..", "private.styk")))
        assertNull(ExportProvider.resolve(roots, listOf("exports", "../private.styk")))
        assertNull(ExportProvider.resolve(roots, listOf("exports", ".")))
        assertNull(ExportProvider.resolve(roots, listOf("exports")), "a root itself is not a file")
        assertNull(ExportProvider.resolve(roots, listOf("files", "private.styk")), "not a root")
        assertNull(ExportProvider.resolve(roots, emptyList()))
    }

    @Test
    fun aLinkOutOfItsRootNamesNothing() {
        val roots = roots()
        val link = File(roots["shared"], "escape")
        try {
            Files.createSymbolicLink(link.toPath(), temporary.root.toPath().resolve("files"))
        } catch (unsupported: Exception) {
            return // a file system without links (Windows without the right) has no such escape
        }
        assertNull(ExportProvider.resolve(roots, listOf("shared", "escape", "private.styk")))
    }

    @Test
    fun theMediaTypeIsTheExports() {
        assertEquals("video/mp4", ExportProvider.mediaType("Kick combo.MP4"))
        assertEquals("video/webm", ExportProvider.mediaType("a.webm"))
        assertEquals("image/gif", ExportProvider.mediaType("a.gif"))
        assertEquals("application/zip", ExportProvider.mediaType("frames.zip"))
        assertEquals(SystemClipboard.FORMAT, ExportProvider.mediaType("packet-1.stykclip"))
        assertEquals("application/octet-stream", ExportProvider.mediaType("no-extension"))
    }

    private fun assertNull(value: Any?, message: String) = org.junit.Assert.assertNull(message, value)
}
