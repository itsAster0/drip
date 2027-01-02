package plugin.http_android

import android.content.Context
import drip.plugin.Cookies
import drip.plugin.Error
import drip.plugin.Tries
import drip.plugin.openHttp
import drip.plugin.sameServer
import drip.plugin.sentTo
import drip.plugin.withQuery
import java.io.ByteArrayOutputStream
import java.io.Closeable
import java.io.File
import java.io.IOException
import java.io.OutputStream
import java.net.ConnectException
import java.net.HttpURLConnection
import java.net.MalformedURLException
import java.net.ProtocolException
import java.net.SocketTimeoutException
import java.net.URL
import java.net.UnknownHostException
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference
import javax.net.ssl.SSLException
import kotlin.concurrent.thread

/** [cookies] has those that the script gave and those that came. [url] is the last one that was asked. */
internal class Answered(val status: Int, val type: String, val body: ByteArray, val cookies: String, val url: String)

/** A request body whose exact length is known beforehand so Android streams it directly without silent retries. */
internal interface Body : Closeable {
    val method: String
    val type: String
    val length: Long
    fun writeTo(out: OutputStream, cancelled: () -> Boolean)
    override fun close() {}
}

/** An in-memory request body, for small text forms. */
internal class BytesBody(override val type: String, private val body: ByteArray, override val method: String = "POST") : Body {
    override val length: Long get() = body.size.toLong()
    override fun writeTo(out: OutputStream, cancelled: () -> Boolean) {
        if (cancelled()) throw IOException("cancelled")
        out.write(body)
    }
}

/** There is no answer. The kind of [why] says whether the server may have got it: `Offline` is only for what never reached it. */
internal class Broken(val why: Error) : Exception()

/** Shared daemon watch for stalled request-body writes; never started when an app only makes GET calls. */
private val writeWatch: ScheduledExecutorService by lazy {
    ScheduledThreadPoolExecutor(1) { task ->
        Thread(task, "http-write-watch").apply { isDaemon = true }
    }.apply { removeOnCancelPolicy = true }
}

private class ProgressStream(private val inner: OutputStream, private val lastProgress: AtomicLong) : OutputStream() {
    override fun write(b: Int) {
        inner.write(b)
        lastProgress.set(System.nanoTime())
    }

    override fun write(b: ByteArray, off: Int, len: Int) {
        inner.write(b, off, len)
        lastProgress.set(System.nanoTime())
    }

    override fun flush() {
        inner.flush()
        lastProgress.set(System.nanoTime())
    }

    override fun close() = inner.close()
}

/** Waits for the answer, on a thread for slow work, or throws [Broken]. With a [body] it sends [Body.method]. [most] is how many bytes may come. */
internal fun ask(
    context: Context,
    call: Tries<*>,
    url: String,
    body: Body?,
    most: Int,
    cookies: String = "",
    connect: Int,
    wait: Int,
    redirects: Int,
    headers: Map<String, String> = emptyMap(),
    query: Map<String, String> = emptyMap(),
    httpEngine: Boolean = false,
    method: String = "GET",
): Answered =
    fetch(context, call, url, body, cookies, connect, wait, redirects, headers, query, httpEngine, method) { connection, jar, status, at ->
        val bytes = ByteArrayOutputStream()
        if (!connection.copyBody(status, most, bytes)) throw Broken(Error.Failed("The answer is too long"))
        Answered(status, connection.contentType ?: "", bytes.toByteArray(), jar.text, "$at")
    }

private fun Throwable.noSpace() = generateSequence(this) { it.cause }.any {
    it is android.system.ErrnoException && it.errno == android.system.OsConstants.ENOSPC
}

/** Streams a `GET` answer straight into [into] when its status is 200, and returns the status. */
internal fun askInto(
    context: Context,
    call: Tries<*>,
    url: String,
    most: Int,
    into: File,
    connect: Int,
    wait: Int,
    redirects: Int,
    httpEngine: Boolean = false,
): Int =
    fetch(context, call, url, null, "", connect, wait, redirects, httpEngine = httpEngine) { connection, _, status, _ ->
        if (status == 200) {
            val ok = try {
                into.outputStream().use { out -> connection.copyBody(status, most, out) }
            } catch (error: IOException) {
                if (error.noSpace()) {
                    connection.disconnect()
                    throw Broken(Error.Full)
                }
                throw error
            }
            if (!ok) throw Broken(Error.Failed("The answer is too long"))
        } else {
            connection.disconnect()
        }
        status
    }

private fun <T> fetch(
    context: Context,
    call: Tries<*>,
    url: String,
    initialBody: Body?,
    cookies: String,
    connect: Int,
    wait: Int,
    redirects: Int,
    headers: Map<String, String> = emptyMap(),
    query: Map<String, String> = emptyMap(),
    httpEngine: Boolean = false,
    method: String = "GET",
    read: (HttpURLConnection, Cookies, Int, URL) -> T,
): T {
    if (!headers.all { (name, value) -> isHeader(name, value) }) throw Broken(Error.Failed("The question has a header that can't be sent"))
    val open = AtomicReference<HttpURLConnection>()
    val gone = AtomicBoolean()
    call.onCancel {
        gone.set(true)
        open.get()?.let { active -> thread(isDaemon = true) { runCatching { active.disconnect() }.let {} } }
    }
    var at = try {
        URL(url)
    } catch (_: MalformedURLException) {
        throw Broken(Error.Failed("This address can't be used"))
    }
    var body = initialBody
    var verb = method
    var reached = false
    val jar = Cookies(cookies)
    repeat(redirects + 1) {
        val request = try {
            if (it == 0) at.withQuery(query) else at
        } catch (wrong: IllegalArgumentException) {
            throw Broken(Error.Failed(wrong.message!!))
        }
        val current = body
        val activeMethod = current?.method ?: verb
        // `HttpEngine`'s `HttpURLConnection` only accepts the standard JDK methods; fall back for methods such as `PATCH`.
        val connection = openHttp(context, request, httpEngine && activeMethod in ENGINE_METHODS)
        open.set(connection)
        // Nobody hears this any more.
        if (gone.get()) throw Broken(Error.Offline)
        connection.connectTimeout = connect
        connection.readTimeout = wait
        // Pages can hold something private, so they never go into a cache on the phone.
        connection.useCaches = false
        connection.instanceFollowRedirects = false
        headers.forEach(connection::setRequestProperty)
        jar.of(at)?.let { connection.setRequestProperty("Cookie", it) }
        try {
            if (current != null) {
                connection.requestMethod = current.method
                connection.doOutput = true
                // With a known length, Android streams directly and doesn't send it a second time by itself.
                connection.setFixedLengthStreamingMode(current.length)
                connection.setRequestProperty("Content-Type", current.type)
            } else if (verb != "GET") {
                connection.requestMethod = verb
            }
        } catch (_: ProtocolException) {
            connection.disconnect()
            throw Broken(Error.Failed("The request method isn't valid"))
        }
        try {
            connection.connect()
        } catch (error: SocketTimeoutException) {
            if (!gone.get() && !reached) call.serverAnswered(false)
            throw Broken(Error.TimedOut)
        } catch (error: SSLException) {
            throw Broken(Error.Failed("The connection to the server isn't safe"))
        } catch (error: IOException) {
            if (!gone.get() && !reached) call.serverAnswered(false)
            // After the first server sent it on, something has happened there.
            throw Broken(if (reached) Error.Failed("The connection broke off") else Error.Offline)
        }
        // A cancel that came before the connection was begun has closed nothing.
        if (gone.get()) {
            connection.disconnect()
            throw Broken(Error.Offline)
        }
        val alreadyReached = reached
        reached = true
        val (status, next) = try {
            var earlyStatus: Int? = null
            if (current != null) {
                val waitNs = TimeUnit.MILLISECONDS.toNanos(wait.toLong().coerceAtLeast(1L))
                val lastProgress = AtomicLong(System.nanoTime())
                val writeTimedOut = AtomicBoolean()
                val writeDone = AtomicBoolean()
                val scheduled = AtomicReference<ScheduledFuture<*>>()
                fun arm(delayNs: Long) {
                    if (writeDone.get() || gone.get()) return
                    val future = writeWatch.schedule({
                        if (writeDone.get() || gone.get()) return@schedule
                        val idle = System.nanoTime() - lastProgress.get()
                        if (idle >= waitNs) {
                            writeTimedOut.set(true)
                            connection.disconnect()
                        } else {
                            arm(waitNs - idle)
                        }
                    }, delayNs.coerceAtLeast(1_000_000L), TimeUnit.NANOSECONDS) // fixed: millisecond timer resolution
                    scheduled.set(future)
                    if (writeDone.get() || gone.get()) future.cancel(false)
                }
                arm(waitNs)
                try {
                    val out = ProgressStream(connection.outputStream, lastProgress)
                    current.writeTo(out) { gone.get() || writeTimedOut.get() }
                    out.flush()
                    out.close()
                } catch (error: SocketTimeoutException) {
                    throw error
                } catch (error: SSLException) {
                    throw error
                } catch (error: UnknownHostException) {
                    throw error
                } catch (error: ConnectException) {
                    throw error
                } catch (error: IOException) {
                    if (gone.get()) throw error
                    if (writeTimedOut.get()) throw SocketTimeoutException("write timed out")
                    // A server may answer early (such as 413) before reading the whole body.
                    earlyStatus = runCatching { connection.responseCode }.getOrNull()?.takeIf { it in 100..599 }
                    if (earlyStatus == null) throw error
                } finally {
                    writeDone.set(true)
                    scheduled.getAndSet(null)?.cancel(false)
                }
            }
            val status = earlyStatus ?: connection.responseCode
            if (!gone.get() && status in 100..599) call.serverAnswered(true)
            for ((name, values) in connection.headerFields) {
                if (name.equals("Set-Cookie", true)) values.forEach { jar.hear(at, it) }
            }
            status to connection.redirect(at)
        } catch (error: SocketTimeoutException) {
            connection.disconnect()
            throw Broken(Error.TimedOut)
        } catch (error: SSLException) {
            connection.disconnect()
            throw Broken(Error.Failed("The connection to the server isn't safe"))
        } catch (error: UnknownHostException) {
            connection.disconnect()
            if (!gone.get() && !alreadyReached) call.serverAnswered(false)
            throw Broken(if (alreadyReached) Error.Failed("The connection broke off") else Error.Offline)
        } catch (error: ConnectException) {
            connection.disconnect()
            if (!gone.get() && !alreadyReached) call.serverAnswered(false)
            throw Broken(if (alreadyReached) Error.Failed("The connection broke off") else Error.Offline)
        } catch (error: IOException) {
            connection.disconnect()
            throw Broken(Error.Failed("The connection broke off"))
        }
        if (next == null) {
            return try {
                read(connection, jar, status, at)
            } catch (error: SocketTimeoutException) {
                connection.disconnect()
                throw Broken(Error.TimedOut)
            } catch (error: IOException) {
                connection.disconnect()
                throw Broken(Error.Failed("The connection broke off"))
            }
        }
        connection.disconnect()
        at = next
        // As a browser does: only these two send the body again.
        if (status != 307 && status != 308) {
            body = null
            if (verb != "HEAD") verb = "GET"
        }
    }
    throw Broken(Error.Failed("The server sends this from one address to the next"))
}

// Methods accepted by `HttpEngine`'s `HttpURLConnection` (inherited from `java.net.HttpURLConnection`).
private val ENGINE_METHODS = setOf("GET", "POST", "HEAD", "OPTIONS", "PUT", "DELETE", "TRACE")

// What the connection says by itself, or what has an input of its own.
private val TAKEN = setOf("host", "cookie", "content-type", "content-length", "transfer-encoding", "connection", "accept-encoding")

/** Nothing that would begin another line. */
private fun isHeader(name: String, value: String) =
    // fixed: ASCII digits in an HTTP header name
    name.isNotEmpty() && name.all { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' || it == '-' || it == '_' } &&
        name.lowercase() !in TAKEN && value.all { it in ' '..'~' }

/** Only to the same server, because the engine has checked the address for no other one. The script gets the answer of any other. */
private fun HttpURLConnection.redirect(from: URL): URL? {
    if (responseCode !in listOf(301, 302, 303, 307, 308)) return null
    return sentTo(from, getHeaderField("Location"))?.takeIf { sameServer(from, it) }
}

private fun HttpURLConnection.copyBody(status: Int, most: Int, out: OutputStream): Boolean {
    var total = 0
    // `errorStream` has the page of a 404, and is null when there is none.
    (if (status >= 400) errorStream else inputStream)?.use { body ->
        val piece = ByteArray(16_384) // fixed: copy buffer only
        while (true) {
            val count = body.read(piece)
            if (count < 0) break
            if (total + count > most) {
                disconnect()
                return false
            }
            out.write(piece, 0, count)
            total += count
        }
    }
    return true
}
