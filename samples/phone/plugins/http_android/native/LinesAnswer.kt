package plugin.http_android

import drip.plugin.App
import drip.plugin.Cookies
import drip.plugin.Error
import drip.plugin.Tries
import java.io.IOException
import java.io.InputStreamReader
import java.net.HttpURLConnection
import java.net.MalformedURLException
import java.net.SocketTimeoutException
import java.net.URL
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicReference
import javax.net.ssl.SSLException
import kotlin.concurrent.thread
import plugin.lines.Line
import plugin.lines.Lines

/** What each message counts next to its letters. Without that, a server could send empty ones until the memory is full. */
private const val EACH = 32 // fixed: account for the string and its reference

class LinesAnswer(@Suppress("UNUSED_PARAMETER") app: App) : Lines {
    /** Those that are open, by their numbers. */
    private val all = ConcurrentHashMap<Long, Messages>()

    override fun open(call: Tries<Unit>, url: String, cookies: String, quiet: Long, event: Long, connect: Long) {
        val open = AtomicReference<HttpURLConnection>()
        val messages = Messages(event.toInt())
        all[call.number] = messages
        call.onCancel {
            all.remove(call.number)
            messages.end(Error.Offline)
            open.get()?.let { active -> thread(isDaemon = true) { runCatching { active.disconnect() }.let {} } }
        }
        call.work {
            var opened = false
            var connection: HttpURLConnection? = null
            try {
                val target = try {
                    URL(url)
                } catch (_: MalformedURLException) {
                    throw Broken(Error.Failed("This address can't be used"))
                }
                val conn = target.openConnection() as HttpURLConnection
                connection = conn
                open.set(conn)
                if (messages.isOver) return@work
                conn.begin(target, cookies, quiet.toInt(), connect.toInt()) {
                    if (!messages.isOver) call.serverAnswered(it)
                }
                // It was closed before there was anything to close.
                if (messages.isOver) return@work
                opened = true
                call.done(Unit)
                InputStreamReader(conn.inputStream, Charsets.UTF_8).use(messages::read)
                messages.end(Error.Failed("The connection broke off"))
            } catch (error: Broken) {
                all.remove(call.number)
                call.fail(error.why)
            } catch (error: SocketTimeoutException) {
                messages.end(Error.TimedOut)
            } catch (error: IOException) {
                messages.end(Error.Failed("The connection broke off"))
            } finally {
                if (!opened) all.remove(call.number)
                connection?.disconnect()
            }
        }
    }

    override fun next(call: Tries<List<String>>, line: Line) {
        val messages = all[line.number] ?: return call.fail(Error.Offline)
        call.onCancel { messages.forget(call) }
        messages.ask(call)
    }

    /** Waits for the server to say that it will send, or throws [Broken]. */
    private fun HttpURLConnection.begin(url: URL, cookies: String, quiet: Int, timeout: Int, report: (Boolean) -> Unit) {
        connectTimeout = timeout
        readTimeout = quiet
        useCaches = false
        instanceFollowRedirects = false
        setRequestProperty("Accept", "text/event-stream")
        // Packed, a message could stay in the server until the next ones fill a block.
        setRequestProperty("Accept-Encoding", "identity")
        Cookies(cookies).of(url)?.let { setRequestProperty("Cookie", it) }
        try {
            connect()
        } catch (error: SocketTimeoutException) {
            report(false)
            throw Broken(Error.TimedOut)
        } catch (error: SSLException) {
            throw Broken(Error.Failed("The connection to the server isn't safe"))
        } catch (error: IOException) {
            report(false)
            throw Broken(Error.Offline)
        }
        val status = try {
            responseCode
        } catch (error: SocketTimeoutException) {
            throw Broken(Error.TimedOut)
        } catch (error: IOException) {
            throw Broken(Error.Failed("The connection broke off"))
        }
        if (status in 100..599) report(true)
        if (status != 200) throw Broken(Error.Failed("The server doesn't connect ($status)"))
        if (contentType?.substringBefore(';')?.trim()?.equals("text/event-stream", true) != true) {
            throw Broken(Error.Failed("The server sends no messages here"))
        }
    }
}

/** What has come and isn't with the script yet. The thread of the connection writes it, and the engine's asks. */
private class Messages(private val most: Int) {
    @Suppress("PLATFORM_CLASS_MAPPED_TO_KOTLIN") // Only Java's own object can wait.
    private val lock = Object()
    private var waiting = ArrayList<String>()
    private var size = 0
    private var asks: Tries<List<String>>? = null

    /** Why nothing more comes. */
    private var over: Error? = null
    val isOver get() = synchronized(lock) { over != null }

    fun ask(call: Tries<List<String>>) = synchronized(lock) {
        val why = over
        when {
            waiting.isNotEmpty() -> call.done(take())
            why != null -> call.fail(why)
            asks != null -> call.fail(Error.Failed("Two wait for the messages of one connection"))
            else -> asks = call
        }
    }

    fun forget(call: Tries<List<String>>) = synchronized(lock) { if (asks === call) asks = null }

    /** Only the first reason counts. */
    fun end(why: Error) = synchronized(lock) {
        if (over == null) over = why
        asks?.fail(over!!)
        asks = null
        lock.notifyAll()
    }

    private fun take(): List<String> {
        val all = waiting
        waiting = ArrayList()
        size = 0
        lock.notifyAll()
        return all
    }

    /** When too much waits, nothing is read, and then the server can't send any more either. */
    private fun add(message: String) = synchronized(lock) {
        while (size + message.length + EACH > most && waiting.isNotEmpty() && over == null) lock.wait()
        if (over != null) return@synchronized
        waiting += message
        size += message.length + EACH
        asks?.let {
            asks = null
            it.done(take())
        }
    }

    /** `data: ..` is a line of the message, and an empty line ends it. An empty message counts too: a server can say with it that something is new. The rest, such as a `:` that only says that the server is there, is left out. */
    fun read(from: InputStreamReader) {
        val piece = CharArray(8192) // fixed: reader buffer only
        val line = StringBuilder()
        val message = StringBuilder()
        var any = false
        var first = true
        var last = ' '
        while (true) {
            val count = from.read(piece)
            if (count < 0 || isOver) return
            for (at in 0 until count) {
                val letter = piece[at]
                if (letter == '\n' && last == '\r') {
                    last = letter
                    continue
                }
                last = letter
                if (letter != '\n' && letter != '\r') {
                    line.append(letter)
                    if (line.length + message.length > most) return end(Error.Failed("A message is too long"))
                    continue
                }
                if (first) line.removePrefix("\uFEFF").let { if (it.length < line.length) line.deleteCharAt(0) }
                first = false
                if (line.isEmpty()) {
                    if (any) add(message.toString())
                    message.setLength(0)
                    any = false
                } else if (line.startsWith("data:") || line.contentEquals("data")) {
                    if (any) message.append('\n')
                    any = true
                    message.append(line, minOf(if (line.startsWith("data: ")) "data: ".length else "data:".length, line.length), line.length)
                }
                line.setLength(0)
            }
        }
    }
}
