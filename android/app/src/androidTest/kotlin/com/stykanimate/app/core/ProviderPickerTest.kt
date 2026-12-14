package com.stykanimate.app.core

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.test.core.app.ApplicationProvider
import com.stykanimate.app.home.IncomingFiles
import com.stykanimate.engine.generated.Dialog
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ProviderPickerTest {
    private val context: Context = ApplicationProvider.getApplicationContext()
    private val picker = DocumentPicker()

    @Test
    fun openAndSaveRequestDurableDocumentGrantsOnly() {
        val required = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION
        val open = picker.createIntent(context, Dialog.EMPTY.copy(mimes = "application/zip,application/octet-stream"))
        assertEquals(Intent.ACTION_OPEN_DOCUMENT, open.action)
        assertTrue(open.hasCategory(Intent.CATEGORY_OPENABLE))
        assertEquals(required, open.flags)
        assertEquals("*/*", open.type)
        assertEquals(listOf("application/zip", "application/octet-stream"), open.getStringArrayExtra(Intent.EXTRA_MIME_TYPES)?.toList())
        val save = picker.createIntent(context, Dialog.EMPTY.copy(save = true, name = "Scene.styk", mimes = "application/zip"))
        assertEquals(Intent.ACTION_CREATE_DOCUMENT, save.action)
        assertEquals(required, save.flags)
        assertEquals("Scene.styk", save.getStringExtra(Intent.EXTRA_TITLE))
    }

    @Test
    fun cancelledPickAndNonDocumentResultsCannotSave() {
        val content = Uri.parse("content://test/scene")
        val response = Intent().setData(content)
        assertNull(picker.parseResult(Activity.RESULT_CANCELED, response))
        assertNull(picker.parseResult(Activity.RESULT_OK, null))
        assertNull(picker.parseResult(Activity.RESULT_OK, Intent().setData(Uri.parse("https://example.invalid"))))
        assertEquals(content, picker.parseResult(Activity.RESULT_OK, response))
    }

    @Test
    fun multipleSharesKeepOrderButDoNotOpenWebLinks() {
        val docs = IncomingFiles(context)
        val one = Uri.parse("content://test/one")
        val two = Uri.parse("content://test/two")
        val rawPath = Uri.fromFile(context.filesDir.resolve("must-not-open.styk"))
        val malformed = Uri.parse("content:///no-authority.styk")
        for (invalid in listOf(rawPath, malformed)) {
            assertNull(picker.parseResult(Activity.RESULT_OK, Intent().setData(invalid)))
            assertTrue(docs.documents(Intent(Intent.ACTION_VIEW).setData(invalid)).isEmpty())
            assertTrue(docs.documents(Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, invalid)).isEmpty())
        }
        val extras = arrayListOf(one, Uri.parse("https://example.invalid"), rawPath, malformed, two)
        val intent = Intent(Intent.ACTION_SEND_MULTIPLE).putParcelableArrayListExtra(Intent.EXTRA_STREAM, extras)
        assertEquals(listOf(one, two), docs.documents(intent))
        assertTrue(docs.documents(Intent(Intent.ACTION_MAIN).setData(one)).isEmpty())
    }
}
