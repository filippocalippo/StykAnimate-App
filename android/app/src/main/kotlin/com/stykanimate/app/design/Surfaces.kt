package com.stykanimate.app.design

import androidx.compose.foundation.border
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.unit.dp

/**
 * What floats over the stage or the timeline (the pill, a menu, a sheet, a message): the mockup's `--elev`, a hairline ring
 * and a soft shadow, in both themes.
 */
@Composable
fun Modifier.elevated(shape: Shape): Modifier {
    val colors = StykTheme.colors
    return this
        .shadow(12.dp, shape, clip = false, ambientColor = colors.shadow, spotColor = colors.shadow)
        .border(1.dp, colors.ring, shape)
}

/** What rests on the field (a card on Home, the continue card): the mockup's `--lift`. */
@Composable
fun Modifier.lifted(shape: Shape): Modifier {
    val colors = StykTheme.colors
    return this
        .shadow(1.dp, shape, clip = false, ambientColor = colors.shadow, spotColor = colors.shadow)
        .border(1.dp, colors.ring, shape)
}
