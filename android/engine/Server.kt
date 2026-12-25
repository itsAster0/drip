package drip.engine

import android.os.Process
import java.io.File
import java.io.IOException
import java.net.ConnectException
import java.net.HttpURLConnection
import java.net.NoRouteToHostException
import java.net.SocketTimeoutException
import java.net.URL
import java.net.UnknownHostException
import java.util.Timer
import java.util.TimerTask
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Looks for updates at [address], a folder of files that docs/release.md describes. Native code always looks by itself and goes on
 * when the engine has failed: a broken release must not stop its repair.
 *
 * A script may ask to look now ([checkFromScript]) and tune [afterMs]/[everyMs]/[onLeave] once via [setup], but only earlier or more
 * often than the defaults, never slower or off. Look cooldowns survive engine restarts in the same process via [clocks].
 */
internal class Server(
    private val updates: Updates,
    address: String,
    folder: File,
    private val told: (String) -> Unit,
) {
    private val address = if (address.endsWith("/")) address else "$address/"

    init {
        val url = URL(address)
        // A signature protects the release, and this the user: nobody on the way sees which app is there, or keeps an update away in silence.
        require(url.protocol == "https" || url.host == "127.0.0.1") { "updates come over https, and not from $address" }
    }

    /** The time of the last look that went through. Written on background and on a clean restart, so after a crash there is none. */
    private val note = File(folder.path + ".looked")

    /** Shared across restarts of the same folder in one process so limits survive `Updates.restart()`. */
    private val clock = clocks.computeIfAbsent(folder.path) { ClockState() }

    private val lock = Any()
    private var running = false
    private val waiters = ArrayList<(UpdateState) -> Unit>()

    private val seen = CountDownLatch(1)
    private val early = CountDownLatch(1)
    @Volatile
    private var begun = false
    @Volatile
    private var foreground = false

    private val setupDone = AtomicBoolean()
    @Volatile
    private var afterMs = PATIENCE
    @Volatile
    private var everyMs = PAUSE
    @Volatile
    var onLeave = false
        private set

    /** Hears update state changes for `Updates.changed` in the running engine. */
    @Volatile
    var listener: ((UpdateState) -> Unit)? = null

    private var timer: Timer? = null

    /** Applies the script's `Updates.setup` once per engine start. Only makes looks earlier or more often. */
    fun setup(after: Long, every: Long, onLeave: Boolean) {
        if (!setupDone.compareAndSet(false, true)) return
        afterMs = after.coerceIn(0L, PATIENCE)
        everyMs = every.coerceIn(AGAIN, PAUSE)
        this.onLeave = onLeave
        if (afterMs < PATIENCE) early.countDown()
        synchronized(lock) {
            if (foreground) scheduleTimer()
        }
    }

    /** An engine starts. Called on its thread. */
    fun begins() {
        if (begun) return
        // Nothing here may stop the app from starting.
        val fromDisk = try {
            note.readText().toLong()
        } catch (_: Exception) {
            0L
        }
        val well = note.delete()
        if (well) {
            if (fromDisk < clock.looked) clock.tried = minOf(clock.tried, fromDisk)
            clock.looked = fromDisk
        } else {
            // A real crash (no `.looked` note) clears cooldowns so repair is immediate regardless of `after`.
            clock.looked = 0
            clock.tried = 0
        }
        begun = true
        // The app's own first requests go before it. Not when it may be about to crash again.
        lookNative(waitFirst = well)
    }

    /** The user sees the first screen. */
    fun drawn() {
        seen.countDown()
        early.countDown()
    }

    /** The engine can't go on, so a repair is needed now. */
    fun failed() {
        stopTimer()
        note.delete()
        clock.looked = 0
        // Also when the one before didn't go through a moment ago.
        clock.tried = 0
        lookNative(waitFirst = false)
    }

    /** Clean restart for an update: save `.looked` so the next engine does not mistake this for a crash. */
    fun restarting() {
        stopTimer()
        clock.lastOutcome = null
        try {
            note.writeText("${maxOf(clock.looked, 1L)}")
        } catch (_: IOException) {
            // Then the next start looks at once.
        }
    }

    fun active(look: Boolean = true) {
        if (!begun) return
        note.delete()
        synchronized(lock) {
            foreground = true
            scheduleTimer()
        }
        if (look) lookNative(waitFirst = false)
    }

    fun background() {
        synchronized(lock) {
            foreground = false
            cancelTimer()
        }
        writeLooked()
    }

    fun online() {
        if (clock.lastOutcome is UpdateState.Failed) {
            clock.tried = 0
        }
    }

    fun stopTimer() = synchronized(lock) {
        foreground = false
        cancelTimer()
    }

    private fun writeLooked() {
        val last = clock.looked
        try {
            if (last > 0) note.writeText("$last")
        } catch (_: IOException) {
            // Then the next start looks at once.
        }
    }

    private fun cancelTimer() {
        timer?.cancel()
        timer = null
    }

    /** Runs periodic foreground looks at [everyMs]; cancelled in background and on stop. */
    private fun scheduleTimer() {
        cancelTimer()
        val now = System.currentTimeMillis()
        val elapsed = (now - clock.looked).coerceAtLeast(0L)
        val delay = (everyMs - elapsed).coerceAtLeast(AGAIN)
        val period = everyMs.coerceAtLeast(AGAIN)
        timer = Timer("updates-timer", true).apply {
            schedule(
                object : TimerTask() {
                    override fun run() {
                        if (foreground) lookNative(waitFirst = false)
                    }
                },
                delay,
                period,
            )
        }
    }

    /** Script-initiated `Updates.check()`: joins an in-flight look, or rate-limits to one server look per 60s. */
    fun checkFromScript(done: (UpdateState) -> Unit) {
        Thread({
            Process.setThreadPriority(Process.THREAD_PRIORITY_BACKGROUND)
            val immediate: UpdateState? = synchronized(lock) {
                if (running) {
                    waiters += done
                    return@Thread
                }
                val now = System.currentTimeMillis()
                if (clock.tried > 0 && now - clock.tried in 0 until AGAIN) {
                    updates.ready()?.let(UpdateState::Ready)
                        ?: clock.lastOutcome?.takeUnless { it is UpdateState.Ready }
                        ?: UpdateState.Nothing
                } else {
                    running = true
                    waiters += done
                    null
                }
            }
            if (immediate != null) {
                done(immediate)
                return@Thread
            }
            executeLook(fromScript = true)
        }, "updates-check").apply { isDaemon = true }.start()
    }

    private fun lookNative(waitFirst: Boolean) {
        Thread({
            if (waitFirst) waitBeforeFirstLook()
            Process.setThreadPriority(Process.THREAD_PRIORITY_BACKGROUND)
            val start = synchronized(lock) {
                if (running) return@Thread
                val now = System.currentTimeMillis()
                // The user can change the clock, so a time that is still to come says nothing.
                if (now - clock.looked in 0 until everyMs || now - clock.tried in 0 until AGAIN) {
                    return@Thread
                }
                running = true
                true
            }
            if (start) executeLook(fromScript = false)
        }, "updates").apply { isDaemon = true }.start()
    }

    /** Waits for the first screen or up to [afterMs], waking early if `setup` lowers [afterMs]. */
    private fun waitBeforeFirstLook() {
        val start = System.nanoTime()
        while (seen.count > 0) {
            val limit = afterMs
            val elapsed = (System.nanoTime() - start) / 1_000_000L
            val left = limit - elapsed
            if (left <= 0) return
            if (early.await(left, TimeUnit.MILLISECONDS)) {
                if (seen.count == 0L) return
                val newLeft = afterMs - (System.nanoTime() - start) / 1_000_000L
                if (newLeft <= 0) return
                seen.await(newLeft, TimeUnit.MILLISECONDS)
                return
            }
            return
        }
    }

    private fun executeLook(fromScript: Boolean) {
        val now = System.currentTimeMillis()
        clock.tried = now
        var lastPercent = -1
        val onProgress: (Double) -> Unit = { done ->
            val pct = (done * 100.0).toInt().coerceIn(0, 100)
            if (pct > lastPercent) {
                lastPercent = pct
                listener?.invoke(UpdateState.Loading(done))
            }
        }
        var toldText: String
        var scriptOutcome: UpdateState
        var notifyState: UpdateState?
        try {
            val ready = updates.lookReady(::get, onProgress)
            clock.looked = System.currentTimeMillis()
            if (ready != null) {
                scriptOutcome = UpdateState.Ready(ready)
                notifyState = scriptOutcome
                toldText = "an update is here for the next start"
            } else {
                scriptOutcome = UpdateState.Nothing
                notifyState = if (fromScript || lastPercent >= 0) scriptOutcome else null
                toldText = "there is no update"
            }
            clock.lastOutcome = scriptOutcome
        } catch (error: Exception) {
            // Offline, a server that is broken, or a file that isn't what was signed.
            val msg = error.message ?: error.javaClass.name
            toldText = "no update: $msg"
            val waiting = updates.ready()
            val undone = error is IllegalStateException && "didn't work" in msg
            if (undone) {
                scriptOutcome = waiting?.let(UpdateState::Ready) ?: UpdateState.Nothing
                notifyState = if (waiting != null || fromScript || lastPercent >= 0) scriptOutcome else null
                clock.lastOutcome = scriptOutcome
            } else {
                val failed = classifyError(error, msg)
                scriptOutcome = failed
                clock.lastOutcome = failed
                notifyState = when {
                    waiting != null -> UpdateState.Ready(waiting)
                    fromScript -> failed
                    lastPercent >= 0 -> UpdateState.Nothing
                    else -> null
                }
            }
        }
        // Finish under the lock so no progress event or waiter races with completion.
        val pending: List<(UpdateState) -> Unit> = synchronized(lock) {
            running = false
            val copy = waiters.toList()
            waiters.clear()
            if (notifyState != null) {
                listener?.invoke(notifyState)
            } else if (copy.isNotEmpty()) {
                listener?.invoke(scriptOutcome)
            }
            copy
        }
        for (waiter in pending) waiter(scriptOutcome)
        told(toldText)
    }

    private fun classifyError(error: Exception, message: String): UpdateState.Failed = when {
        error is UnknownHostException || error is ConnectException || error is NoRouteToHostException ->
            UpdateState.Failed(0, "")
        error is SocketTimeoutException -> UpdateState.Failed(1, "")
        "StorageFull" in message || "No space" in message -> UpdateState.Failed(3, "")
        else -> UpdateState.Failed(4, message)
    }

    /** Asks the server for one file, and says whether it has it. */
    private fun get(want: Want, piece: (Long, ByteArray, Int) -> Unit): Boolean {
        val connection = URL(address + want.path).openConnection() as HttpURLConnection
        try {
            connection.connectTimeout = WAIT
            connection.readTimeout = WAIT
            connection.useCaches = false
            // The page of a hotel's network, or another server than the one that the app was built for.
            connection.instanceFollowRedirects = false
            // Otherwise Android unpacks what comes, and the places in it are others than those that were asked for.
            connection.setRequestProperty("Accept-Encoding", "identity")
            // Android's own would tell the phone's model.
            connection.setRequestProperty("User-Agent", "drip")
            if (want.from > 0) connection.setRequestProperty("Range", "bytes=${want.from}-")
            val code = connection.responseCode
            var at = when {
                code == 200 -> 0
                code == 206 && connection.getHeaderField("Content-Range").orEmpty().startsWith("bytes ${want.from}-") -> want.from
                code == 404 && want.path.endsWith(".list") -> return false
                else -> throw IOException("the server said $code")
            }
            val end = want.from + want.most
            val bytes = ByteArray(1 shl 16)
            connection.inputStream.use {
                while (at < end) {
                    val count = it.read(bytes, 0, minOf(bytes.size.toLong(), end - at).toInt())
                    if (count < 0) break
                    piece(at, bytes, count)
                    at += count
                }
            }
            return true
        } finally {
            connection.disconnect()
        }
    }

    private class ClockState(
        @Volatile var looked: Long = 0L,
        @Volatile var tried: Long = 0L,
        @Volatile var lastOutcome: UpdateState? = null,
    )

    companion object {
        /** Between two looks, and after one that didn't go through. */
        const val PAUSE = 30 * 60_000L
        const val AGAIN = 60_000L

        /** So long the first look waits for the first screen. */
        private const val PATIENCE = 3_000L

        /** For the server to answer, and between two pieces. */
        private const val WAIT = 15_000

        private val clocks = ConcurrentHashMap<String, ClockState>()

        /** Clears in-process look cooldowns for tests when resetting app state. */
        fun resetForTests() {
            for (clock in clocks.values) {
                clock.looked = 0L
                clock.tried = 0L
                clock.lastOutcome = null
            }
            clocks.clear()
        }
    }
}
