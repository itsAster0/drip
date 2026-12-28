package plugin.audio_android

import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Tries
import drip.plugin.isOn
import plugin.audio.AudioWeb
import java.net.MalformedURLException
import java.net.URL

private const val LONGEST = 4096

class AudioWebAnswer(private val app: App) : AudioWeb {
    override fun play(call: Tries<Unit>, url: String, title: String, by: String) = call.main {
        call.web(url, title, by)?.let { Player.start(app, it, call) }
    }

    override fun append(call: Tries<Unit>, url: String, title: String, by: String) = call.main {
        call.web(url, title, by)?.let { call.says(Player.append(it)) }
    }

    /** It asks the server at its turn. By then no script may be there, so the address has to be good now. */
    private fun Tries<Unit>.web(url: String, title: String, by: String): Item? {
        val address = try {
            URL(url).takeIf { url.length <= LONGEST && it.userInfo == null }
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
        return item(title, by) { WebSource(address, app::serverAnswered) }
    }
}
