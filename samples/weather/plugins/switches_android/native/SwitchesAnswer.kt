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

class SwitchesAnswer(private val app: App) : Switches, AppObserver {
    private val events = SwitchesEvents(app)
    private var active = false
    private var shown = false
    private var due: AppInfo? = null
    private var busy = false
    private var next = 0L
    private var pause = 0L
    private var wait = 0
    private var source: String? = null

    init { app.observe(this) }

    // An older release in this build may not use the plugin. It must send nothing.
    override fun begin(every: Long, wait: Long) {
        synchronized(this) {
            pause = every
            this.wait = wait.toInt()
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
            source = info.server
            if (due?.published != true || info.published || !info.hasScreen) due = info.takeIf { it.hasScreen }
        }
        fetch()
    }

    private fun fetch() {
        do {
            val info = synchronized(this) {
                if (!active || !shown || busy) return
                val info = due ?: return
                due = null
                if (!info.published && SystemClock.elapsedRealtime() < next) return
                busy = true
                info
            }
            try {
                download(info)
            } finally {
                synchronized(this) { busy = false }
            }
        } while (synchronized(this) { due?.published == true })
    }

    private fun download(info: AppInfo) {
        val address = info.server ?: return
        val bytes = get(address.trimEnd('/') + "/" + info.id + "/switches", synchronized(this) { wait }) ?: return
        val answer = readSwitches(bytes, app::fits) ?: return
        synchronized(this) {
            next = SystemClock.elapsedRealtime() + pause
            if (address == source) events.changed(answer)
        }
    }
}

private fun get(address: String, wait: Int): ByteArray? = try {
    val url = URL(address)
    val local = url.protocol == "http" && url.host == "127.0.0.1"
    if ((!local && url.protocol != "https") || url.userInfo != null || url.query != null || url.ref != null ||
        CookieHandler.getDefault() != null) null
    else read(url.openConnection() as HttpURLConnection, wait)
} catch (_: java.io.IOException) {
    null
}

private fun read(connection: HttpURLConnection, wait: Int): ByteArray? {
    try {
        connection.instanceFollowRedirects = false
        connection.useCaches = false
        connection.connectTimeout = wait
        connection.readTimeout = wait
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
