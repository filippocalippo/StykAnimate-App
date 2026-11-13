package com.stykanimate.engine

/**
 * The native methods of libstyk_android.so. `JNI_OnLoad` registers each by the name and signature listed in
 * `engine/crates/styk-android/src/android/exports.rs` (`METHODS`): a method declared here differently fails the load itself,
 * and the instrumented test `LibraryTest` fails for one declared here that the library does not register. Every method throws
 * [StykException] for an error and [StykPanicException] for a panic. Handles are numbers the library hands out; 0 is none.
 *
 * The library's own and the stage's methods are kept when the application core is bound; the document's (`document*`,
 * `stageShow`, `stageCompare`) are the proof's, replaced then (docs/ANDROID.md).
 */
internal object NativeBridge {
    init {
        System.loadLibrary("styk_android")
    }

    @JvmStatic external fun version(): String
    @JvmStatic external fun registered(): Array<String>
    @JvmStatic external fun liveResources(): LongArray
    @JvmStatic external fun testPanic()

    @JvmStatic external fun documentOpen(bytes: ByteArray, extension: String, name: String, threads: Int): Long
    @JvmStatic external fun documentInfo(document: Long): DoubleArray
    @JvmStatic external fun documentClose(document: Long)
    @JvmStatic external fun documentTestFail(document: Long)

    @JvmStatic external fun stageCreate(backends: IntArray, listener: StageListener?): Long
    @JvmStatic external fun stageAttach(stage: Long, surface: android.view.Surface, width: Int, height: Int)
    @JvmStatic external fun stageResize(stage: Long, width: Int, height: Int)
    @JvmStatic external fun stageDetach(stage: Long, timeoutMillis: Long): Boolean
    @JvmStatic external fun stageShow(stage: Long, document: Long, tick: Int)
    @JvmStatic external fun stageStatus(stage: Long): LongArray
    @JvmStatic external fun stageText(stage: Long, which: Int): String?
    @JvmStatic external fun stageAwait(stage: Long, after: Long, timeoutMillis: Long): LongArray
    @JvmStatic external fun stageTrim(stage: Long)
    @JvmStatic external fun stageTestLoseDevice(stage: Long)
    @JvmStatic external fun stageTestPanic(stage: Long)
    @JvmStatic external fun stageCompare(stage: Long, argb: IntArray, width: Int, height: Int, dump: String?): DoubleArray
    @JvmStatic external fun stageRelease(stage: Long)
}

/** Called by the render thread with what happens to a stage (see [StageEvent]). */
internal fun interface StageListener {
    fun onStageEvent(kind: Int, message: String)
}
