package com.stykanimate.app.shell

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.core.CoreHolder
import com.stykanimate.app.core.CoreState
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.SystemPickers
import com.stykanimate.app.design.ProvideHaptics
import com.stykanimate.app.design.StykMotion
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.home.HomeScreen

/**
 * The app's root: the theme, the core once it has started, and the screen the core's facts say (Home when no project is in
 * front, else the editor). Nothing here decides anything about a document.
 */
@Composable
fun AppRoot(holder: CoreHolder) {
    val state by holder.state
    StykTheme {
        ProvideHaptics {
            when (val current = state) {
                CoreState.Starting -> Box(Modifier.fillMaxSize().background(StykTheme.colors.field))
                is CoreState.Failed -> Box(Modifier.fillMaxSize().background(StykTheme.colors.field).padding(24.dp), contentAlignment = Alignment.Center) {
                    // The catalogue lives in the library that failed to load, so this one text cannot come from it.
                    Text(current.message, style = StykType.body, color = StykTheme.colors.text1)
                }
                is CoreState.Ready -> AppScreens(current.core)
            }
        }
    }
}

/** Home or the editor, at the window's layout, for a running core. The screenshot tests start here too. */
@Composable
fun AppScreens(core: CoreConnection, leftHand: Boolean = false) {
    CompositionLocalProvider(LocalCore provides core) {
        BoxWithConstraints(Modifier.fillMaxSize()) {
            val layout = remember(maxWidth, maxHeight, leftHand) { WindowLayout.of(maxWidth, maxHeight, leftHand) }
            val density = LocalDensity.current.density
            // The core lays out its stage and its touch rules for this window (docs/ANDROID.md, "Following a drag").
            LaunchedEffect(layout, density) {
                core.setDensity(density)
                core.device(coarse = true, width = layout.width.value, height = layout.height.value)
            }
            CompositionLocalProvider(LocalWindowLayout provides layout) {
                // Home when the core says it shows: no project open, or the person went Home over the open ones.
                val home = core.home.value.shown || core.documents.value.active == 0L
                AnimatedContent(home, transitionSpec = { fadeIn(tween(StykMotion.STANDARD)) togetherWith fadeOut(tween(StykMotion.EXIT)) }, label = "home or editor") { atHome ->
                    if (atHome) HomeScreen() else Editor()
                }
            }
            SystemPickers()
            com.stykanimate.app.home.IncomingFilesEffect()
        }
    }
}
