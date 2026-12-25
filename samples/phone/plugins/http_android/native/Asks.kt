package plugin.http_android

import drip.plugin.Error
import drip.plugin.Tries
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

/** [cookies] has those that the script gave and those that came. */
internal class Answered(val status: Int, val type: String, val body: ByteArray, val cookies: String)

/** There is no answer. The kind of [why] says whether the server may have got it: `Offline` is only for what never reached it. */
internal class Broken(val why: Error) : Exception()

private const val CONNECT = 15_000
private const val READ = 30_000
private const val REDIRECTS = 5

/** Waits for the answer, on a thread for slow work, or throws [Broken]. With a [form] it's a `POST`. [most] is how many bytes may come. */
internal fun ask(call: Tries<*>, url: String, form: ByteArray?, most: Int, cookies: String = ""): Answered =
    fetch(call, url, form, cookies) { connection, jar, status ->
        val bytes = ByteArrayOutputStream()
        if (!connection.copyBody(status, most, bytes)) throw Broken(Error.Failed("The answer is too long"))
        Answered(status, connection.contentType ?: "", bytes.toByteArray(), jar.text)
    }

/** Streams a `GET` answer straight into [into] when its status is 200, and returns the status. */
internal fun askInto(call: Tries<*>, url: String, most: Int, into: File): Int =
    fetch(call, url, null, "") { connection, _, status ->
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
    form: ByteArray?,
    cookies: String,
    read: (HttpURLConnection, Cookies, Int) -> T,
): T {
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
    repeat(REDIRECTS + 1) {
        val connection = at.openConnection() as HttpURLConnection
        open.set(connection)
        // Nobody hears this any more.
        if (gone.get()) throw Broken(Error.Offline)
        connection.connectTimeout = CONNECT
        connection.readTimeout = READ
        // Pages can hold something private, so they never go into a cache on the phone.
        connection.useCaches = false
        connection.instanceFollowRedirects = false
        jar.of(at)?.let { connection.setRequestProperty("Cookie", it) }
        if (body != null) {
            connection.doOutput = true
            // With a known length, Android doesn't send it a second time by itself.
            connection.setFixedLengthStreamingMode(body.size)
            connection.setRequestProperty("Content-Type", "application/x-www-form-urlencoded")
        }
        try {
            connection.connect()
        } catch (error: SSLException) {
            throw Broken(Error.Failed("The connection to the server isn't safe"))
        } catch (error: IOException) {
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
            body?.let { bytes -> connection.outputStream.use { it.write(bytes) } }
            val status = connection.responseCode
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
                read(connection, jar, status)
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

/** Only to the same server, because the engine has checked the address for no other one. The script gets the answer of any other. */
private fun HttpURLConnection.redirect(from: URL): URL? {
    if (responseCode !in listOf(301, 302, 303, 307, 308)) return null
    return redirectTarget(from, getHeaderField("Location"))
}

internal fun redirectTarget(from: URL, location: String?): URL? {
    if (location.isNullOrEmpty()) return null
    if (location.any { it <= ' ' || it == '\\' || it.isISOControl() }) return null
    // Refuse scheme-without-slashes such as `https:evil.com/x`, which parsers don't read the same way.
    val colon = location.indexOf(':')
    if (colon >= 0) {
        val end = location.indexOfAny(charArrayOf('/', '?', '#'))
        if ((end < 0 || colon < end) && !location.startsWith("${from.protocol}://", true)) return null
    }
    val to = runCatching { URL(from, location) }.getOrNull() ?: return null
    if (to.userInfo != null) return null
    if (!to.protocol.equals(from.protocol, true)) return null
    if (to.host.isEmpty() || !to.host.equals(from.host, true)) return null
    val expectedAuthority = if (to.port == -1) to.host else "${to.host}:${to.port}"
    if (!to.authority.equals(expectedAuthority, true)) return null
    val fromPort = from.effectivePort()
    val toPort = to.effectivePort()
    return to.takeIf { fromPort > 0 && toPort == fromPort }
}

private fun URL.effectivePort() = if (port != -1) port else defaultPort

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
