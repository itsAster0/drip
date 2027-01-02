package plugin.downloads_android

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Build
import android.os.SystemClock
import drip.plugin.Cookies
import drip.plugin.isOn
import drip.plugin.openHttp
import drip.plugin.sameServer
import drip.plugin.sentTo
import drip.plugin.withQuery
import java.io.FileOutputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import plugin.downloads.State
import plugin.downloads.Why

/** Trying again would change nothing. */
private class Refused(val why: Why = Why.Other) : Exception()
private class Retry(val status: Int) : IOException()

private fun Throwable.noSpace() = generateSequence(this) { it.cause }.any {
    it is android.system.ErrnoException && it.errno == android.system.OsConstants.ENOSPC
}

/** Loads one, for as long as Android gives it. The messages of exceptions stay here, because they can have addresses and headers in them. */
internal class Run(private val context: Context, private val loads: Loads, val load: Load, private val shows: () -> Unit) {
    @Volatile private var stopped = false
    @Volatile private var connection: HttpURLConnection? = null
    private val stopSignal = CountDownLatch(1)
    private val over = CountDownLatch(1)

    /** From any thread. What came until now stays. */
    fun stop() {
        stopped = true
        stopSignal.countDown()
        // Android lets nobody close a connection on the main thread.
        thread { connection?.disconnect() }
    }

    /** Before another one takes its file. */
    fun await() = over.await(1, TimeUnit.MINUTES) // fixed: guard against a stuck worker during job handover

    /** Gives `true` when it has to come again later. */
    fun load(): Boolean {
        try {
            if (!loads.begins(this)) return false
            // The phone ended the app after the form was sent.
            if (load.sent) return fail()
            while (!stopped) {
                val before = load.loaded
                try {
                    if (canGo()) {
                        ask()
                        return false
                    }
                    break
                } catch (refused: Refused) {
                    return fail(refused.why)
                } catch (error: IOException) {
                    if (error.noSpace()) return fail(Why.NoSpace)
                    val why = if (error is Retry) Why.Status(error.status.toLong()) else Why.Other
                    if (stopped) break
                    // The server has the form. Nobody knows what a second one would do.
                    if (load.sent) return fail(why)
                    loads.change(load) { tries = if (loaded > before) 0 else tries + 1 }
                    if (load.tries >= load.limits.tries) return fail(why)
                    if (load.tries > load.limits.quick) break
                    stopSignal.await(load.limits.retry, TimeUnit.MILLISECONDS)
                } catch (_: Exception) {
                    return fail()
                }
            }
            if (load.sent) return fail()
            // Nobody wants it any more when this is false.
            return loads.change(load) { state = State.Waiting }
        } finally {
            loads.ends(this)
            over.countDown()
        }
    }

    private fun fail(reason: Why = Why.Other): Boolean {
        loads.change(load) {
            loads.places.delete(this)
            loaded = 0
            why = reason
            state = State.Failed
        }
        return false
    }

    /** The job waits for the right network, and the phone can change to another one while it runs. */
    private fun canGo(): Boolean {
        val all = context.getSystemService(ConnectivityManager::class.java)
        val now = all.getNetworkCapabilities(all.activeNetwork) ?: return false
        return (load.onMobile || now.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)) &&
            (load.roaming || Build.VERSION.SDK_INT < 28 || now.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_ROAMING))
    }

    /** Goes from server to server until one has the file. */
    private fun ask() {
        val secrets = loads.secrets(load)
        // Only then the server can say whether the rest belongs to what is here. And somebody can have deleted that while it waited.
        val goesOn = load.loaded > 0 && load.tag != null && !load.isPost && !loads.places.isGone(load)
        val from = if (goesOn) load.loaded else 0
        var at = URL(load.url)
        var form = secrets.form
        val jar = Cookies(secrets.cookies)
        // Until it leaves the first server. After that, even an address there could be one that somebody else has picked.
        var first = true
        repeat(load.limits.redirects.toInt() + 1) {
            val request = if (it == 0) at.withQuery(secrets.query) else at
            val asks = openHttp(context, request, load.limits.http_engine)
            connection = asks
            try {
                if (stopped) throw IOException()
                asks.connectTimeout = load.limits.connect.toInt()
                asks.readTimeout = load.limits.wait.toInt()
                asks.useCaches = false
                asks.instanceFollowRedirects = false
                for ((name, value) in load.headers) asks.setRequestProperty(name, value)
                if (first) {
                    for ((name, value) in secrets.headers) asks.setRequestProperty(name, value)
                    jar.of(at)?.let { asks.setRequestProperty("Cookie", it) }
                }
                // A packed one has another length, and no parts that fit together.
                asks.setRequestProperty("Accept-Encoding", "identity")
                if (from > 0) {
                    asks.setRequestProperty("Range", "bytes=$from-")
                    asks.setRequestProperty("If-Range", load.tag)
                }
                // fixed: forms use UTF-8
                val body = form?.entries?.joinToString("&") { "${URLEncoder.encode(it.key, "UTF-8")}=${URLEncoder.encode(it.value, "UTF-8")}" }?.toByteArray()
                if (body != null) {
                    asks.doOutput = true
                    // With a known length, Android doesn't send it a second time by itself.
                    asks.setFixedLengthStreamingMode(body.size)
                    asks.setRequestProperty("Content-Type", "application/x-www-form-urlencoded")
                }
                asks.connect()
                if (body != null) {
                    if (!loads.change(load) { sent = true }) throw IOException()
                    asks.outputStream.use { it.write(body) }
                }
                val status = asks.responseCode
                if (status !in listOf(301, 302, 303, 307, 308)) return take(asks, status, from)
                val next = sentTo(at, asks.getHeaderField("Location"))?.takeIf { it.isOn(load.hosts) } ?: throw Refused()
                // The next page of this server gets what just came, as with `Http`. The script never sees it.
                if (first) for ((name, values) in asks.headerFields) if (name.equals("Set-Cookie", true)) values.forEach { jar.hear(at, it) }
                // As a browser does: only these two send the form again.
                if (status != 307 && status != 308) form = null
                if (!sameServer(at, next)) {
                    if (form != null) throw Refused()
                    first = false
                }
                at = next
            } finally {
                asks.disconnect()
                if (connection === asks) connection = null
            }
        }
        throw Refused()
    }

    private fun take(asks: HttpURLConnection, status: Int, from: Long) {
        if (load.types.isNotEmpty() && (status in 200..203 || status == 206)) {
            val type = asks.fileType() ?: throw Refused(Why.WrongType)
            val family = type.substringBefore('/') + "/*"
            if (load.types.none {
                    val wanted = it.substringBefore(';').trim()
                    wanted.equals(type, true) || wanted.equals(family, true)
                }) throw Refused(Why.WrongType)
        }
        when {
            status == 206 && from > 0 && goesOn(asks, from) -> receive(asks, from)
            status in 200..203 -> {
                // HttpEngine ignores `Accept-Encoding: identity`, so a server may compress the wire bytes while
                // `inputStream` yields decoded bytes; then `Content-Length` is the wire length and Range won't align.
                val encoded = asks.getHeaderField("Content-Encoding")?.trim()?.lowercase()
                    .let { !it.isNullOrEmpty() && it != "identity" }
                val size = if (encoded) null else asks.contentLengthLong.takeIf { it >= 0 }
                if (size != null && size > loads.places.space(load)) throw Refused(Why.NoSpace)
                // The old half and the new file never meet.
                val there = loads.change(load) {
                    loads.places.begin(this, asks.fileType())
                    loaded = 0
                    shown = 0
                    this.size = size
                    // A weak one, `W/".."`, only says that the two look the same.
                    tag = if (encoded) null else asks.getHeaderField("ETag")?.takeIf { it.startsWith("\"") }
                }
                if (!there) throw IOException()
                receive(asks, 0)
            }
            // The half one is of no use any more. The next try begins anew.
            status == 206 || status == 416 -> {
                loads.change(load) {
                    loaded = 0
                    tag = null
                }
                if (from == 0L) throw Refused(Why.Status(status.toLong()))
                throw Retry(status)
            }
            status == 408 || status == 425 || status == 429 || status >= 500 -> throw Retry(status)
            else -> throw Refused(Why.Status(status.toLong()))
        }
    }

    /** Whether the server sends the rest of the very same file. */
    private fun goesOn(asks: HttpURLConnection, from: Long): Boolean {
        val (startText, endText, totalText) = Regex("bytes (\\d+)-(\\d+)/(\\d+|\\*)", RegexOption.IGNORE_CASE)
            .matchEntire(asks.getHeaderField("Content-Range")?.trim() ?: "")?.destructured ?: return false
        val start = startText.toLongOrNull() ?: return false
        val end = endText.toLongOrNull() ?: return false
        val total = if (totalText == "*") null else totalText.toLongOrNull() ?: return false
        if (start != from || end < start) return false
        if (total != null && (end + 1 != total || load.size != null && total != load.size)) return false
        if (asks.getHeaderField("ETag").let { it != null && it != load.tag }) return false
        if (total != null && load.size == null) loads.change(load) { size = total }
        return true
    }

    private fun receive(asks: HttpURLConnection, from: Long) {
        var at = from
        loads.places.open(load).use { place ->
            val out = FileOutputStream(place.fileDescriptor)
            // After a break there can be more than what is surely right.
            out.channel.truncate(from).position(from)
            var safe = from
            var kept = SystemClock.elapsedRealtime()
            var shown = 0L
            fun keep() {
                if (at == safe) return
                place.fileDescriptor.sync()
                if (!loads.change(load) { loaded = at }) throw IOException()
                safe = at
                kept = SystemClock.elapsedRealtime()
            }
            try {
                asks.inputStream.use { body ->
                    val piece = ByteArray(65_536) // fixed: copy buffer only
                    while (true) {
                        val count = body.read(piece)
                        if (count < 0) break
                        if (stopped) throw IOException()
                        // There is no space, or the place is gone. That isn't the fault of the network.
                        orRefused { out.write(piece, 0, count) }
                        at += count
                        load.shown = at
                        val now = SystemClock.elapsedRealtime()
                        // fixed: a phone that loses its power loses at most this much
                        if (at - safe >= 8_000_000 || now - kept >= load.limits.save) orRefused { keep() }
                        if (now - shown >= load.limits.progress) {
                            shown = now
                            shows()
                        }
                    }
                }
            } finally {
                runCatching { keep() }
            }
            orRefused { keep() }
        }
        // Under HttpEngine, Cronet may transparently decompress gzip/brotli while still reporting the wire Content-Length
        // (and stripping Content-Encoding), so a cleanly completed decoded body can be larger than `load.size`.
        if (load.size.let { it != null && (if (load.limits.http_engine) at < it else it != at) }) throw IOException()
        loads.change(load) {
            loads.places.finish(this)
            loaded = at
            size = at
            state = State.Done
        }
    }

    private fun orRefused(run: () -> Unit) = try {
        run()
    } catch (error: IOException) {
        if (stopped) throw error
        throw Refused(if (error.noSpace()) Why.NoSpace else Why.Other)
    }
}
