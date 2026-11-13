package com.stykanimate.shell

import androidx.test.ext.junit.runners.AndroidJUnit4
import com.stykanimate.engine.StykDocument
import com.stykanimate.engine.StykException
import com.stykanimate.engine.StykLibrary
import com.stykanimate.engine.StykPanicException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.lang.reflect.Modifier

/** The library loads, its two sides agree, and failures arrive in Kotlin as exceptions a caller can catch. */
@RunWith(AndroidJUnit4::class)
class LibraryTest {
    @Test
    fun theLibraryLoadsAndRegistersEveryNativeMethodKotlinDeclares() {
        assertTrue(StykLibrary.version, StykLibrary.version.startsWith("styk-android "))
        // The library registers by name and signature, so a method Kotlin declares differently fails the load; this is the
        // other direction: no method Kotlin declares is missing from the library.
        val declared = Class.forName("com.stykanimate.engine.NativeBridge").declaredMethods.filter { Modifier.isNative(it.modifiers) }.map { it.name }.toSortedSet()
        assertEquals(declared, StykLibrary.registeredMethods().toSortedSet())
    }

    @Test
    fun aPanicInsideACallIsAPanicExceptionAndTheLibraryGoesOn() {
        val panic = assertThrows(StykPanicException::class.java) { StykLibrary.panicForTest() }
        assertTrue(panic.message, panic.message!!.startsWith("a test asked the library to fail (at "))
        assertTrue("the library still answers", StykLibrary.version.isNotEmpty())
    }

    @Test
    fun aFileTheEngineCannotReadIsAnErrorWithItsMessage() {
        val error = assertThrows(StykException::class.java) { StykDocument.open("not a project".toByteArray(), "styk") }
        assertFalse("an error, not a panic", error is StykPanicException)
        assertTrue(error.message, error.message!!.isNotBlank())
        val unknown = assertThrows(StykException::class.java) { StykDocument.open(ByteArray(4), "doc") }
        assertEquals("Unsupported file type .doc", unknown.message)
    }

    @Test
    fun aPanicOnAnEngineThreadFailsItsDocumentAndEveryLaterCall() {
        fixture("outlined-text.json").use { document ->
            document.failForTest()
            val deadline = System.nanoTime() + 30_000_000_000
            var caught: StykPanicException? = null
            while (caught == null && System.nanoTime() < deadline) {
                caught = runCatching { document.refreshInfo() }.exceptionOrNull() as? StykPanicException
                Thread.sleep(10)
            }
            assertTrue("the panic was reported", caught != null)
            assertTrue(caught!!.message, caught.message!!.contains("an engine thread stopped"))
            assertThrows(StykPanicException::class.java) { document.refreshInfo() }
        }
    }

    @Test
    fun openingADocumentOnTheMainThreadIsRefused() {
        launch().use { scenario ->
            scenario.onActivity {
                assertThrows(IllegalStateException::class.java) { StykDocument.open(ByteArray(0), "styk") }
            }
        }
    }
}
