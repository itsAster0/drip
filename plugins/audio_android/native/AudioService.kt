package plugin.audio_android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import drip.plugin.App
import plugin.audio.Position
import plugin.audio.State

/** Keeps the app alive while something plays, and shows the user what that is. What it does is up to the [Player]. */
internal class AudioService : Service() {
    private lateinit var session: MediaSession

    /**
     * Another for each service. When a notification goes, Android's own app for them may press `stop` for whatever has its number by then, and that
     * would end the next start.
     */
    private val id = FIRST + starts++
    private val news by lazy { getSystemService(NotificationManager::class.java) }

    /** Whether Android has the notification. The first one goes with `startForeground`. */
    private var shown = false
    private var told: Any? = null

    override fun onBind(intent: Intent?) = null

    override fun onCreate() {
        super.onCreate()
        one = this
        session = MediaSession(this, "drip.audio").apply {
            setCallback(object : MediaSession.Callback() {
                override fun onPlay() = press(TOGGLE, true)
                override fun onPause() = press(TOGGLE, false)
                override fun onStop() = press(STOP)
                override fun onCustomAction(action: String, extras: Bundle?) = press(action)
                override fun onSeekTo(pos: Long) {
                    if (one === this@AudioService) Player.seek(pos)
                }
            })
            setSessionActivity(opens())
            isActive = true
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // Android still brings the starts that it had for one that has ended itself. They count for the next.
        if (one !== this) return START_NOT_STICKY
        intent?.action?.let { press(it) }
        // Stopped before it began, or a button of a notification that is older than this process.
        if (Player.item == null) end() else if (!shown) show()
        return START_NOT_STICKY
    }

    private fun press(what: String, play: Boolean = !Player.wanted) {
        // What was meant for a sound that is over by now.
        if (one !== this) return
        if (what == STOP) Player.stop() else if (what == TOGGLE) if (play) Player.resume() else Player.pause()
    }

    /** The user has swiped the app away. What plays goes on, and what is paused doesn't stay behind. */
    override fun onTaskRemoved(rootIntent: Intent?) {
        if (!Player.wanted) Player.stop()
    }

    override fun onDestroy() {
        session.release()
        // Android ended it, and not the player.
        if (one === this) {
            one = null
            Player.stop()
        }
        super.onDestroy()
    }

    private fun show() {
        val item = Player.item ?: return
        val now = Player.now()
        val says = listOf(item, now.length, now.state, Player.wanted)
        session.setPlaybackState(playback(now, item.source.jumps))
        // Its place alone is nothing new in the notification.
        if (shown && says == told) return
        told = says
        val meta = MediaMetadata.Builder().putString(MediaMetadata.METADATA_KEY_TITLE, item.title.ifEmpty { app() })
            .putString(MediaMetadata.METADATA_KEY_ARTIST, item.by)
            // Without a length the phone shows no bar.
            .putLong(MediaMetadata.METADATA_KEY_DURATION, now.length ?: -1)
        val artwork = item.artwork
        if (artwork != null) {
            meta.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, artwork.picture)
            meta.putBitmap(MediaMetadata.METADATA_KEY_ART, artwork.picture)
            meta.putString(MediaMetadata.METADATA_KEY_ART_URI, artwork.uri)
        }
        session.setMetadata(meta.build())
        val notification = notification(item)
        // On Android 11 and older, `startForeground` posts asynchronously via AMS; calling `news.notify` right after can race ahead without FLAG_FOREGROUND_SERVICE.
        if (shown && Build.VERSION.SDK_INT >= 31) {
            runCatching { news.notify(id, notification) }.let {}
            return
        }
        try {
            if (Build.VERSION.SDK_INT >= 29) startForeground(id, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
            else startForeground(id, notification)
            shown = true
        } catch (_: IllegalStateException) {
            // Since Android 12: the user left the app in this very moment.
            Player.stop()
        } catch (_: SecurityException) {
            Player.stop()
        }
    }

    private fun playback(now: Position, jumps: Boolean): PlaybackState {
        val how = when (now.state) {
            State.Playing -> PlaybackState.STATE_PLAYING
            State.Paused -> PlaybackState.STATE_PAUSED
            else -> PlaybackState.STATE_BUFFERING
        }
        var can = PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE or PlaybackState.ACTION_STOP
        if (jumps) can = can or PlaybackState.ACTION_SEEK_TO
        val speed = if (now.state == State.Playing) now.speed.toFloat() else 0f
        // Since Android 13 the phone makes the buttons from this, and has none for the end by itself.
        return PlaybackState.Builder().setState(how, now.at, speed, SystemClock.elapsedRealtime()).setActions(can)
            .addCustomAction(STOP, word("stop", "Stop"), android.R.drawable.ic_menu_close_clear_cancel).build()
    }

    private fun notification(item: Item): Notification {
        // The user finds it under this name in the settings. Without a sound.
        news.createNotificationChannel(NotificationChannel(CHANNEL, app(), NotificationManager.IMPORTANCE_LOW))
        val toggle = if (Player.wanted) button(android.R.drawable.ic_media_pause, word("pause", "Pause"), TOGGLE)
        else button(android.R.drawable.ic_media_play, word("play", "Play"), TOGGLE)
        val builder = Notification.Builder(this, CHANNEL).setSmallIcon(android.R.drawable.ic_media_play)
            .setContentTitle(item.title.ifEmpty { app() }).setContentText(item.by.ifEmpty { null })
            .setContentIntent(opens()).setDeleteIntent(does(STOP)).setCategory(Notification.CATEGORY_TRANSPORT)
            .setVisibility(Notification.VISIBILITY_PUBLIC).setShowWhen(false).setOngoing(Player.wanted)
            .addAction(toggle).addAction(button(android.R.drawable.ic_menu_close_clear_cancel, word("stop", "Stop"), STOP))
            .setStyle(Notification.MediaStyle().setMediaSession(session.sessionToken).setShowActionsInCompactView(0, 1))
        val artwork = item.artwork
        if (artwork != null) builder.setLargeIcon(Icon.createWithBitmap(artwork.picture))
        return builder.build()
    }

    private fun button(icon: Int, says: String, what: String) = Notification.Action.Builder(Icon.createWithResource(this, icon), says, does(what)).build()

    private fun does(what: String) = PendingIntent.getService(this, 0, Intent(this, AudioService::class.java).setAction(what), FLAGS)

    private fun opens() = packageManager.getLaunchIntentForPackage(packageName)?.let { PendingIntent.getActivity(this, 0, it, FLAGS) }

    private fun app() = applicationInfo.loadLabel(packageManager).toString()

    /** Android has these words in every language, but promises nobody their names. */
    private fun word(name: String, english: String): String {
        val number = resources.getIdentifier("lockscreen_transport_${name}_description", "string", "android")
        return if (number == 0) english else getString(number)
    }

    private fun end() {
        // The next start gets a service of its own, also when Android hasn't ended this one yet.
        if (one === this) one = null
        session.isActive = false
        stopForeground(STOP_FOREGROUND_REMOVE)
        runCatching { news.cancel(id) }.let {}
        stopSelf()
    }

    companion object {
        private const val FIRST = 0x44726961
        private var starts = 0
        private const val CHANNEL = "drip.audio"
        private const val TOGGLE = "toggle"
        private const val STOP = "stop"
        private const val FLAGS = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE

        private var one: AudioService? = null

        /** Whether it runs, or may begin. Only an open app may begin with sound. */
        fun begin(app: App): Boolean {
            if (one != null) return true
            var open = false
            app.whileVisible {
                open = true
                ({})
            }
            val context = app.context.applicationContext
            return open && try {
                // Not `startForegroundService`: Android ends an app that stops such a service before it has shown something.
                context.startService(Intent(context, AudioService::class.java))
                true
            } catch (_: IllegalStateException) {
                false
            }
        }

        /** A button of a headset or Bluetooth with no service yet, after Android ended the app. */
        fun beginFromButton(context: Context): Boolean {
            if (one != null) return true
            return try {
                context.startForegroundService(Intent(context, AudioService::class.java))
                true
            } catch (_: IllegalStateException) {
                false
            } catch (_: SecurityException) {
                false
            }
        }

        fun show() = one?.show()

        fun end() = one?.end()

        /** Only tests: ends the service as if Android removed the process, keeping the saved track. */
        fun killForTest() {
            val old = one ?: return
            one = null
            runCatching { old.stopForeground(Service.STOP_FOREGROUND_REMOVE) }.let {}
            old.stopSelf()
        }
    }
}
