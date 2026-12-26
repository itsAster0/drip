package plugin.counts_android

import drip.plugin.App
import drip.plugin.Call
import plugin.counts.Counts
import plugin.counts.Setup

class CountsAnswer(app: App) : Counts {
    private val core = CountsCore.of(app)

    override fun setup(to: Setup) = core.setupAsync(to)

    override fun allow(yes: Boolean) = core.allowAsync(yes)

    override fun allowed(call: Call<Boolean>) = core.allowedAsync(call)
}
