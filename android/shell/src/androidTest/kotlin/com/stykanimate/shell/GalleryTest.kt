package com.stykanimate.shell

import android.content.ContentResolver
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.MediaStore
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.stykanimate.engine.MediaStoreGallery
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.UUID

/**
 * Saving to the gallery: a file is in the media store but hidden while it is copied, and shown once complete; a failed copy
 * leaves nothing. The test saves into Pictures itself (no folder of the app's is made on the phone) under a name of its own,
 * and removes every item it made. Needs no engine.
 */
@RunWith(AndroidJUnit4::class)
class GalleryTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val resolver = context.contentResolver
    private val name = "styk-test-${UUID.randomUUID()}.gif"
    private val pictures = MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    private val source = File(context.cacheDir, "gallery-test.gif")

    /** The items named [name]: published ones only, or pending ones too. */
    private fun found(includePending: Boolean): List<Pair<Uri, Int>> {
        val args = Bundle().apply {
            putString(ContentResolver.QUERY_ARG_SQL_SELECTION, "${MediaStore.MediaColumns.DISPLAY_NAME} = ?")
            putStringArray(ContentResolver.QUERY_ARG_SQL_SELECTION_ARGS, arrayOf(name))
            if (includePending) putInt(MediaStore.QUERY_ARG_MATCH_PENDING, MediaStore.MATCH_INCLUDE)
        }
        return resolver.query(pictures, arrayOf(MediaStore.MediaColumns._ID, MediaStore.MediaColumns.IS_PENDING), args, null)!!.use { rows ->
            buildList { while (rows.moveToNext()) add(Uri.withAppendedPath(pictures, rows.getLong(0).toString()) to rows.getInt(1)) }
        }
    }

    @Before
    fun androidElevenOrLater() {
        // Pending items are queried with QUERY_ARG_MATCH_PENDING (Android 11): Android 10 is not covered by this test.
        assumeTrue("needs Android 11 or later", Build.VERSION.SDK_INT >= Build.VERSION_CODES.R)
    }

    @After
    fun removeWhatTheTestPutInTheGallery() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        for ((uri, _) in found(includePending = true)) resolver.delete(uri, null, null)
        source.delete()
        assertTrue("nothing of the test's is left in the gallery", found(includePending = true).isEmpty())
    }

    @Test
    fun aSavedFileIsFoundOnlyOnceItIsComplete() {
        source.writeBytes(GIF)
        val gallery = MediaStoreGallery(context, folder = "")
        val pending = gallery.begin("image/gif", name)
        gallery.write(pending, source)
        assertTrue("not shown while pending", found(includePending = false).isEmpty())
        assertEquals(listOf(pending.uri to 1), found(includePending = true))
        gallery.publish(pending)
        assertEquals(listOf(pending.uri to 0), found(includePending = false))
        assertArrayEquals(GIF, resolver.openInputStream(pending.uri)!!.use { it.readBytes() })
    }

    @Test
    fun saveCopiesAndPublishesInOneCall() {
        source.writeBytes(GIF)
        val uri = MediaStoreGallery(context, folder = "").save(source, "image/gif", name)
        assertEquals(listOf(uri to 0), found(includePending = false))
    }

    @Test
    fun aFailedCopyLeavesNothingInTheGallery() {
        source.delete()
        assertThrows(Exception::class.java) { MediaStoreGallery(context, folder = "").save(source, "image/gif", name) }
        assertTrue(found(includePending = true).isEmpty())
    }

    @Test
    fun whatTheGalleryDoesNotShowIsRefused() {
        source.writeBytes(GIF)
        assertThrows(IllegalArgumentException::class.java) { MediaStoreGallery(context, folder = "").save(source, "application/zip", name) }
        assertTrue(found(includePending = true).isEmpty())
    }
}
