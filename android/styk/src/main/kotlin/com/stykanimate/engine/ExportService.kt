package com.stykanimate.engine

import android.app.ForegroundServiceStartNotAllowedException
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder

/**
 * Keeps the app's process running while an export runs, also when the person switches to another app: a foreground service
 * with a progress notification and a Cancel action. The export itself runs on the core's worker in the same process; this
 * service runs nothing, it only tells Android the process is doing work the person asked for.
 *
 * What the interface does: [start] when an export begins (while the app is in the foreground: Android 12 and later refuse a
 * start from the background, and [start] then answers false and the export runs unprotected), [progress] as it advances,
 * [stop] when it ends however it ends, and set [onCancel] to send the core its cancel command (the notification's Cancel and
 * Android's own time limit for such work call it). The texts are the interface's, in the person's language.
 */
class ExportService : Service() {
    /** The notification's texts, from the interface. */
    data class Notice(val channel: String, val title: String, val cancel: String)

    companion object {
        private const val CHANNEL_ID = "styk-export"
        private const val NOTIFICATION_ID = 0x5717
        private const val ACTION_START = "com.stykanimate.engine.export.START"
        /** The notification's Cancel: an intent to this service with this action calls [onCancel] and stops it. */
        const val ACTION_CANCEL = "com.stykanimate.engine.export.CANCEL"
        private const val EXTRA_CHANNEL = "channel"
        private const val EXTRA_TITLE = "title"
        private const val EXTRA_CANCEL = "cancel"

        /** Called when the person cancels from the notification or Android ends the service's time; set by the interface. */
        @Volatile
        var onCancel: (() -> Unit)? = null

        /** Whether the service is in the foreground now. */
        @Volatile
        var running: Boolean = false
            private set

        @Volatile
        private var notice: Notice? = null

        /** Starts the service in the foreground; false when Android refuses (the app is not in the foreground). */
        fun start(context: Context, notice: Notice): Boolean {
            this.notice = notice
            val intent = Intent(context, ExportService::class.java).setAction(ACTION_START)
                .putExtra(EXTRA_CHANNEL, notice.channel).putExtra(EXTRA_TITLE, notice.title).putExtra(EXTRA_CANCEL, notice.cancel)
            return try {
                context.startForegroundService(intent)
                true
            } catch (refused: IllegalStateException) {
                // ForegroundServiceStartNotAllowedException (Android 12 and later) is one.
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && refused !is ForegroundServiceStartNotAllowedException) throw refused
                false
            }
        }

        /** Shows how far the export is, 0 to 1 (null: not known). Does nothing when the service is not running. */
        fun progress(context: Context, fraction: Float?) {
            val shown = notice ?: return
            if (!running) return
            context.getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, notification(context, shown, fraction))
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, ExportService::class.java))
        }

        private fun notification(context: Context, notice: Notice, fraction: Float?): Notification {
            val cancel = PendingIntent.getService(context, 0, Intent(context, ExportService::class.java).setAction(ACTION_CANCEL), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
            return Notification.Builder(context, CHANNEL_ID)
                .setSmallIcon(android.R.drawable.stat_sys_upload)
                .setContentTitle(notice.title)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setProgress(1000, ((fraction ?: 0f).coerceIn(0f, 1f) * 1000).toInt(), fraction == null)
                .addAction(Notification.Action.Builder(null, notice.cancel, cancel).build())
                .build()
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_CANCEL) {
            onCancel?.invoke()
            stopSelf()
            return START_NOT_STICKY
        }
        val shown = Notice(
            intent?.getStringExtra(EXTRA_CHANNEL) ?: notice?.channel ?: "",
            intent?.getStringExtra(EXTRA_TITLE) ?: notice?.title ?: "",
            intent?.getStringExtra(EXTRA_CANCEL) ?: notice?.cancel ?: "",
        )
        notice = shown
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(NotificationChannel(CHANNEL_ID, shown.channel, NotificationManager.IMPORTANCE_LOW))
        val notification = notification(this, shown, null)
        when {
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM -> startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROCESSING)
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q -> startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
            else -> startForeground(NOTIFICATION_ID, notification)
        }
        running = true
        return START_NOT_STICKY
    }

    /** Android's limit for this kind of work (six hours a day on Android 15) is reached: the export is cancelled. */
    override fun onTimeout(startId: Int, foregroundServiceType: Int) {
        onCancel?.invoke()
        stopSelf()
    }

    override fun onDestroy() {
        running = false
        stopForeground(STOP_FOREGROUND_REMOVE)
        super.onDestroy()
    }
}
