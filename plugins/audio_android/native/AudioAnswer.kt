package plugin.audio_android

import drip.plugin.App
import drip.plugin.Call
import drip.plugin.Error
import drip.plugin.Image
import drip.plugin.Tries
import plugin.audio.Audio
import plugin.audio.AudioEvents
import plugin.audio.Playback
import plugin.audio.Position

/** For each engine. The [Player] outlives it, because the user can leave the app while something plays. */
class AudioAnswer(private val app: App) : Audio {
    private val watcher: (Position) -> Unit = AudioEvents(app)::changed

    override fun file(call: Tries<Unit>, file: Image, title: String, by: String, how: Playback, artwork: Image?) = call.main {
        call.item(title, by, how.letters, artwork) { FileSource(file.path) }?.let { Player.start(app, it, call, how) }
    }

    override fun append(call: Tries<Unit>, file: Image, title: String, by: String, artwork: Image?) = call.main {
        call.item(title, by, Player.letters, artwork) { FileSource(file.path) }?.let { call.says(Player.append(it)) }
    }

    override fun pause(call: Tries<Unit>) = call.main { call.says(Player.pause()) }

    override fun resume(call: Tries<Unit>) = call.main { call.says(Player.resume()) }

    override fun seek(call: Tries<Unit>, to: Long) = call.main { call.says(Player.seek(to)) }

    override fun speed(call: Tries<Unit>, rate: Double) = call.main { call.says(Player.speed(rate)) }

    override fun stop(call: Tries<Unit>) = call.main {
        Player.stop()
        call.done(Unit)
    }

    override fun now(call: Call<Position>) = call.main { call.done(Player.now()) }

    override fun listening(event: String, yes: Boolean) = app.main { if (yes) Player.watch(watcher) else Player.unwatch(watcher) }
}

internal fun Tries<Unit>.says(why: Error?) = if (why == null) done(Unit) else fail(why)

/** Null after a failure that the script has heard of. A picture that is too large or can't be read is left out. */
internal fun Tries<Unit>.item(title: String, by: String, letters: Long, artwork: Image?, source: () -> Source): Item? {
    if (listOf(title, by).any { it.codePointCount(0, it.length) > letters }) {
        fail(Error.Failed("A title has at most $letters characters"))
        return null
    }
    return try {
        Item(source(), title, by, Artwork.read(artwork))
    } catch (_: java.io.IOException) {
        fail(Error.Failed("This file can't be read"))
        null
    }
}
