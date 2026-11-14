package com.stykanimate.engine

import android.view.Surface
import android.view.SurfaceHolder

/**
 * The engine's stage on an Android [Surface] (docs/ANDROID.md, "The stage"). It draws on a render thread of its own, never the
 * main thread: every call here only posts to that thread and returns, except [detach], which waits until the thread has let go
 * of the surface, as `surfaceDestroyed` requires.
 *
 * A host adds the stage to its `SurfaceView`'s holder (`holder.addCallback(stage)`): the stage attaches when the surface has a
 * size, resizes when it changes, and detaches when it is destroyed (the activity going to the background, a rotation). The
 * stage outlives any one surface and keeps its graphics device across them; [trimMemory] releases the device while no surface
 * is attached, and [close] releases everything.
 *
 * @param backends tried in order: Vulkan, then GLES, then the CPU, unless the host chooses.
 * @param listener told on the render thread what happens (a backend opened or refused, a lost device, the stage stopping).
 */
class StykStage internal constructor(
    /** The library's stage: one of its own, or the application core's (`StykCore.stage`). */
    @Volatile private var handle: Long,
) : AutoCloseable, SurfaceHolder.Callback {

    @JvmOverloads
    constructor(backends: List<Backend> = Backend.AUTO, listener: ((StageEvent) -> Unit)? = null) : this(
        NativeBridge.stageCreate(
            backends.map { it.code }.toIntArray(),
            listener?.let { receive -> StageListener { kind, message -> receive(StageEvent.fromNative(kind, message)) } },
        ),
    )

    @Volatile
    private var attached = false

    private fun handle(): Long = handle.takeIf { it != 0L } ?: throw StykException("this stage is closed")

    // --- The surface -------------------------------------------------------------------------------------------------------

    override fun surfaceCreated(holder: SurfaceHolder) {
        // The size comes with surfaceChanged, which always follows.
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        if (attached) resize(width, height) else attach(holder.surface, width, height)
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        detach()
    }

    /** Draws on `surface` from now on, at `width × height` pixels. */
    fun attach(surface: Surface, width: Int, height: Int) {
        NativeBridge.stageAttach(handle(), surface, width, height)
        attached = true
    }

    fun resize(width: Int, height: Int) = NativeBridge.stageResize(handle(), width, height)

    /**
     * Lets go of the surface: returns once the render thread has dropped it (after the frame it is drawing, if any), or after
     * [timeoutMillis]. True when it let go in time. Called from `surfaceDestroyed`, on the main thread: the wait is one frame.
     */
    @JvmOverloads
    fun detach(timeoutMillis: Long = DETACH_TIMEOUT_MILLIS): Boolean {
        attached = false
        val stage = handle
        return stage == 0L || NativeBridge.stageDetach(stage, timeoutMillis)
    }

    // --- What it shows -----------------------------------------------------------------------------------------------------

    /** Shows the frame of `tick` of `document`, or the empty card for none. The proof's stage only: the core's shows what the core shows. */
    fun show(document: StykDocument?, tick: Int) = NativeBridge.stageShow(handle(), document?.handle() ?: 0L, tick)

    val status: StageStatus get() = StageStatus.fromNative(NativeBridge.stageStatus(handle()))

    /** The backend and the graphics adapter, for a status line and reports. */
    val description: String get() = NativeBridge.stageText(handle(), 0) ?: ""

    /** Why the last frame could not be drawn, or null. */
    val error: String? get() = NativeBridge.stageText(handle(), 1)

    /** Why the stage stopped, or null. */
    val failure: String? get() = NativeBridge.stageText(handle(), 2)

    /**
     * Waits until more than `after` frames were presented, and returns the status then. Throws the stage's failure, the
     * frame's error, or a [StykException] when no frame came within [timeoutMillis]. Not on the main thread.
     */
    fun awaitPresented(after: Long, timeoutMillis: Long): StageStatus {
        Threads.requireBackground("Waiting for a frame")
        return StageStatus.fromNative(NativeBridge.stageAwait(handle(), after, timeoutMillis))
    }

    /**
     * Compares a picture read back from the surface (`Bitmap.getPixels`, `width × height` ARGB words) with the CPU
     * rasterizer's picture of the frame the stage drew last. Draws on the CPU on the calling thread: not the main thread.
     * When it fails and [dump] names a path in the app's own storage, both pictures are written beside it
     * (`<dump>-surface.pam`, `<dump>-cpu.pam`) for a person to look at.
     */
    @JvmOverloads
    fun compareWithCpu(argb: IntArray, width: Int, height: Int, dump: String? = null): Parity {
        Threads.requireBackground("Comparing with the CPU's picture")
        return Parity.fromNative(NativeBridge.stageCompare(handle(), argb, width, height, dump))
    }

    /** Releases the graphics device if no surface is attached: for `onTrimMemory`. The next attach makes one again. */
    fun trimMemory() = NativeBridge.stageTrim(handle())

    /** Destroys the graphics device as a driver reset would (tests of what a lost device does). */
    fun loseDeviceForTest() = NativeBridge.stageTestLoseDevice(handle())

    /** Panics on the render thread (tests of what a panic does). */
    fun failForTest() = NativeBridge.stageTestPanic(handle())

    /**
     * Makes [backend] fail to open from now on, as a driver that refuses it would (tests of falling through to the next
     * backend). Called before the surface is handed over, the stage's first open meets it.
     */
    fun refuseBackendForTest(backend: Backend) = NativeBridge.stageTestRefuse(handle(), backend.code)

    /** Draws with one sample per pixel instead of four (tests: whether a GPU's multisampled depth is what fails it). */
    fun singleSampleForTest(single: Boolean) = NativeBridge.stageTestSingleSample(handle(), single)

    /** Stops the render thread, which releases the device, the surface and the window; does not wait for it. */
    override fun close() {
        val closing = synchronized(this) { handle.also { handle = 0L } }
        if (closing != 0L) NativeBridge.stageRelease(closing)
    }

    companion object {
        /** How long `surfaceDestroyed` waits for the render thread at most. */
        const val DETACH_TIMEOUT_MILLIS = 2_000L
    }
}
