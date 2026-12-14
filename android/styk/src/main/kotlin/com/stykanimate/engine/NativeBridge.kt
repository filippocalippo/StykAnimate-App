package com.stykanimate.engine

import java.nio.ByteBuffer

/**
 * The native methods of libstyk_android.so. `JNI_OnLoad` registers each by the name and signature listed in
 * `engine/crates/styk-android/src/binding/exports.rs` and `binding/app.rs` (`METHODS`): a method declared here differently
 * fails the load itself, and the tests fail for one declared here that the library does not register. The load also fails
 * when `generated/Wire.kt` was generated from another schema than the library's. Every method throws [StykException] for
 * an error and [StykPanicException] for a panic. Handles are numbers the library hands out; 0 is none.
 */
internal object NativeBridge {
    init {
        System.loadLibrary("styk_android")
    }

    @JvmStatic external fun version(): String
    @JvmStatic external fun registered(): Array<String>
    @JvmStatic external fun liveResources(): LongArray
    @JvmStatic external fun testPanic()

    // The proof's document (docs/ANDROID.md, "The proof").
    @JvmStatic external fun documentOpen(bytes: ByteArray, extension: String, name: String, threads: Int): Long
    @JvmStatic external fun documentInfo(document: Long): DoubleArray
    @JvmStatic external fun documentClose(document: Long)
    @JvmStatic external fun documentTestFail(document: Long)

    // Stages: the proof's and the application core's alike, except `stageShow` and `stageCompare` (the proof's only).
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
    @JvmStatic external fun stageTestRefuse(stage: Long, backend: Int)
    @JvmStatic external fun stageTestSingleSample(stage: Long, single: Boolean)
    @JvmStatic external fun stageCompare(stage: Long, argb: IntArray, width: Int, height: Int, dump: String?): DoubleArray
    @JvmStatic external fun stageRelease(stage: Long)

    // The application core (StykCore).
    @JvmStatic external fun coreStart(dataDir: String, platform: Int, backends: IntArray, language: String, listener: NativeCoreListener?, documents: Any?): Long
    @JvmStatic external fun coreStage(core: Long): Long
    @JvmStatic external fun coreSend(core: Long, batch: ByteBuffer, length: Int)
    @JvmStatic external fun coreMotion(core: Long, samples: ByteBuffer, count: Int)
    @JvmStatic external fun coreFacts(core: Long, known: LongArray): Array<ByteArray?>?
    @JvmStatic external fun corePreview(core: Long, kind: Int, token: Long): IntArray?
    @JvmStatic external fun coreTestPaint(core: Long, width: Int, height: Int): IntArray
    @JvmStatic external fun coreClose(core: Long)
    @JvmStatic external fun schemaHash(): Long
    @JvmStatic external fun textGet(locale: String, key: String, names: Array<String>?, values: Array<String>?): String
    @JvmStatic external fun coreLive(): Long
    @JvmStatic external fun coreTestAttach(core: Long, width: Int, height: Int)
    @JvmStatic external fun testWireSections(): Array<ByteArray>
    @JvmStatic external fun testWireMessages(batch: ByteBuffer, length: Int): Int
    @JvmStatic external fun platformConfigure(densityDpi: Int, locale: String)
    @JvmStatic external fun coreTestMetrics(core: Long): DoubleArray
    @JvmStatic external fun coreTestCompare(core: Long, argb: IntArray, width: Int, height: Int, dump: String?): DoubleArray
}

/** Called by the render thread with what happens to a stage (see [StageEvent]). */
internal fun interface StageListener {
    fun onStageEvent(kind: Int, message: String)
}
