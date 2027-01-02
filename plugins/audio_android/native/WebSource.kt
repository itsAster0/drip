package plugin.audio_android

import android.media.MediaDataSource
import android.media.MediaPlayer
import android.os.SystemClock
import drip.plugin.Error
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.SocketTimeoutException
import java.net.URL
import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import javax.net.ssl.SSLException
import kotlin.concurrent.thread
import kotlin.concurrent.withLock
import plugin.audio.Stream

/** Why a block didn't come. With [again], the same question may work later. */
private class Broken(val why: Error, val again: Boolean) : Exception()

/**
 * A file of a web server, of which it has about four blocks: the one that the decoder reads and those after it. [answered] hears whether the
 * server could be reached.
 *
 * A thread of its own asks for each block. The decoder waits in [readAt], on a thread of Android's. When the network goes away, the decoder has
 * what is there already, and then waits up to [Stream.patience] for the rest.
 */
internal class WebSource(private val url: URL, private val stream: Stream, private val answered: (Boolean) -> Unit) : MediaDataSource(), Source {
    private lateinit var heard: Heard
    private val lock = ReentrantLock()
    private val changed = lock.newCondition()

    // All of these are for whoever holds the lock.
    private val blocks = HashMap<Long, ByteArray>()
    private var want = 0L
    /** Since when the decoder waits, or null. */
    private var waiting: Long? = null
    private var connection: HttpURLConnection? = null
    private var asked = 0L
    private var closed = false
    /** Nothing more comes, and why. What is there can still be heard. */
    private var fault: Error? = null
    /** Where the file ends, once that is known. */
    private var end = -1L

    // Only the thread of [load] writes these.
    private var tag: String? = null
    /** The answer of a server that only sends all of it, from the start. */
    private var flow: InputStream? = null
    private var flowed = 0L

    @Volatile
    override var jumps = true
        private set

    override fun open(heard: Heard) {
        this.heard = heard
        thread(name = "audio", isDaemon = true, block = ::load)
    }

    override fun attach(player: MediaPlayer) = player.setDataSource(this)

    /** A decoder that knows the size may look at the end first, which a server without ranges can't give. */
    override fun getSize() = lock.withLock { if (jumps) end else -1 }

    override fun close() {
        val old = lock.withLock {
            closed = true
            blocks.clear()
            changed.signalAll()
            connection.also { connection = null }
        } ?: return
        // Saying goodbye to the server is work for the network, which Android forbids on the main thread.
        thread { old.disconnect() }
    }

    // The decoder.

    override fun readAt(position: Long, buffer: ByteArray, offset: Int, size: Int): Int {
        var done = 0
        // Some decoders take fewer bytes than they asked for as the end.
        while (done < size) {
            val at = position + done
            val block = block(at) ?: break
            val from = (at % stream.block).toInt()
            val count = minOf(size - done, block.size - from)
            block.copyInto(buffer, offset + done, from, from + count)
            done += count
        }
        return if (done == 0 && size > 0) -1 else done
    }

    /** The one with this byte, or null after the end. */
    private fun block(at: Long): ByteArray? = lock.withLock {
        val number = at / stream.block
        if (number != want) {
            want = number
            // Nobody needs what comes there any more. The other end hears of it when the next one is asked.
            if (jumps && asked !in number..number + stream.ahead) connection?.let { old -> thread { old.disconnect() } }
            changed.signalAll()
        }
        var said = false
        try {
            while (true) {
                if (closed) throw IOException("closed")
                if (end in 0..at) return null
                blocks[number]?.let { return it }
                val behind = !jumps && number * stream.block < flowed
                (if (behind) Error.Failed("This server only sends sound from its start") else fault)?.let {
                    heard.broken(it)
                    throw IOException("gone")
                }
                if (waiting == null) {
                    waiting = SystemClock.elapsedRealtime()
                    changed.signalAll()
                }
                if (!changed.await(stream.stall, TimeUnit.MILLISECONDS) && !said) {
                    said = true
                    heard.waits(true)
                }
            }
            @Suppress("UNREACHABLE_CODE")
            null
        } finally {
            waiting = null
            if (said) heard.waits(false)
        }
    }

    // The server.

    private fun load() {
        try {
            try {
                keep(0, first())
            } catch (broken: Broken) {
                return heard.broken(broken.why)
            }
            heard.ready()
            var delay = stream.retry
            while (true) {
                val next = lock.withLock {
                    while (!closed && fault == null && missing() == null) changed.await()
                    if (closed || fault != null) return
                    missing()!!
                }
                try {
                    keep(next, if (jumps) range(next, stream.later.toInt(), stream.later.toInt()) else read(flow!!))
                    delay = stream.retry
                } catch (broken: Broken) {
                    lock.withLock {
                        val gone = jumps && next !in want..want + stream.ahead
                        val since = waiting
                        if (gone || closed) {
                            // It was cut off here.
                        } else if (!broken.again || since != null && SystemClock.elapsedRealtime() - since >= stream.patience) {
                            fault = broken.why
                            changed.signalAll()
                        } else {
                            // A decoder that begins to wait comes in between.
                            changed.await(if (since == null) stream.idle_retry else minOf(delay, stream.max_retry), TimeUnit.MILLISECONDS)
                            delay = minOf(delay * 2, stream.max_retry)
                        }
                    }
                }
            }
        } finally {
            runCatching { flow?.close() }.let {}
            flow = null
            val open = lock.withLock { connection.also { connection = null } }
            runCatching { open?.disconnect() }.let {}
        }
    }

    /** What to ask for next. */
    private fun missing(): Long? {
        if (!jumps) return (flowed / stream.block).takeIf { end < 0 && it <= want + stream.ahead - 1 }
        return (want..want + stream.ahead).firstOrNull { it !in blocks && it * stream.block < end }
    }

    private fun keep(number: Long, block: ByteArray) {
        var finishedFlow: Pair<InputStream?, HttpURLConnection?>? = null
        lock.withLock {
            if (closed) return
            if (!jumps) {
                flowed += block.size
                if (block.size < stream.block) {
                    end = flowed
                    finishedFlow = flow to connection
                    flow = null
                    connection = null
                }
            }
            if (block.isNotEmpty()) blocks[number] = block
            // A server that sends nothing twice: one behind stays, and what came for a decoder that has gone back since.
            blocks.keys.removeAll { if (jumps) it !in want..want + stream.ahead else it < want - 1 }
            changed.signalAll()
        }
        finishedFlow?.let { (stream, conn) ->
            runCatching { stream?.close() }.let {}
            runCatching { conn?.disconnect() }.let {}
        }
    }

    private fun first(): ByteArray = range(0, stream.connect.toInt(), stream.wait.toInt())

    /** Asks for one block. The first answer decides whether the server has blocks at all. */
    private fun range(number: Long, connect: Int, wait: Int): ByteArray {
        val from = number * stream.block
        val known = end
        val to = if (known < 0) from + stream.block - 1 else minOf(from + stream.block, known) - 1
        val one = url.openConnection() as HttpURLConnection
        lock.withLock {
            if (closed) throw Broken(Error.Offline, false)
            connection = one
            asked = number
        }
        one.connectTimeout = connect
        one.readTimeout = wait
        one.useCaches = false
        one.instanceFollowRedirects = false
        one.setRequestProperty("Accept-Encoding", "identity")
        one.setRequestProperty("Range", "bytes=$from-$to")
        tag?.let { one.setRequestProperty("If-Range", it) }
        try {
            one.connect()
        } catch (_: SocketTimeoutException) {
            if (!lock.withLock { closed }) answered(false)
            throw Broken(Error.TimedOut, true)
        } catch (_: SSLException) {
            throw Broken(Error.Failed("The connection to the server isn't safe"), false)
        } catch (_: IOException) {
            if (!lock.withLock { closed }) answered(false)
            throw Broken(Error.Offline, true)
        }
        var whole = false
        try {
            val status = one.responseCode
            if (status in 100..599) answered(true)
            if (status == 200 && known < 0) {
                jumps = false
                flow = one.inputStream
                whole = true
                return read(flow!!)
            }
            if (status != 206) throw Broken(
                Error.Failed(if (status == 200) CHANGED else "The server has no sound here ($status)"), status >= 500 || status == 408 || status == 429,
            )
            val said = CONTENT_RANGE.matchEntire(one.getHeaderField("Content-Range").orEmpty())?.groupValues?.drop(1)?.map { it.toLongOrNull() ?: -1 }
            val total = said?.get(2) ?: -1
            if (total <= 0 || said!![0] != from || said[1] != minOf(from + stream.block, total) - 1) throw Broken(Error.Failed("The server sends another part than was asked for"), false)
            // One that begins with `W/` may stand for other bytes.
            val mark = one.getHeaderField("ETag")?.takeIf { it.startsWith("\"") }
            if (known >= 0 && (total != known || tag != null && mark != null && mark != tag)) throw Broken(Error.Failed(CHANGED), false)
            val count = (said[1] - from + 1).toInt()
            val block = one.inputStream.use { body -> body.fill(count).also { if (body.read() >= 0) throw Broken(Error.Failed("The server sends more than it says"), false) } }
            if (block.size < count) throw IOException("cut off")
            if (known < 0) {
                tag = mark
                lock.withLock { end = total }
            }
            whole = true
            return block
        } catch (_: SocketTimeoutException) {
            throw Broken(Error.TimedOut, true)
        } catch (_: IOException) {
            throw Broken(Error.Failed("The connection broke off"), true)
        } finally {
            // One that was read to its end can be used for the next question.
            if (!whole) one.disconnect()
        }
    }

    /** The next block of a server that sends all of it. It can't be asked again for the rest. */
    private fun read(flow: InputStream): ByteArray = try {
        flow.fill(stream.block.toInt())
    } catch (_: SocketTimeoutException) {
        throw Broken(Error.TimedOut, false)
    } catch (_: IOException) {
        throw Broken(Error.Failed("The connection broke off"), false)
    }

    private fun InputStream.fill(count: Int): ByteArray {
        val bytes = ByteArray(count)
        var done = 0
        while (done < count) {
            val more = read(bytes, done, count - done)
            if (more < 0) return bytes.copyOf(done)
            done += more
        }
        return bytes
    }

    companion object {
        private const val CHANGED = "The sound on the server has changed"
        private val CONTENT_RANGE = Regex("bytes (\\d+)-(\\d+)/(\\d+)")
    }
}
