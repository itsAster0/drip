package plugin.audio_android

import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Image
import drip.plugin.Tries
import drip.plugin.isOn
import plugin.audio.AudioWeb
import plugin.audio.Playback
import plugin.audio.Stream
import java.net.MalformedURLException
import java.net.URL

class AudioWebAnswer(private val app: App) : AudioWeb {
    override fun play(call: Tries<Unit>, url: String, title: String, by: String, how: Playback, stream: Stream, artwork: Image?) = call.main {
        call.web(url, title, by, how.letters, stream, artwork)?.let { Player.start(app, it, call, how) }
    }

    override fun append(call: Tries<Unit>, url: String, title: String, by: String, stream: Stream, artwork: Image?) = call.main {
        call.web(url, title, by, Player.letters, stream, artwork)?.let { call.says(Player.append(it)) }
    }

    /** It asks the server at its turn. By then no script may be there, so the address has to be good now. */
    private fun Tries<Unit>.web(url: String, title: String, by: String, letters: Long, stream: Stream, artwork: Image?): Item? {
        val address = try {
            URL(url).takeIf { url.length <= 4096 && it.userInfo == null } // fixed: longer than any address that servers take
        } catch (_: MalformedURLException) {
            null
        }
        if (address == null) {
            fail(Error.Failed("This address can't be used"))
            return null
        }
        if (!address.isOn(hosts)) {
            fail(Error.Denied)
            return null
        }
        return item(title, by, letters, artwork) { WebSource(address, stream, app::serverAnswered) }
    }
}
