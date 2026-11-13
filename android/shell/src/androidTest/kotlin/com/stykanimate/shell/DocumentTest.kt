package com.stykanimate.shell

import androidx.test.ext.junit.runners.AndroidJUnit4
import com.stykanimate.engine.DocumentInfo
import com.stykanimate.engine.LiveResources
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith

/** The repository's projects open on the device and report what a host shows of them. */
@RunWith(AndroidJUnit4::class)
class DocumentTest {
    @Test
    fun projectsOpenFromBytesAndReportTheirSizeAndFrames() {
        // The same numbers as styk-android's Rust test of the same files (document.rs).
        val expected = mapOf(
            "project-images.styk" to DocumentInfo(960, 540, 1, 24.0, 1, 1),
            "modern-media.piv" to DocumentInfo(800, 600, 65539, 33.0, 5, 1),
            "outlined-text.json" to DocumentInfo(800, 400, 1, 24.0, 3, 0),
            "drawing-cel.json" to DocumentInfo(960, 540, 1, 24.0, 1, 0),
            "mesh-instances.json" to DocumentInfo(960, 540, 5, 24.0, 1, 0),
            "smoke.json" to DocumentInfo(960, 540, 20, 24.0, 3, 0),
            "explosions.json" to DocumentInfo(960, 540, 26, 24.0, 5, 0),
            "pose-native.json" to DocumentInfo(960, 540, 19, 24.0, 2, 0),
        )
        for ((name, info) in expected) {
            fixture(name).use { document ->
                assertEquals(name, info, document.info)
                assertEquals(name, info, document.refreshInfo())
            }
        }
    }

    @Test
    fun aClosedDocumentIsReleasedWithItsThreads() {
        val before = LiveResources.now()
        val document = fixture("smoke.json", threads = 3)
        assertEquals(before.openDocuments + 1, LiveResources.now().openDocuments)
        document.close()
        document.close()
        val deadline = System.nanoTime() + 30_000_000_000
        var now = LiveResources.now()
        while ((now.documents > before.documents || now.engineThreads > before.engineThreads) && System.nanoTime() < deadline) {
            Thread.sleep(20)
            now = LiveResources.now()
        }
        assertEquals("open documents", before.openDocuments, now.openDocuments)
        assertEquals("documents in memory", before.documents, now.documents)
        assertEquals("engine threads", before.engineThreads, now.engineThreads)
    }
}
