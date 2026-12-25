package drip.engine

import android.os.Process
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Looks for updates at [address], a folder of files that docs/release.md describes. A script has no part in it, and it goes on when the
 * engine has failed: a broken release must not stop its repair.
 *
 * When: at the start of an engine, after the first screen, and each time that the user comes back. But not within [PAUSE] of the last look,
 * unless the app didn't end well. [told] hears for the developer what became of each look, on a thread of its own.
 */
internal class Server(private val updates: Updates, address: String, folder: File, private val told: (String) -> Unit) {
    private val address = if (address.endsWith("/")) address else "$address/"

    init {
        val url = URL(address)
        // A signature protects the release, and this the user: nobody on the way sees which app is there, or keeps an update away in silence.
        require(url.protocol == "https" || url.host == "127.0.0.1") { "updates come over https, and not from $address" }
    }

    /** The time of the last look that went through. It's only here while the app is in the background, so after a crash there is none. */
    private val note = File(folder.path + ".looked")

    /** Milliseconds since 1970. */
    @Volatile
    private var looked = 0L
    @Volatile
    private var tried = 0L
    private val busy = AtomicBoolean()
    private val seen = CountDownLatch(1)
    @Volatile
    private var begun = false

    /** An engine starts. Called on its thread. */
    fun begins() {
        if (begun) return
        // Nothing here may stop the app from starting.
        looked = try {
            note.readText().toLong()
        } catch (_: Exception) {
            0
        }
        val well = note.delete()
        begun = true
        // The app's own first requests go before it. Not when it may be about to crash again.
        look(if (well) PATIENCE else 0)
    }

    /** The user sees the first screen. */
    fun drawn() = seen.countDown()

    /** The engine can't go on, so a repair is needed now. */
    fun failed() {
        looked = 0
        // Also when the one before didn't go through a moment ago.
        tried = 0
        look(0)
    }

    fun active() {
        if (!begun) return
        note.delete()
        look(0)
    }

    fun background() {
        val last = looked
        try {
            if (last > 0) note.writeText("$last")
        } catch (_: IOException) {
            // Then the next start looks at once.
        }
    }

    private fun look(patience: Long) {
        Thread({
            seen.await(patience, TimeUnit.MILLISECONDS)
            Process.setThreadPriority(Process.THREAD_PRIORITY_BACKGROUND)
            // One at a time.
            if (!busy.compareAndSet(false, true)) return@Thread
            try {
                now()?.let(told)
            } finally {
                busy.set(false)
            }
        }, "updates").apply { isDaemon = true }.start()
    }

    /** Null when it's too early for another look. */
    private fun now(): String? {
        val now = System.currentTimeMillis()
        // The user can change the clock, so a time that is still to come says nothing.
        if (now - looked in 0 until PAUSE || now - tried in 0 until AGAIN) return null
        tried = now
        return try {
            val new = updates.look(::get)
            looked = now
            if (new) "an update is here for the next start" else "there is no update"
        } catch (error: Exception) {
            // Offline, a server that is broken, or a file that isn't what was signed.
            "no update: ${error.message ?: error.javaClass.name}"
        }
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

    companion object {
        /** Between two looks, and after one that didn't go through. */
        const val PAUSE = 30 * 60_000L
        const val AGAIN = 60_000L

        /** So long the first look waits for the first screen. */
        private const val PATIENCE = 3_000L

        /** For the server to answer, and between two pieces. */
        private const val WAIT = 15_000
    }
}
