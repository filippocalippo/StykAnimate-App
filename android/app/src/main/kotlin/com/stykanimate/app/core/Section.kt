package com.stykanimate.app.core

import androidx.compose.runtime.MutableState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.State
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.referentialEqualityPolicy

/**
 * One section of the core's facts as Compose state (docs/ANDROID-INTERFACE.md, "The state rule"). Its [value] is the
 * generated, immutable value the binding decoded; it changes only when the section's revision changes, because the
 * binding hands back the very same object for a section that did not change and this state compares by reference.
 * A composable that reads [value] recomposes when this section changes and for nothing else.
 */
@Stable
class Section<T : Any> internal constructor(initial: T) : State<T> {
    private val state: MutableState<T> = mutableStateOf(initial, referentialEqualityPolicy())

    override val value: T get() = state.value

    /** Publishes a value the binding decoded; the same object as before changes nothing. Inside a mutable snapshot. */
    internal fun publish(next: T) {
        state.value = next
    }
}
