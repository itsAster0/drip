package plugin.counts_android

import drip.plugin.App
import drip.plugin.Call
import plugin.counts.Counts
import plugin.counts.Phones

class CountsAnswer(app: App) : Counts {
    private val core = CountsCore.of(app)

    // Another engine may have used this folder with a different consent policy.
    init {
        core.setServer(null)
        core.enqueue { core.awaitSettings() }
    }

    override fun begin(phones: Phones, ask: Boolean, interval: Long, retry: Long, backoff: Long, timeout: Long) = core.enqueue { core.begin(phones, ask, interval, retry, backoff, timeout) }

    override fun allow(yes: Boolean) = core.allowAsync(yes)

    override fun allowed(call: Call<Boolean>, ask: Boolean) = core.enqueue { call.done(core.isAllowed(ask)) }

    override fun set_id(id: String?) = core.setIdAsync(id)
}
