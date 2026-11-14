package com.stykanimate.shell

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.net.Uri
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.stykanimate.engine.AndroidClipboard
import com.stykanimate.engine.ClipContent
import com.stykanimate.engine.ClipKind
import com.stykanimate.engine.ClipboardTooLargeException
import com.stykanimate.engine.SystemClipboard
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * The system clipboard: text and the app's own packet round-trip, another app's packet is not ours, an oversize one is refused
 * before it is read. Needs no engine.
 *
 * Android lets only the app in the foreground read the clipboard. The test reads it with the shell's permission to read it
 * from the background, and keeps the clipboard the person had: it is read first and put back after every test. Where that
 * permission is not given, nothing is written and the tests are skipped, saying so: the person's clipboard is never lost.
 */
@RunWith(AndroidJUnit4::class)
class ClipboardTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val manager = context.getSystemService(ClipboardManager::class.java)
    private val clipboard = AndroidClipboard(context)
    private var kept: ClipData? = null
    /** Set once the person's clipboard was read whole: only then does the test write, and put it back. */
    private var mayWrite = false

    @Before
    fun keepThePersonsClipboard() {
        instrumentation.uiAutomation.adoptShellPermissionIdentity("android.permission.READ_CLIPBOARD_IN_BACKGROUND")
        kept = manager.primaryClip
        assumeTrue("the clipboard cannot be read from the background here: skipped so that the person's clipboard is kept", kept != null || !manager.hasPrimaryClip())
        // A file of another app on the clipboard could not be put back by this app: leave it alone.
        val holdsFile = kept?.let { clip -> (0 until clip.itemCount).any { clip.getItemAt(it).uri != null } } ?: false
        assumeTrue("the clipboard holds another app's file: skipped so that it is kept", !holdsFile)
        mayWrite = true
    }

    @After
    fun putItBack() {
        try {
            if (mayWrite) kept?.let { manager.setPrimaryClip(it) } ?: manager.clearPrimaryClip()
        } finally {
            instrumentation.uiAutomation.dropShellPermissionIdentity()
            context.cacheDir.resolve("clipboard").deleteRecursively()
        }
    }

    /** A packet as the core frames it: a 36-character identity, then chunks of the STYKCBW1 wire with their lengths. */
    private fun packet(size: Int = 64): ByteArray {
        val chunk = "STYKCBW1".toByteArray() + ByteArray(size) { it.toByte() }
        return ByteBuffer.allocate(36 + 4 + chunk.size).order(ByteOrder.LITTLE_ENDIAN)
            .put("0f8e2c4a-1b2d-4e5f-8a9b-0c1d2e3f4a5b".toByteArray()).putInt(chunk.size).put(chunk).array()
    }

    @Test
    fun textRoundTrips() {
        clipboard.writeText("Name", "Kick combo")
        assertEquals(ClipContent.Text("Kick combo"), clipboard.read(listOf(ClipKind.PACKET, ClipKind.TEXT), 1L shl 28))
        assertNull("text is not a packet", clipboard.read(listOf(ClipKind.PACKET), 1L shl 28))
    }

    @Test
    fun aPacketRoundTripsAsItsBytes() {
        val bytes = packet()
        clipboard.writePacket("Figures", bytes)
        assertEquals(SystemClipboard.FORMAT, manager.primaryClipDescription!!.getMimeType(0))
        val read = clipboard.read(listOf(ClipKind.PACKET, ClipKind.TEXT), 1L shl 28) as ClipContent.Packet
        assertArrayEquals(bytes, read.bytes)
        clipboard.writePacket("Figures", packet(128))
        assertEquals("one packet is kept", 1, context.cacheDir.resolve("clipboard").listFiles()!!.size)
    }

    @Test
    fun anotherAppsPacketIsNotOurs() {
        val foreign = ClipData(ClipDescription("Figures", arrayOf(SystemClipboard.FORMAT)), ClipData.Item(Uri.parse("content://another.app.files/packet")))
        manager.setPrimaryClip(foreign)
        assertNull(clipboard.read(listOf(ClipKind.PACKET), 1L shl 28))
    }

    @Test
    fun anOversizePacketIsRefusedBeforeItIsRead() {
        clipboard.writePacket("Figures", packet(4096))
        val refused = assertThrows(ClipboardTooLargeException::class.java) { clipboard.read(listOf(ClipKind.PACKET), 1024) }
        assertEquals(36L + 4 + 8 + 4096, refused.bytes)
    }
}
