package com.stykanimate.app.home

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.OpenableColumns
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.platform.LocalContext
import com.stykanimate.app.core.LocalCore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Files another app hands to StykAnimate (a file manager's "Open with", a share to the app): a project (`.styk`, `.piv`, a
 * Stick Nodes file) opens in its own tab, a figure file is added to the project in front, as the core decides for each.
 * The activity passes each intent here ([receive], from `onCreate` and `onNewIntent`: the activity is single-task, so a
 * second file reaches the running app); [IncomingFilesEffect] opens them once the core runs.
 */
object IncomingFiles {
    /** The documents handed over and not opened yet, oldest first. */
    private val pending = mutableStateOf<List<Uri>>(emptyList())

    /** The documents an intent hands over: a view's data, a share's stream or streams. Others are not files. */
    fun documents(intent: Intent?): List<Uri> {
        intent ?: return emptyList()
        return when (intent.action) {
            Intent.ACTION_VIEW -> listOfNotNull(intent.data)
            Intent.ACTION_SEND -> listOfNotNull(stream(intent))
            Intent.ACTION_SEND_MULTIPLE -> streams(intent)
            else -> emptyList()
        }.filter { it.scheme == "content" || it.scheme == "file" }
    }

    @Suppress("DEPRECATION")
    private fun stream(intent: Intent): Uri? = if (Build.VERSION.SDK_INT >= 33) intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java) else intent.getParcelableExtra(Intent.EXTRA_STREAM)

    @Suppress("DEPRECATION")
    private fun streams(intent: Intent): List<Uri> = (if (Build.VERSION.SDK_INT >= 33) intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java) else intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM)).orEmpty()

    /** Keeps what [intent] hands over until the core opens it. Any thread. */
    fun receive(intent: Intent?) {
        val documents = documents(intent)
        if (documents.isEmpty()) return
        Snapshot.withMutableSnapshot { pending.value = pending.value + documents }
    }

    internal fun take(): List<Uri> {
        val taken = pending.value
        if (taken.isNotEmpty()) Snapshot.withMutableSnapshot { pending.value = emptyList() }
        return taken
    }

    internal val waiting: List<Uri> get() = pending.value
}

/**
 * Opens what another app handed over, once the core runs: each document by its address, with its display name and type
 * read off the main thread (a query of its provider). A file another app only lends for now is opened now: the core keeps
 * a project in the app's own storage when it saves it.
 */
@Composable
fun IncomingFilesEffect() {
    val core = LocalCore.current
    val context = LocalContext.current
    val waiting = IncomingFiles.waiting
    LaunchedEffect(waiting) {
        for (uri in IncomingFiles.take()) {
            val (name, mime) = withContext(Dispatchers.IO) { describe(context, uri) }
            core.open(uri.toString(), name, mime)
        }
    }
}

private fun describe(context: Context, uri: Uri): Pair<String, String> {
    val name = runCatching {
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor -> if (cursor.moveToFirst()) cursor.getString(0) else null }
    }.getOrNull() ?: uri.lastPathSegment.orEmpty()
    val mime = runCatching { context.contentResolver.getType(uri) }.getOrNull().orEmpty()
    return name to mime
}
