package com.stykanimate.engine

import com.stykanimate.engine.generated.Facts
import com.stykanimate.engine.generated.FactsDecoder
import com.stykanimate.engine.generated.Wire
import com.stykanimate.engine.generated.timelineWindow
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.BeforeClass
import org.junit.Test
import java.io.File
import java.nio.file.Files
import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/**
 * What the interface's main thread spends on the core per frame (docs/ANDROID.md, "The Kotlin API"): sending the frame's
 * message, then reading the facts once the core has answered, during a timeline scrub and a drag on the stage, on the
 * performance system's small, large and stress scenes (`perf/workloads.mjs`: 240, 30,000 and 200,000 segments a frame).
 * The time the core's thread works is not the main thread's and is not counted; the bytes that crossed are.
 *
 * The budget is the phone's (docs/ANDROID.md): 0.5 ms at the 95th percentile per frame, whatever the document. Here, on a
 * computer, the test states what must hold everywhere: what crosses does not grow with the document.
 */
class CoreCostTest {
    companion object {
        private val library = System.getProperty("styk.jvmLibrary")?.let(::File)
        private val documents = System.getProperty("styk.testDocuments")?.let(::File)

        @BeforeClass
        @JvmStatic
        fun desktopLibrary() {
            assumeTrue("the library for this computer is not built (npm run android:jvm makes $library)", library?.isFile == true)
            assumeTrue("the measurement's documents are not generated (npm run android:jvm makes them in $documents)", documents?.resolve("workload-small.json")?.isFile == true)
            Threads.isMainThread = { false }
        }

        private const val FRAMES = 60
    }

    /** The core's answers, as its listener hears them. */
    private class Answers : StykCore.Listener {
        val lock = ReentrantLock()
        val changed = lock.newCondition()
        var serial = 0L

        override fun onFacts(serial: Long) = lock.withLock {
            this.serial = serial
            changed.signalAll()
        }

        /** Waits (not the main thread's time) until a snapshot after [after] is published, or [millis] pass. */
        fun after(after: Long, millis: Long) = lock.withLock {
            var left = TimeUnit.MILLISECONDS.toNanos(millis)
            while (serial <= after && left > 0) left = changed.awaitNanos(left)
        }
    }

    private class Cost(val name: String) {
        val micros = mutableListOf<Long>()
        val bytes = mutableListOf<Int>()
        var oversizedScrub = ""

        fun percentile(values: List<Long>, p: Double) = values.sorted()[((values.size - 1) * p).toInt()]

        override fun toString(): String {
            val sizes = bytes.map { it.toLong() }
            return "$name: ${micros.size} frames; main thread per frame median ${percentile(micros, 0.5)} µs, 95th ${percentile(micros, 0.95)} µs, " +
                "worst ${micros.max()} µs; crossed per frame median ${percentile(sizes, 0.5)} bytes, worst ${sizes.max()}"
        }
    }

    /**
     * Runs [frames] frames: [step] sends the frame's message (main thread), then the facts are read once each time the core
     * publishes, until [done] says the answer arrived (main thread); waiting in between is not counted.
     */
    private fun measure(core: StykCore, answers: Answers, name: String, frames: Int, step: (Int) -> Unit, done: (Facts, Int) -> Boolean): Cost {
        val cost = Cost(name)
        var shown = core.facts()
        for (frame in 0 until frames) {
            var nanos = 0L
            var crossed = 0
            var start = System.nanoTime()
            step(frame)
            nanos += System.nanoTime() - start
            val deadline = System.nanoTime() + 2_000_000_000L
            while (true) {
                answers.after(shown.serial, 50)
                start = System.nanoTime()
                val facts = core.facts()
                nanos += System.nanoTime() - start
                for (index in 0 until Wire.SECTION_COUNT) {
                    if (facts.revision(index) != shown.revision(index)) crossed += facts.buffer(index).limit()
                }
                // Keep one actionable trace for byte-budget regressions outside the timed span.
                if (crossed >= 1_024 && name.endsWith("scrub") && cost.oversizedScrub.isEmpty()) {
                    val changed = (0 until Wire.SECTION_COUNT).filter { facts.revision(it) != shown.revision(it) }
                    val sizes = changed.joinToString { "$it:${facts.buffer(it).limit()}" }
                    val commands = shown.registry.commands.zip(facts.registry.commands).filter { (a, b) -> a != b }.map { it.first.id }
                    cost.oversizedScrub = "$name frame $frame sections $sizes; changes ${commands.take(12)}, pending ${shown.playhead.pending} -> ${facts.playhead.pending}"
                }
                shown = facts
                if (done(facts, frame) || System.nanoTime() > deadline) break
            }
            cost.micros += nanos / 1000
            cost.bytes += crossed
        }
        return cost
    }

    private fun scene(id: String): List<Cost> {
        val answers = Answers()
        val folder = Files.createTempDirectory("styk-core-cost").toFile().apply { deleteOnExit() }
        StykCore.start(StykCore.Config(folder, StykCore.Platform.TEST, listOf(Backend.CPU)), answers).use { core ->
            // A phone's stage: 1080 × 2340 pixels at 2.75 pixels a point.
            core.testing.attach(1080, 2340, 2.75f)
            core.device(true, 1080 / 2.75f, 2340 / 2.75f)
            core.open(documents!!.resolve("workload-$id.json"))
            val opened = core.testing.awaitFacts(120_000) { it.documents.projects.size == 1 && it.playhead.total > 0 && !it.playhead.pending }
            core.setTimelineWindow(0, 12, 0, 48)
            core.testing.awaitFacts { it.timeline.frames == 48 }
            val total = opened.playhead.total
            val scrub = measure(core, answers, "$id scrub", FRAMES, { frame -> core.seek(((frame + 1) % total).toDouble()) }) { facts, frame ->
                facts.playhead.tick == ((frame + 1) % total).toDouble()
            }
            // A finger down in the middle of the stage, moved a little each frame: it moves whatever it landed on.
            val (x, y) = 1080 / 2.75f / 2 to 2340 / 2.75f / 2
            core.pointer(1, PointerPhase.DOWN, PointerKind.FINGER, x, y, 0)
            val drag = measure(core, answers, "$id drag", FRAMES, { frame ->
                core.pointer(1, PointerPhase.MOVE, PointerKind.FINGER, x + 15 + frame * 2, y + frame, 16L * (frame + 1))
            }) { _, _ -> true } // each move: the core's next answer, or 50 ms without one
            core.pointer(1, PointerPhase.UP, PointerKind.FINGER, x + 15 + FRAMES * 2, y + FRAMES, 16L * (FRAMES + 2))
            val edited = runCatching { core.testing.awaitFacts(5_000) { it.documents.projects.single().unsaved } }.isSuccess
            // The floor: a read with nothing new, and a send, many times over (the JIT warm).
            repeat(2_000) { core.facts() }
            var start = System.nanoTime()
            repeat(10_000) { core.facts() }
            val read = (System.nanoTime() - start) / 10_000
            start = System.nanoTime()
            repeat(10_000) { core.send { this.timelineWindow(0, 12, 0, 48) } }
            val sent = (System.nanoTime() - start) / 10_000
            // Each section's decoding alone, warm: what one frame costs for the sections that changed in it.
            val now = core.facts()
            val names = listOf("registry" to 1, "documents" to 2, "playhead" to 3, "selection" to 4, "timeline" to 5, "notices" to 6, "jobs" to 8, "stage" to 9)
            val decoded = names.joinToString(", ") { (name, index) ->
                val buffer = now.buffer(index)
                val bytes = ByteArray(buffer.limit()).also { buffer.get(it) }
                val changed = arrayOfNulls<ByteArray>(Wire.SECTION_COUNT).also { it[index] = bytes }
                val decoder = FactsDecoder()
                val revisions = LongArray(Wire.SECTION_COUNT)
                repeat(300) { decoder.update(1, revisions, changed) }
                val begin = System.nanoTime()
                repeat(2_000) { decoder.update(1, revisions, changed) }
                "$name ${bytes.size} bytes ${"%.1f".format((System.nanoTime() - begin) / 2_000 / 1000.0)} µs"
            }
            println("core cost: $id: decoding, warm: $decoded")
            println("core cost: $id: a read with nothing new $read ns, a send $sent ns")
            println("core cost: ${opened.playhead.total} frames, the drag ${if (edited) "moved something" else "moved nothing (it landed on no figure)"}")
            return listOf(scrub, drag)
        }
    }

    @Test
    fun theMainThreadsCostPerFrameDoesNotGrowWithTheDocument() {
        val small = scene("small")
        val large = scene("large")
        val stress = if (documents!!.resolve("workload-stress.json").isFile) scene("stress") else emptyList()
        for (cost in small + large + stress) {
            println("core cost: $cost")
            if (cost.oversizedScrub.isNotEmpty()) println(cost.oversizedScrub)
        }
        val crossed = { costs: List<Cost> -> costs.first().bytes.sorted()[costs.first().bytes.size / 2] }
        // A scrub crosses the playhead and what the stage says of its picture: the same bytes whatever the document.
        assertTrue("a scrub of the large scene crosses ${crossed(large)} bytes a frame, the small one ${crossed(small)}", crossed(large) <= 2 * crossed(small) + 256)
        if (stress.isNotEmpty()) assertTrue("the stress scene crosses ${crossed(stress)} bytes a frame", crossed(stress) <= 2 * crossed(small) + 256)
    }
}
