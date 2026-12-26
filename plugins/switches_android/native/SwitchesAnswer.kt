package plugin.switches_android

import android.os.SystemClock
import drip.plugin.App
import drip.plugin.AppInfo
import drip.plugin.AppObserver
import plugin.switches.Switches
import plugin.switches.SwitchesEvents
import java.net.CookieHandler
import java.net.HttpURLConnection
import java.net.URL

// Until plugin settings can supply these, use every look and the release server.
private const val EVERY_MS = 0L
private val server: String? = null

class SwitchesAnswer(private val app: App) : Switches, AppObserver {
    private val events = SwitchesEvents(app)
    private var active = false
    private var shown = false
    private var due: AppInfo? = null
    private var busy = false
    private var next = 0L
    private var source: String? = null

    init { app.observe(this) }

    // An older release in this build may not use the plugin. It must send nothing.
    override fun begin() {
        synchronized(this) {
            if (active) return
            active = true
            if (!shown || due == null) return
        }
        Thread(::fetch, "switches").start()
    }

    override fun onShown(info: AppInfo) {
        synchronized(this) { shown = true }
        fetch()
    }

    override fun onSync(info: AppInfo) {
        synchronized(this) {
            source = server ?: info.server
            due = info.takeIf { it.hasScreen }
        }
        fetch()
    }

    private fun fetch() {
        val address: String
        val info: AppInfo
        synchronized(this) {
            if (!active || !shown || busy) return
            info = due ?: return
            due = null
            address = source ?: return
            val now = SystemClock.elapsedRealtime()
            if (now < next) return
            next = now + EVERY_MS
            busy = true
        }
        try {
            val bytes = get(address.trimEnd('/') + "/" + info.id + "/switches") ?: return
            val answer = readSwitches(bytes, app::fits) ?: return
            synchronized(this) {
                if (address == source) events.changed(answer)
            }
        } finally {
            synchronized(this) { busy = false }
        }
    }
}

private fun get(address: String): ByteArray? = try {
    val url = URL(address)
    val local = url.protocol == "http" && url.host == "127.0.0.1"
    if ((!local && url.protocol != "https") || url.userInfo != null || url.query != null || url.ref != null ||
        CookieHandler.getDefault() != null) null
    else read(url.openConnection() as HttpURLConnection)
} catch (_: java.io.IOException) {
    null
}

private fun read(connection: HttpURLConnection): ByteArray? {
    try {
        connection.instanceFollowRedirects = false
        connection.useCaches = false
        connection.connectTimeout = 10_000
        connection.readTimeout = 10_000
        connection.setRequestProperty("User-Agent", "drip")
        connection.setRequestProperty("Accept-Encoding", "identity")
        if (connection.responseCode != 200) return null
        val size = connection.contentLengthLong
        if (size > MAX_BYTES) return null
        val buffer = ByteArray(MAX_BYTES + 1)
        var count = 0
        connection.inputStream.use { input ->
            while (count < buffer.size) {
                val got = input.read(buffer, count, buffer.size - count)
                if (got < 0) break
                count += got
            }
        }
        if (count > MAX_BYTES || (size >= 0 && count.toLong() != size)) return null
        return buffer.copyOf(count)
    } finally {
        connection.disconnect()
    }
}
