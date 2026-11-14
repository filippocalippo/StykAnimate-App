package com.stykanimate.engine

import android.annotation.TargetApi
import android.content.ContentValues
import android.content.Context
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import java.io.File
import java.io.IOException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * Saves a finished export to the gallery (`styk_services::share::ExportDestination::save_to_gallery`): videos to Movies,
 * pictures to Pictures, in a folder of the app's. The gallery shows the file only once it is complete: on Android 10 and later
 * the media store's item is pending while its bytes are copied and published in one update; before that the file is written
 * under a hidden name, renamed, then scanned. A failure removes what was made.
 *
 * Every call reads or writes a file: call it from a worker thread.
 */
interface Gallery {
    /** Copies [file] into the gallery under [displayName]; returns its address there. */
    fun save(file: File, mediaType: String, displayName: String): Uri
}

/** Saves into the gallery's [folder] of the app (empty: the collection itself, Movies or Pictures). */
class MediaStoreGallery(context: Context, private val folder: String = DEFAULT_FOLDER) : Gallery {
    companion object {
        const val DEFAULT_FOLDER = "StykAnimate"

        /** The gallery's collection of a media type: Movies, Pictures, or none (a ZIP, a project). */
        fun collection(mediaType: String): String? = when {
            mediaType.startsWith("video/") -> Environment.DIRECTORY_MOVIES
            mediaType.startsWith("image/") && mediaType != "image/svg+xml" -> Environment.DIRECTORY_PICTURES
            else -> null
        }
    }

    private val app = context.applicationContext
    private val resolver = app.contentResolver

    /** An item that exists in the media store but is not shown yet (Android 10 and later). */
    class Pending internal constructor(val uri: Uri)

    override fun save(file: File, mediaType: String, displayName: String): Uri {
        Threads.requireBackground("Saving to the gallery")
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return saveByFile(file, mediaType, displayName)
        val pending = begin(mediaType, displayName)
        try {
            write(pending, file)
            publish(pending)
        } catch (error: Throwable) {
            discard(pending)
            throw error
        }
        return pending.uri
    }

    @TargetApi(Build.VERSION_CODES.Q)
    private fun table(mediaType: String): Uri = when (collection(mediaType)) {
        Environment.DIRECTORY_MOVIES -> MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
        Environment.DIRECTORY_PICTURES -> MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
        else -> throw IllegalArgumentException("Only videos and pictures can be saved to the gallery.")
    }

    /** A pending item for the file: in the media store, hidden from the gallery and from other apps. */
    @TargetApi(Build.VERSION_CODES.Q)
    fun begin(mediaType: String, displayName: String): Pending {
        check(Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) { "Pending items exist from Android 10." }
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, displayName)
            put(MediaStore.MediaColumns.MIME_TYPE, mediaType)
            put(MediaStore.MediaColumns.RELATIVE_PATH, if (folder.isEmpty()) "${collection(mediaType)}/" else "${collection(mediaType)}/$folder")
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val uri = resolver.insert(table(mediaType), values) ?: throw IOException("The gallery did not take the file.")
        return Pending(uri)
    }

    fun write(pending: Pending, file: File) {
        val out = resolver.openOutputStream(pending.uri, "w") ?: throw IOException("The gallery's file could not be opened.")
        out.use { stream -> file.inputStream().use { it.copyTo(stream, 256 * 1024) } }
    }

    /** Shows the item: one update, after its bytes are all written. */
    @TargetApi(Build.VERSION_CODES.Q)
    fun publish(pending: Pending) {
        val values = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
        if (resolver.update(pending.uri, values, null, null) != 1) throw IOException("The gallery did not publish the file.")
    }

    /** Removes an item that will not be published. */
    fun discard(pending: Pending) {
        runCatching { resolver.delete(pending.uri, null, null) }
    }

    /** Android 8 and 9: the public folder, a hidden name until complete, then the media scanner. */
    @Suppress("DEPRECATION")
    private fun saveByFile(file: File, mediaType: String, displayName: String): Uri {
        val directory = File(Environment.getExternalStoragePublicDirectory(collection(mediaType) ?: throw IllegalArgumentException("Only videos and pictures can be saved to the gallery.")), folder).let { if (folder.isEmpty()) it.parentFile!! else it }
        if (!directory.isDirectory && !directory.mkdirs()) throw IOException("The gallery's folder could not be made.")
        var target = File(directory, displayName)
        var copy = 1
        while (target.exists()) target = File(directory, "${displayName.substringBeforeLast('.')} (${copy++}).${displayName.substringAfterLast('.')}")
        val staged = File(directory, ".${target.name}.part")
        try {
            staged.outputStream().use { out -> file.inputStream().use { it.copyTo(out, 256 * 1024) }; out.fd.sync() }
            if (!staged.renameTo(target)) throw IOException("The gallery's file could not be named.")
        } finally {
            staged.delete()
        }
        var scanned: Uri? = null
        val done = CountDownLatch(1)
        MediaScannerConnection.scanFile(app, arrayOf(target.path), arrayOf(mediaType)) { _, uri -> scanned = uri; done.countDown() }
        done.await(10, TimeUnit.SECONDS)
        return scanned ?: Uri.fromFile(target)
    }
}
