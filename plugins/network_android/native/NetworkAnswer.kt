package plugin.network_android

import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import drip.plugin.App
import drip.plugin.Call
import plugin.network.Connection
import plugin.network.Mode
import plugin.network.NetworkEvents
import plugin.network.Status

/** All decisions and event delivery run on the main thread. Only the HTTPS exchange runs elsewhere. */
class NetworkAnswer(private val app: App) : plugin.network.Network {
    private val manager = app.context.getSystemService(ConnectivityManager::class.java)
    private val events = NetworkEvents(app)
    private val timer = Handler(Looper.getMainLooper()) { refresh(true); true }
    private var listener: ConnectivityManager.NetworkCallback? = null
    private var stopServer: (() -> Unit)? = null
    private var mode: Mode = Mode.Balanced
    // `setup` comes before the first event, with what the app has set.
    private var interval = 0L
    private var settle = 0L
    private var answer = 0L
    private var slower = 0
    private var last: Connection? = null
    private var route: Network? = null
    private var android: Connection? = null
    private var proof: Status? = null
    private var confirmedUntil = 0L
    private var revision = 0L
    private var running = false
    private var next = 0L
    private var failures = 0
    private val waiting = mutableListOf<Call<Connection>>()

    private fun reading(network: Network?): Connection {
        if (network == null) return Connection(Status.None, false)
        val caps = manager.getNetworkCapabilities(network) ?: return Connection(Status.Unknown, false)
        val online = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) &&
            caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)
        return Connection(if (online) Status.Online else Status.Limited, !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED))
    }

    private fun current(): Connection {
        val active = manager.activeNetwork
        val value = reading(active)
        return if (active == route && value == android && active != null) value.copy(status = proof ?: value.status) else value
    }

    private fun publish(value: Connection) {
        if (value != last) {
            last = value
            events.changed(value)
        }
    }

    // The old route can disappear before Android announces the replacement. Re-read once after the grace period.
    private fun refresh(settled: Boolean = false) {
        val active = manager.activeNetwork
        val value = reading(active)
        val changed = active != route || value != android
        if (changed) {
            confirmedUntil = 0
            route = active
            android = value
            proof = null
            revision++
            failures = 0
            if (active != null && mode == Mode.Accurate) schedule()
        }
        val result = value.copy(status = proof ?: value.status)
        if (!settled && last?.status == Status.Online && result.status != Status.Online) {
            if (!timer.hasMessages(OFFLINE)) timer.sendEmptyMessageDelayed(OFFLINE, settle)
        } else {
            timer.removeMessages(OFFLINE)
            publish(result)
        }
    }

    private fun hint(yes: Boolean) {
        val active = manager.activeNetwork ?: return
        if (route != active) refresh()
        if (yes) {
            revision++
            confirmedUntil = SystemClock.uptimeMillis() + interval
            proof = Status.Online
            failures = 0
            refresh()
        } else {
            manager.reportNetworkConnectivity(active, false)
            // Only our own replies said online here, so Android has nothing to take back.
            if (android?.status != Status.Online && SystemClock.uptimeMillis() >= confirmedUntil) {
                proof = null
                refresh()
            }
            if (mode == Mode.Accurate) schedule()
        }
    }

    override fun setup(mode: Mode, interval: Long, settle: Long, answer: Long, slower: Long) = app.main {
        val changed = this.mode != mode || this.interval != interval
        this.mode = mode
        this.interval = interval
        this.settle = settle
        this.answer = answer
        this.slower = slower.toInt()
        if (changed && listener != null) {
            stopServer?.invoke()
            stopServer = if (mode == Mode.Fast) null else app.hearServers(::hint)
            if (mode == Mode.Accurate && manager.activeNetwork != null) schedule()
        }
    }

    override fun listening(event: String, yes: Boolean) {
        if (event != "Network.changed") return
        app.main {
            if (yes) {
                if (listener != null) return@main
                val callback = object : ConnectivityManager.NetworkCallback() {
                    private fun changed() = app.main { if (listener === this) refresh() }
                    override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) = changed()
                    override fun onLost(network: Network) = app.main {
                        // activeNetwork can still be the lost route at this point.
                        if (listener === this && !timer.hasMessages(OFFLINE)) timer.sendEmptyMessageDelayed(OFFLINE, settle)
                    }
                }
                manager.registerDefaultNetworkCallback(callback)
                listener = callback
                stopServer = if (mode == Mode.Fast) null else app.hearServers(::hint)
                last = null
                refresh(true)
                if (mode == Mode.Accurate && manager.activeNetwork != null) schedule()
            } else {
                val callback = listener ?: return@main
                listener = null
                stopServer?.invoke()
                stopServer = null
                timer.removeCallbacksAndMessages(null)
                revision++
                route = null
                android = null
                proof = null
                last = null
                finish()
                manager.unregisterNetworkCallback(callback)
            }
        }
    }

    private val due = Runnable { probe() }
    private fun schedule() {
        timer.removeCallbacks(due)
        timer.postAtTime(due, maxOf(next, SystemClock.uptimeMillis() + if (ProbeAnswer.target(app) == null) settle else 0))
    }

    private fun finish() {
        for (call in waiting) call.done(current())
        waiting.clear()
    }

    private fun probe() {
        if (running) return
        val address = ProbeAnswer.target(app)
        if (address == null) {
            app.trouble("Accurate network mode needs Probe.to with the app's HTTPS address at startup")
            finish()
            return
        }
        val now = SystemClock.uptimeMillis()
        if (now < next || manager.activeNetwork == null) {
            finish()
            return
        }
        timer.removeCallbacks(due)
        val started = revision
        running = true
        val wait = answer.toInt()
        next = now + interval
        kotlin.concurrent.thread(name = "network check", isDaemon = true) {
            val yes = runCatching { answered(address, wait) }.getOrDefault(false)
            app.main {
                running = false
                if (started == revision && manager.activeNetwork == route && listener != null) {
                    // A different server answering recently outweighs one unavailable endpoint.
                    proof = if (yes || SystemClock.uptimeMillis() < confirmedUntil) Status.Online else Status.Limited
                    failures = if (yes) 0 else minOf(slower, failures + 1)
                    next = now + interval * (1L shl failures)
                    refresh()
                }
                finish()
            }
        }
    }

    override fun read(call: Call<Connection>) = call.main {
        call.done(reading(manager.activeNetwork))
    }

    override fun check(call: Call<Connection>, mode: Mode, interval: Long) = call.main {
        if (listener != null) refresh()
        if (mode != Mode.Accurate || listener == null) {
            call.done(current())
        } else {
            waiting.add(call)
            call.onCancel { app.main { waiting.remove(call) } }
            probe()
        }
    }

    private companion object { const val OFFLINE = 1 }
}
