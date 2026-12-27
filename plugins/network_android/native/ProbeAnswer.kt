package plugin.network_android

import drip.plugin.App
import drip.plugin.Call
import drip.plugin.isOn
import java.net.URL
import java.util.WeakHashMap
import javax.net.ssl.HttpsURLConnection
import plugin.network.Probe

class ProbeAnswer(private val app: App) : Probe {
    override fun to(call: Call<Unit>, url: String) = call.main {
        val address = runCatching { URL(url) }.getOrNull()
        if (url.length > 2048 || url.any { it <= ' ' || it == '\\' } || address == null ||
            address.userInfo != null || address.ref != null || !address.isOn(call.hosts)) {
            app.trouble("Probe.to needs an HTTPS address on the app's declared host")
        } else {
            targets[app] = address
        }
        call.done(Unit)
    }

    companion object {
        // Main thread only. A URL never holds its engine.
        private val targets = WeakHashMap<App, URL>()
        internal fun target(app: App) = targets[app]
    }
}

/** No redirects, response body, saved result or custom trust policy. Even a 404 proves the server answered. */
internal fun answered(address: URL): Boolean {
    val request = address.openConnection() as HttpsURLConnection
    return try {
        request.instanceFollowRedirects = false
        request.useCaches = false
        request.requestMethod = "HEAD"
        request.connectTimeout = 2000
        request.readTimeout = 2000
        request.responseCode in 100..599
    } finally {
        request.disconnect()
    }
}
