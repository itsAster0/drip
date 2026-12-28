package drip.test

import android.app.ActivityManager
import android.app.Notification
import android.app.NotificationManager
import android.content.Intent
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Looper
import android.os.SystemClock
import android.view.KeyEvent
import drip.plugin.App
import drip.plugin.Image
import drip.plugin.Kinds
import drip.plugin.Outlet
import drip.plugin.Record
import drip.plugin.Tries
import plugin.audio.Position
import plugin.audio.State
import plugin.audio_android.AudioAnswer
import plugin.audio_android.Player
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.math.PI
import kotlin.math.sin

/** A quiet tone as a WAV file, 16000 bytes for each second. */
internal fun tone(seconds: Double): ByteArray {
    val count = (seconds * 8000).toInt()
    val out = ByteBuffer.allocate(44 + count * 2).order(ByteOrder.LITTLE_ENDIAN)
    out.put("RIFF".toByteArray()).putInt(36 + count * 2).put("WAVEfmt ".toByteArray()).putInt(16)
    out.putShort(1).putShort(1).putInt(8000).putInt(16000).putShort(2).putShort(16)
    out.put("data".toByteArray()).putInt(count * 2)
    for (i in 0 until count) out.putShort((sin(i * 2 * PI * 440 / 8000) * 2000).toInt().toShort())
    return out.array()
}

/** Asks the plugin without a script, in an app that is open. */
internal class Listening(val world: World, hosts: String = "") : Outlet {
    val app = App(world.activity.applicationContext).also { it.outlet = this }
    val audio = AudioAnswer(app)
    private val answers = LinkedBlockingQueue<String>()
    val events = CopyOnWriteArrayList<Record>()
    private val effect = "test $hosts".trim()
    private var calls = 0L

    init {
        world.main {
            app.activity = world.activity
            app.visibility(true)
        }
    }

    override fun answer(call: Long, results: List<Any?>) {
        answers += if (results[0] == true) "failed ${results[1]} ${results[3]}".trim() else "ok"
    }

    override fun happened(event: String, inputs: List<Any?>) {
        events += inputs.single() as? Record ?: Record(inputs)
    }

    override fun trouble(why: String) {
        answers += "trouble: $why"
    }

    fun begin(run: (Tries<Unit>) -> Unit): Long {
        app.begins(++calls)
        run(Tries(calls, app, effect, false, Kinds.nil))
        return calls
    }

    fun next(seconds: Long = 20) = answers.poll(seconds, TimeUnit.SECONDS)
    fun ask(run: (Tries<Unit>) -> Unit): String? {
        begin(run)
        return next()
    }

    fun file(name: String, seconds: Double) = File(app.context.cacheDir, "saved").apply { mkdirs() }.resolve(name).also { it.writeBytes(tone(seconds)) }
    fun plays(file: File, title: String = "", by: String = "") = same("ok", ask { audio.file(it, Image(file), title, by) }, "start")
    fun adds(file: File) = ask { audio.append(it, Image(file), "", "") }
    fun now(): Position = if (Looper.myLooper() == Looper.getMainLooper()) Player.now() else world.main { Player.now() }
    fun until(state: State, seconds: Int = 20, index: Long? = null) = world.until("$state", seconds) { Player.now().let { it.state == state && (index == null || it.index == index) } }
    fun pause() = ask { audio.pause(it) }
    fun resume() = ask { audio.resume(it) }
}

private val World.news get() = activity.getSystemService(NotificationManager::class.java)
private fun World.player(): Notification? = news.activeNotifications.map { it.notification }.firstOrNull { it.extras.containsKey(Notification.EXTRA_MEDIA_SESSION) }

@Suppress("DEPRECATION")
private fun Notification.controller(world: World) =
    MediaController(world.activity, extras.getParcelable<MediaSession.Token>(Notification.EXTRA_MEDIA_SESSION)!!)

/** The app's own services are all that Android still tells it about. */
@Suppress("DEPRECATION")
private fun World.service() = activity.getSystemService(ActivityManager::class.java).getRunningServices(100).firstOrNull { "AudioService" in it.service.className }

private const val NOTHING = "failed 4 Nothing is playing"

val audioTests: List<Pair<String, World.() -> Unit>> = listOf(
    "audio plays a file, waits, jumps, goes faster and ends" to {
        Listening(this).run {
            same(State.Idle, now().state)
            audio.listening("Audio.changed", true)
            plays(file("one", 6.0), "Arrival", "Lee")
            same(State.Playing, now().state)
            same(6000L, now().length)
            until("some sound") { now().at > 1500 }
            same("ok", pause())
            val at = now().at
            SystemClock.sleep(700)
            same(Position(at, 6000, 1.0, 0, State.Paused), now(), "paused")
            check(events.size >= 3) { "it told only ${events.size} times" }
            // Without a seek or another speed, a paused player says nothing by itself.
            val told = events.size
            SystemClock.sleep(1500)
            same(told, events.size, "events while paused")
            same("ok", ask { audio.seek(it, 3000) })
            same("ok", ask { audio.speed(it, 2.0) })
            until("the jump") { now().at in 2900..3100 }
            same(State.Paused, now().state, "a new speed starts nothing")
            same("ok", resume())
            val began = SystemClock.elapsedRealtime()
            until(State.Ended)
            val took = SystemClock.elapsedRealtime() - began
            check(took in 1000..2700) { "three seconds took $took ms at twice the speed" }
            same(Position(6000, 6000, 2.0, 0, State.Ended), now())
            same(NOTHING, resume())
            same("failed 4 The speed is from 0.5 to 2", ask { audio.speed(it, Double.NaN) })
            until("the end of the service") { player() == null && service() == null }
            // Nobody listens any more, so nobody hears of the next.
            audio.listening("Audio.changed", false)
            settle()
            events.clear()
            plays(file("two", 3.0))
            same(1.0, now().speed, "a new start has its own speed")
            SystemClock.sleep(1300)
            same(0, events.size, "events without a listener")
            same("ok", ask { audio.stop(it) })
            same(Position(0, null, 1.0, 0, State.Idle), now())
        }
    },
    "audio goes from one to the next by itself" to {
        Listening(this).run {
            val short = file("short", 0.7)
            same(NOTHING, adds(short), "nothing to follow")
            plays(file("first", 0.7))
            same("ok", adds(short))
            // Somebody makes room in the cache before its turn.
            same(true, short.delete())
            same("ok", adds(file("last", 20.0)))
            // Another engine may ask meanwhile, and the app may be gone.
            app.main { app.visibility(false) }
            until(State.Playing, index = 1)
            until(State.Playing, index = 2)
            same(20_000L, now().length)
            // A new start takes the place of all.
            same("ok", adds(short.also { it.writeBytes(tone(0.7)) }))
            app.main { app.visibility(true) }
            plays(file("other", 0.7))
            same(0L, now().index)
            until(State.Ended)
            same(0L, now().index, "nothing is left of the older list")
        }
    },
    "audio says what can't be played, and keeps at most 100" to {
        Listening(this).run {
            val broken = file("broken", 0.0).also { it.writeText("this is no sound") }
            same("failed 4 This can't be played", ask { audio.file(it, Image(broken), "", "") })
            same(State.Failed, now().state)
            same("failed 4 This file can't be read", ask { audio.file(it, Image("/nowhere"), "", "") })
            same("failed 4 A title has at most 128 characters", ask { audio.file(it, Image(broken), "é".repeat(129), "") })
            val one = file("one", 1.0)
            plays(one, "\uD83C\uDFB5".repeat(128))
            same("ok", adds(broken))
            repeat(99) { same("ok", adds(one)) }
            same("failed 3", adds(one), "the 101st")
            until(State.Failed)
            same(1L, now().index)
            until("the end of the service") { player() == null && service() == null }
            plays(one)
        }
    },
    "audio pauses for other sound, headphones and phone calls" to {
        Listening(this).run {
            val sounds = activity.getSystemService(AudioManager::class.java)
            plays(file("one", 30.0))
            for (kind in listOf(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK, AudioManager.AUDIOFOCUS_GAIN_TRANSIENT, AudioManager.AUDIOFOCUS_GAIN)) {
                val other = AudioFocusRequest.Builder(kind).setOnAudioFocusChangeListener { }.build()
                same(AudioManager.AUDIOFOCUS_REQUEST_GRANTED, sounds.requestAudioFocus(other))
                until(State.Paused)
                sounds.abandonAudioFocusRequest(other)
                SystemClock.sleep(400)
                same(State.Paused, now().state, "only the user goes on")
                same("ok", resume())
                until(State.Playing)
            }
            // Only Android may send this one.
            main { Player.unplugged.onReceive(activity, Intent(AudioManager.ACTION_AUDIO_BECOMING_NOISY)) }
            same(State.Paused, now().state, "without headphones")
            same("ok", resume())
            same(State.Playing, now().state)
        }
    },
    "audio has buttons in a notification and on the lock screen" to {
        Listening(this).run {
            plays(file("one", 30.0), "Arrival", "Lee")
            until("the notification") { player() != null }
            val shown = player()!!
            same(listOf("Arrival", "Lee", 2), shown.extras.run { listOf(getString(Notification.EXTRA_TITLE), getString(Notification.EXTRA_TEXT), shown.actions.size) })
            check(shown.flags and Notification.FLAG_FOREGROUND_SERVICE != 0) { "Android may end the app" }
            same(listOf("Pause", "Stop"), shown.actions.map { "${it.title}" })
            same(true, service()!!.foreground)
            val lock = shown.controller(world)
            same(listOf("Arrival", "Lee", 30_000L), lock.metadata!!.run { listOf(getString(MediaMetadata.METADATA_KEY_TITLE), getString(MediaMetadata.METADATA_KEY_ARTIST), getLong(MediaMetadata.METADATA_KEY_DURATION)) })
            shown.actions[0].actionIntent.send()
            until(State.Paused)
            until("the other button") { "${player()!!.actions[0].title}" == "Play" }
            until("the lock screen") { lock.playbackState!!.run { state == PlaybackState.STATE_PAUSED && playbackSpeed == 0f } }
            lock.transportControls.play()
            until(State.Playing)
            lock.transportControls.seekTo(12_000)
            until("the jump") { now().at in 12_000..14_000 }
            same("ok", ask { audio.speed(it, 1.5) })
            until("the speed") { lock.playbackState!!.run { state == PlaybackState.STATE_PLAYING && playbackSpeed == 1.5f && position >= 12_000 } }
            // As the button of a headset.
            for (action in listOf(KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP)) lock.dispatchMediaButtonEvent(KeyEvent(action, KeyEvent.KEYCODE_MEDIA_PAUSE))
            until(State.Paused)
            player()!!.actions[1].actionIntent.send()
            until(State.Idle)
            until("the end of the service") { player() == null && service() == null }
            // A press on what isn't there any more brings nothing back.
            shown.actions[0].actionIntent.send()
            SystemClock.sleep(500)
            same(State.Idle, now().state)
            until("the end of the service") { service() == null }
        }
    },
    "audio needs the open app to begin, and lets go after a long pause" to {
        Listening(this).run {
            val one = file("one", 30.0)
            main { app.visibility(false) }
            same("failed 2", ask { audio.file(it, Image(one), "", "") })
            main { app.visibility(true) }
            plays(one)
            main { app.visibility(false) }
            // What plays already makes room for another, as a job may ask for.
            plays(one)
            val before = Player.patience
            try {
                Player.patience = 600
                same("ok", pause())
                SystemClock.sleep(200)
                same("ok", resume())
                SystemClock.sleep(800)
                same(State.Playing, now().state, "it goes on")
                same("ok", pause())
                until(State.Idle)
                until("the end of the service") { player() == null && service() == null }
            } finally {
                Player.patience = before
            }
        }
    },
    "audio_app: goes on without the app, and the app finds it again" to {
        Web.answer = { Reply(200, tone(60.0)) }
        press("Play")
        shows("now playing 0 after 1 s")
        restart {
            SystemClock.sleep(2500)
            check(Player.now().let { it.state == State.Playing && it.at > 3000 }) { "it ended with the app: ${Player.now()}" }
            same("Arrival", player()!!.extras.getString(Notification.EXTRA_TITLE))
        }
        until("the place") { renderer.view.words().any { Regex("now playing 0 after ([4-9]|1\\d) s") in it } }
        player()!!.actions[0].actionIntent.send()
        shows("now paused")
        same(emptyList<String>(), drip.demo.DemoActivity.troubles.toList(), "troubles")
    },
)
