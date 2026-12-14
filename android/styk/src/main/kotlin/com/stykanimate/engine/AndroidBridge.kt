package com.stykanimate.engine

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import java.io.File
import java.lang.ref.WeakReference

/**
 * The platform halves the core reaches through Kotlin (docs/ANDROID.md, "The Kotlin API"): the library calls these methods
 * on a core worker, never the main thread, and turns their exceptions into the core's errors.
 *
 * - The documents a person picks (the Storage Access Framework, docs/native/documents.md): read and written through the file
 *   descriptor [openFd] detaches. A `SecurityException` is a withdrawn permission, a `FileNotFoundException` a document
 *   that is gone.
 * - The system clipboard ([AndroidClipboard]): text, and the app's packet whole.
 * - Where a finished export goes: the share sheet ([AndroidExportShare]) and the gallery ([MediaStoreGallery]).
 */
internal class AndroidBridge(context: Context) {
    private val context = context.applicationContext ?: context
    private val resolver = this.context.contentResolver
    private val clipboard by lazy { AndroidClipboard(this.context) }
    private val sharing by lazy { AndroidExportShare(this.context) }
    private val gallery by lazy { MediaStoreGallery(this.context) }

    /** The activity in front, for the share sheet (`StykCore.setActivity`); without one the sheet starts as a new task. */
    @Volatile
    var activity: WeakReference<Activity>? = null

    // --- Documents ---------------------------------------------------------------------------------------------------------

    private fun document(address: String): Uri {
        val uri = Uri.parse(address)
        if (uri.scheme != "content" || uri.authority.isNullOrBlank()) {
            throw SecurityException("A provider address is required")
        }
        return uri
    }

    /** A descriptor of the document, the caller's to close: `"r"` to read, `"wt"` to write it anew. */
    fun openFd(address: String, mode: String): Int {
        val descriptor = resolver.openFileDescriptor(document(address), mode) ?: throw java.io.FileNotFoundException(address)
        return descriptor.detachFd()
    }

    /** Its display name, size, last change (milliseconds) and type, or null when it is gone. */
    fun describe(address: String): Array<String>? {
        val uri = document(address)
        val columns = arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE, DocumentsContract.Document.COLUMN_LAST_MODIFIED)
        return resolver.query(uri, columns, null, null, null)?.use { row ->
            if (!row.moveToFirst()) return null
            fun text(column: String): String = row.getColumnIndex(column).takeIf { it >= 0 && !row.isNull(it) }?.let(row::getString) ?: ""
            arrayOf(text(OpenableColumns.DISPLAY_NAME), text(OpenableColumns.SIZE), text(DocumentsContract.Document.COLUMN_LAST_MODIFIED), resolver.getType(uri) ?: "")
        }
    }

    /** Keeps reading and writing it across restarts. */
    fun keep(address: String) {
        val uri = document(address)
        try {
            resolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
        } catch (_: SecurityException) {
            // Some document providers persist only a read grant. Keep that portable source available
            // to Home without assuming the sender granted the right to overwrite it.
            resolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
    }

    fun forget(address: String) {
        runCatching { resolver.releasePersistableUriPermission(document(address), Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION) }
    }

    // --- The clipboard -----------------------------------------------------------------------------------------------------

    fun clipWriteText(label: String, text: String) = clipboard.writeText(label, text)

    fun clipWritePacket(label: String, bytes: ByteArray) = clipboard.writePacket(label, bytes)

    /** What the clipboard holds of the kinds asked, in order (1 text, 2 the app's packet): a String, a ByteArray, or null. */
    fun clipRead(kinds: IntArray, maxBytes: Long): Any? {
        val accept = kinds.map { if (it == 1) ClipKind.TEXT else ClipKind.PACKET }
        return when (val content = clipboard.read(accept, maxBytes)) {
            is ClipContent.Text -> content.text
            is ClipContent.Packet -> content.bytes
            null -> null
        }
    }

    // --- Where an export goes ----------------------------------------------------------------------------------------------

    /** The share sheet for a finished export (a file of the export provider's folders). */
    fun share(path: String, mediaType: String, title: String) {
        val file = File(path)
        val activity = activity?.get()
        if (activity != null && !activity.isFinishing) {
            activity.runOnUiThread { sharing.share(activity, file, mediaType, title) }
        } else {
            context.startActivity(sharing.intent(file, mediaType, title).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }
    }

    /** Copies a finished export into the gallery, published once whole: its address there. */
    fun gallerySave(path: String, mediaType: String, displayName: String): String = gallery.save(File(path), mediaType, displayName).toString()
}
