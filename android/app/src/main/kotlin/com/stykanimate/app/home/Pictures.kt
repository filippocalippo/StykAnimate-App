package com.stykanimate.app.home

import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalInspectionMode
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.stykanimate.app.design.StykIcon
import com.stykanimate.app.design.StykTheme
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File

/**
 * The projects' pictures Home shows: PNGs the core keeps on the device's own storage (the `picture` of a card), decoded off
 * the main thread and kept for the process, at most 48 (a screen of cards and some scrolling either way). A picture that
 * changed comes with a new stamp and is read again.
 */
internal object PictureCache {
    private val decoded = LruCache<String, ImageBitmap>(48)

    /** The cache's key for a card's picture. */
    fun key(path: String, stamp: Long): String = "$path#$stamp"

    /** Keeps a picture made elsewhere (the screenshot tests, which cannot decode a file outside their renderer). */
    fun put(key: String, picture: ImageBitmap) {
        decoded.put(key, picture)
    }

    fun get(key: String): ImageBitmap? = decoded.get(key)

    suspend fun load(path: String, key: String): ImageBitmap? = withContext(Dispatchers.IO) { read(path, key) }

    /** Reads and keeps a picture on the calling thread: [load] off the main thread, or a preview's one frame. */
    fun read(path: String, key: String): ImageBitmap? = decoded.get(key) ?: runCatching {
        val file = File(path)
        if (!file.isFile) null else BitmapFactory.decodeFile(file.path)?.asImageBitmap()
    }.getOrNull()?.also { decoded.put(key, it) }
}

/**
 * A project's picture ([path] and [stamp] from its card), or its placeholder while there is none: the glyph of where it
 * came from on the card colour, or the warning of a missing file.
 */
@Composable
fun ProjectPicture(path: String, stamp: Long, modifier: Modifier = Modifier, glyph: String = "person", missing: Boolean = false, glyphSize: Dp = 28.dp, radius: Dp = 12.dp, preview: Int? = null) {
    val colors = StykTheme.colors
    val key = PictureCache.key(path, stamp)
    // A preview (the screenshot tests) draws its one frame at once: the picture is read before it.
    val first = if (path.isEmpty()) null else PictureCache.get(key) ?: if (LocalInspectionMode.current) PictureCache.read(path, key) else null
    // A card can keep its slot when its file or its latest revision changes. Never show an older project's image.
    val picture by androidx.compose.runtime.key(key) {
        produceState(first, key) {
            if (path.isNotEmpty() && value == null) value = PictureCache.load(path, key)
        }
    }
    Box(modifier.clip(RoundedCornerShape(radius)).background(if (missing) colors.well else colors.card), contentAlignment = Alignment.Center) {
        val shown = picture
        if (shown != null && !missing) Image(shown, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        else if (preview != null && !missing) Image(
            androidx.compose.ui.res.painterResource(preview), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop,
        )
        else StykIcon(if (missing) "warning" else glyph, tint = if (missing) colors.text3 else colors.accentLine, size = glyphSize)
    }
}

/** A canvas's shape as Start draws it (`.shape`): a rounded outline with the canvas's proportions, in the accent's line. */
@Composable
fun CanvasShape(width: Int, height: Int, modifier: Modifier = Modifier, box: Dp = 40.dp) {
    val line = StykTheme.colors.accentLine
    Canvas(modifier.padding(2.dp)) {
        val longest = maxOf(width, height).coerceAtLeast(1).toFloat()
        val w = box.toPx() * width / longest
        val h = box.toPx() * height / longest
        val stroke = 2.5.dp.toPx()
        drawRoundRect(line, Offset((size.width - w) / 2, (size.height - h) / 2), Size(w, h), CornerRadius(6.dp.toPx()), style = Stroke(stroke))
    }
}
