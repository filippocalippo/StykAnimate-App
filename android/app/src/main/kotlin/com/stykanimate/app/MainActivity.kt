package com.stykanimate.app

import android.content.Intent
import android.content.res.Configuration
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import com.stykanimate.app.shell.AppRoot

/**
 * The app's one activity: edge to edge, Compose all the way down, and the system's lifecycle passed to the core
 * (docs/ANDROID-INTERFACE.md, "Lifecycle"). It keeps itself across rotations (the manifest's `configChanges`), so the
 * stage's surface is resized, not made again.
 */
class MainActivity : ComponentActivity() {
    private val holder get() = (application as StykApplication).core

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        holder.start()
        // A recreated activity must not import a second copy into the still-running core.
        if (savedInstanceState?.getString(PROCESS) != holder.processToken) holder.receive(intent)
        setContent { AppRoot(holder) }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        holder.receive(intent)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        outState.putString(PROCESS, holder.processToken)
        super.onSaveInstanceState(outState)
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        holder.connection?.configurationChanged(newConfig)
    }

    override fun onStart() {
        super.onStart()
        holder.started()
    }

    override fun onResume() {
        super.onResume()
        holder.resumed(this)
    }

    override fun onPause() {
        holder.paused(this)
        super.onPause()
    }

    override fun onStop() {
        // Unsaved work gets its recovery copy now: the system may end the process at any time after this.
        holder.stopped()
        super.onStop()
    }

    @Deprecated("Deprecated in Java")
    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        holder.connection?.trimMemory(level)
    }

    private companion object {
        const val PROCESS = "com.stykanimate.app.coreProcess"
    }
}
