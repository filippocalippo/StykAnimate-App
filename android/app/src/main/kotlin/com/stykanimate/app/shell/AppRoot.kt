package com.stykanimate.app.shell

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.ui.unit.Density
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.structuralEqualityPolicy
import com.stykanimate.app.settings.displayPreferences
import com.stykanimate.app.settings.LocalPreferences
import com.stykanimate.app.settings.Preferences
import com.stykanimate.app.core.LocalLanguage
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
    val core = (state as? CoreState.Ready)?.core
    val prefs by remember(core) {
        derivedStateOf(structuralEqualityPolicy()) { core?.settings?.value?.displayPreferences() ?: Preferences() }
    }
    val dark = prefs.dark ?: isSystemInDarkTheme()
    val system = LocalDensity.current
    val config = androidx.compose.ui.platform.LocalConfiguration.current
    // Keep the 48 dp minimum even when the user asks for smaller text. Larger scales grow the targets as well.
    val shortEdge = minOf(config.screenWidthDp, config.screenHeightDp)
    val density = remember(system, prefs.scale, shortEdge) {
        val chrome = prefs.scale.coerceIn(1f, (shortEdge / 320f).coerceAtLeast(1f))
        Density(system.density * chrome, system.fontScale * prefs.scale / chrome)
    }
    // The core publishes catalogue IDs, not Android regional tags such as en-US. Empty is the safe startup fallback.
    CompositionLocalProvider(
        LocalPreferences provides prefs, LocalDensity provides density,
        LocalLanguage provides prefs.locale,
    ) {
        StykTheme(dark = dark, dim = prefs.dim) {
            ProvideHaptics(enabled = { prefs.haptics }) {
                when (val current = state) {
                    CoreState.Starting -> Box(Modifier.fillMaxSize().background(StykTheme.colors.field))
                    is CoreState.Failed -> Box(Modifier.fillMaxSize().background(StykTheme.colors.field).padding(24.dp), contentAlignment = Alignment.Center) {
                        // The catalogue lives in the library that failed to load, so this one text cannot come from it.
                        Text(current.message, style = StykType.body, color = StykTheme.colors.text1)
                    }
                    is CoreState.Ready -> AppScreens(current.core, prefs.leftHand)
                }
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
                val home by remember(core) { derivedStateOf(structuralEqualityPolicy()) { core.home.value.shown || core.documents.value.active == 0L } }
                // Only one root owns the window at a time. AnimatedContent used to retain the departing
                // editor and its SurfaceView while Home took over. Rapid Close → Home → Open could corrupt
                // the outgoing transition's slots in the middle of a measure. Fade a drawing layer instead:
                // no second root, no stale accessibility nodes or competing pointer handlers.
                val curtain = remember(core) { Animatable(0f) }
                var previous by remember(core) { mutableStateOf(home) }
                LaunchedEffect(home, core) {
                    if (previous != home) {
                        previous = home
                        curtain.snapTo(0.38f)
                        curtain.animateTo(0f, tween(StykMotion.EXIT))
                    }
                }
                val field = StykTheme.colors.field
                Box(Modifier.fillMaxSize().drawWithContent {
                    drawContent()
                    if (curtain.value > 0f) drawRect(field, alpha = curtain.value)
                }) {
                    if (home) HomeScreen() else Editor()
                }
            }
            SystemPickers()
        }
    }
}
