package com.stykanimate.shell

import android.content.Intent
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.stykanimate.engine.ExportService
import org.junit.After
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The service that keeps a long export alive: it comes to the foreground, shows progress, calls the interface's cancel from
 * its notification, and goes. Android starts such a service only for an app in the foreground; the test asks the shell's
 * permission to start it from the background (the test host shows no activity), and is skipped, saying so, without it.
 * Needs no engine. A notification of the test host is shown on the phone for under a second.
 */
@RunWith(AndroidJUnit4::class)
class ExportServiceTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext

    private fun waitFor(what: String, until: () -> Boolean) {
        val deadline = System.nanoTime() + 5_000_000_000
        while (!until()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(20)
        }
    }

    @After
    fun stop() {
        ExportService.onCancel = null
        ExportService.stop(context)
        instrumentation.uiAutomation.dropShellPermissionIdentity()
    }

    @Test
    fun theServiceComesToTheForegroundAndItsCancelReachesTheInterface() {
        instrumentation.uiAutomation.adoptShellPermissionIdentity("android.permission.START_FOREGROUND_SERVICES_FROM_BACKGROUND")
        var cancelled = false
        ExportService.onCancel = { cancelled = true }
        val started = ExportService.start(context, ExportService.Notice("Exports", "Exporting Kick combo.mp4", "Cancel"))
        assumeTrue("Android refused to start the service from the background here", started)
        waitFor("the service in the foreground") { ExportService.running }
        ExportService.progress(context, 0.5f)
        context.startService(Intent(context, ExportService::class.java).setAction(ExportService.ACTION_CANCEL))
        waitFor("the cancel") { cancelled }
        waitFor("the service to end") { !ExportService.running }
        assertTrue(cancelled)
        assertFalse(ExportService.running)
    }
}
