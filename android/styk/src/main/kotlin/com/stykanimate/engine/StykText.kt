package com.stykanimate.engine

/**
 * The core's catalogue of interface texts (docs/ANDROID.md, "Texts and icons"): the same keys and translations as the
 * desktop app's, with its plural rules and number formatting. Labels in the facts arrive translated already; a screen asks
 * here for a text of its own (a heading, a hint, an empty state) by its key. Any thread; microseconds (the catalogue is in
 * the library; a thread keeps the last language it asked for ready).
 *
 * A text the interface needs that the catalogue lacks is added to the catalogue (`engine/crates/styk-core/messages/en.json`
 * and the translations under `locales/`, docs/LOCALIZATION.md), never written in Kotlin: one catalogue for every front end.
 */
object StykText {
    /**
     * The text of [key] in [locale] ("en", "it", "pt-BR"; empty for English), its `{name}` placeholders filled from
     * [args] (a number chooses the plural form where the text has one). A key the catalogue lacks comes back as the key.
     */
    @JvmStatic
    @JvmOverloads
    fun get(key: String, locale: String = "", args: Map<String, Any> = emptyMap()): String {
        if (args.isEmpty()) return NativeBridge.textGet(locale, key, null, null)
        val names = args.keys.toTypedArray()
        val values = Array(names.size) { args.getValue(names[it]).toString() }
        return NativeBridge.textGet(locale, key, names, values)
    }
}

/**
 * The design system's icons (docs/ANDROID.md, "Texts and icons"): the desktop's glyphs, by the same names and aliases the
 * facts carry (`CommandState.icon`), as Android vector drawables that `cargo xtask android generate` writes from
 * `styk-design`'s icon table into this library's resources (`res/drawable/styk_icon_<name>.xml`), so the app draws the same
 * glyphs as the desktop. Each is drawn in black on a 24-unit grid: tint it. A vector drawable has no dashes: the five dashed
 * glyphs (the Build tools' joint and split marks, the selection outlines, the tween) are drawn solid.
 */
object StykIcons {
    /** The drawable resource of [name] (a glyph's name or alias); an unknown name gives the `file` glyph, as on the desktop. */
    @JvmStatic
    fun drawable(name: String): Int = com.stykanimate.engine.generated.Icons.drawable(name)

    /** Every glyph's name. */
    @JvmStatic
    val names: List<String> get() = com.stykanimate.engine.generated.Icons.NAMES
}

/** The listener the library calls on the core's thread (`onFacts`, `onStageEvent`), passed on to the app's. */
internal class NativeCoreListener(private val listener: StykCore.Listener?) : StageListener {
    /** Set once the core exists: a publish before it is the app's listener's alone. */
    @Volatile
    var core: StykCore? = null

    fun onFacts(serial: Long, playing: Boolean) {
        val core = core
        if (core != null) core.published(serial, playing, listener) else listener?.onFacts(serial)
    }

    override fun onStageEvent(kind: Int, message: String) {
        listener?.onStageEvent(StageEvent.fromNative(kind, message))
    }
}
