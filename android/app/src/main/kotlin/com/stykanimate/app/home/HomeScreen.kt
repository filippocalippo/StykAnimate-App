package com.stykanimate.app.home

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.IconButton
import com.stykanimate.app.design.StykIcon
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.lifted
import com.stykanimate.app.design.press
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

/** The sample project Home offers (the app's assets, `samples/`), until the Home task brings the real list. */
const val SAMPLE_ASSET = "samples/sample.json"

/**
 * Copies the sample into the app's own storage (once) and opens it there: the core opens files by their path. Off the main
 * thread: it reads and writes a file.
 */
suspend fun openSample(context: Context, core: CoreConnection) {
    val file = withContext(Dispatchers.IO) {
        File(context.filesDir, SAMPLE_ASSET).also { target ->
            if (!target.exists()) {
                target.parentFile?.mkdirs()
                context.assets.open(SAMPLE_ASSET).use { input -> target.outputStream().use(input::copyTo) }
            }
        }
    }
    core.open(file)
}

/**
 * Home (the mockup's `.home`): the brand, the sample to open, new animations and the projects. Round 3's full Home (the
 * Continue card, the project list, Learn) is the Home task's; this is its structure with one real tile, the sample.
 */
@Composable
fun HomeScreen() {
    val core = LocalCore.current
    val colors = StykTheme.colors
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    Box(Modifier.fillMaxSize().background(colors.field).windowInsetsPadding(WindowInsets.safeDrawing)) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
            Row(Modifier.fillMaxWidth().widthIn(max = 760.dp).height(64.dp), verticalAlignment = Alignment.CenterVertically) {
                StykIcon("person", tint = colors.accentText, size = 26.dp)
                Text(text("app.name"), style = StykType.screenTitle.copy(fontSize = StykType.screenTitle.fontSize * 1.1f), color = colors.text1, modifier = Modifier.padding(start = 8.dp).weight(1f))
                IconButton("settings", text("settings.title"), onClick = {})
            }
            Heading(text("native.phone.projects"))
            Column(
                Modifier.fillMaxWidth().lifted(RoundedCornerShape(20.dp)).clip(RoundedCornerShape(20.dp)).background(colors.surface).padding(4.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                ProjectTile(
                    name = text("native.phone.sampleName"),
                    detail = text("native.phone.sampleDetail"),
                    badge = text("native.phone.sample"),
                    onOpen = { scope.launch { openSample(context, core) } },
                )
            }
            Heading(text("menu.newAnimation"))
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                NewTile(text("native.phone.landscape"), "canvas-landscape", Modifier.weight(1f)) { core.newDocument() }
                NewTile(text("native.phone.openFile"), "import", Modifier.weight(1f)) { core.run("open") }
            }
            Spacer(Modifier.height(24.dp))
        }
    }
}

@Composable
private fun Heading(label: String) {
    Text(label, style = StykType.title.copy(fontSize = StykType.title.fontSize * 0.88f), color = StykTheme.colors.text2, modifier = Modifier.padding(start = 2.dp, top = 26.dp, bottom = 10.dp).semantics { heading() })
}

/** One project of the list (`.proj`): its picture, name, what it holds, and a badge. */
@Composable
private fun ProjectTile(name: String, detail: String, badge: String, onOpen: () -> Unit) {
    val colors = StykTheme.colors
    Row(
        Modifier.fillMaxWidth().heightIn(min = 64.dp).clip(RoundedCornerShape(16.dp)).press(onOpen, null, true, name).padding(start = 6.dp, end = 12.dp, top = 6.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Box(Modifier.size(96.dp, 54.dp).aspectRatio(16f / 9f).clip(RoundedCornerShape(10.dp)).background(colors.card), contentAlignment = Alignment.Center) {
            StykIcon("person", tint = colors.accent, size = 28.dp)
        }
        Column(Modifier.weight(1f)) {
            Text(name, style = StykType.title, color = colors.text1, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(detail, style = StykType.body.copy(fontSize = StykType.caption.fontSize * 1.06f), color = colors.text3, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Text(badge, style = StykType.caption, color = colors.text2, modifier = Modifier.clip(RoundedCornerShape(50)).background(colors.well).padding(horizontal = 12.dp, vertical = 6.dp))
    }
}

/** A tile of "New animation" (`.new-tile`). */
@Composable
private fun NewTile(label: String, icon: String, modifier: Modifier, onClick: () -> Unit) {
    val colors = StykTheme.colors
    Column(
        modifier.heightIn(min = 96.dp).lifted(RoundedCornerShape(18.dp)).clip(RoundedCornerShape(18.dp)).background(colors.surface).press(onClick, null, true, label),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(10.dp, Alignment.CenterVertically),
    ) {
        StykIcon(icon, tint = colors.accentLine, size = 30.dp)
        Text(label, style = StykType.caption.copy(fontWeight = androidx.compose.ui.text.font.FontWeight(600)), color = colors.text2)
    }
}
