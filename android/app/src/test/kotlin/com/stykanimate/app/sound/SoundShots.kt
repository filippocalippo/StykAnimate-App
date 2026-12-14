package com.stykanimate.app.sound

import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.shell.Editor
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.Overlay
import com.stykanimate.app.shell.WindowLayout
import com.stykanimate.app.testing.*
import com.stykanimate.engine.generated.answerDialog
import com.stykanimate.engine.generated.soundWindow
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class SoundShots {
    @get:Rule val paparazzi = shots()
    @get:Rule val folder = TemporaryFolder()

    @Test fun mixerRendersTheActualRecordingAtEveryBreakpoint() {
        val path = toneSample(folder)
        TestCore.startDisk(folder.newFolder("mixer")).use { core ->
            core.openSample()
            fun shot(size: ShotSize, dark: Boolean) {
                core.send { soundWindow(0, 6, 0, 6) }
                core.testing.await { it.sound.ready && it.sound.clips.singleOrNull()?.peaks?.isNotEmpty() == true }
                paparazzi.shoot("sound-mixer", size, dark, core) {
                    BoxWithConstraints(Modifier.fillMaxSize()) {
                        val layout = WindowLayout.of(maxWidth, maxHeight)
                        CompositionLocalProvider(LocalCore provides core, LocalWindowLayout provides layout) {
                            Editor { show(Overlay.Sheet(SOUND, "mix")) }
                        }
                    }
                }
            }
            core.send { soundWindow(0, 6, 0, 6) }
            val model = core.testing.await { it.sound.ready }.sound
            core.mix(model, 0)
            val dialog = core.testing.await { it.dialogs.dialogs.isNotEmpty() }.dialogs.dialogs.single()
            core.send { answerDialog(dialog.id, path, "", "", false) }
            core.testing.await { it.sound.clips.singleOrNull()?.peaks?.isNotEmpty() == true }
            core.seek(6.0)
            core.testing.await { it.sound.ready && it.playhead.tick == 6.0 }
            shot(ShotSize.PHONE, false)
            shot(ShotSize.PHONE_SIDE, true)
            shot(ShotSize.TABLET, true)
        }
    }
}
