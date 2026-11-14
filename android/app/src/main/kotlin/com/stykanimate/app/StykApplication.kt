package com.stykanimate.app

import android.app.Application
import com.stykanimate.app.core.CoreHolder

/** The app's process: it holds the one core ([CoreHolder]), which outlives activities and rotations. */
class StykApplication : Application() {
    val core: CoreHolder by lazy { CoreHolder(this) }

    override fun onCreate() {
        super.onCreate()
        // The core starts on its own thread while the first frame is drawn (docs/ANDROID-INTERFACE.md, "The core").
        core.start()
    }
}
