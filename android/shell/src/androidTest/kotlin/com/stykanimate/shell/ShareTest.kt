package com.stykanimate.shell

import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.stykanimate.engine.AndroidExportShare
import com.stykanimate.engine.ExportProvider
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/** A tiny animated GIF's bytes (one transparent pixel), the export a person shares most. */
val GIF: ByteArray = byteArrayOf(
    0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01, 0x00, 0x01, 0x00, 0x80.toByte(), 0x00, 0x00, 0xFF.toByte(), 0xFF.toByte(), 0xFF.toByte(),
    0x00, 0x00, 0x00, 0x21, 0xF9.toByte(), 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x2C, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00,
    0x00, 0x02, 0x02, 0x44, 0x01, 0x00, 0x3B,
)

/** Sharing a finished export: the share sheet's intent carries a content address the receiving app can read. Needs no engine. */
@RunWith(AndroidJUnit4::class)
class ShareTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val folder = File(context.cacheDir, "shared")

    @After
    fun removeWhatTheTestMade() {
        folder.deleteRecursively()
    }

    @Test
    fun aSharedGifArrivesAsAReadableContentAddress() {
        folder.mkdirs()
        val gif = File(folder, "Kick combo.gif").apply { writeBytes(GIF) }
        val chooser = AndroidExportShare(context).intent(gif, "image/gif", "Share")
        assertEquals(Intent.ACTION_CHOOSER, chooser.action)
        val send = chooser.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)!!
        assertEquals(Intent.ACTION_SEND, send.action)
        assertEquals("image/gif", send.type)
        assertTrue("the receiver is granted reading", send.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0)
        val uri = send.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)!!
        assertEquals("content", uri.scheme)
        assertEquals("com.stykanimate.shell.styk.files", uri.authority)
        assertEquals(uri, send.clipData!!.getItemAt(0).uri)
        val resolver = context.contentResolver
        assertEquals("image/gif", resolver.getType(uri))
        resolver.query(uri, null, null, null, null)!!.use { row ->
            assertTrue(row.moveToFirst())
            assertEquals("Kick combo.gif", row.getString(row.getColumnIndexOrThrow(OpenableColumns.DISPLAY_NAME)))
            assertEquals(GIF.size.toLong(), row.getLong(row.getColumnIndexOrThrow(OpenableColumns.SIZE)))
        }
        assertArrayEquals(GIF, resolver.openInputStream(uri)!!.use { it.readBytes() })
        assertThrows("the address is read only", SecurityException::class.java) { resolver.openOutputStream(uri)!!.close() }
    }

    @Test
    fun onlyTheAppsSharedFoldersHaveAddresses() {
        val project = File(context.filesDir, "projects-test.styk").apply { writeText("a project") }
        try {
            assertThrows(IllegalArgumentException::class.java) { ExportProvider.uriFor(context, project) }
            val outside = Uri.parse("content://com.stykanimate.shell.styk.files/exports/..%2F..%2Fprojects-test.styk")
            assertThrows(Exception::class.java) { context.contentResolver.openInputStream(outside)!!.close() }
        } finally {
            project.delete()
        }
    }
}
