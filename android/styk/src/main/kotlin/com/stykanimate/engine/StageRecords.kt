package com.stykanimate.engine

/** A way a stage draws frames. */
enum class Backend(internal val code: Int) {
    VULKAN(1),
    GLES(2),
    CPU(3);

    companion object {
        /** The order a stage tries when the host does not choose. */
        @JvmField
        val AUTO: List<Backend> = listOf(VULKAN, GLES, CPU)

        internal fun fromCode(code: Int): Backend? = entries.firstOrNull { it.code == code }
    }
}

/** What a stage is doing (read with [StykStage.status]). */
data class StageStatus(
    /** Frames presented since the stage started. */
    val presented: Long,
    /** The backend drawing, or none (no window yet, a device being made again). */
    val backend: Backend?,
    val attached: Boolean,
    val width: Int,
    val height: Int,
    val deviceLosses: Int,
    /** The render thread's time for the last frame presented, in microseconds. */
    val drawMicros: Long,
    /** The last frame could not be drawn (the document failed): [StykStage.error] says why. The stage goes on. */
    val hasError: Boolean,
    /** The stage stopped or nothing can draw: [StykStage.failure] says why. */
    val failed: Boolean,
    /** The render thread has ended. */
    val stopped: Boolean,
) {
    val drawMillis: Double get() = drawMicros / 1000.0

    internal companion object {
        fun fromNative(record: LongArray): StageStatus {
            require(record.size == 10) { "a stage record has 10 numbers, not ${record.size}" }
            return StageStatus(
                presented = record[0],
                backend = Backend.fromCode(record[1].toInt()),
                attached = record[2] != 0L,
                width = record[3].toInt(),
                height = record[4].toInt(),
                deviceLosses = record[5].toInt(),
                drawMicros = record[6],
                hasError = record[7] != 0L,
                failed = record[8] != 0L,
                stopped = record[9] != 0L,
            )
        }
    }
}

/** What a stage tells its listener, on its render thread: return quickly and never wait for the main thread there. */
sealed class StageEvent {
    /** A backend opened: which, and the graphics adapter. */
    data class Opened(val description: String) : StageEvent()

    /** A backend could not be opened, and why; the next one is tried. */
    data class Refused(val reason: String) : StageEvent()

    /** The graphics device was lost, and why; a new one is being made and the frame drawn again on it. */
    data class DeviceLost(val reason: String) : StageEvent()

    /** The stage stopped: a panic on its render thread, or nothing can draw on this device. */
    data class Failed(val message: String, val panic: Boolean) : StageEvent()

    internal companion object {
        fun fromNative(kind: Int, message: String): StageEvent = when (kind) {
            1 -> Opened(message)
            2 -> Refused(message)
            3 -> DeviceLost(message)
            4 -> Failed(message, panic = false)
            5 -> Failed(message, panic = true)
            else -> throw IllegalArgumentException("there is no stage event $kind")
        }
    }
}

/**
 * A picture read back from a stage's surface against the CPU rasterizer's picture of the frame the stage drew, by the app's
 * parity rule (D13: no pixel more than 32 levels off together with its eight neighbours, a mean beyond two levels of at most
 * 0.25).
 */
data class Parity(val solid: Int, val mean: Double, val raw: Double, val max: Int, val passes: Boolean, val tick: Int) {
    internal companion object {
        fun fromNative(record: DoubleArray): Parity {
            require(record.size == 6) { "a parity record has 6 numbers, not ${record.size}" }
            return Parity(record[0].toInt(), record[1], record[2], record[3].toInt(), record[4] != 0.0, record[5].toInt())
        }
    }
}

/** What the library holds in the process: for the tests of what a closed stage or document releases. */
data class LiveResources(
    val windows: Long,
    val surfaces: Long,
    val devices: Long,
    /** Documents not yet freed (a closed one is freed on a thread of its own, soon after). */
    val documents: Long,
    val engineThreads: Long,
    val openStages: Long,
    val openDocuments: Long,
) {
    companion object {
        @JvmStatic
        fun now(): LiveResources = fromNative(NativeBridge.liveResources())

        internal fun fromNative(record: LongArray): LiveResources {
            require(record.size == 7) { "a resources record has 7 numbers, not ${record.size}" }
            return LiveResources(record[0], record[1], record[2], record[3], record[4], record[5], record[6])
        }
    }
}

/** The library's version, which also loads it. */
object StykLibrary {
    @JvmStatic
    val version: String get() = NativeBridge.version()

    /** The native methods the library registered (the instrumented test compares them with NativeBridge's declarations). */
    @JvmStatic
    fun registeredMethods(): List<String> = NativeBridge.registered().toList()

    /** Panics inside a call, for the test of how a panic reaches Kotlin. */
    @JvmStatic
    fun panicForTest() = NativeBridge.testPanic()
}
