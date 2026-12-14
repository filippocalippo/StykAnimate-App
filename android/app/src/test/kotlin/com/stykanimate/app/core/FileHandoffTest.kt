package com.stykanimate.app.core

import com.stykanimate.app.home.PendingFiles
import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.openSample
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** No Compose effect owns the list of arriving documents. A slow provider cannot cancel the next handoff. */
class FileHandoffTest {
    @Test
    fun arrivalsBeforeStartupAndWhileReadingGoToTheSameCoreInOrder() {
        val arrivals = PendingFiles<String>()
        val delivered = ArrayList<String>()
        val opened = CountDownLatch(1)
        val unblock = CountDownLatch(1)
        val done = CountDownLatch(4)
        val caller = Thread.currentThread()
        arrivals.receive(listOf("project.styk", "first.stx"))
        arrivals.receive(listOf("second.stx"))
        TestCore.start().use { core ->
            arrivals.attach { name ->
                core.resolveFile {
                    check(Thread.currentThread() !== caller)
                    if (name == "project.styk") {
                        opened.countDown()
                        check(unblock.await(10, TimeUnit.SECONDS))
                    }
                    delivered.add(name)
                    done.countDown()
                }
            }
            try {
                assertTrue(opened.await(5, TimeUnit.SECONDS))
                // Same URI, deliberately sent a second time. Equality must not suppress a new send.
                arrivals.receive(listOf("second.stx"))
                assertEquals(4L, done.count)
            } finally {
                unblock.countDown()
            }
            assertTrue(done.await(10, TimeUnit.SECONDS))
            assertEquals(listOf("project.styk", "first.stx", "second.stx", "second.stx"), delivered)
        }
    }

    @Test
    fun failedPostDoesNotConsumeTheTailOfAMultiFileShare() {
        val arrivals = PendingFiles<Int>()
        val delivered = ArrayList<Int>()
        var failOnce = true
        arrivals.receive(listOf(1, 2, 3))
        val first = runCatching {
            arrivals.attach { id ->
                if (id == 2 && failOnce) {
                    failOnce = false
                    error("simulated worker rejection")
                }
                delivered.add(id)
            }
        }
        assertTrue(first.isFailure)
        arrivals.receive(listOf(4))
        assertEquals(listOf(1, 2, 3, 4), delivered)
    }

    @Test
    fun everyEditorSectionIsPublishedAcrossRepeatedColdStartsAndShutdown() {
        repeat(5) {
            TestCore.start().use { core ->
                core.openSample()
                core.testing.await { !it.selection.pending && it.selection.figures == 1 && it.selection.sections.isNotEmpty() }
                core.testing.inspectPublished { opened ->
                    assertFalse(core.registry.value.commands.isEmpty())
                    assertEquals(opened.documents.active, core.documents.value.active)
                    assertEquals(opened.effects, core.effects.value)
                    assertEquals(opened.selection, core.selection.value)
                    assertEquals(opened.properties, core.properties.value)
                    assertEquals(opened.tools, core.tools.value)
                    assertEquals(opened.settings, core.settings.value)
                    assertEquals(opened.build, core.build.value)
                }
                // Publish again without awaiting: close must quiesce the connection before closing the JNI handle.
                core.seek(1.0)
                core.setLanguage("it")
            }
        }
    }
}
