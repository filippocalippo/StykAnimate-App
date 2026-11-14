package com.stykanimate.app.design

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import com.stykanimate.engine.StykIcons

/**
 * A glyph of the design system (`styk-design`'s icon table, the desktop's own icons) by the name a command's `icon` carries
 * or a name of that table ("undo", "play", "layers"). Drawn in [tint] on a 24-unit grid at [size].
 *
 * [contentDescription] is what a screen reader says; leave it null when the control around the icon already says it (a
 * button labelled by its command), so it is not said twice.
 */
@Composable
fun StykIcon(name: String, modifier: Modifier = Modifier, tint: Color = StykTheme.colors.text2, size: Dp = StykSize.icon, contentDescription: String? = null) {
    val resource = remember(name) { iconResource(name) }
    if (resource != null) {
        Icon(painterResource(resource), contentDescription, modifier.size(size), tint)
    } else {
        // The library's drawables are not generated yet: keep the glyph's place so layouts do not move when they are.
        Box(modifier.size(size).semantics { if (contentDescription != null) this.contentDescription = contentDescription })
    }
}

/** The drawable of a glyph, or null while `StykIcons` cannot give one (docs/ANDROID-INTERFACE.md, "Icons"). */
private fun iconResource(name: String): Int? = if (name.isEmpty()) null else try {
    StykIcons.drawable(name)
} catch (_: RuntimeException) {
    null
}
