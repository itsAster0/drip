package plugin.downloads_android

import android.R
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.text.format.Formatter

/** The notification of one download. Without the permission for them, Android shows none, and the download goes on. */
internal class News(private val context: Context, private val load: Load) {
    val id = Loads.FIRST + load.number
    private val all = context.getSystemService(NotificationManager::class.java)

    private fun new(icon: Int): Notification.Builder {
        // The user finds it under this name in the settings, and Android has no word for it in their language. Without a sound.
        val app = context.applicationInfo.loadLabel(context.packageManager)
        all.createNotificationChannel(NotificationChannel(CHANNEL, app, NotificationManager.IMPORTANCE_LOW))
        return Notification.Builder(context, CHANNEL).setSmallIcon(icon).setContentTitle(load.title)
    }

    fun loading(): Notification {
        val loaded = maxOf(load.shown, load.loaded)
        val size = load.size
        val cancel = PendingIntent.getBroadcast(context, id, Intent(context, Cancel::class.java).putExtra("load", load.number), FLAGS)
        val opens = context.packageManager.getLaunchIntentForPackage(context.packageName)?.let { PendingIntent.getActivity(context, id, it, FLAGS) }
        val far = Formatter.formatShortFileSize(context, loaded) + if (size == null) "" else " / ${Formatter.formatShortFileSize(context, size)}"
        val progress = if (size == null || size <= 0L) 0 else (loaded.toDouble() / size * 1000).toInt().coerceIn(0, 1000)
        return new(R.drawable.stat_sys_download).setOngoing(true).setContentText(if (loaded == 0L) null else far).setContentIntent(opens)
            .setProgress(1000, progress, size == null)
            // It goes when the phone ends the app in the middle.
            .setTimeoutAfter(load.limits.notice).setCategory(Notification.CATEGORY_PROGRESS)
            .addAction(Notification.Action.Builder(null, context.getString(R.string.cancel), cancel).build()).build()
    }

    fun show() = all.notify(id, loading())

    fun gone() = all.cancel(id)

    /** A tap opens the file. */
    fun done(file: Uri) {
        val view = Intent(Intent.ACTION_VIEW).setDataAndType(file, load.type).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        all.notify(DONE, id, new(R.drawable.stat_sys_download_done).setAutoCancel(true).setContentIntent(PendingIntent.getActivity(context, id, view, FLAGS)).build())
    }

    companion object {
        private const val CHANNEL = "drip.downloads"
        private const val DONE = "drip.done"
        private const val FLAGS = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE

        /** Both, when the download is taken away. */
        fun gone(context: Context, load: Load) = News(context, load).run {
            gone()
            all.cancel(DONE, id)
        }

        /** Minimal notification when a foreground service starts just as its last download finishes. */
        fun fallback(context: Context): Notification {
            val all = context.getSystemService(NotificationManager::class.java)
            val app = context.applicationInfo.loadLabel(context.packageManager)
            all.createNotificationChannel(NotificationChannel(CHANNEL, app, NotificationManager.IMPORTANCE_LOW))
            return Notification.Builder(context, CHANNEL).setSmallIcon(R.drawable.stat_sys_download).setContentTitle(app)
                .setOngoing(true).setCategory(Notification.CATEGORY_PROGRESS).build()
        }
    }
}
