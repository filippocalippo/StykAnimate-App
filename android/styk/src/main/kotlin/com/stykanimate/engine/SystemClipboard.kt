package com.stykanimate.engine

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.provider.OpenableColumns
import java.io.ByteArrayOutputStream
import java.io.File

/** What the system clipboard holds that the app takes. */
sealed interface ClipContent {
    data class Text(val text: String) : ClipContent

    /** The app's own clipboard packet, as the clipboard held it; the core checks it (`styk_services::clipboard::Packet`). */
    class Packet(val bytes: ByteArray) : ClipContent
}

enum class ClipKind { TEXT, PACKET }

/** The clipboard holds a packet over the limit the reader gave: refused before it is read. */
class ClipboardTooLargeException(val bytes: Long) : StykException("The clipboard exceeds the 256 MB limit.")

/**
 * The system clipboard, as the core's `styk_services::clipboard::SystemClipboard` uses it: text for every app, and the app's
 * own packet (the bytes the core framed: an identity and the clipboard wire's chunks, `docs/CLIPBOARD-WIRE.md`).
 *
 * The binding calls these from a worker thread, never the main thread: a packet is a file to write or read.
 */
interface SystemClipboard {
    companion object {
        /** The packet's type on the clipboard: the desktop's format name. */
        const val FORMAT = "application/x-stykanimate-clipboard-v1"
        const val EXTENSION = "stykclip"
    }

    fun writeText(label: String, text: String)

    /** Publishes a packet whole: the clipboard changes only once its bytes are in place. */
    fun writePacket(label: String, bytes: ByteArray)

    /**
     * What the clipboard holds of the kinds [accept], the first that matches, or null when it holds nothing the app takes (or
     * Android does not let the app read it now: it must be in the foreground). A packet is ours only when it is at this app's
     * own address; one over [maxBytes] is refused with [ClipboardTooLargeException] without being read. Text is the item's own
     * text, never read from another app's address.
     */
    fun read(accept: List<ClipKind>, maxBytes: Long): ClipContent?
}

/** [SystemClipboard] on Android's clipboard manager; a packet is a file of the app's cache behind [ExportProvider]. */
class AndroidClipboard(context: Context) : SystemClipboard {
    private val app = context.applicationContext
    private val manager = app.getSystemService(ClipboardManager::class.java)
    private val folder = File(app.cacheDir, "clipboard")

    override fun writeText(label: String, text: String) {
        manager.setPrimaryClip(ClipData.newPlainText(label, text))
    }

    override fun writePacket(label: String, bytes: ByteArray) {
        Threads.requireBackground("Copying to the clipboard")
        folder.mkdirs()
        // Written under a temporary name and renamed, so that a paste never reads half a packet; one packet is kept.
        val name = "packet-${System.nanoTime()}.${SystemClipboard.EXTENSION}"
        val staged = File(folder, ".$name.part")
        staged.outputStream().use { out -> out.write(bytes); out.fd.sync() }
        val file = File(folder, name)
        if (!staged.renameTo(file)) {
            staged.delete()
            throw StykException("The clipboard packet could not be written.")
        }
        val clip = ClipData(ClipDescription(label, arrayOf(SystemClipboard.FORMAT)), ClipData.Item(ExportProvider.uriFor(app, file)))
        try {
            manager.setPrimaryClip(clip)
        } catch (error: RuntimeException) {
            file.delete()
            throw error
        }
        folder.listFiles()?.filter { it.name != name }?.forEach { it.delete() }
    }

    override fun read(accept: List<ClipKind>, maxBytes: Long): ClipContent? {
        Threads.requireBackground("Pasting from the clipboard")
        val clip = manager.primaryClip ?: return null
        if (clip.itemCount < 1) return null
        val item = clip.getItemAt(0)
        for (kind in accept) {
            when (kind) {
                ClipKind.PACKET -> {
                    val uri = item.uri ?: continue
                    if (!clip.description.hasMimeType(SystemClipboard.FORMAT) || uri.authority != ExportProvider.authority(app)) continue
                    val resolver = app.contentResolver
                    val size = resolver.query(uri, arrayOf(OpenableColumns.SIZE), null, null, null)?.use { if (it.moveToFirst()) it.getLong(0) else null } ?: return null
                    if (size > maxBytes) throw ClipboardTooLargeException(size)
                    val bytes = resolver.openInputStream(uri)?.use { input ->
                        val out = ByteArrayOutputStream(size.toInt())
                        val buffer = ByteArray(64 * 1024)
                        while (true) {
                            val read = input.read(buffer)
                            if (read < 0) break
                            if (out.size() + read > maxBytes) throw ClipboardTooLargeException(out.size().toLong() + read)
                            out.write(buffer, 0, read)
                        }
                        out.toByteArray()
                    } ?: return null
                    return ClipContent.Packet(bytes)
                }
                ClipKind.TEXT -> {
                    val text = item.text?.toString() ?: continue
                    if (text.toByteArray(Charsets.UTF_8).size > maxBytes) throw ClipboardTooLargeException(text.length.toLong())
                    return ClipContent.Text(text)
                }
            }
        }
        return null
    }
}
