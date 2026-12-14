package com.stykanimate.app.panels

import android.graphics.Bitmap
import androidx.compose.runtime.*
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import com.stykanimate.app.core.LocalCore
import com.stykanimate.engine.StykException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/** Validate a whole picture before bitmap allocation. A stale/nonexistent id means no picture, never a previous one. */
internal fun validPicture(words: IntArray): Boolean {
    if (words.size < 3 || words[0] !in 1..512 || words[1] !in 1..512) return false
    return words.size == 2 + words[0] * words[1]
}

/**
 * The worker publishes a token once, not the pixels every time the stage moves. Key the state itself so switching
 * documents, gallery pages or masks cannot briefly reuse an older picture. Android color conversion also stays off UI.
 */
@Composable
internal fun workerPicture(kind: Int, token: Long): ImageBitmap? {
    if (token <= 0L) return null
    val core = LocalCore.current
    return key(core, kind, token) {
        val picture by produceState<ImageBitmap?>(null) {
            value = withContext(Dispatchers.Default) {
                try {
                    // try_current() can miss while Rust exchanges snapshots; it never blocks the drawing thread.
                    repeat(3) { attempt ->
                        val words = core.preview(kind, token)
                        if (words != null) {
                            if (!validPicture(words)) return@withContext null
                            return@withContext Bitmap.createBitmap(
                                words, 2, words[0], words[0], words[1], Bitmap.Config.ARGB_8888,
                            ).asImageBitmap()
                        }
                        if (attempt != 2) delay(12)
                    }
                    null
                } catch (_: StykException) {
                    // Teardown can race a gallery read. The bitmap is optional; the core already owns any notice.
                    null
                }
            }
        }
        picture
    }
}
