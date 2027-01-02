package plugin.notices_android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.drawable.Icon
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.UserManager
import org.json.JSONObject
import java.util.concurrent.Executors
import kotlin.math.roundToInt

/**
 * Restores non-private `direct_boot: true` notices after a restart (including before first unlock) or app update, using device-protected
 * storage alone. Never touches credential-encrypted storage while the user is locked.
 */
internal class NoticesBoot : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val action = intent.action ?: return
        val pending = goAsync()
        worker.execute {
            try {
                handle(context.applicationContext, intent, action)
            } finally {
                pending.finish()
            }
        }
    }

    internal companion object {
        const val PREFS = "drip_notices_direct_boot"
        const val WIPED_PREFS = "drip_notices_direct_wiped"
        const val ACTION_DIRECT_WIPED = "plugin.notices_android.DIRECT_WIPED"
        private const val ACTION_WIPED = "plugin.notices.wiped"
        private const val ID = 1
        private const val LOUDNESS_QUIET = 0
        private const val LOUDNESS_URGENT = 2 // fixed: enum tag written by notices_android.drip
        private const val LOUDNESS_SILENT = 3 // fixed: enum tag written by notices_android.drip
        private const val SEALED = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT

        private val worker = Executors.newSingleThreadExecutor { run ->
            Thread(run, "notices-boot").apply { isDaemon = true }
        }

        fun isUnlocked(context: Context): Boolean =
            context.getSystemService(UserManager::class.java)?.isUserUnlocked != false

        /** Testable entry point; [unlocked] defaults to [UserManager.isUserUnlocked]. */
        fun handle(
            context: Context,
            intent: Intent,
            action: String = intent.action.orEmpty(),
            unlocked: () -> Boolean = { isUnlocked(context) },
            now: () -> Long = System::currentTimeMillis,
        ) {
            when (action) {
                ACTION_DIRECT_WIPED -> {
                    val name = intent.getStringExtra("notice").orEmpty()
                    val news = intent.getStringExtra("news").orEmpty()
                    if (name.isEmpty()) return
                    val de = context.createDeviceProtectedStorageContext()
                    val stored = de.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                    val entry = stored.getString(name, null)?.let { runCatching { JSONObject(it) }.getOrNull() }
                    val endsAt = entry?.takeIf { it.has("ends_at") }?.optLong("ends_at", -1L)?.takeIf { it > 0 }
                    val expired = endsAt != null && now() >= endsAt
                    if (stored.contains(name)) stored.edit().remove(name).commit()
                    if (!expired) {
                        if (unlocked()) {
                            forwardWipe(context, name, news)
                        } else {
                            de.getSharedPreferences(WIPED_PREFS, Context.MODE_PRIVATE)
                                .edit().putString(name, news).commit()
                        }
                    }
                }
                Intent.ACTION_LOCKED_BOOT_COMPLETED -> {
                    restoreAll(context, now())
                }
                Intent.ACTION_USER_UNLOCKED,
                Intent.ACTION_BOOT_COMPLETED,
                Intent.ACTION_MY_PACKAGE_REPLACED -> {
                    if (unlocked()) flushPendingWipes(context)
                    restoreAll(context, now())
                }
            }
        }

        private fun flushPendingWipes(context: Context) {
            val de = context.createDeviceProtectedStorageContext()
            val wiped = de.getSharedPreferences(WIPED_PREFS, Context.MODE_PRIVATE)
            val all = wiped.all
            if (all.isEmpty()) return
            val edit = wiped.edit()
            for ((name, raw) in all) {
                val news = raw as? String ?: ""
                forwardWipe(context, name, news)
                edit.remove(name)
            }
            edit.commit()
        }

        private fun forwardWipe(context: Context, name: String, news: String) {
            runCatching {
                val intent = Intent(ACTION_WIPED)
                    .setClassName(context.packageName, "plugin.os.Waking")
                    .setData(Uri.fromParts("wiped", name, ""))
                    .putExtra("notice", name)
                    .putExtra("news", news)
                context.sendBroadcast(intent)
            }.let {}
        }

        fun restoreAll(context: Context, now: Long = System.currentTimeMillis()): Int {
            val de = context.createDeviceProtectedStorageContext()
            val prefs = de.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            val entries = prefs.all
            if (entries.isEmpty()) return 0
            val manager = context.getSystemService(NotificationManager::class.java) ?: return 0
            val enabled = runCatching { manager.areNotificationsEnabled() }.getOrDefault(false)
            val active = runCatching {
                manager.activeNotifications.filter { it.id == ID }.mapNotNull { it.tag }.toHashSet()
            }.getOrDefault(emptySet())
            var icon: Icon? = null
            var restored = 0
            val expired = ArrayList<String>()
            for ((key, raw) in entries) {
                val text = raw as? String ?: continue
                val it = runCatching { JSONObject(text) }.getOrNull() ?: continue
                val name = it.optString("name", key).ifEmpty { key }
                val endsAt = if (it.has("ends_at")) it.optLong("ends_at", -1L).takeIf { t -> t > 0 } else null
                if (endsAt != null && now >= endsAt) {
                    expired += key
                    continue
                }
                if (!enabled || name in active) continue
                val channelId = it.optString("channel_id")
                val channelTitle = it.optString("channel_title")
                val title = it.optString("title")
                if (channelId.isEmpty() || title.isEmpty()) continue
                runCatching {
                    val loudness = it.optInt("loudness", 1)
                    val importance = when (loudness) {
                        LOUDNESS_QUIET -> NotificationManager.IMPORTANCE_LOW
                        LOUDNESS_URGENT -> NotificationManager.IMPORTANCE_HIGH
                        else -> NotificationManager.IMPORTANCE_DEFAULT
                    }
                    val channel = NotificationChannel(channelId, channelTitle.ifEmpty { channelId }, importance)
                    if (loudness == LOUDNESS_SILENT) {
                        channel.setSound(null, null)
                        channel.enableVibration(false)
                    }
                    manager.createNotificationChannel(channel)
                    val existing = manager.getNotificationChannel(channelId)
                    if (existing != null && existing.importance == NotificationManager.IMPORTANCE_NONE) return@runCatching
                    val small = icon ?: makeIcon(de).also { icon = it }
                    val body = it.optString("body")
                    val news = it.optString("news")
                    val link = it.optString("link")
                    val builder = Notification.Builder(de, channelId)
                        .setSmallIcon(small)
                        .setContentTitle(title)
                        .setContentText(body)
                        .setOnlyAlertOnce(true)
                        .setGroupAlertBehavior(Notification.GROUP_ALERT_SUMMARY)
                        .setAutoCancel(true)
                        .setStyle(Notification.BigTextStyle().bigText(body))
                    val subtitle = it.optString("subtitle")
                    if (subtitle.isNotEmpty()) builder.setSubText(subtitle)
                    if (it.optBoolean("bar_endless", false)) {
                        builder.setProgress(0, 0, true)
                    } else if (it.has("bar_share")) {
                        val share = it.optDouble("bar_share", 0.0).coerceIn(0.0, 1.0)
                        builder.setProgress(1000, (share * 1000.0).roundToInt(), false)
                    }
                    if (it.has("timer_ms")) {
                        builder.setWhen(it.optLong("timer_ms"))
                            .setShowWhen(true)
                            .setUsesChronometer(true)
                        if (it.optBoolean("timer_down", false)) builder.setChronometerCountDown(true)
                    }
                    if (endsAt != null) builder.setTimeoutAfter((endsAt - now).coerceAtLeast(1L))
                    if (it.optBoolean("ongoing", false)) builder.setOngoing(true)
                    val contentIntent = openIntent(de, link)
                    if (contentIntent != null) {
                        builder.setContentIntent(PendingIntent.getActivity(de, 0, contentIntent, SEALED))
                    }
                    builder.setDeleteIntent(wipeIntent(de, name, news))
                    val extras = Bundle().apply {
                        putString("drip.title", title)
                        putString("drip.body", body)
                        putString("drip.link", link)
                        val chip = it.optString("chip")
                        if (chip.isNotEmpty()) {
                            putString("android.shortCriticalText", chip)
                            putBoolean("android.requestPromotedOngoing", true)
                        }
                    }
                    builder.addExtras(extras)
                    manager.notify(name, ID, builder.build())
                    restored += 1
                }.let {}
            }
            if (expired.isNotEmpty()) {
                val edit = prefs.edit()
                for (key in expired) edit.remove(key)
                edit.commit()
            }
            return restored
        }

        private fun openIntent(context: Context, link: String): Intent? {
            val pm = context.packageManager
            if (link.isNotEmpty()) {
                val view = Intent(Intent.ACTION_VIEW, Uri.parse("drip-app:/$link"))
                    .setPackage(context.packageName)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                if (view.resolveActivity(pm) != null) return view
            }
            return pm.getLaunchIntentForPackage(context.packageName)
        }

        private fun wipeIntent(context: Context, name: String, news: String): PendingIntent {
            val intent = Intent(ACTION_DIRECT_WIPED)
                .setClass(context, NoticesBoot::class.java)
                .setData(Uri.fromParts("direct-wiped", name, ""))
                .putExtra("notice", name)
                .putExtra("news", news)
            return PendingIntent.getBroadcast(context, 0, intent, SEALED)
        }

        private fun makeIcon(context: Context): Icon {
            val pm = context.packageManager
            val info = if (Build.VERSION.SDK_INT >= 33) {
                pm.getApplicationInfo(context.packageName, PackageManager.ApplicationInfoFlags.of(PackageManager.GET_META_DATA.toLong()))
            } else {
                @Suppress("DEPRECATION")
                pm.getApplicationInfo(context.packageName, PackageManager.GET_META_DATA)
            }
            val res = info.metaData?.getInt("drip.notice_icon", 0) ?: 0
            if (res != 0) return Icon.createWithResource(context, res)
            val density = context.resources.displayMetrics.density
            val size = (24f * density).roundToInt().coerceAtLeast(1) // fixed: Android status-bar small icon is 24 dp
            val label = pm.getApplicationLabel(info).toString()
            val letter = label.take(1).uppercase()
            val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
                color = -1
                textSize = size * 0.9f // fixed: fills the 24 dp icon, matching notices_android.drip
                textAlign = Paint.Align.CENTER
                isFakeBoldText = true
            }
            val line = (size - paint.ascent() - paint.descent()) / 2f
            val bitmap = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
            Canvas(bitmap).drawText(letter, size / 2f, line, paint)
            return Icon.createWithBitmap(bitmap)
        }
    }
}
