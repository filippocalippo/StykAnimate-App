package com.stykanimate.engine

import android.app.Activity
import android.content.ClipData
import android.content.Context
import android.content.Intent
import java.io.File

/**
 * Hands a finished export to another app: the system's share sheet, with a content address of [ExportProvider] that the
 * receiving app is granted to read (`styk_services::share::ExportDestination::share`). The file must be in one of the
 * provider's folders (the app's `exports`, or `shared` in its cache); the receiver sees its file name.
 */
interface ExportShare {
    /** The share sheet's intent for [file] of type [mediaType]. */
    fun intent(file: File, mediaType: String, title: CharSequence?): Intent

    /** Opens the share sheet over [activity]. */
    fun share(activity: Activity, file: File, mediaType: String, title: CharSequence?)
}

class AndroidExportShare(context: Context) : ExportShare {
    private val app = context.applicationContext

    override fun intent(file: File, mediaType: String, title: CharSequence?): Intent {
        val uri = ExportProvider.uriFor(app, file)
        val send = Intent(Intent.ACTION_SEND).apply {
            type = mediaType
            putExtra(Intent.EXTRA_STREAM, uri)
            // The grant travels with the clip data too, which is how the share sheet passes it on to the chosen app.
            clipData = ClipData.newRawUri(file.name, uri)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        return Intent.createChooser(send, title).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }

    override fun share(activity: Activity, file: File, mediaType: String, title: CharSequence?) {
        activity.startActivity(intent(file, mediaType, title))
    }
}
