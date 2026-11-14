package com.stykanimate.app.export

import androidx.compose.runtime.Composable
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.IconButton
import com.stykanimate.app.design.WordButton

/**
 * Share: the export of the project in front (the registry's `export`; hold it for the formats, the Export task's). The
 * core runs the export as a job with its progress in the `jobs` facts and asks where to save through the `dialogs` facts.
 */
@Composable
fun ShareButton(words: Boolean = false) {
    val core = LocalCore.current
    val label = text("native.phone.share")
    if (words) WordButton(label, onClick = { core.run("export") }, icon = "export", ink = true)
    else IconButton("export", label, onClick = { core.run("export") })
}
