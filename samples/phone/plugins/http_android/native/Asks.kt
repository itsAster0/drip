package plugin.http_android

import drip.plugin.Error
import drip.plugin.Tries
import drip.plugin.sameServer
import drip.plugin.sentTo
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.io.OutputStream
import java.net.HttpURLConnection
import java.net.SocketTimeoutException
import java.net.URL
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import javax.net.ssl.SSLException

/** [cookies] has those that the script gave and those that came. [url] is the last one that was asked. */
internal class Answered(val status: Int, val type: String, val body: ByteArray, val cookies: String, val url: String)

/** What a `POST` sends, and what [type] of text that is. */
internal class Form(val type: String, val body: ByteArray)

/** There is no answer. The kind of [why] says whether the server may have got it: `Offline` is only for what never reached it. */
internal class Broken(val why: Error) : Exception()

private const val CONNECT = 15_000
private const val READ = 30_000
private const val REDIRECTS = 5

/** Waits for the answer, on a thread for slow work, or throws [Broken]. With a [form] it's a `POST`. [most] is how many bytes may come. */
internal fun ask(call: Tries<*>, url: String, form: Form?, most: Int, cookies: String = "", connect: Int = CONNECT, wait: Int = READ, redirects: Int = REDIRECTS, headers: Map<String, String> = emptyMap()): Answered =
    fetch(call, url, form, cookies, connect, wait, redirects, headers) { connection, jar, status, at ->
        val bytes = ByteArrayOutputStream()
        if (!connection.copyBody(status, most, bytes)) throw Broken(Error.Failed("The answer is too long"))
        Answered(status, connection.contentType ?: "", bytes.toByteArray(), jar.text, "$at")
    }

/** Streams a `GET` answer straight into [into] when its status is 200, and returns the status. */
internal fun askInto(call: Tries<*>, url: String, most: Int, into: File): Int =
    fetch(call, url, null, "") { connection, _, status, _ ->
        if (status == 200) {
            val ok = into.outputStream().use { out -> connection.copyBody(status, most, out) }
            if (!ok) throw Broken(Error.Failed("The answer is too long"))
        } else {
            connection.disconnect()
        }
        status
    }

private fun <T> fetch(
    call: Tries<*>,
    url: String,
    form: Form?,
    cookies: String,
    connect: Int = CONNECT,
    wait: Int = READ,
    redirects: Int = REDIRECTS,
    headers: Map<String, String> = emptyMap(),
    read: (HttpURLConnection, Cookies, Int, URL) -> T,
): T {
    if (!headers.all { (name, value) -> isHeader(name, value) }) throw Broken(Error.Failed("The question has a header that can't be sent"))
    val open = AtomicReference<HttpURLConnection>()
    val gone = AtomicBoolean()
    call.onCancel {
        gone.set(true)
        open.get()?.disconnect()
    }
    var at = URL(url)
    var body = form
    var reached = false
    val jar = Cookies(cookies)
    repeat(redirects + 1) {
        val connection = at.openConnection() as HttpURLConnection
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
        if (body != null) {
            connection.doOutput = true
            // With a known length, Android doesn't send it a second time by itself.
            connection.setFixedLengthStreamingMode(body.body.size)
            connection.setRequestProperty("Content-Type", body.type)
        }
        try {
            connection.connect()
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
        reached = true
        val (status, next) = try {
            body?.let { form -> connection.outputStream.use { it.write(form.body) } }
            val status = connection.responseCode
            if (!gone.get() && status in 100..599) call.serverAnswered(true)
            for ((name, values) in connection.headerFields) {
                if (name.equals("Set-Cookie", true)) values.forEach { jar.hear(at, it) }
            }
            status to connection.redirect(at)
        } catch (error: SocketTimeoutException) {
            throw Broken(Error.TimedOut)
        } catch (error: IOException) {
            throw Broken(Error.Failed("The connection broke off"))
        }
        if (next == null) {
            return try {
                read(connection, jar, status, at)
            } catch (error: SocketTimeoutException) {
                throw Broken(Error.TimedOut)
            } catch (error: IOException) {
                throw Broken(Error.Failed("The connection broke off"))
            }
        }
        connection.disconnect()
        at = next
        // As a browser does: only these two send the form again.
        if (status != 307 && status != 308) body = null
    }
    throw Broken(Error.Failed("The server sends this from one address to the next"))
}

// What the connection says by itself, or what has an input of its own.
private val TAKEN = setOf("host", "cookie", "content-type", "content-length", "transfer-encoding", "connection", "accept-encoding")

/** Nothing that would begin another line. */
private fun isHeader(name: String, value: String) =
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
        val piece = ByteArray(16_384)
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
