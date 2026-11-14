package com.stykanimate.app.core

import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.structuralEqualityPolicy
import com.stykanimate.engine.StykText
import com.stykanimate.engine.generated.CommandState

/** The connection every screen reads and sends through. Provided once, by the app's root (or a test's harness). */
val LocalCore = staticCompositionLocalOf<CoreConnection> { error("no CoreConnection provided: wrap the screen in AppRoot or the test harness") }

/**
 * The registry's command [id] as state that changes only when this command's label, icon, enabled state or toggle state
 * changes: a button reads it and recomposes for nothing else.
 */
@Composable
fun rememberCommand(id: String): State<CommandState> {
    val core = LocalCore.current
    return remember(core, id) { derivedStateOf(structuralEqualityPolicy()) { core.command(id) } }
}

/**
 * The language of the interface's own texts, a catalogue locale ("en", "it"), or empty for the system's. Facts arrive in
 * it already; [text] uses it for the texts a screen asks for by key.
 */
val LocalLanguage = staticCompositionLocalOf { "" }

/**
 * A text of the core's catalogue by its key (docs/LOCALIZATION.md): headings, hints and empty states that are the
 * interface's own. Never write interface text in Kotlin: add the key to the catalogue. Placeholders `{name}` are filled
 * from [args]; a number chooses the plural form.
 */
@Composable
fun text(key: String, vararg args: Pair<String, Any>): String {
    val language = LocalLanguage.current
    return remember(key, language, *args) { StykText.get(key, language, args.toMap()) }
}
