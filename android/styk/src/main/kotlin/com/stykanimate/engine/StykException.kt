package com.stykanimate.engine

/** An error the engine or the library reported: a file it cannot read, a closed object, nothing able to draw. */
open class StykException(message: String) : RuntimeException(message)

/**
 * A panic inside the library: a bug. Its message says what and where. The object it happened in (a document, a stage) answers
 * every later call with it; open a new one.
 */
class StykPanicException(message: String) : StykException(message)
