package com.stykanimate.app.home

import java.io.File
import java.io.IOException
import java.io.InputStream
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class SampleFilesTest {
    @get:Rule val folder = TemporaryFolder()

    @Test
    fun interruptedStarterCopyNeverPublishesAPartialProjectAndRetryWorks() {
        val target = File(folder.root, "lessons/Sprint.json")
        assertThrows(IOException::class.java) {
            SampleFiles.materialize(target) {
                object : InputStream() {
                    private var count = 0
                    override fun read(): Int {
                        if (count++ >= 9000) throw IOException("asset interrupted")
                        return 65
                    }
                }
            }
        }
        assertFalse("A partial copy must never become the project", target.exists())
        assertTrue(target.parentFile!!.listFiles().orEmpty().isEmpty())
        SampleFiles.materialize(target) { "complete".byteInputStream() }
        assertEquals("complete", target.readText())
        target.writeText("a personal edit")
        SampleFiles.materialize(target) { error("An existing file must not be reopened for writing") }
        assertEquals("a personal edit", target.readText())
    }

    @Test
    fun concurrentOpenRequestsSeeOnlyTheCompletedStarterAndCopyOnce() {
        val target = File(folder.root, "samples/sample.json")
        val calls = AtomicInteger()
        val ready = CountDownLatch(6)
        val go = CountDownLatch(1)
        val workers = Executors.newFixedThreadPool(6)
        try {
            val futures = (1..6).map {
                workers.submit<String> {
                    ready.countDown()
                    check(go.await(10, TimeUnit.SECONDS))
                    SampleFiles.materialize(target) {
                        calls.incrementAndGet()
                        "complete".byteInputStream()
                    }.readText()
                }
            }
            assertTrue(ready.await(10, TimeUnit.SECONDS))
            go.countDown()
            futures.forEach { assertEquals("complete", it.get(10, TimeUnit.SECONDS)) }
            assertEquals(1, calls.get())
        } finally { workers.shutdownNow() }
    }
}
