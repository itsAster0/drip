package plugin.audio_android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaPlayer
import android.media.PlaybackParams
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Tries
import plugin.audio.Playback
import plugin.audio.Position
import plugin.audio.State
import java.io.Closeable
import java.io.FileInputStream

/** What the decoder reads. The [Player] closes it when it's over, also when it never got its turn. */
internal interface Source : Closeable {
    /** Whether it can go to another place. */
    val jumps get() = true

    /** Tells [heard] when a decoder can [attach]. */
    fun open(heard: Heard) = heard.ready()
    fun attach(player: MediaPlayer)
}

/** Any thread may tell it. */
internal interface Heard {
    fun ready()

    /** The decoder needs what doesn't come, now or ever. */
    fun waits(yes: Boolean)
    fun broken(why: Error)
}

/** Open from the start, so that it's still there at its turn when somebody makes room in the cache. */
internal class FileSource(val path: String) : Source {
    private val file = FileInputStream(path)

    override fun attach(player: MediaPlayer) = player.setDataSource(file.fd)
    override fun close() = file.close()
}

internal class Item(val source: Source, val title: String, val by: String, val artwork: Artwork? = null)

/**
 * The one player of the process, with the list of what comes next. An engine ends when the user leaves the app, so nothing here belongs to one.
 * All of it is on the main thread. Commands give null, or why they can't be done.
 */
internal object Player {
    private val nothing = Error.Failed("Nothing is playing")
    private val sound = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build()
    private val handler = Handler(Looper.getMainLooper())

    private lateinit var playback: Playback

    /** How long a title may be. Without a player, what comes next fails anyway. */
    val letters get() = if (item == null) Long.MAX_VALUE else playback.letters

    private lateinit var context: Context
    private val audio by lazy { context.getSystemService(AudioManager::class.java) }

    /** The processor would sleep with the screen off, also between two of them, where a `MediaPlayer` holds nothing. */
    private val awake by lazy {
        context.getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "drip:audio").apply { setReferenceCounted(false) }
    }

    /** What plays now, or null when all is over. */
    var item: Item? = null
        private set
    private val waiting = ArrayDeque<Item>()
    private var media: MediaPlayer? = null
    private var state: State = State.Idle
    private var index = 0L
    private var speed = 1.0

    /** What the user wants, also while it still loads. */
    var wanted = false
        private set
    private var ready = false

    /** The decoder waits for the server. */
    private var starved = false
    private var length: Long? = null

    /** Where it goes, until it's there. */
    private var target: Long? = null

    /** The level that the decoder has now. */
    internal var volume = 1f
        private set

    /** The script that waits for the first sound. */
    private var starting: Tries<Unit>? = null

    /** What stays to be seen when there is no player any more. */
    private var last = Position(0, null, 1.0, 0, State.Idle)

    private val watchers = LinkedHashSet<(Position) -> Unit>()

    fun now() = if (item == null) last else Position(at(), length, speed, index, state)

    private fun at() = target ?: if (ready) runCatching { media?.currentPosition?.toLong() }.getOrNull() ?: 0 else 0

    // What scripts and the user's buttons do.

    fun start(app: App, first: Item, call: Tries<Unit>, how: Playback) {
        if (!AudioService.begin(app)) {
            first.source.close()
            return call.fail(Error.Denied)
        }
        context = app.context.applicationContext
        clear()
        playback = how
        starting = call
        call.onCancel { app.main { if (starting === call) stop() } }
        index = 0
        speed = 1.0
        wanted = true
        prepare(first)
    }

    /** A button of a headset or Bluetooth, after Android ended the app. */
    fun restore(app: Context): Boolean {
        if (item != null) return false
        val saved = LastTrack.read(app) ?: run {
            LastTrack.forget(app)
            return false
        }
        if (!AudioService.beginFromButton(app)) {
            saved.item.source.close()
            return false
        }
        context = app.applicationContext
        clear()
        playback = saved.how
        index = 0
        speed = 1.0
        wanted = true
        prepare(saved.item)
        return true
    }

    fun append(next: Item): Error? {
        val why = if (item == null) nothing else if (waiting.size >= playback.queue) Error.Full else null
        if (why == null) waiting += next else next.source.close()
        return why
    }

    fun pause(): Error? {
        if (item == null) return nothing
        wanted = false
        if (ready) {
            if (state != State.Paused) runCatching { media?.pause() }.let {}
            state = State.Paused
        }
        quiet()
        handler.removeCallbacks(tired)
        handler.postDelayed(tired, playback.paused)
        changed()
        return null
    }

    fun resume(): Error? {
        if (item == null) return nothing
        if (wanted) return null
        // One that still loads asks for the sound when it's ready.
        if (ready && !play()) return Error.Denied
        wanted = true
        handler.removeCallbacks(tired)
        changed()
        return null
    }

    fun seek(to: Long): Error? {
        val source = item?.source ?: return nothing
        if (!source.jumps) return Error.Failed("This server only sends sound from its start")
        val place = to.coerceIn(0, length ?: Long.MAX_VALUE)
        target = place
        if (ready) {
            try {
                media!!.seekTo(place, MediaPlayer.SEEK_CLOSEST)
            } catch (_: IllegalStateException) {
                val err = Error.Failed("This can't be played")
                broken(err)
                return err
            }
        }
        changed()
        return null
    }

    fun speed(rate: Double): Error? {
        if (item == null) return nothing
        val how = playback
        fun factor(percent: Long) = percent / 100.0 // fixed: percent to playback rate
        fun label(percent: Long) = factor(percent).toString().removeSuffix(".0")
        if (rate !in factor(how.slowest)..factor(how.fastest)) return Error.Failed("The speed is from ${label(how.slowest)} to ${label(how.fastest)}")
        val before = speed
        speed = rate
        // Android starts a paused player when it gets a speed.
        if (ready && wanted && !hurry()) {
            speed = before
            return Error.Failed("This phone can't play it at this speed")
        }
        changed()
        return null
    }

    fun stop() {
        if (::context.isInitialized) LastTrack.forget(context)
        if (item != null) end(State.Idle) else if (state != State.Idle) rest(State.Idle, 0)
    }

    // One after the other.

    private fun prepare(next: Item) {
        item = next
        state = State.Loading
        ready = false
        length = null
        target = null
        LastTrack.update(context, next, playback)
        next.source.open(object : Heard {
            private fun main(run: () -> Unit) {
                handler.post { if (item === next) run() }
            }
            override fun ready() = main { attach(next.source) }
            override fun waits(yes: Boolean) = main {
                starved = yes
                still = -1
                handler.removeCallbacks(silence)
                if (yes) handler.post(silence)
                if (!yes && ready && wanted && state == State.Loading) {
                    state = State.Playing
                    changed()
                }
            }
            override fun broken(why: Error) = main { this@Player.broken(why) }
        })
        changed()
    }

    private fun attach(source: Source) {
        val player = MediaPlayer()
        media = player
        // What an older one still says is about something that is gone.
        player.setOnPreparedListener { if (it === media) prepared() }
        player.setOnCompletionListener { if (it === media) completed() }
        player.setOnSeekCompleteListener {
            if (it === media) {
                target = null
                changed()
            }
        }
        player.setOnErrorListener { it, _, _ ->
            if (it === media) broken(Error.Failed("This can't be played"))
            true
        }
        player.setAudioAttributes(sound)
        try {
            source.attach(player)
            player.prepareAsync()
        } catch (_: Exception) {
            broken(Error.Failed("This can't be played"))
        }
    }

    /** Where it was at the last look. */
    private var still = -1L

    /** A decoder waits long before the user hears it, because it has some seconds of its own. So this looks whether it still moves. */
    private val silence = object : Runnable {
        override fun run() {
            if (!starved) return
            if (state == State.Playing) {
                val at = at()
                if (at == still) {
                    state = State.Loading
                    changed()
                }
                still = at
            }
            handler.postDelayed(this, 500) // fixed: how often it looks whether the sound still moves
        }
    }

    private fun prepared() {
        ready = true
        length = runCatching { media?.duration?.toLong() }.getOrNull()?.takeIf { it > 0 }
        target?.let {
            target = null
            seek(it)
        }
        if (!wanted) {
            state = State.Paused
        } else if (!play()) {
            // A phone call. The user can go on with one of a list after it.
            starting?.let {
                starting = null
                it.fail(Error.Denied)
                return stop()
            }
            pause()
        }
        starting?.done(Unit)
        starting = null
        changed()
    }

    private fun completed() {
        val next = waiting.removeFirstOrNull() ?: return end(State.Ended)
        release()
        index++
        prepare(next)
    }

    private fun broken(why: Error) {
        val call = starting
        starting = null
        end(State.Failed)
        call?.fail(why)
    }

    /** Whether Android lets it be heard. */
    private fun play(): Boolean {
        if (!loud()) return false
        setLevel(if (lowered) DUCKED else 1f)
        try {
            media!!.start()
        } catch (_: IllegalStateException) {
            quiet()
            broken(Error.Failed("This can't be played"))
            return false
        }
        state = State.Playing
        hurry()
        return true
    }

    private fun setLevel(level: Float) {
        volume = level
        runCatching { media?.setVolume(level, level) }.let {}
    }

    /** What the player has from Android on its own is 1. */
    private fun hurry() = try {
        val player = media!!
        if (speed != 1.0 || player.playbackParams.speed != 1f) player.playbackParams = PlaybackParams().setSpeed(speed.toFloat()).setPitch(1f)
        true
    } catch (_: RuntimeException) {
        false
    }

    private fun end(how: State) {
        if (how == State.Failed && ::context.isInitialized) LastTrack.forget(context)
        val at = if (how == State.Ended) length ?: at() else if (how == State.Failed) at() else 0
        clear()
        rest(how, at)
        AudioService.end()
    }

    private fun rest(how: State, at: Long) {
        last = if (how == State.Idle) Position(0, null, 1.0, 0, how) else Position(at, length, speed, index, how)
        state = how
        changed()
    }

    /** Lets go of all that it holds. */
    private fun clear() {
        starting?.let {
            starting = null
            it.fail(Error.Failed("It was stopped"))
        }
        handler.removeCallbacks(tired)
        if (item != null) quiet()
        release()
        for (one in waiting) one.source.close()
        waiting.clear()
        wanted = false
    }

    private fun release() {
        // First what it reads, because it may wait for that.
        item?.source?.close()
        item = null
        media?.release()
        media = null
        ready = false
        starved = false
        handler.removeCallbacks(silence)
        target = null
    }

    private val tired = Runnable { stop() }

    // Other sound on the phone.

    private var listens = false
    private var focus: AudioFocusRequest? = null
    private var lowered = false
    internal val unplugged = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (listens) pause()
        }
    }

    private fun loud(): Boolean {
        if (listens) return true
        val ask = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN).setAudioAttributes(sound)
            // Pause where Android would only make it quieter, unless this start asks for ducking.
            .setWillPauseWhenDucked(!playback.duck)
            .setOnAudioFocusChangeListener({ hears(it) }, handler).build()
        if (audio.requestAudioFocus(ask) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) return false
        val filter = IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
        if (Build.VERSION.SDK_INT >= 33) context.registerReceiver(unplugged, filter, Context.RECEIVER_NOT_EXPORTED)
        else context.registerReceiver(unplugged, filter)
        focus = ask
        listens = true
        lowered = false
        return true
    }

    private fun hears(change: Int) {
        if (!listens) return
        when {
            change == AudioManager.AUDIOFOCUS_GAIN -> lower(false)
            change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK && playback.duck -> lower(true)
            change < 0 -> pause()
        }
    }

    private fun lower(yes: Boolean) {
        if (lowered == yes) return
        lowered = yes
        setLevel(if (yes) DUCKED else 1f)
    }

    private fun quiet() {
        if (!listens) return
        listens = false
        focus?.let { audio.abandonAudioFocusRequest(it) }
        focus = null
        lowered = false
        setLevel(1f)
        runCatching { context.unregisterReceiver(unplugged) }.let {}
    }

    // Who hears of it.

    fun watch(watcher: (Position) -> Unit) {
        watchers += watcher
        ticks()
    }

    fun unwatch(watcher: (Position) -> Unit) {
        watchers -= watcher
        ticks()
    }

    private fun changed() {
        if (item != null && wanted) runCatching { awake.acquire() }.let {}
        else if (::context.isInitialized && awake.isHeld) runCatching { awake.release() }.let {}
        if (item != null) AudioService.show()
        tell()
        ticks()
    }

    private fun tell() {
        val position = now()
        for (watcher in watchers.toList()) watcher(position)
    }

    private val tick = object : Runnable {
        override fun run() {
            tell()
            handler.postDelayed(this, playback.tick)
        }
    }

    private fun ticks() {
        handler.removeCallbacks(tick)
        if (state == State.Playing && watchers.isNotEmpty()) handler.postDelayed(tick, playback.tick)
    }

    /** Only tests: as if Android ended the process, without touching the saved track. */
    internal fun forgetForTest() {
        clear()
        handler.removeCallbacks(tick)
        state = State.Idle
        index = 0
        speed = 1.0
        last = Position(0, null, 1.0, 0, State.Idle)
        watchers.clear()
        if (::context.isInitialized && awake.isHeld) runCatching { awake.release() }.let {}
    }

    // fixed: quiet enough to hear another app's short sound
    private const val DUCKED = 0.2f
}
