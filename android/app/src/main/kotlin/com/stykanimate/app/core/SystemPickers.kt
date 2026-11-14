package com.stykanimate.app.core

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContract
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import com.stykanimate.engine.generated.Dialog
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The system's document picker for a dialog of the core: open (`ACTION_OPEN_DOCUMENT`) or save (`ACTION_CREATE_DOCUMENT`). */
private class DocumentPicker : ActivityResultContract<Dialog, Uri?>() {
    override fun createIntent(context: Context, input: Dialog): Intent {
        val mimes = input.mimes.split(',').map(String::trim).filter(String::isNotEmpty).ifEmpty { listOf("*/*") }
        val intent = Intent(if (input.save) Intent.ACTION_CREATE_DOCUMENT else Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
        intent.type = if (input.save || mimes.size == 1) mimes.first() else "*/*"
        if (!input.save && mimes.size > 1) intent.putExtra(Intent.EXTRA_MIME_TYPES, mimes.toTypedArray())
        if (input.save && input.name.isNotEmpty()) intent.putExtra(Intent.EXTRA_TITLE, input.name)
        intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION or if (input.save) Intent.FLAG_GRANT_WRITE_URI_PERMISSION else 0)
        return intent
    }

    override fun parseResult(resultCode: Int, intent: Intent?): Uri? = intent?.data
}

/**
 * Shows the system's picker for each file dialog the core asks for (the `dialogs` facts), one at a time, and answers it
 * with the document the person chose (its address and display name) or with nothing when they dismissed it. The display
 * name is read off the main thread (it is a query of the document's provider).
 */
@Composable
fun SystemPickers() {
    // A screenshot on the computer renders without an activity: no picker can be shown there.
    if (androidx.activity.compose.LocalActivityResultRegistryOwner.current == null) return
    val core = LocalCore.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val dialog = core.dialogs.value.dialogs.firstOrNull()
    var asked by remember { mutableLongStateOf(0L) }
    val launcher = rememberLauncherForActivityResult(DocumentPicker()) { uri ->
        val id = asked
        if (uri == null) {
            core.dismissDialog(id)
            return@rememberLauncherForActivityResult
        }
        scope.launch {
            val name = withContext(Dispatchers.IO) { displayName(context, uri) }
            runCatching { context.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
            core.answerDialog(id, uri.toString(), name)
        }
    }
    LaunchedEffect(dialog?.id) {
        if (dialog != null && dialog.id != asked) {
            asked = dialog.id
            launcher.launch(dialog)
        }
    }
}

private fun displayName(context: Context, uri: Uri): String = runCatching {
    context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
        if (cursor.moveToFirst()) cursor.getString(0) else null
    }
}.getOrNull() ?: uri.lastPathSegment.orEmpty()
