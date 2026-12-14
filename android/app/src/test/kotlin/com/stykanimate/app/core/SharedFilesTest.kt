package com.stykanimate.app.core

import java.io.File
import java.util.concurrent.CancellationException
import java.util.zip.ZipFile
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class SharedFilesTest {
    @get:Rule val folder = TemporaryFolder()

    private fun File.frame(index: Int) = resolve("Luce d’estate-${index.toString().padStart(5, '0')}.png")
    private fun bytes(index: Int) = ByteArray(72_019) { (it * 17 + index).toByte() }

    @Test
    fun eachGrantGetsItsOwnFolderAndZipContainsEveryFrameInOrder() {
        val a = SharedFiles.begin(folder.root)
        val b = SharedFiles.begin(folder.root)
        assertNotEquals(a, b)
        b.frame(1).writeBytes(bytes(77))
        for (index in 1..13) a.frame(index).writeBytes(bytes(index))
        val archive = SharedFiles.pack(a, a.frame(1))
        assertEquals("Luce d’estate.zip", archive.name)
        assertEquals(listOf(archive), a.listFiles()!!.toList())
        ZipFile(archive).use { zip ->
            val names = zip.entries().toList().map { it.name }
            assertEquals((1..13).map { a.frame(it).name }, names)
            for ((offset, name) in names.withIndex()) {
                zip.getInputStream(zip.getEntry(name)).use {
                    assertArrayEquals(bytes(offset + 1), it.readBytes())
                }
            }
        }
        assertArrayEquals(bytes(77), b.frame(1).readBytes())
    }

    @Test
    fun aMissingMiddleFrameOrForeignSourceNeverBecomesAShortSuccessfulSequence() {
        val a = SharedFiles.begin(folder.root)
        val b = SharedFiles.begin(folder.root)
        for (file in listOf(a.frame(1), a.frame(3), b.frame(1))) file.writeBytes(bytes(1))
        assertThrows(IllegalArgumentException::class.java) { SharedFiles.pack(a, b.frame(1)) }
        assertThrows(IllegalArgumentException::class.java) { SharedFiles.pack(a, a.frame(1)) }
        assertTrue(a.frame(1).isFile)
        assertTrue(a.frame(3).isFile)
        assertFalse(a.listFiles()!!.any { it.name.endsWith(".zip") || it.name.endsWith(".part") })
    }

    @Test
    fun cancellationBetweenChunksRemovesOnlyTheUnfinishedArchive() {
        val a = SharedFiles.begin(folder.root)
        for (index in 1..5) a.frame(index).writeBytes(bytes(index))
        var calls = 0
        assertThrows(CancellationException::class.java) {
            SharedFiles.pack(a, a.frame(1)) { if (++calls == 5) throw CancellationException() }
        }
        assertEquals(5, a.listFiles()!!.size)
        for (index in 1..5) assertArrayEquals(bytes(index), a.frame(index).readBytes())
    }
}
