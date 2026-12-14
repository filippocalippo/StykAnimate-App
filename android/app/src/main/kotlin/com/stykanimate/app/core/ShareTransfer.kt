package com.stykanimate.app.core

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.stykanimate.engine.generated.Share
import com.stykanimate.engine.generated.shareExport
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.BufferedOutputStream
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.nio.file.LinkOption.NOFOLLOW_LINKS
import java.util.zip.Deflater
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/**
 * Android delivery, not a second exporter. The engine owns the snapshot and every encoded
 * frame. A URI grant must never turn into access to a later version of the same project.
 * Each operation has its own directory. Keep only the finished ZIP after packing a sequence.
 */
internal object SharedFiles {
    fun begin(root: File): File {
        val path = Files.createDirectories(root.toPath())
        return Files.createTempDirectory(path, "share-").toFile()
    }

    /** Stream compressed PNGs without loading the timeline or the archive into memory. */
    fun pack(folder: File, first: File, check: () -> Unit = {}): File {
        val base = folder.toPath().toRealPath()
        val suffix = "-00001.png"
        require(first.name.endsWith(suffix) && first.toPath().toRealPath().parent == base)
        val stem = first.name.removeSuffix(suffix)
        require(stem.isNotBlank() && stem != "." && stem != ".." && '\\' !in stem && '/' !in stem)
        val count = Files.newDirectoryStream(base).use { paths ->
            paths.count { it.fileName.toString().endsWith(".png") }
        }
        require(count > 0)
        fun source(index: Int) = base.resolve("$stem-${index.toString().padStart(5, '0')}.png")
        val pending = Files.createTempFile(base, ".frames-", ".part")
        val target = base.resolve("$stem.zip")
        try {
            ZipOutputStream(BufferedOutputStream(Files.newOutputStream(pending))).use { zip ->
                // PNG is compressed already. Deflate level zero also lets ZipOutputStream calculate the CRC in one pass.
                zip.setLevel(Deflater.NO_COMPRESSION)
                val bytes = ByteArray(64 * 1024)
                for (i in 1..count) {
                    check()
                    val path = source(i)
                    require(Files.isRegularFile(path, NOFOLLOW_LINKS) && path.toRealPath().parent == base)
                    zip.putNextEntry(ZipEntry(path.fileName.toString()))
                    Files.newInputStream(path).use { input ->
                        while (true) {
                            check()
                            val n = input.read(bytes)
                            if (n < 0) break
                            zip.write(bytes, 0, n)
                        }
                    }
                    zip.closeEntry()
                }
            }
            check()
            Files.move(pending, target)
            for (i in 1..count) {
                try { Files.deleteIfExists(source(i)) } catch (_: IOException) { /* Already archived. */ }
            }
            return target.toFile()
        } finally {
            Files.deleteIfExists(pending)
        }
    }
}

/**
 * Owned by the connection, not the current screen: rotation during an export cannot repeat the
 * share sheet or orphan the final file. All file creation and ZIP work runs off the UI thread;
 * neither this class nor its jobs hold an Activity.
 */
internal class ShareTransfer(private val core: CoreConnection) : AutoCloseable {
    private data class Pending(val before: Int, val kind: Int, val directory: File)
    private val work = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var pending by mutableStateOf<Pending?>(null)
    private var creating by mutableStateOf(false)
    private var writing: Job? = null
    private var shouldOpen = false

    var ready by mutableStateOf<Share?>(null)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    var deliveryFailed by mutableStateOf(false)
        private set
    var packing by mutableStateOf(false)
        private set

    val busy: Boolean get() = creating || packing || pending != null

    fun start(root: File, kind: Int, quality: String, audio: Boolean) {
        val share = core.share.value
        if (busy || share.running) return
        val document = core.documents.value.active
        ready = null
        deliveryFailed = false
        error = null
        creating = true
        shouldOpen = true
        work.launch(Dispatchers.Main.immediate) {
            try {
                val directory = withContext(Dispatchers.IO) { SharedFiles.begin(root) }
                if (document != core.documents.value.active || core.share.value.running ||
                    core.share.value.ended != share.ended) {
                    deliveryFailed = true
                    return@launch
                }
                pending = Pending(share.ended, kind, directory)
                core.send { shareExport(kind, quality, audio, directory.path) }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                pending = null
                deliveryFailed = true
            } finally {
                creating = false
            }
        }
    }

    fun observe(share: Share) {
        val requested = pending ?: return
        if (share.running || share.ended <= requested.before) return
        pending = null
        if (share.outcome == 1) return
        if (share.outcome != 0) {
            error = share.message
            return
        }
        val file = File(share.file)
        if (share.kind != requested.kind || file.parentFile != requested.directory) {
            deliveryFailed = true
            return
        }
        if (share.kind != 2) {
            ready = share
            return
        }
        packing = true
        writing = work.launch(Dispatchers.Main.immediate) {
            try {
                val zip = withContext(Dispatchers.IO) {
                    SharedFiles.pack(requested.directory, file) { ensureActive() }
                }
                ready = share.copy(file = zip.path, name = zip.name, mime = "application/zip")
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                deliveryFailed = true
            } finally {
                packing = false
            }
        }
    }

    fun cancelPacking() { writing?.cancel() }
    fun dismiss() { shouldOpen = false }

    fun takeAutoOpen(): Boolean {
        if (!shouldOpen || ready == null) return false
        shouldOpen = false
        return true
    }

    override fun close() { work.cancel() }
}
