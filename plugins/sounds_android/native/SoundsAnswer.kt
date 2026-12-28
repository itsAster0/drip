package plugin.sounds_android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.SoundPool
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.provider.Settings
import drip.plugin.App
import plugin.sounds.Sounds

private const val VOICES = 4

/** A cue that comes later than this after its tap would sound like a mistake. */
private const val LATE = 250L

private data class Clip(val id: Int, val millis: Long)

class SoundsAnswer(private val app: App) : Sounds {
    private val context = app.context.applicationContext
    private val audio = context.getSystemService(AudioManager::class.java)
    private var pool: SoundPool? = null
    private val ready = mutableMapOf<String, Clip>()
    internal val voices = mutableMapOf<Int, Long>()

    // The last cue that was asked for while it was loading, and until when it may still begin.
    private var waiting: Pair<String, Long>? = null

    override fun play(name: String) {
        val screen = app.activity ?: return
        app.main {
            if (screen === app.activity && screen.hasWindowFocus()) playNow(name)
        }
    }

    // SoundPool replaces an old voice on overflow. Keep end times to drop the new one instead.
    internal fun playNow(name: String): Int {
        if (app.activity?.hasWindowFocus() != true) return 0
        if (pool == null) app.whileVisible(::start)
        if (audio.ringerMode != AudioManager.RINGER_MODE_NORMAL || audio.mode != AudioManager.MODE_NORMAL ||
            Settings.System.getInt(context.contentResolver, Settings.System.SOUND_EFFECTS_ENABLED, 1) == 0
        ) return 0
        val now = SystemClock.elapsedRealtime()
        val clip = ready[name]
        waiting = if (clip == null) name to now + LATE else null
        if (clip == null) return 0
        voices.values.removeAll { it <= now }
        if (voices.size >= VOICES) return 0
        val stream = pool?.play(clip.id, 1f, 1f, 1, 0, 1f) ?: return 0
        if (stream != 0) voices[stream] = now + clip.millis
        return stream
    }

    private fun start(): () -> Unit {
        val attributes = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build()
        val sounds = SoundPool.Builder().setMaxStreams(VOICES).setAudioAttributes(attributes).build()
        pool = sounds
        val noisy = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                voices.keys.forEach { sounds.stop(it) }
                voices.clear()
            }
        }
        context.registerReceiver(noisy, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
        val thread = HandlerThread("Load sounds").apply { start() }
        val worker = Handler(thread.looper)
        worker.post { load(sounds) }
        return {
            context.unregisterReceiver(noisy)
            waiting = null
            ready.clear()
            voices.keys.forEach { sounds.stop(it) }
            voices.clear()
            pool = null
            worker.post { sounds.release() }
            thread.quitSafely()
        }
    }

    private fun load(sounds: SoundPool) {
        // The listener and load calls share this looper, so even a fast callback finds its name.
        val pending = mutableMapOf<Int, Pair<String, Long>>()
        sounds.setOnLoadCompleteListener { _, id, status ->
            val clip = pending.remove(id)
            if (clip != null && status == 0) app.main {
                if (pool === sounds) {
                    ready[clip.first] = Clip(id, clip.second)
                    val (name, until) = waiting ?: return@main
                    if (name == clip.first && SystemClock.elapsedRealtime() <= until) playNow(name)
                }
            }
        }
        val assets = context.assets
        val files = try { assets.list("sounds") ?: return } catch (_: Exception) { return }
        var encoded = 0L
        var decoded = 0L
        for (file in files.take(12)) {
            try {
                assets.openFd("sounds/$file").use { fd ->
                    if (fd.length !in 1..524288L || encoded + fd.length > 3 * 1024 * 1024) return@use
                    val reader = MediaExtractor()
                    val format = try {
                        reader.setDataSource(fd.fileDescriptor, fd.startOffset, fd.length)
                        reader.getTrackFormat(0)
                    } finally {
                        reader.release()
                    }
                    val us = format.getLong(MediaFormat.KEY_DURATION)
                    val rate = format.getInteger(MediaFormat.KEY_SAMPLE_RATE)
                    val channels = format.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
                    if (us !in 1..3_000_000L || rate !in 1..384000 || channels !in 1..32) return@use
                    val pcm = ((us * rate + 999999) / 1000000) * channels * 2
                    if (pcm >= 1_000_000 || decoded + pcm > 4 * 1024 * 1024) return@use
                    val id = sounds.load(fd, 1)
                    if (id != 0) {
                        encoded += fd.length
                        decoded += pcm
                        pending[id] = file.substringBeforeLast('.') to ((us + 999) / 1000)
                    }
                }
            } catch (_: Exception) {
                // An unreadable cue leaves the others available.
            }
        }
    }
}
