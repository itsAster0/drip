package plugin.counts_android

import drip.plugin.App
import plugin.counts.CountsServer

class CountsServerAnswer(app: App) : CountsServer {
    private val core = CountsCore.of(app)

    override fun to(url: String) = core.setServer(url)
}
