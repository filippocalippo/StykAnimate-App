package com.stykanimate.engine

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** The records the library returns, read on the JVM: the shapes `exports.rs` writes them in (no device, no library). */
class RecordsTest {
    @Test
    fun aDocumentRecordReadsAsItsInfo() {
        val info = DocumentInfo.fromNative(doubleArrayOf(1920.0, 1080.0, 120.0, 24.0, 12.0, 3.0))
        assertEquals(DocumentInfo(1920, 1080, 120, 24.0, 12, 3), info)
        assertEquals(5.0, info.seconds, 1e-12)
        assertEquals(0.0, info.copy(fps = 0.0).seconds, 0.0)
        assertThrows(IllegalArgumentException::class.java) { DocumentInfo.fromNative(doubleArrayOf(1.0, 2.0)) }
        assertThrows(IllegalArgumentException::class.java) { DocumentInfo.fromNative(doubleArrayOf(1.0, -2.0, 1.0, 1.0, 0.0, 0.0)) }
    }

    @Test
    fun aStageRecordReadsAsItsStatus() {
        val status = StageStatus.fromNative(longArrayOf(42, 1, 1, 1080, 2400, 2, 16_500, 0, 0, 0))
        assertEquals(42L, status.presented)
        assertEquals(Backend.VULKAN, status.backend)
        assertTrue(status.attached)
        assertEquals(1080 to 2400, status.width to status.height)
        assertEquals(2, status.deviceLosses)
        assertEquals(16.5, status.drawMillis, 1e-12)
        assertFalse(status.hasError || status.failed || status.stopped)
        val stopped = StageStatus.fromNative(longArrayOf(0, 0, 0, 1, 1, 0, 0, 1, 1, 1))
        assertNull("no backend while none draws", stopped.backend)
        assertTrue(stopped.hasError && stopped.failed && stopped.stopped)
        assertThrows(IllegalArgumentException::class.java) { StageStatus.fromNative(LongArray(9)) }
    }

    @Test
    fun backendsHaveTheLibrarysNumbersAndTheirOrder() {
        assertEquals(listOf(1, 2, 3), Backend.AUTO.map { it.code })
        assertEquals(Backend.GLES, Backend.fromCode(2))
        assertNull(Backend.fromCode(0))
    }

    @Test
    fun eventsReadAsTheirKind() {
        assertEquals(StageEvent.Opened("Vulkan · Adreno"), StageEvent.fromNative(1, "Vulkan · Adreno"))
        assertEquals(StageEvent.Refused("Vulkan: no adapter"), StageEvent.fromNative(2, "Vulkan: no adapter"))
        assertEquals(StageEvent.DeviceLost("Destroyed"), StageEvent.fromNative(3, "Destroyed"))
        assertEquals(StageEvent.Failed("nothing can draw", panic = false), StageEvent.fromNative(4, "nothing can draw"))
        assertEquals(StageEvent.Failed("index out of range", panic = true), StageEvent.fromNative(5, "index out of range"))
        assertThrows(IllegalArgumentException::class.java) { StageEvent.fromNative(9, "") }
    }

    @Test
    fun parityAndResourceRecordsRead() {
        assertEquals(Parity(0, 0.01, 0.2, 5, true, 12), Parity.fromNative(doubleArrayOf(0.0, 0.01, 0.2, 5.0, 1.0, 12.0)))
        assertFalse(Parity.fromNative(doubleArrayOf(3.0, 0.5, 0.9, 200.0, 0.0, 0.0)).passes)
        assertEquals(LiveResources(1, 1, 1, 2, 4, 1, 2), LiveResources.fromNative(longArrayOf(1, 1, 1, 2, 4, 1, 2)))
    }

    @Test
    fun heavyCallsAreRefusedOnTheMainThread() {
        val previous = Threads.isMainThread
        try {
            Threads.isMainThread = { true }
            val refused = assertThrows(IllegalStateException::class.java) { Threads.requireBackground("Opening a document") }
            assertTrue(refused.message!!.startsWith("Opening a document must not run on the main thread"))
            Threads.isMainThread = { false }
            Threads.requireBackground("Opening a document")
        } finally {
            Threads.isMainThread = previous
        }
    }
}
