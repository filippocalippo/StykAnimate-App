package com.stykanimate.engine

/** What a host needs to show a document: the canvas in scene units, the frames, their rate, what it holds. */
data class DocumentInfo(
    val width: Int,
    val height: Int,
    val frames: Int,
    val fps: Double,
    val figures: Int,
    val images: Int,
) {
    /** How long the animation plays, in seconds. */
    val seconds: Double get() = if (fps > 0) frames / fps else 0.0

    internal companion object {
        /** The library's record: width, height, frames, frames a second, figures, pictures. */
        fun fromNative(record: DoubleArray): DocumentInfo {
            require(record.size == 6) { "a document record has 6 numbers, not ${record.size}" }
            require(record.all { it.isFinite() && it >= 0 }) { "a document record holds no negative or infinite number" }
            return DocumentInfo(record[0].toInt(), record[1].toInt(), record[2].toInt(), record[3], record[4].toInt(), record[5].toInt())
        }
    }
}

/**
 * A project file opened by the engine. Its frames are prepared on engine threads of its own ([threads] of them) until it is
 * closed; closing it never waits for them. The proof's document: replaced when the application core is bound.
 */
class StykDocument private constructor(handle: Long, val info: DocumentInfo) : AutoCloseable {
    @Volatile
    private var handle: Long = handle

    internal fun handle(): Long = handle.takeIf { it != 0L } ?: throw StykException("this document is closed")

    /** Asks the library again: throws the failure an engine thread reported, if one did. */
    fun refreshInfo(): DocumentInfo = DocumentInfo.fromNative(NativeBridge.documentInfo(handle()))

    /** Makes one of the document's engine threads panic, for the tests of how failures arrive. */
    fun failForTest() = NativeBridge.documentTestFail(handle())

    override fun close() {
        val closing = synchronized(this) { handle.also { handle = 0L } }
        if (closing != 0L) NativeBridge.documentClose(closing)
    }

    companion object {
        const val DEFAULT_THREADS = 2

        /**
         * Opens a project from its bytes: `extension` is its file type (styk, piv, stk, stkz, json). Decodes it on the calling
         * thread, which must not be the main thread.
         */
        @JvmStatic
        @JvmOverloads
        fun open(bytes: ByteArray, extension: String, name: String = "document", threads: Int = DEFAULT_THREADS): StykDocument {
            Threads.requireBackground("Opening a document")
            val handle = NativeBridge.documentOpen(bytes, extension, name, threads)
            return try {
                StykDocument(handle, DocumentInfo.fromNative(NativeBridge.documentInfo(handle)))
            } catch (error: Throwable) {
                NativeBridge.documentClose(handle)
                throw error
            }
        }
    }
}
