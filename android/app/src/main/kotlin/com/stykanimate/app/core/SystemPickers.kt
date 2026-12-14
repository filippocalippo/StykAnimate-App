package com.stykanimate.app.core

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContract
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import com.stykanimate.app.home.describe
import com.stykanimate.app.home.isProviderDocument
import com.stykanimate.app.home.mayWrite
import com.stykanimate.engine.generated.Dialog

/** The system's document picker for a dialog of the core: open (`ACTION_OPEN_DOCUMENT`) or save (`ACTION_CREATE_DOCUMENT`). */
internal class DocumentPicker : ActivityResultContract<Dialog, Uri?>() {
    override fun createIntent(context: Context, input: Dialog): Intent {
        val mimes = input.mimes.split(',').map(String::trim).filter(String::isNotEmpty).ifEmpty { listOf("*/*") }
        val intent = Intent(if (input.save) Intent.ACTION_CREATE_DOCUMENT else Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
        intent.type = if (input.save || mimes.size == 1) mimes.first() else "*/*"
        if (!input.save && mimes.size > 1) intent.putExtra(Intent.EXTRA_MIME_TYPES, mimes.toTypedArray())
        if (input.save && input.name.isNotEmpty()) intent.putExtra(Intent.EXTRA_TITLE, input.name)
        intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
        return intent
    }

    override fun parseResult(resultCode: Int, intent: Intent?): Uri? =
        if (resultCode == Activity.RESULT_OK) intent?.data?.takeIf(Uri::isProviderDocument) else null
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
    val context = LocalContext.current.applicationContext
    val dialog = core.dialogs.value.dialogs.firstOrNull()
    var asked by rememberSaveable { mutableLongStateOf(-1L) }
    val launcher = rememberLauncherForActivityResult(DocumentPicker()) { uri ->
        val id = asked
        // An answer to a picker from a previous process is not an answer to a new document.
        val request = core.dialogs.value.dialogs.find { it.id == id } ?: return@rememberLauncherForActivityResult
        if (uri == null) {
            core.dismissDialog(id)
            return@rememberLauncherForActivityResult
        }
        // The core keeps and releases access with the corresponding entry in Recents. A provider may rename
        // a new document; query the final name after picking, even for Save As. Rotation cannot cancel this work.
        core.resolveFile {
            val (name, _) = describe(context, uri)
            core.answerDialog(id, uri.toString(), name, readOnly = !request.save && !context.mayWrite(uri))
        }
    }
    LaunchedEffect(dialog?.id) {
        if (dialog == null) {
            asked = -1L
        } else if (dialog.id != asked) {
            asked = dialog.id
            try {
                launcher.launch(dialog)
            } catch (_: android.content.ActivityNotFoundException) {
                core.dismissDialog(dialog.id)
            }
        }
    }
}
