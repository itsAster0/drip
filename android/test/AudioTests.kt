package drip.test

import android.app.ActivityManager
import android.app.Notification
import android.app.NotificationManager
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Color
import android.net.Uri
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
import drip.plugin.Error
import drip.plugin.Image
import drip.plugin.Kinds
import drip.plugin.Outlet
import drip.plugin.Record
import drip.plugin.Tries
import plugin.audio.Position
import plugin.audio.Playback
import plugin.audio.Stream
import plugin.audio.State
import plugin.audio_android.AudioAnswer
import plugin.audio_android.AudioService
import plugin.audio_android.AudioWebAnswer
import plugin.audio_android.Heard
import plugin.audio_android.MediaButtonReceiver
import plugin.audio_android.Player
import plugin.audio_android.WebSource
import java.io.File
import java.net.URL
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.math.PI
import kotlin.math.sin

/** A quiet tone as a WAV file, with two bytes for each of the [rate] steps in a second. */
internal fun tone(seconds: Double, rate: Int = 8000): ByteArray {
    val count = (seconds * rate).toInt()
    val out = ByteBuffer.allocate(44 + count * 2).order(ByteOrder.LITTLE_ENDIAN)
    out.put("RIFF".toByteArray()).putInt(36 + count * 2).put("WAVEfmt ".toByteArray()).putInt(16)
    out.putShort(1).putShort(1).putInt(rate).putInt(rate * 2).putShort(2).putShort(16)
    out.put("data".toByteArray()).putInt(count * 2)
    for (i in 0 until count) out.putShort((sin(i * 2 * PI * 440 / rate) * 2000).toInt().toShort())
    return out.array()
}

/** Asks the plugin without a script, in an app that is open. */
internal class Listening(val world: World, hosts: String = "a.example.com") : Outlet {
    val app = App(world.activity.applicationContext).also { it.outlet = this }
    val audio = AudioAnswer(app)
    val audioWeb = AudioWebAnswer(app)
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
    fun picture(name: String, width: Int = 64, height: Int = 64): File {
        val out = File(app.context.cacheDir, "saved").apply { mkdirs() }.resolve(name)
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        bitmap.eraseColor(Color.MAGENTA)
        out.outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
        bitmap.recycle()
        return out
    }
    fun plays(
        file: File,
        title: String = "",
        by: String = "",
        paused: Long = 300000,
        queue: Long = 100,
        duck: Boolean = false,
        keep: Boolean = false,
        artwork: File? = null,
    ) = same(
        "ok",
        ask { audio.file(it, Image(file), title, by, how.copy(queue = queue, paused = paused, duck = duck, keep = keep), artwork?.let(::Image)) },
        "start",
    )
    fun adds(file: File) = ask { audio.append(it, Image(file), "", "", null) }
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

// As the settings have them.
private val how = Playback(letters = 128, queue = 100, paused = 300_000, tick = 1000, slowest = 50, fastest = 200, duck = false, keep = false)
private val stream = Stream(
    block = BLOCK.toLong(), ahead = 3, stall = 500, connect = 15_000, wait = 30_000, later = 10_000, patience = 30_000,
    idle_retry = 10_000, retry = 500, max_retry = 4000,
)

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
            same("failed 4 The speed is from 0.5 to 2", ask { audio.speed(it, Double.NaN) })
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
            same("failed 4 This can't be played", ask { audio.file(it, Image(broken), "", "", how, null) })
            same(State.Failed, now().state)
            same("failed 4 This file can't be read", ask { audio.file(it, Image("/nowhere"), "", "", how, null) })
            same("failed 4 A title has at most 128 characters", ask { audio.file(it, Image(broken), "é".repeat(129), "", how, null) })
            val one = file("one", 1.0)
            plays(one, queue = 1)
            same("ok", adds(one))
            same("failed 3", adds(one))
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
            same("failed 2", ask { audio.file(it, Image(one), "", "", how, null) })
            main { app.visibility(true) }
            plays(one)
            main { app.visibility(false) }
            // What plays already makes room for another, as a job may ask for.
            plays(one, paused = 600)
            same("ok", pause())
            SystemClock.sleep(200)
            same("ok", resume())
            SystemClock.sleep(800)
            same(State.Playing, now().state, "it goes on")
            same("ok", pause())
            until(State.Idle)
            until("the end of the service") { player() == null && service() == null }
        }
    },
    "audio shows bounded artwork in its metadata" to {
        Listening(this).run {
            val cover = picture("cover.png", 1024, 1024)
            plays(file("one", 30.0), "Arrival", "Lee", artwork = cover)
            until("the notification") { player() != null }
            val lock = player()!!.controller(world)
            until("the artwork") { lock.metadata?.getBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART) != null }
            val meta = lock.metadata!!
            val art = meta.getBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART)!!
            same(listOf(512, 512), listOf(art.width, art.height), "bounded artwork")
            same(Uri.fromFile(cover).toString(), meta.getString(MediaMetadata.METADATA_KEY_ART_URI))
            check(meta.getBitmap(MediaMetadata.METADATA_KEY_ART) != null) { "no METADATA_KEY_ART" }
            // A file over the artwork limit is left out, without stopping playback.
            val huge = File(app.context.cacheDir, "saved").resolve("huge.png").also { it.writeBytes(ByteArray(4 * 1024 * 1024 + 1)) }
            plays(file("two", 30.0), "Second", artwork = huge)
            until("the next track") { player()?.controller(world)?.metadata?.getString(MediaMetadata.METADATA_KEY_TITLE) == "Second" }
            val next = player()!!.controller(world).metadata!!
            same(null, next.getBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART), "oversized artwork")
            same(State.Playing, now().state)
            same("ok", ask { audio.stop(it) })
            until("the end of the service") { player() == null && service() == null }
        }
    },
    "audio ducks for another app when asked, and comes back" to {
        Listening(this).run {
            val sounds = activity.getSystemService(AudioManager::class.java)
            plays(file("one", 30.0), duck = true)
            until("some sound") { now().state == State.Playing && now().at > 100 }
            same(1.0f, Player.volume, "before ducking")
            val other = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK).setOnAudioFocusChangeListener { }.build()
            same(AudioManager.AUDIOFOCUS_REQUEST_GRANTED, sounds.requestAudioFocus(other))
            until("the lower sound") { Player.volume == 0.2f }
            same(State.Playing, now().state, "it goes on under another app")
            sounds.abandonAudioFocusRequest(other)
            until("the sound back") { Player.volume == 1.0f }
            same(State.Playing, now().state)
            // A call still pauses it, even with ducking.
            val call = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT).setOnAudioFocusChangeListener { }.build()
            same(AudioManager.AUDIOFOCUS_REQUEST_GRANTED, sounds.requestAudioFocus(call))
            until(State.Paused)
            sounds.abandonAudioFocusRequest(call)
            same(1.0f, Player.volume, "paused sound level")
            same("ok", resume())
            until(State.Playing)
            same(1.0f, Player.volume, "resumed sound level")
            same("ok", ask { audio.stop(it) })
            until("the end of the service") { player() == null && service() == null }
        }
    },
    "audio plays again from a headset button after process death" to {
        Listening(this).run {
            val cover = picture("cover.png")
            val one = file("one", 30.0)
            val receivers = activity.packageManager.queryBroadcastReceivers(Intent(Intent.ACTION_MEDIA_BUTTON).setPackage(activity.packageName), 0)
            check(receivers.any { it.activityInfo.name == MediaButtonReceiver::class.java.name && it.activityInfo.exported }) { "no exported MEDIA_BUTTON receiver" }
            plays(one, "Arrival", "Lee", keep = true, artwork = cover)
            until("the notification") { player() != null }
            val saved = activity.getSharedPreferences("drip.audio", 0)
            same("Arrival", saved.getString("title", null))
            same(one.path, saved.getString("path", null))
            // Android ends the process: the service and player are gone, only the saved track stays.
            main {
                AudioService.killForTest()
                Player.forgetForTest()
            }
            until("the end of the service") { player() == null && service() == null }
            same(State.Idle, now().state)
            fun key(code: Int) = main {
                MediaButtonReceiver().onReceive(
                    activity,
                    Intent(Intent.ACTION_MEDIA_BUTTON).putExtra(Intent.EXTRA_KEY_EVENT, KeyEvent(KeyEvent.ACTION_DOWN, code)),
                )
            }
            key(KeyEvent.KEYCODE_MEDIA_PLAY)
            until("sound again") { Player.item != null && now().state == State.Playing }
            until("its notification") { player() != null }
            val lock = player()!!.controller(world)
            until("the saved track") { lock.metadata?.getString(MediaMetadata.METADATA_KEY_TITLE) == "Arrival" }
            same("Lee", lock.metadata!!.getString(MediaMetadata.METADATA_KEY_ARTIST))
            check(lock.metadata!!.getBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART) != null) { "artwork didn't return" }
            key(KeyEvent.KEYCODE_MEDIA_PAUSE)
            until(State.Paused)
            key(KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE)
            until(State.Playing)
            key(KeyEvent.KEYCODE_MEDIA_STOP)
            until(State.Idle)
            until("the end of the service") { player() == null && service() == null }
            same(emptyMap<String, Any?>(), saved.all, "stop forgets the track")
            key(KeyEvent.KEYCODE_MEDIA_PLAY)
            SystemClock.sleep(500)
            same(State.Idle, now().state, "a stopped track doesn't return")
        }
    },
    "audio keeps no web address for the next media button" to {
        Listening(this).run {
            Web.answer = { Reply(200, tone(5.0)) }
            same("ok", web("/one?token=s3cret", "Private", keep = true))
            until("the notification") { player() != null }
            same(emptyMap<String, Any?>(), activity.getSharedPreferences("drip.audio", 0).all, "web address kept")
            val onDisk = File(activity.applicationInfo.dataDir, "shared_prefs/drip.audio.xml")
            check(!onDisk.exists() || !onDisk.readText().contains("s3cret")) { "a web secret was written" }
            same("ok", ask { audio.stop(it) })
            until("the end of the service") { player() == null && service() == null }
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

private const val BLOCK = 128 * 1024

/** As a server with parts does it. [asked] hears which one was wanted. */
private fun parts(sound: ByteArray, tag: String = "\"one\"", asked: (String) -> Unit = {}): (Asked) -> Reply = { it ->
    val range = it.headers["range"]!!
    asked(range)
    val (from, to) = range.removePrefix("bytes=").split('-').map(String::toInt)
    val last = minOf(to, sound.size - 1)
    Reply(206, sound.copyOfRange(from, last + 1), listOf("ETag: $tag", "Content-Range: bytes $from-$last/${sound.size}"))
}

private const val SECOND = 192_000

/** With so many bytes for each second, what the phone has at once is over after some seconds: four blocks, and up to 4 MB of a WAV file in Android's decoder. */
private fun loud(seconds: Double) = tone(seconds, SECOND / 2)

private fun Listening.web(path: String, title: String = "", patience: Long = 30000, keep: Boolean = false, artwork: File? = null) = ask {
    audioWeb.play(it, "https://a.example.com$path", title, "", how.copy(keep = keep), stream.copy(patience = patience), artwork?.let(::Image))
}
private fun Listening.webAdds(path: String) = ask { audioWeb.append(it, "https://a.example.com$path", "", "", stream, null) }

val audioWebTests: List<Pair<String, World.() -> Unit>> = listOf(
    "audio from the web asks for a part at a time, and for the one that is needed" to {
        Listening(this).run {
            val sound = loud(40.0)
            val ranges = CopyOnWriteArrayList<String>()
            val heads = CopyOnWriteArrayList<Map<String, String>>()
            val serve = parts(sound) { ranges += it }
            Web.answer = { heads += it.headers; serve(it) }
            same("ok", web("/one", "Arrival"))
            same(40_000L, now().length)
            same("ok", pause())
            // What nobody hears yet costs nothing.
            val rests = (1..10).any {
                val before = ranges.size
                SystemClock.sleep(1500)
                before == ranges.size
            }
            check(rests && ranges.size in 4..48) { "it asks on while it's paused: ${ranges.size} of ${sound.size / BLOCK + 1} parts" }
            same("bytes=0-${BLOCK - 1}", ranges[0])
            same("identity", heads[0]["accept-encoding"])
            same(null, heads[0]["if-range"])
            same("\"one\"", heads[1]["if-range"])
            check(heads.all { "cookie" !in it && "authorization" !in it }) { "it says who asks" }
            ranges.clear()
            same("ok", ask { audio.seek(it, 37_000) })
            until("the part there") { ranges.any { it.startsWith("bytes=${37 * SECOND / BLOCK * BLOCK}-") } }
            same("ok", webAdds("/two"))
            same("ok", resume())
            until(State.Playing, index = 1)
            check(now().at < 2000) { "the next one begins at ${now().at}" }
        }
    },
    "audio from the web waits for a network that comes back, and gives up on one that doesn't" to {
        Listening(this).run {
            try {
                Web.answer = parts(loud(25.0))
                audio.listening("Audio.changed", true)
                same("ok", web("/one"))
                same("ok", ask { audio.speed(it, 2.0) })
                Web.online = false
                until("some sound") { now().at > 1000 }
                until(State.Loading)
                val at = now().at
                check(at in 1000..20_000) { "it had something to play until $at" }
                SystemClock.sleep(1500)
                same(State.Loading, now().state)
                Web.online = true
                until(State.Playing)
                check(now().at in at - 200..at + 1500) { "it went on at ${now().at} after $at" }
                until(State.Ended)
                same(25_000L, now().at)

                same("ok", web("/one", patience = 1500))
                same("ok", webAdds("/two"))
                Web.online = false
                until(State.Failed)
                check(now().at in 500..20_000) { "the place is lost: ${now()}" }
                same("failed 4 Nothing is playing", webAdds("/three"))
                until("the end of the service") { player() == null && service() == null }
                same("failed 0", web("/one"), "offline")
            } finally {
                Web.online = true
                audio.listening("Audio.changed", false)
            }
        }
    },
    "audio from the web refuses what isn't what it asked for" to {
        Listening(this).run {
            val sound = loud(12.0)
            val good = parts(sound)
            same("failed 2", ask { audioWeb.play(it, "https://b.example.com/one", "", "", how, stream, null) }, "a server that isn't in needs")
            same("failed 2", ask { audioWeb.append(it, "http://a.example.com/one", "", "", stream, null) }, "without a safe connection")
            same("failed 4 This address can't be used", ask { audioWeb.play(it, "https://me:secret@a.example.com/one", "", "", how, stream, null) })
            same("failed 4 This address can't be used", web("/" + "a".repeat(4096)))
            Web.answer = { Reply(404) }
            same("failed 4 The server has no sound here (404)", web("/one"))
            Web.asked.clear()
            Web.answer = { Reply(302, headers = listOf("Location: https://a.example.com/two")) }
            same("failed 4 The server has no sound here (302)", web("/one"))
            same(1, Web.asked.size, "it followed: ${Web.asked}")
            for (range in listOf("bytes 1-${BLOCK}/${sound.size}", "bytes 0-9/${sound.size}", "bytes 0-${BLOCK - 1}/*", "", "bytes 0-${BLOCK - 1}/99999999999999999999")) {
                Web.answer = { Reply(206, sound.copyOf(BLOCK), listOf("Content-Range: $range")) }
                same("failed 4 The server sends another part than was asked for", web("/one"), range)
            }
            Web.answer = { good(it).let { all -> Reply(206, all.body, all.headers, cut = true) } }
            same("failed 4 The connection broke off", web("/one"))
            Web.answer = parts("this is no sound".toByteArray())
            same("failed 4 This can't be played", web("/one"))
            same("failed 4 The connection to the server isn't safe", Listening(world, "wrong.example.com").run { ask { audioWeb.play(it, "https://wrong.example.com/one", "", "", how, stream, null) } })
            // Another file under the same address, in the middle.
            for (other in listOf<(Asked) -> Reply>(parts(sound, "\"two\""), parts(sound + sound), { Reply(200, sound) })) {
                Web.answer = { (if (it.headers["range"]!!.startsWith("bytes=0-")) good else other)(it) }
                // The decoder may get there before the first sound, and then the start hears of it.
                val said = web("/one")
                check(said == "ok" || said == "failed 4 The sound on the server has changed") { "$said" }
                until(State.Failed)
            }
        }
    },
    "audio from a web server without parts plays from its start" to {
        Listening(this).run {
            Web.answer = { Reply(200, loud(9.0)) }
            same("ok", web("/one"))
            same("failed 4 This server only sends sound from its start", ask { audio.seek(it, 1000) })
            same("ok", ask { audio.speed(it, 2.0) })
            until("some sound") { now().at > 3000 }
            same("ok", pause())
            SystemClock.sleep(500)
            same("ok", resume())
            until(State.Ended)
            // It breaks off, and can't be asked for the rest.
            Web.answer = { Reply(200, loud(9.0), cut = true) }
            same("ok", web("/one"))
            until(State.Failed)
        }
    },
    "audio from a web server without parts keeps what comes while the decoder looks back" to {
        val sound = ByteArray(6 * BLOCK) { (it / BLOCK).toByte() }
        val back = CountDownLatch(1)
        Web.raw = { _, _, _, _, out, _ ->
            out.write("HTTP/1.1 200 OK\r\nContent-Length: ${sound.size}\r\nConnection: close\r\n\r\n".toByteArray())
            // The fourth block is on its way when the decoder goes back to the first.
            out.write(sound, 0, 3 * BLOCK + 9)
            out.flush()
            back.await(10, TimeUnit.SECONDS)
            out.write(sound, 3 * BLOCK + 9, sound.size - 3 * BLOCK - 9)
            true
        }
        val source = WebSource(URL("https://a.example.com/one"), stream) {}
        try {
            val ready = CountDownLatch(1)
            var broken: Any? = null
            source.open(object : Heard {
                override fun ready() = ready.countDown()
                override fun waits(yes: Boolean) = Unit
                override fun broken(why: Error) {
                    broken = why
                }
            })
            check(ready.await(10, TimeUnit.SECONDS)) { "no first block" }
            val byte = ByteArray(1)
            fun at(block: Int): Int = source.readAt(block.toLong() * BLOCK, byte, 0, 1).also { same(block, byte[0].toInt()) }
            at(1)
            SystemClock.sleep(500)
            at(0)
            back.countDown()
            SystemClock.sleep(500)
            for (block in 1..5) at(block)
            same(null, broken)
        } finally {
            back.countDown()
            Web.raw = null
            source.close()
        }
    },
    "audio from the web stops asking when nobody waits for it" to {
        Listening(this).run {
            Web.left.clear()
            val hangs = CountDownLatch(1)
            Web.raw = { _, path, _, body, _, _ ->
                hangs.countDown()
                // Ends when the phone hangs up.
                runCatching { body.read() }.let {}
                Web.left += path
                true
            }
            val call = begin { audioWeb.play(it, "https://a.example.com/one", "", "", how, stream, null) }
            check(hangs.await(10, TimeUnit.SECONDS)) { "nobody asked" }
            same(State.Loading, now().state)
            onEngine { app.cancelled(call) }
            until(State.Idle)
            until("the phone to hang up") { "/one" in Web.left }
            // Another start does the same to the first, and tells it.
            begin { audioWeb.play(it, "https://a.example.com/two", "", "", how, stream, null) }
            until("the question") { now().state == State.Loading }
            val file = file("one", 5.0)
            begin { audio.file(it, Image(file), "", "", how, null) }
            same(listOf("failed 4 It was stopped", "ok"), listOf(next(), next()))
            same(State.Playing, now().state)
            Web.raw = null
        }
    },
    "audio_app: web sound goes on without the app" to {
        Web.answer = parts(loud(60.0))
        press("Web")
        shows("now playing 0 after 1 s")
        restart {
            // Longer than what was there when the app ended.
            SystemClock.sleep(7000)
            check(Player.now().let { it.state == State.Playing && it.at > 7000 }) { "it ended with the app: ${Player.now()}" }
        }
        until("the place") { renderer.view.words().any { Regex("now playing 0 after ([89]|1\\d) s") in it } }
        same(emptyList<String>(), drip.demo.DemoActivity.troubles.toList(), "troubles")
    },
    "audio handles released player and omits seek action on non-seekable streams" to {
        Listening(this).run {
            // Non-seekable 200 stream must not advertise ACTION_SEEK_TO in MediaSession PlaybackState.
            Web.answer = { Reply(200, loud(15.0)) }
            same("ok", web("/live", "Live"))
            until("the notification") { player() != null }
            val liveActions = player()!!.controller(world).playbackState!!.actions
            same(0L, liveActions and PlaybackState.ACTION_SEEK_TO, "non-seekable should omit seek action")
            same("ok", ask { audio.stop(it) })
            until("the end of the service") { player() == null && service() == null }

            // Seekable file includes ACTION_SEEK_TO, and a broken/released MediaPlayer does not crash now/pause/seek.
            plays(file("guard", 15.0), "Guard")
            until("the notification") { player() != null }
            val fileActions = player()!!.controller(world).playbackState!!.actions
            check(fileActions and PlaybackState.ACTION_SEEK_TO != 0L) { "seekable file should expose seek action" }
            main {
                val field = Player::class.java.getDeclaredField("media").apply { isAccessible = true }
                (field.get(Player) as android.media.MediaPlayer).release()
            }
            // Without IllegalStateException guards, now() and seek() crash here.
            same(0L, now().at)
            same("failed 4 This can't be played", ask { audio.seek(it, 1000) })
            same(State.Failed, now().state)
            until("the end of the service") { player() == null && service() == null }
        }
    },
)
