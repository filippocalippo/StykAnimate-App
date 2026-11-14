package com.stykanimate.engine

import android.os.Looper

/** Nothing heavy runs on Android's main thread: opening a file, waiting for the render thread or drawing on the CPU. */
internal object Threads {
    /** Whether the caller is Android's main thread. The JVM tests, which have no Looper, replace it. */
    @Volatile
    var isMainThread: () -> Boolean = { Looper.getMainLooper().isCurrentThread }

    fun requireBackground(what: String) {
        check(!isMainThread()) { "$what must not run on the main thread: call it from a background thread." }
    }
}
