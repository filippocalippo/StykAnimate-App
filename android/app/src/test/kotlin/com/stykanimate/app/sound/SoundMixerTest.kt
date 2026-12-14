package com.stykanimate.app.sound

import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.openSample
import com.stykanimate.engine.generated.Sound
import com.stykanimate.engine.generated.answerDialog
import com.stykanimate.engine.generated.soundWindow
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.PI
import kotlin.math.sin
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

internal fun toneSample(folder: TemporaryFolder): String {
    val n = 12_000
    val b = ByteBuffer.allocate(44 + n * 2).order(ByteOrder.LITTLE_ENDIAN)
    b.put("RIFF".toByteArray()).putInt(36 + n * 2).put("WAVEfmt ".toByteArray()).putInt(16)
        .putShort(1).putShort(1).putInt(24_000).putInt(48_000).putShort(2).putShort(16)
        .put("data".toByteArray()).putInt(n * 2)
    repeat(n) { b.putShort((sin(2 * PI * 440 * it / 24_000) * 16_000).toInt().toShort()) }
    return folder.newFile("a pulse.wav").apply { writeBytes(b.array()) }.absolutePath
}

class SoundMixerTest {
    @get:Rule val folder = TemporaryFolder()

    private fun CoreConnection.waitFor(check: (Sound) -> Boolean): Sound =
        testing.await(5_000) { it.sound.open && it.sound.ready && check(it.sound) }.sound

    private fun CoreConnection.openMixer(): Sound {
        openSample()
        send { soundWindow(0, 6, 0, 6) }
        return waitFor { it.trackCount == 0 }
    }

    @Test fun mixerIsPagedAndRejectsStaleGesturesWithoutMutatingAnotherTrack() {
        TestCore.start().use { core ->
            var model = core.openMixer()
            repeat(8) { i ->
                core.mix(model, 1)
                model = core.waitFor { it.trackCount == i + 1 }
            }
            assertEquals(6, model.tracks.size)
            core.send { soundWindow(6, 6, 0, 6) }
            val page = core.waitFor { it.trackStart == 6 }
            assertEquals(2, page.tracks.size)
            val chosen = page.tracks.last().id
            core.mix(page, 3, chosen, label = "  Foley  ")
            val renamed = core.waitFor { it.tracks.lastOrNull()?.name == "Foley" }
            core.mix(page, 7, chosen) // stale destructive confirmation
            core.mix(renamed, 5, chosen, amount = 1.0)
            model = core.waitFor { it.tracks.lastOrNull()?.muted == true }
            assertEquals(8, model.trackCount)
            core.mix(model, 6, chosen, amount = 1.0)
            model = core.waitFor { it.tracks.lastOrNull()?.solo == true }
            core.mix(model, 4, chosen, amount = 1.45)
            model = core.waitFor { it.tracks.lastOrNull()?.gain == 1.45 }
            core.run("undo")
            core.waitFor { it.tracks.lastOrNull()?.gain == 1.0 }
            core.send { soundWindow(0, 0, 0, 0) }
            val hidden = core.testing.await { !it.sound.open }.sound
            assertEquals(0, hidden.trackCount)
            assertTrue(hidden.tracks.isEmpty() && hidden.clips.isEmpty())
        }
    }

    @Test fun wavPickerStaysAtRequestedTimeAndClipEditsHaveRealWaveformsAndUndo() {
        val path = toneSample(folder)
        TestCore.startDisk(folder.newFolder("mixer")).use { core ->
            core.openMixer()
            core.seek(2.0)
            val model = core.testing.await { it.playhead.tick == 2.0 && it.sound.ready && !it.playhead.pending }.sound
            core.mix(model, 0)
            val chooser = core.testing.await { it.dialogs.dialogs.isNotEmpty() }.dialogs.dialogs.single()
            assertFalse(chooser.save)
            core.seek(6.0)
            core.testing.await { it.playhead.tick == 6.0 && !it.playhead.pending }
            core.send { answerDialog(chooser.id, path, "", "", false) }
            var audio = core.waitFor { it.clips.singleOrNull()?.peaks?.isNotEmpty() == true }
            val clip = audio.clips.single()
            assertTrue(clip.peaks.size <= 96 && clip.peaks.any { it.level > 0 })
            assertEquals(2.0 / 24.0, clip.start, .001)
            assertEquals(.5, clip.duration, .001)
            core.mix(audio, 9, clip = clip.id, amount = .75)
            audio = core.waitFor { it.clips.singleOrNull()?.gain == .75 }
            core.mix(audio, 10, clip = clip.id)
            audio = core.waitFor { it.clipCount == 2 }
            assertEquals(.5, audio.clips.sumOf { it.duration }, .001)
            core.run("undo")
            audio = core.waitFor { it.clipCount == 1 }
            core.mix(audio, 11, clip = audio.clips.single().id)
            audio = core.waitFor { it.clipCount == 2 }
            core.mix(audio, 8, clip = audio.clips.last().id, amount = 1.25)
            audio = core.waitFor { it.end >= 1.749 }
            core.mix(audio, 13)
            core.testing.await { it.playhead.total >= 42 }
            core.mix(core.waitFor { it.clipCount == 2 }, 12, clip = clip.id)
            core.waitFor { it.clipCount == 1 }
        }
    }

    @Test fun cancelledOrSupersededPickerCannotChangeTheActiveProject() {
        val path = toneSample(folder)
        TestCore.startDisk(folder.newFolder("switch")).use { core ->
            val owner = core.openMixer()
            core.mix(owner, 0)
            val first = core.testing.await { it.dialogs.dialogs.isNotEmpty() }.dialogs.dialogs.single()
            core.dismissDialog(first.id)
            core.testing.await { it.dialogs.dialogs.isEmpty() && !it.sound.importing }
            core.mix(owner, 0)
            val choice = core.testing.await { it.dialogs.dialogs.isNotEmpty() }.dialogs.dialogs.single()
            val copy = TestCore.sample.copyTo(folder.newFile("second.json"), overwrite = true)
            core.open(copy)
            val next = core.waitFor { it.document != owner.document && it.document != 0L }
            core.send { answerDialog(choice.id, path, "", "", false) }
            val idle = core.testing.await { it.dialogs.dialogs.isEmpty() && it.sound.ready }
            assertEquals(next.document, idle.sound.document)
            assertFalse(idle.sound.importing)
            assertEquals(0, idle.sound.trackCount)
            core.mix(idle.sound, 1)
            assertEquals(0, core.waitFor { it.trackCount == 1 }.clipCount)
        }
    }

    @Test fun exactTimingAndPercentageLabelsStayCompact() {
        assertEquals("0", seconds(0.0))
        assertEquals("1.5", seconds(1.5))
        assertEquals("0.042", seconds(1.0 / 24.0))
        assertEquals("125%", percent(1.25))
    }
}
