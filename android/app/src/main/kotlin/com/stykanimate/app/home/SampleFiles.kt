package com.stykanimate.app.home

import java.io.File
import java.io.IOException
import java.io.InputStream
import java.nio.file.FileAlreadyExistsException
import java.nio.file.Files

/** First open only, on Dispatchers.IO. Never publish an unfinished copy, or replace a user's saved edits. */
internal object SampleFiles {
    @Synchronized
    fun materialize(target: File, source: () -> InputStream): File {
        if (target.isFile) return target
        val folder = target.parentFile ?: throw IOException("Missing sample folder")
        if (!folder.isDirectory && !folder.mkdirs() && !folder.isDirectory) throw IOException("Cannot create sample folder")
        // A single, known staging name in the app-only sample directory lets the next attempt recover
        // from a process death in the middle of copying the asset. It is never a registered project.
        val stage = File(folder, "." + target.name + ".partial")
        try {
            source().use { input ->
                stage.outputStream().use { output ->
                    if (input.copyTo(output) == 0L) throw IOException("Empty sample")
                    output.fd.sync()
                }
            }
            try {
                Files.move(stage.toPath(), target.toPath())
            } catch (exists: FileAlreadyExistsException) {
                if (!target.isFile) throw exists
            }
            return target
        } finally {
            stage.delete()
        }
    }
}
