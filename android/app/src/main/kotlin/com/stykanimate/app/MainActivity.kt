package com.stykanimate.app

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
        // A file another app opened StykAnimate with: opened once the core runs.
        com.stykanimate.app.home.IncomingFiles.receive(intent)
        setContent { AppRoot(holder) }
    }

    override fun onNewIntent(intent: android.content.Intent) {
        super.onNewIntent(intent)
        com.stykanimate.app.home.IncomingFiles.receive(intent)
    }

    override fun onStart() {
        super.onStart()
        holder.connection?.foreground()
    }

    override fun onStop() {
        // Unsaved work gets its recovery copy now: the system may end the process at any time after this.
        holder.connection?.background()
        super.onStop()
    }

    @Deprecated("Deprecated in Java")
    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        holder.connection?.trimMemory(level)
    }
}
