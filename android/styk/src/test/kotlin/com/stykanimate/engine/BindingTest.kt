package com.stykanimate.engine

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.BeforeClass
import org.junit.Test
import java.io.File
import java.lang.reflect.Modifier
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * The JNI boundary on this computer's JVM: the same Rust binding the Android library holds, built for the desktop with the
 * `jni` feature (`npm run android:build` makes it). Loading registers every native method by signature, so a Kotlin
 * declaration that drifts from the Rust table fails here, on every build, without a device. What needs an Android Surface is
 * the instrumented tests' (android/shell/src/androidTest).
 */
class BindingTest {
    companion object {
        private val library = System.getProperty("styk.jvmLibrary")?.let(::File)
        private val repository = System.getProperty("styk.repository")?.let(::File)

        @BeforeClass
        @JvmStatic
        fun desktopLibrary() {
            assumeTrue("the library for this computer is not built (npm run android:build makes $library)", library?.isFile == true)
            Threads.isMainThread = { false }
        }

        private fun fixture(path: String) = repository!!.resolve(path).readBytes()
    }

    @Test
    fun loadingRegistersEveryNativeMethodKotlinDeclares() {
        assertTrue(StykLibrary.version, StykLibrary.version.startsWith("styk-android "))
        val declared = NativeBridge::class.java.declaredMethods.filter { Modifier.isNative(it.modifiers) }.map { it.name }.toSortedSet()
        assertEquals(declared, StykLibrary.registeredMethods().toSortedSet())
        assertTrue("native preview reader is present", "corePreview" in declared)
        assertTrue("native test timings are available", "coreTestMetrics" in declared)
        assertEquals(40, declared.size)
    }

    @Test
    fun aPanicInsideACallIsAPanicExceptionWithItsPlace() {
        val panic = assertThrows(StykPanicException::class.java) { StykLibrary.panicForTest() }
        assertTrue(panic.message, panic.message!!.startsWith("a test asked the library to fail (at "))
        assertTrue(panic.message, panic.message!!.contains("exports.rs"))
        assertTrue("the library still answers", StykLibrary.version.isNotEmpty())
    }

    @Test
    fun aDocumentOpensReportsItselfAndFailsAsTheEngineSays() {
        StykDocument.open(fixture("engine/crates/styk-eval/tests/fixtures/generators/smoke.json"), "json", "smoke").use { document ->
            assertEquals(DocumentInfo(960, 540, 20, 24.0, 3, 0), document.info)
            assertEquals(document.info, document.refreshInfo())
            document.failForTest()
            val deadline = System.nanoTime() + 30_000_000_000
            var caught: Throwable? = null
            while (caught == null && System.nanoTime() < deadline) {
                caught = runCatching { document.refreshInfo() }.exceptionOrNull()
                Thread.sleep(5)
            }
            assertTrue("$caught", caught is StykPanicException && caught.message!!.contains("an engine thread stopped"))
        }
        val refused = assertThrows(StykException::class.java) { StykDocument.open("not a project".toByteArray(), "styk") }
        assertFalse(refused is StykPanicException)
        assertEquals("Unsupported file type .doc", assertThrows(StykException::class.java) { StykDocument.open(ByteArray(1), "doc") }.message)
    }

    @Test
    fun aClosedObjectAnswersClosedOnBothSides() {
        val document = StykDocument.open(fixture("engine/tests/containers/project-images.styk"), "styk")
        val handle = document.handle()
        val open = LiveResources.now().openDocuments
        document.close()
        assertEquals(open - 1, LiveResources.now().openDocuments)
        assertEquals("this document is closed", assertThrows(StykException::class.java) { document.refreshInfo() }.message)
        assertEquals("this document is closed", assertThrows(StykException::class.java) { NativeBridge.documentInfo(handle) }.message)
        assertEquals("not a handle", assertThrows(StykException::class.java) { NativeBridge.documentInfo(-1) }.message)
    }

    @Test
    fun aStagesRenderThreadCallsItsListenerAndAPanicThereReachesKotlin() {
        val events = CopyOnWriteArrayList<StageEvent>()
        val failed = CountDownLatch(1)
        val threads = CopyOnWriteArrayList<String>()
        StykStage(listOf(Backend.CPU)) { event ->
            events += event
            threads += Thread.currentThread().name
            if (event is StageEvent.Failed) failed.countDown()
        }.use { stage ->
            val status = stage.status
            assertFalse(status.attached || status.failed || status.stopped)
            assertEquals(0L, status.presented)
            StykDocument.open(fixture("engine/crates/styk-eval/tests/fixtures/vfx/pose-native.json"), "json").use { document ->
                stage.show(document, 6)
            }
            stage.failForTest()
            val panic = assertThrows(StykPanicException::class.java) { stage.awaitPresented(0, 30_000) }
            assertTrue(panic.message, panic.message!!.contains("a test asked the render thread to fail"))
            assertTrue("the listener was called", failed.await(30, TimeUnit.SECONDS))
            assertEquals(listOf(StageEvent.Failed(panic.message!!, panic = true)), events.toList())
            assertEquals("on the render thread, attached to the JVM", listOf("styk-render"), threads.toList())
            assertTrue(stage.status.stopped && stage.status.failed)
            assertEquals(panic.message, stage.failure?.removePrefix("panic: "))
            assertThrows(StykPanicException::class.java) { stage.show(null, 0) }
        }
        val closed = StykStage(listOf(Backend.CPU))
        closed.close()
        closed.close()
        assertEquals("this stage is closed", assertThrows(StykException::class.java) { closed.status }.message)
        assertTrue("a closed stage's detach has nothing to wait for", closed.detach())
    }
}
