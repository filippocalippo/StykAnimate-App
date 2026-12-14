package com.stykanimate.app.home

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Process
import android.os.Build
import android.provider.OpenableColumns
import com.stykanimate.app.core.CoreConnection

/**
 * Single ordered handoff for incoming files. Before startup the list belongs to the process, never the activity.
 * Once the connection is ready, posting one item transfers it to the connection's serial provider executor. Main
 * thread only: no ContentResolver call and no blocking wait here.
 */
internal class PendingFiles<T> {
    private val pending = ArrayDeque<T>()
    private var post: ((T) -> Unit)? = null

    fun receive(documents: List<T>) {
        pending.addAll(documents)
        flush()
    }

    fun attach(post: (T) -> Unit) {
        check(this.post == null) { "A process has one core" }
        this.post = post
        flush()
    }

    private fun flush() {
        val enqueue = post ?: return
        while (pending.isNotEmpty()) {
            enqueue(pending.first())
            pending.removeFirst()
        }
    }
}

/** System files: preserve the order of shares, including those received during startup or another provider's query. */
internal class IncomingFiles(private val context: Context) {
    private data class Incoming(val uri: Uri, val offersWrite: Boolean)
    private val pending = PendingFiles<Incoming>()

    fun receive(intent: Intent?) {
        // SEND and SEND_MULTIPLE always mean an attachment, not "modify the sender's file".
        // For VIEW, both the sender's explicit grant and Android's permission must agree.
        val offersWrite = intent?.action == Intent.ACTION_VIEW &&
            (intent.flags and Intent.FLAG_GRANT_WRITE_URI_PERMISSION) != 0
        pending.receive(documents(intent).map { Incoming(it, offersWrite) })
    }

    fun attach(core: CoreConnection) {
        pending.attach { (uri, offersWrite) ->
            core.resolveFile {
                val (name, mime) = describe(context, uri)
                core.open(uri.toString(), name, mime, readOnly = !offersWrite || !context.mayWrite(uri))
            }
        }
    }

    /** The documents an intent hands over: a view's data, a share's stream or streams. Others are not files. */
    fun documents(intent: Intent?): List<Uri> {
        intent ?: return emptyList()
        return try {
            when (intent.action) {
                Intent.ACTION_VIEW -> listOfNotNull(intent.data)
                Intent.ACTION_SEND -> listOfNotNull(stream(intent))
                Intent.ACTION_SEND_MULTIPLE -> streams(intent)
                else -> emptyList()
            }.filter(Uri::isProviderDocument)
        } catch (_: android.os.BadParcelableException) {
            emptyList()
        } catch (_: ClassCastException) {
            emptyList()
        }
    }

    @Suppress("DEPRECATION")
    private fun stream(intent: Intent): Uri? = if (Build.VERSION.SDK_INT >= 33) intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java) else intent.getParcelableExtra(Intent.EXTRA_STREAM)

    @Suppress("DEPRECATION")
    private fun streams(intent: Intent): List<Uri> = (if (Build.VERSION.SDK_INT >= 33) intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java) else intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM)).orEmpty()
}

// Shared intents are untrusted. A plain file path must never be treated as an app-owned
// writable project, even when it points at a file the process happens to be able to read.
internal fun Uri.isProviderDocument() = scheme == "content" && !authority.isNullOrBlank()

/** Called on the serial provider worker only. A refused check never grants a right. */
internal fun Context.mayWrite(uri: Uri): Boolean = runCatching {
    checkUriPermission(uri, Process.myPid(), Process.myUid(), Intent.FLAG_GRANT_WRITE_URI_PERMISSION) ==
        PackageManager.PERMISSION_GRANTED
}.getOrDefault(false)

internal fun describe(context: Context, uri: Uri): Pair<String, String> {
    val name = runCatching {
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor -> if (cursor.moveToFirst()) cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME).takeIf { it >= 0 }?.let(cursor::getString) else null }
    }.getOrNull() ?: uri.lastPathSegment.orEmpty()
    val mime = runCatching { context.contentResolver.getType(uri) }.getOrNull().orEmpty()
    return name to mime
}
