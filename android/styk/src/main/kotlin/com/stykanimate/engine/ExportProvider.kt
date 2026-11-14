package com.stykanimate.engine

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import java.io.File
import java.io.FileNotFoundException

/**
 * The app's own files another app may read, by a content address it was granted: a finished export the person shares, the
 * clipboard packet the app copied. Read only, never exported (`android:exported="false"`, `grantUriPermissions`): an app
 * reads a file only through an address the share sheet or the clipboard granted it, and only files under [roots].
 *
 * Addresses are `content://<application id>.styk.files/<root>/<path>`. A path that leaves its root (`..`, a link) names
 * nothing. Written here rather than with AndroidX's FileProvider so that the library depends on nothing but the platform.
 */
class ExportProvider : ContentProvider() {
    companion object {
        /** The provider's authority is the application id followed by this (the manifest's `${applicationId}.styk.files`). */
        const val AUTHORITY_SUFFIX = ".styk.files"

        /** The folders served, by the first segment of an address: finished exports, files shared once, clipboard packets. */
        fun roots(context: Context): Map<String, File> = mapOf(
            "exports" to File(context.filesDir, "exports"),
            "shared" to File(context.cacheDir, "shared"),
            "clipboard" to File(context.cacheDir, "clipboard"),
        )

        fun authority(context: Context): String = context.packageName + AUTHORITY_SUFFIX

        /** The address of [file], which must be under one of the [roots]. */
        fun uriFor(context: Context, file: File): Uri {
            val canonical = file.canonicalFile
            for ((name, root) in roots(context)) {
                val base = root.canonicalFile
                val relative = canonical.relativeToOrNull(base) ?: continue
                if (relative.path.isEmpty() || relative.path.startsWith("..")) continue
                val builder = Uri.Builder().scheme("content").authority(authority(context)).appendPath(name)
                relative.invariantSeparatorsPath.split('/').forEach { builder.appendPath(it) }
                return builder.build()
            }
            throw IllegalArgumentException("${file.name} is not in a folder the app shares.")
        }

        /**
         * The file an address's path segments name under [roots], or null when they leave it, name no root or name nothing
         * that exists. Links are followed before the check (`toRealPath`), so a link cannot lead out of a root.
         */
        internal fun resolve(roots: Map<String, File>, segments: List<String>): File? {
            if (segments.size < 2) return null
            if (segments.drop(1).any { it.isEmpty() || it == "." || it == ".." || it.contains('/') || it.contains('\\') }) return null
            return try {
                val root = roots[segments[0]]?.toPath()?.toRealPath() ?: return null
                val file = segments.drop(1).fold(root) { folder, name -> folder.resolve(name) }.toRealPath()
                file.takeIf { it != root && it.startsWith(root) }?.toFile()
            } catch (missing: java.io.IOException) {
                null
            }
        }

        /** The media type of a file by its extension: the types the export writes (`styk_services::share::media_type`). */
        fun mediaType(name: String): String = when (name.substringAfterLast('.', "").lowercase()) {
            "mp4" -> "video/mp4"
            "webm" -> "video/webm"
            "gif" -> "image/gif"
            "apng" -> "image/apng"
            "png" -> "image/png"
            "jpg", "jpeg" -> "image/jpeg"
            "svg" -> "image/svg+xml"
            "zip" -> "application/zip"
            SystemClipboard.EXTENSION -> SystemClipboard.FORMAT
            else -> "application/octet-stream"
        }
    }

    private fun fileOf(uri: Uri): File {
        val context = context ?: throw FileNotFoundException("The provider is not attached.")
        if (uri.authority != authority(context)) throw FileNotFoundException("Not this app's address.")
        val file = resolve(roots(context), uri.pathSegments) ?: throw FileNotFoundException("Not a file the app shares.")
        if (!file.isFile) throw FileNotFoundException("The file is gone.")
        return file
    }

    override fun onCreate(): Boolean = true

    override fun query(uri: Uri, projection: Array<out String>?, selection: String?, selectionArgs: Array<out String>?, sortOrder: String?): Cursor {
        val file = fileOf(uri)
        val columns = projection?.filter { it == OpenableColumns.DISPLAY_NAME || it == OpenableColumns.SIZE }?.toTypedArray()
            ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        return MatrixCursor(columns, 1).apply {
            addRow(columns.map { if (it == OpenableColumns.DISPLAY_NAME) file.name else file.length() })
        }
    }

    override fun getType(uri: Uri): String = mediaType(uri.lastPathSegment ?: "")

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        if (mode != "r") throw SecurityException("The app's shared files are read only.")
        return ParcelFileDescriptor.open(fileOf(uri), ParcelFileDescriptor.MODE_READ_ONLY)
    }

    override fun insert(uri: Uri, values: ContentValues?): Uri? = throw UnsupportedOperationException("Read only.")

    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?): Int = throw UnsupportedOperationException("Read only.")

    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int = throw UnsupportedOperationException("Read only.")
}
