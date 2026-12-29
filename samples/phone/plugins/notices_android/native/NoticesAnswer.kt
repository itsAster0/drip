package plugin.notices_android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.drawable.Icon
import android.net.Uri
import android.os.Bundle
import drip.plugin.App
import drip.plugin.Call
import drip.plugin.Error
import drip.plugin.Home
import drip.plugin.Tries
import plugin.notices.Channel
import plugin.notices.Loudness
import plugin.notices.Notice
import plugin.notices.Notices
import plugin.notices.Shown

class NoticesAnswer(private val app: App) : Notices {
    private val context = app.context.applicationContext
    private val manager = context.getSystemService(NotificationManager::class.java)
    private val news by lazy { News(context) }
    private val icon by lazy(::ownIcon)

    override fun show(call: Tries<Unit>, notice: Notice, remember: Long) = call.work {
        if (notice.buttons.isNotEmpty() && context !is Home) app.trouble("no button of a notice can work, because the `Application` of the app isn't a `Home`")
        manager.createNotificationChannel(made(notice.channel))
        val muted = manager.getNotificationChannel(notice.channel.id)?.importance == NotificationManager.IMPORTANCE_NONE
        if (muted || !manager.areNotificationsEnabled()) return@work call.fail(Error.Denied)
        synchronized(news) {
            val old = news.last(notice.name) == notice.news
            // The user has seen it, and took it away.
            if (!old || manager.activeNotifications.any { it.tag == notice.name }) {
                manager.notify(notice.name, ID, made(notice, old))
                // After it: if the app is stopped in between, the same one takes its place later, and none is lost.
                if (!old) news.keep(notice.name, notice.news, remember)
            }
        }
        call.done(Unit)
    }

    override fun take(name: String) = manager.cancel(name, ID)

    override fun there(call: Call<List<Shown>>) = call.work {
        val all = manager.activeNotifications.filter { it.id == ID && it.tag != null }.sortedBy { it.postTime }
        call.done(all.map { it.notification.extras.run { Shown(it.tag, getString(TITLE, ""), getString(BODY, ""), getString(LINK, "")) } })
    }

    private fun made(channel: Channel) = NotificationChannel(
        channel.id, channel.title,
        when (channel.loudness) {
            Loudness.Quiet -> NotificationManager.IMPORTANCE_LOW
            Loudness.Normal -> NotificationManager.IMPORTANCE_DEFAULT
            Loudness.Urgent -> NotificationManager.IMPORTANCE_HIGH
        },
    )

    private fun made(notice: Notice, old: Boolean): Notification {
        val all = listOf(notice.body, notice.secret).filter { it != "" }.joinToString("\n")
        val made = begun(notice, all).setOnlyAlertOnce(old).setAutoCancel(true).setContentIntent(opens(notice.link))
            .setStyle(Notification.BigTextStyle().bigText(all))
            .addExtras(Bundle().apply {
                putString(TITLE, notice.title)
                putString(BODY, notice.body)
                putString(LINK, notice.link)
            })
        // Without a word about it, the user's own setting says what the lock screen shows.
        if (notice.secret != "") {
            if (notice.on_lock_screen) made.setPublicVersion(begun(notice, notice.body).build()) else made.setVisibility(Notification.VISIBILITY_SECRET)
        }
        for (button in notice.buttons) made.addAction(Notification.Action.Builder(null, button.title, presses(notice.name, button.id)).build())
        return made.build()
    }

    private fun begun(notice: Notice, text: String) =
        Notification.Builder(context, notice.channel.id).setSmallIcon(icon).setContentTitle(notice.title).setContentText(text)

    /** The app, as from the home screen, or a place in it. The plugin for links takes the address, and without that one the app just opens. */
    private fun opens(link: String): PendingIntent {
        val place = Intent(Intent.ACTION_VIEW, Uri.parse("drip-app:/$link")).setPackage(context.packageName).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val opens = link != "" && place.resolveActivity(context.packageManager) != null
        if (link != "" && !opens) app.trouble("the link of a notice can't work without an `on Links.opened` in the app")
        val intent = if (opens) place else context.packageManager.getLaunchIntentForPackage(context.packageName) ?: Intent()
        return PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
    }

    private fun presses(notice: String, button: String): PendingIntent {
        // Android keeps two of these apart by the address and not by what else is in them.
        val where = Uri.Builder().scheme("press").authority("notice").appendPath(notice).appendPath(button).build()
        return PendingIntent.getBroadcast(context, 0, Intent(context, Pressed::class.java).setData(where), PendingIntent.FLAG_IMMUTABLE)
    }

    /** The one that the manifest names, or else the first letter of the app: Android wants a shape in one colour, which the app's icon isn't. */
    private fun ownIcon(): Icon {
        val info = context.packageManager.getApplicationInfo(context.packageName, PackageManager.GET_META_DATA)
        val named = info.metaData?.getInt("drip.notice_icon") ?: 0
        if (named != 0) return Icon.createWithResource(context, named)
        // fixed: Android's size for this icon
        val size = (24 * context.resources.displayMetrics.density).toInt()
        val picture = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
        val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = Color.WHITE
            textSize = size * 0.9f // fixed: one letter fills it
            textAlign = Paint.Align.CENTER
            isFakeBoldText = true
        }
        val letter = context.packageManager.getApplicationLabel(info).take(1).toString().uppercase()
        Canvas(picture).drawText(letter, size / 2f, (size - paint.ascent() - paint.descent()) / 2, paint)
        return Icon.createWithBitmap(picture)
    }

    private companion object {
        /** All have the same number, because their names keep them apart. */
        const val ID = 1
        const val TITLE = "drip.title"
        const val BODY = "drip.body"
        const val LINK = "drip.link"
    }
}
