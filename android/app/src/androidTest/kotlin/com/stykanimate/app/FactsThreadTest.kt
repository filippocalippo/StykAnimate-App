package com.stykanimate.app

import android.os.Looper
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.stykanimate.app.panels.closeTestSample
import com.stykanimate.app.panels.openTestSample
import java.util.Collections
import java.util.IdentityHashMap
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Check the actual state backing the editor, not just which thread completed a future. */
@RunWith(AndroidJUnit4::class)
class FactsThreadTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    @Test
    fun editorWritesAreOnTheWindowThreadEvenThoughRustFactsAreDecodedOffIt() {
        val core = rule.homeCore()
        val watched = Collections.newSetFromMap(IdentityHashMap<Any, Boolean>())
        Snapshot.observe(readObserver = { watched.add(it) }) {
            core.documents.value
            core.stage.value
            core.playhead.value
            core.home.value
        }
        val count = AtomicInteger()
        val wrong = AtomicReference<String?>(null)
        val registration = Snapshot.registerApplyObserver { changes, _ ->
            if (changes.any { it in watched }) {
                count.incrementAndGet()
                if (Looper.myLooper() != Looper.getMainLooper()) wrong.compareAndSet(null, Thread.currentThread().name)
            }
        }
        try {
            rule.openTestSample()
            rule.closeTestSample(core)
        } finally { registration.dispose() }
        assertTrue("Must see real editor snapshots", count.get() > 0)
        assertNull("Only the UI dispatcher may publish editor sections", wrong.get())
    }
}
