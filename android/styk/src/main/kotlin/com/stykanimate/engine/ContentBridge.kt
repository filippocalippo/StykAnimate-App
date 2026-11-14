package com.stykanimate.engine

import android.content.ContentResolver
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns

/**
 * The documents a person chooses (the Storage Access Framework) as the core reaches them (docs/native/documents.md, "What
 * Android's Kotlin half provides"): the library calls these methods on a core worker, never the main thread, and reads or
 * writes a document through the file descriptor [openFd] detaches. A `SecurityException` is a withdrawn permission and a
 * `FileNotFoundException` a document that is gone: the library turns them into the core's file errors.
 */
internal class ContentBridge(private val resolver: ContentResolver) {
    /** A descriptor of the document, the caller's to close: `"r"` to read, `"wt"` to write it anew. */
    fun openFd(address: String, mode: String): Int {
        val descriptor = resolver.openFileDescriptor(Uri.parse(address), mode) ?: throw java.io.FileNotFoundException(address)
        return descriptor.detachFd()
    }

    /** Its display name, size, last change (milliseconds) and type, or null when it is gone. */
    fun describe(address: String): Array<String>? {
        val uri = Uri.parse(address)
        val columns = arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE, DocumentsContract.Document.COLUMN_LAST_MODIFIED)
        return resolver.query(uri, columns, null, null, null)?.use { row ->
            if (!row.moveToFirst()) return null
            fun text(column: String): String = row.getColumnIndex(column).takeIf { it >= 0 && !row.isNull(it) }?.let(row::getString) ?: ""
            arrayOf(text(OpenableColumns.DISPLAY_NAME), text(OpenableColumns.SIZE), text(DocumentsContract.Document.COLUMN_LAST_MODIFIED), resolver.getType(uri) ?: "")
        }
    }

    /** Keeps reading and writing it across restarts. */
    fun keep(address: String) {
        resolver.takePersistableUriPermission(Uri.parse(address), Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
    }

    fun forget(address: String) {
        runCatching { resolver.releasePersistableUriPermission(Uri.parse(address), Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION) }
    }
}
