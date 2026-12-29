package plugin.sockets_android

import drip.plugin.App
import drip.plugin.Cookies
import drip.plugin.Error
import drip.plugin.Tries
import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.ProxySelector
import java.net.URI
import java.net.URL
import java.net.UnknownHostException
import java.nio.ByteBuffer
import java.nio.channels.SelectionKey
import java.nio.channels.Selector
import java.nio.channels.SocketChannel
import java.util.ArrayDeque
import java.util.concurrent.ConcurrentHashMap
import javax.net.ssl.HostnameVerifier
import javax.net.ssl.HttpsURLConnection
import javax.net.ssl.SNIHostName
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLEngine
import javax.net.ssl.SSLEngineResult
import javax.net.ssl.SSLException
import plugin.sockets.Socket
import plugin.sockets.Sockets

/** Per-message overhead so empty messages cannot fill memory without limit. */
private const val EACH_OVERHEAD = 32 // fixed: charge for the queue entry even for empty messages

/** Test hook allowing local TLS test servers without mutating global `SSLContext`. */
internal class TlsConfig(
    val context: () -> SSLContext = { SSLContext.getDefault() },
    val verifier: () -> HostnameVerifier = { HttpsURLConnection.getDefaultHostnameVerifier() },
    val resolve: (String, Int) -> List<InetSocketAddress> = { host, port ->
        InetAddress.getAllByName(host).map { InetSocketAddress(it, port) }
    },
    val useProxy: Boolean = true,
    val socketBuffer: Int = 0,
)

class SocketsAnswer internal constructor(
    private val app: App,
    private val tls: TlsConfig,
) : Sockets {
    constructor(app: App) : this(app, TlsConfig())

    private val all = ConcurrentHashMap<Long, Connection>()

    override fun open(
        call: Tries<Unit>,
        url: String,
        cookies: String,
        headers: Map<String, String>,
        connect: Long,
        quiet: Long,
        ping: Long,
        message: Long,
        grace: Long,
        handshake: Long,
        proxy: Long,
    ) {
        val target = parseWssUrl(url) ?: return call.fail(Error.Denied)
        if (!headers.all { (k, v) -> isValidHeader(k, v) }) {
            return call.fail(Error.Failed("The connection has a header that can't be sent"))
        }
        val maxMessage = message.coerceIn(1024L, 16L * 1024L * 1024L).toInt() // fixed: bounds of the message setting protect frame allocations
        val conn = Connection(
            app = app,
            tls = tls,
            target = target,
            cookies = cookies,
            headers = headers,
            connectMs = connect.coerceAtLeast(1L),
            quietMs = quiet.coerceAtLeast(1L),
            pingMs = ping.coerceAtLeast(0L),
            maxMessage = maxMessage,
            grace = grace.coerceAtLeast(0L),
            handshakeBytes = handshake.coerceIn(1L, 1024L * 1024).toInt(),
            proxyBytes = proxy.coerceIn(1L, 1024L * 1024).toInt(),
            openCall = call,
            onDone = { all.remove(call.number) },
        )
        all[call.number] = conn
        call.onCancel {
            all.remove(call.number)
            conn.cancel()
        }
        conn.start()
    }

    override fun send(call: Tries<Unit>, socket: Socket, text: String) {
        val conn = all[socket.number] ?: return call.fail(Error.Offline)
        conn.send(call, text)
    }

    override fun next(call: Tries<List<String>>, socket: Socket) {
        val conn = all[socket.number] ?: return call.fail(Error.Offline)
        call.onCancel { conn.forgetNext(call) }
        conn.next(call)
    }

    override fun close(call: Tries<Unit>, socket: Socket, code: Long, reason: String) {
        val conn = all[socket.number] ?: return call.done(Unit)
        conn.closeFromScript(call, code.toInt(), reason)
    }
}

internal data class WssTarget(val host: String, val port: Int, val target: String) {
    val hostHeader: String get() = if (port == 443) host else "$host:$port" // fixed: default TLS port
}

internal fun parseWssUrl(url: String): WssTarget? {
    if (!url.startsWith("wss://")) return null
    val rest = url.removePrefix("wss://")
    if (rest.isEmpty() || rest.any { it <= ' ' || it == '\\' || it == '#' || it.isISOControl() }) return null
    val split = rest.indexOfAny(charArrayOf('/', '?'))
    val authority = if (split < 0) rest else rest.substring(0, split)
    val pathAndQuery = when {
        split < 0 -> "/"
        rest[split] == '?' -> "/${rest.substring(split)}"
        else -> rest.substring(split)
    }
    if (authority.isEmpty() || '@' in authority) return null
    val colon = authority.indexOf(':')
    val host: String
    val port: Int
    if (colon < 0) {
        host = authority.lowercase()
        port = 443 // fixed: default TLS port
    } else {
        if (authority.indexOf(':', colon + 1) >= 0) return null
        host = authority.substring(0, colon).lowercase()
        val portStr = authority.substring(colon + 1)
        if (portStr.isEmpty() || portStr.startsWith('0') || !portStr.all { it in '0'..'9' }) return null // fixed: decimal TCP port
        port = portStr.toIntOrNull()?.takeIf { it in 1..65535 } ?: return null // fixed: decimal TCP port
    }
    if (host.isEmpty() || host.length > 253 || host.any { it !in 'a'..'z' && it !in '0'..'9' && it != '-' && it != '.' }) return null // fixed: DNS host syntax
    if (host.split('.').any { it.isEmpty() || it.length > 63 || it.startsWith('-') || it.endsWith('-') }) return null // fixed: RFC 1035 DNS label bounds
    return WssTarget(host, port, pathAndQuery)
}

private class Broken(val why: Error) : Exception()

private class Outbound(
    val bytes: ByteArray,
    val call: Tries<Unit>?,
    val isClose: Boolean = false,
    val isPong: Boolean = false,
    val isPing: Boolean = false,
) {
    var offset = 0
    var started = false
}

/**
 * Single-threaded non-blocking WebSocket connection on `SocketChannel` + `Selector` + `SSLEngine`.
 * Runs one dedicated daemon thread (`"websocket"`) that exits as soon as the connection ends.
 */
private class Connection(
    private val app: App,
    private val tls: TlsConfig,
    private val target: WssTarget,
    private val cookies: String,
    private val headers: Map<String, String>,
    private val connectMs: Long,
    private val quietMs: Long,
    private val pingMs: Long,
    private val maxMessage: Int,
    private val grace: Long,
    private val handshakeBytes: Int,
    private val proxyBytes: Int,
    private val openCall: Tries<Unit>,
    private val onDone: () -> Unit,
) {
    private val lock = Object()
    private val inbox = ArrayList<String>()
    private var inboxBytes = 0
    private var nextCall: Tries<List<String>>? = null
    private var over: Error? = null

    private val controlOut = ArrayDeque<Outbound>()
    private val dataOut = ArrayDeque<Outbound>()
    private var dataOutBytes = 0
    @Volatile
    private var activeOut: Outbound? = null
    private val closeCalls = ArrayList<Tries<Unit>>()

    @Volatile
    private var opened = false
    @Volatile
    private var cancelled = false
    private var scriptClosed = false
    /** Only for the thread of the connection. */
    private var answered = false

    @Volatile
    private var selectorRef: Selector? = null

    fun start() {
        Thread({
            try {
                run()
            } catch (e: Exception) {
                app.trouble("the plugin for `sockets.Sockets` threw ${e.javaClass.name}")
                openCall.fail(Error.Failed("Something went wrong"))
                finishAll(Error.Failed("Something went wrong"))
            } finally {
                if (!opened) onDone()
            }
        }, "websocket").apply { isDaemon = true }.start()
    }

    fun cancel() {
        cancelled = true
        synchronized(lock) {
            inbox.clear()
            inboxBytes = 0
            if (over == null) over = Error.Offline
            nextCall?.fail(over!!)
            nextCall = null
            failPendingSends(Error.Offline)
            completeCloseCalls()
        }
        selectorRef?.wakeup()
    }

    fun next(call: Tries<List<String>>) = synchronized(lock) {
        val why = over
        when {
            inbox.isNotEmpty() -> {
                val batch = ArrayList(inbox)
                inbox.clear()
                inboxBytes = 0
                call.done(batch)
                selectorRef?.wakeup()
            }
            why != null -> call.fail(why)
            nextCall != null -> call.fail(Error.Failed("Two wait for the messages of one connection"))
            else -> nextCall = call
        }
    }

    fun forgetNext(call: Tries<List<String>>) = synchronized(lock) {
        if (nextCall === call) nextCall = null
    }

    fun send(call: Tries<Unit>, text: String) {
        val frame = FrameEncoder.encodeText(text, maxMessage)
            ?: return call.fail(Error.Failed("The message is too long"))
        var item: Outbound? = null
        synchronized(lock) {
            if (cancelled || scriptClosed || over != null) {
                call.fail(Error.Failed("The connection is closed"))
                return
            }
            if (dataOutBytes + frame.size > maxMessage && (dataOut.isNotEmpty() || activeOut?.call != null)) {
                call.fail(Error.Full)
                return
            }
            val out = Outbound(frame, call)
            dataOut.addLast(out)
            dataOutBytes += frame.size
            item = out
        }
        call.onCancel {
            synchronized(lock) {
                val pending = item ?: return@synchronized
                if (!pending.started && dataOut.remove(pending)) {
                    dataOutBytes -= pending.bytes.size
                }
            }
        }
        selectorRef?.wakeup()
    }

    fun closeFromScript(call: Tries<Unit>, code: Int, reason: String) {
        val frame = FrameEncoder.encodeClose(code, reason)
            ?: return call.fail(Error.Failed("Invalid close code or reason"))
        synchronized(lock) {
            if (cancelled || over != null) {
                call.done(Unit)
                return
            }
            closeCalls += call
            if (!scriptClosed) {
                scriptClosed = true
                controlOut.addLast(Outbound(frame, null, isClose = true))
                failPendingSends(Error.Failed("The connection is closed"))
            }
        }
        selectorRef?.wakeup()
    }

    private fun failPendingSends(why: Error) {
        while (dataOut.isNotEmpty()) {
            val out = dataOut.removeFirst()
            dataOutBytes -= out.bytes.size
            out.call?.fail(why)
        }
        activeOut?.takeIf { it.call != null }?.let { it.call?.fail(why) }
    }

    private fun completeCloseCalls() {
        for (c in closeCalls) c.done(Unit)
        closeCalls.clear()
    }

    private fun finishAll(why: Error) = synchronized(lock) {
        if (over == null) over = why
        if (inbox.isEmpty()) {
            nextCall?.fail(over!!)
            nextCall = null
        }
        failPendingSends(over!!)
        completeCloseCalls()
    }

    private fun run() {
        val selector = Selector.open()
        selectorRef = selector
        if (cancelled) {
            runCatching { selector.close() }
            selectorRef = null
            openCall.fail(Error.Offline)
            finishAll(Error.Offline)
            return
        }
        var channel: SocketChannel? = null
        var engine: SSLEngine? = null
        try {
            val connectDeadline = nowMs() + connectMs
            val proxy = findHttpProxy()
            channel = connectTcp(selector, addresses(proxy), connectDeadline)
            val key = channel.keyFor(selector)
            if (proxy != null) {
                tunnelProxy(channel, selector, key, connectDeadline)
            }
            val ssl = tls.context().createSSLEngine(target.host, target.port).apply {
                useClientMode = true
                val params = sslParameters
                params.endpointIdentificationAlgorithm = "HTTPS"
                if (!isIpLiteral(target.host)) {
                    runCatching { SNIHostName(target.host) }.getOrNull()?.let { params.serverNames = listOf(it) }
                }
                sslParameters = params
            }
            engine = ssl
            val session = ssl.session
            val netIn = ByteBuffer.allocate(maxOf(session.packetBufferSize, 16_384)) // fixed: TLS record buffers
            val netOut = ByteBuffer.allocate(maxOf(session.packetBufferSize, 16_384)) // fixed: TLS record buffers
            val appIn = ByteBuffer.allocate(maxOf(session.applicationBufferSize, 16_384)) // fixed: TLS record buffers

            val io = TlsIo(channel, selector, key, ssl, netIn, netOut, appIn)
            io.handshake(connectDeadline) { cancelled }
            if (!tls.verifier().verify(target.host, ssl.session)) {
                throw Broken(Error.Failed("The connection to the server isn't safe"))
            }

            val wsKey = FrameEncoder.randomKey()
            val expected = expectedAccept(wsKey)
            val req = buildHandshakeRequest(wsKey)
            io.writeBlocking(req, connectDeadline) { cancelled }
            readHandshakeResponse(io, expected, connectDeadline)

            if (cancelled) throw Broken(Error.Offline)
            opened = true
            openCall.done(Unit)

            eventLoop(io)
        } catch (broken: Broken) {
            if (!answered && !cancelled && (broken.why == Error.Offline || broken.why == Error.TimedOut)) openCall.serverAnswered(false)
            openCall.fail(broken.why)
            finishAll(broken.why)
        } catch (_: SSLException) {
            val err = Error.Failed("The connection to the server isn't safe")
            openCall.fail(err)
            finishAll(err)
        } catch (_: IOException) {
            val err = Error.Failed("The connection broke off")
            openCall.fail(err)
            finishAll(err)
        } finally {
            runCatching { engine?.closeOutbound() }
            runCatching { channel?.close() }
            runCatching { selector.close() }
            selectorRef = null
        }
    }

    private fun findHttpProxy(): InetSocketAddress? {
        if (!tls.useProxy) return null
        val uri = runCatching { URI("https://${target.host}:${target.port}${target.target}") }.getOrNull() ?: return null
        val proxies = runCatching { ProxySelector.getDefault()?.select(uri) }.getOrNull() ?: return null
        val http = proxies.firstOrNull { it.type() == Proxy.Type.HTTP } ?: return null
        return http.address() as? InetSocketAddress
    }

    /** The address of a proxy comes without its number. */
    private fun addresses(proxy: InetSocketAddress?): List<InetSocketAddress> = try {
        if (proxy == null) tls.resolve(target.host, target.port)
        else InetAddress.getAllByName(proxy.hostString).map { InetSocketAddress(it, proxy.port) }
    } catch (_: UnknownHostException) {
        throw Broken(Error.Offline)
    } catch (_: SecurityException) {
        throw Broken(Error.Denied)
    }

    /** A host can have several addresses, and not each works in every network. One that is silent leaves time for the next. */
    private fun connectTcp(selector: Selector, all: List<InetSocketAddress>, deadline: Long): SocketChannel {
        var why: Error = Error.Offline
        for ((at, address) in all.withIndex()) {
            val now = nowMs()
            if (now >= deadline) throw Broken(Error.TimedOut)
            val until = now + maxOf(1L, (deadline - now) / (all.size - at))
            val channel = SocketChannel.open()
            var good = false
            try {
                channel.configureBlocking(false)
                if (tls.socketBuffer > 0) {
                    channel.socket().receiveBufferSize = tls.socketBuffer
                    channel.socket().sendBufferSize = tls.socketBuffer
                }
                channel.socket().tcpNoDelay = true
                val key = channel.register(selector, SelectionKey.OP_CONNECT)
                good = channel.connect(address) || finishes(channel, selector, until)
                if (good) {
                    key.interestOps(0)
                    return channel
                }
                why = Error.TimedOut
            } catch (_: IOException) {
                why = Error.Offline
            } finally {
                if (!good) channel.close()
            }
        }
        throw Broken(why)
    }

    private fun finishes(channel: SocketChannel, selector: Selector, until: Long): Boolean {
        while (!channel.finishConnect()) {
            if (cancelled) throw Broken(Error.Offline)
            val left = until - nowMs()
            if (left <= 0L) return false
            selector.select(left)
            selector.selectedKeys().clear()
        }
        return true
    }

    private fun tunnelProxy(
        channel: SocketChannel,
        selector: Selector,
        key: SelectionKey,
        deadline: Long,
    ) {
        val req = ByteBuffer.wrap(
            "CONNECT ${target.host}:${target.port} HTTP/1.1\r\nHost: ${target.host}:${target.port}\r\n\r\n"
                .toByteArray(Charsets.US_ASCII)
        )
        while (req.hasRemaining()) {
            if (cancelled) throw Broken(Error.Offline)
            val left = deadline - nowMs()
            if (left <= 0L) throw Broken(Error.TimedOut)
            channel.write(req)
            if (req.hasRemaining()) {
                key.interestOps(SelectionKey.OP_WRITE)
                selector.select(left)
                selector.selectedKeys().clear()
            }
        }
        val buf = ByteArray(proxyBytes)
        var got = 0
        val single = ByteBuffer.allocate(1)
        while (true) {
            if (cancelled) throw Broken(Error.Offline)
            val left = deadline - nowMs()
            if (left <= 0L) throw Broken(Error.TimedOut)
            single.clear()
            val n = channel.read(single)
            if (n < 0) throw Broken(Error.Offline)
            if (n == 0) {
                key.interestOps(SelectionKey.OP_READ)
                selector.select(left)
                selector.selectedKeys().clear()
                continue
            }
            if (got >= buf.size) throw Broken(Error.Failed("The proxy answer is too long"))
            buf[got++] = single.get(0)
            if (got >= 4 && buf[got - 4] == '\r'.code.toByte() && buf[got - 3] == '\n'.code.toByte() && // fixed: HTTP CRLF pair
                buf[got - 2] == '\r'.code.toByte() && buf[got - 1] == '\n'.code.toByte()
            ) break
        }
        key.interestOps(0)
        val statusLine = String(buf, 0, got, Charsets.US_ASCII).substringBefore("\r\n")
        val code = statusLine.split(' ').getOrNull(1)?.toIntOrNull()
        if (code != 200) throw Broken(Error.Failed("The proxy refused the connection (${code ?: 0})")) // fixed: HTTP CONNECT success
    }

    private fun buildHandshakeRequest(wsKey: String): ByteArray {
        val sb = StringBuilder(256) // fixed: initial buffer capacity
        sb.append("GET ").append(target.target).append(" HTTP/1.1\r\n")
        sb.append("Host: ").append(target.hostHeader).append("\r\n")
        sb.append("Upgrade: websocket\r\n")
        sb.append("Connection: Upgrade\r\n")
        sb.append("Sec-WebSocket-Key: ").append(wsKey).append("\r\n")
        sb.append("Sec-WebSocket-Version: 13\r\n")
        Cookies(cookies).of(URL("https", target.host, target.target))?.let {
            sb.append("Cookie: ").append(it).append("\r\n")
        }
        for ((k, v) in headers) {
            sb.append(k).append(": ").append(v).append("\r\n")
        }
        sb.append("\r\n")
        return sb.toString().toByteArray(Charsets.US_ASCII)
    }

    private fun readHandshakeResponse(io: TlsIo, expectedAccept: String, deadline: Long) {
        val headerBytes = ByteArray(handshakeBytes)
        var got = 0
        var headerEnd = -1
        while (headerEnd < 0) {
            io.appIn.flip()
            while (io.appIn.hasRemaining()) {
                if (got >= handshakeBytes) throw Broken(Error.Failed("The server answer is too long"))
                headerBytes[got++] = io.appIn.get()
                if (got >= 4 && // fixed: HTTP CRLF pair
                    headerBytes[got - 4] == '\r'.code.toByte() && // fixed: HTTP CRLF pair
                    headerBytes[got - 3] == '\n'.code.toByte() && // fixed: HTTP CRLF pair
                    headerBytes[got - 2] == '\r'.code.toByte() &&
                    headerBytes[got - 1] == '\n'.code.toByte()
                ) {
                    headerEnd = got
                    break
                }
            }
            io.appIn.compact()
            if (headerEnd < 0) {
                if (!io.readMore(deadline) { cancelled }) {
                    throw Broken(Error.Failed("The connection broke off"))
                }
            }
        }
        val text = String(headerBytes, 0, headerEnd - 4, Charsets.ISO_8859_1) // fixed: HTTP CRLF pair
        val lines = text.split("\r\n")
        val statusParts = lines.firstOrNull()?.split(' ') ?: emptyList()
        if (statusParts.size < 2 || !statusParts[0].equals("HTTP/1.1", ignoreCase = true)) {
            throw Broken(Error.Failed("The server doesn't connect (0)"))
        }
        val status = statusParts[1].toIntOrNull() ?: 0
        answered = true
        if (!cancelled) openCall.serverAnswered(true)
        if (status != 101) {
            throw Broken(Error.Failed("The server doesn't connect ($status)"))
        }
        val parsed = HashMap<String, MutableList<String>>()
        for (line in lines.drop(1)) {
            val colon = line.indexOf(':')
            if (colon <= 0) throw Broken(Error.Failed("The server broke the web socket rules"))
            val name = line.substring(0, colon).trim().lowercase()
            val value = line.substring(colon + 1).trim()
            parsed.getOrPut(name) { ArrayList() }.add(value)
        }
        val upgrade = parsed["upgrade"]?.singleOrNull()
        if (upgrade == null || !upgrade.equals("websocket", ignoreCase = true)) {
            throw Broken(Error.Failed("The server broke the web socket rules"))
        }
        val connTokens = parsed["connection"]?.flatMap { it.split(',') }?.map { it.trim().lowercase() }.orEmpty()
        if ("upgrade" !in connTokens) {
            throw Broken(Error.Failed("The server broke the web socket rules"))
        }
        val acceptValues = parsed["sec-websocket-accept"]
        if (acceptValues == null || acceptValues.size != 1 || acceptValues[0] != expectedAccept) {
            throw Broken(Error.Failed("The server broke the web socket rules"))
        }
        val extensions = parsed["sec-websocket-extensions"]?.filter { it.isNotEmpty() }.orEmpty()
        if (extensions.isNotEmpty()) {
            throw Broken(Error.Failed("The server broke the web socket rules"))
        }
        val offeredProtocols = headers.entries
            .firstOrNull { it.key.equals("sec-websocket-protocol", ignoreCase = true) }
            ?.value?.split(',')?.map { it.trim() }?.filter { it.isNotEmpty() }.orEmpty()
        val chosenProtocol = parsed["sec-websocket-protocol"]?.singleOrNull()?.takeIf { it.isNotEmpty() }
        if (chosenProtocol != null && chosenProtocol !in offeredProtocols) {
            throw Broken(Error.Failed("The server broke the web socket rules"))
        }
        if ((parsed["sec-websocket-protocol"]?.size ?: 0) > 1) {
            throw Broken(Error.Failed("The server broke the web socket rules"))
        }
    }

    private fun eventLoop(io: TlsIo) {
        val decoder = FrameDecoder(maxMessage)
        var lastActivity = nowMs()
        var nextPingAt = if (pingMs > 0L) lastActivity + pingMs else Long.MAX_VALUE
        var closeSent = false
        var closeDeadline = Long.MAX_VALUE
        var peerClosed = false
        var endReason: Error? = null
        var wasPaused = false

        fun shouldPauseRead(): Boolean = synchronized(lock) {
            !closeSent && inbox.isNotEmpty() && inboxBytes >= maxMessage
        }

        fun enqueueControl(bytes: ByteArray, isClose: Boolean = false) = synchronized(lock) {
            controlOut.addLast(Outbound(bytes, null, isClose))
        }

        fun handleEvent(ev: FrameEvent) {
            lastActivity = nowMs()
            when (ev) {
                is FrameEvent.Text -> synchronized(lock) {
                    // Nobody reads any more, and nothing would hold the server back.
                    if (scriptClosed) return@synchronized
                    inbox += ev.text
                    inboxBytes += ev.utf8Bytes + EACH_OVERHEAD
                    nextCall?.let { waiting ->
                        nextCall = null
                        val batch = ArrayList(inbox)
                        inbox.clear()
                        inboxBytes = 0
                        waiting.done(batch)
                    }
                }
                is FrameEvent.Ping -> {
                    if (!closeSent) {
                        val pong = Outbound(FrameEncoder.encodeControl(OP_PONG, ev.payload), null, isPong = true)
                        // Only the newest needs an answer, so a flood of them can't fill memory.
                        synchronized(lock) {
                            controlOut.removeAll { it.isPong }
                            controlOut.addLast(pong)
                        }
                    }
                }
                is FrameEvent.Pong -> Unit
                is FrameEvent.Close -> {
                    peerClosed = true
                    if (!closeSent) {
                        val replyCode = ev.code?.takeIf(::isValidSendCloseCode) ?: 1000
                        FrameEncoder.encodeClose(replyCode, "")?.let { enqueueControl(it, isClose = true) }
                        closeSent = true
                        closeDeadline = nowMs() + grace
                    }
                    if (endReason == null) {
                        endReason = if (scriptClosed) Error.Offline
                        else Error.Failed("The server closed the connection (${ev.code ?: 1005})") // fixed: WebSocket close codes
                    }
                }
                is FrameEvent.ProtocolError -> {
                    peerClosed = true
                    if (!closeSent) {
                        FrameEncoder.encodeClose(ev.closeCode, "")?.let { enqueueControl(it, isClose = true) }
                        closeSent = true
                        closeDeadline = nowMs() + grace
                    }
                    if (endReason == null) endReason = ev.why
                }
            }
        }

        fun drainAppIn(): Boolean {
            if (io.appIn.position() == 0) return true
            io.appIn.flip()
            val scratch = ByteArray(minOf(io.appIn.remaining(), 8192)) // fixed: initial buffer capacity
            while (io.appIn.hasRemaining() && !peerClosed && !shouldPauseRead()) {
                val n = minOf(io.appIn.remaining(), scratch.size)
                io.appIn.get(scratch, 0, n)
                if (!decoder.feed(scratch, 0, n, ::handleEvent)) {
                    io.appIn.compact()
                    return false
                }
            }
            io.appIn.compact()
            return !peerClosed
        }

        fun pickNextOutbound(): Outbound? = synchronized(lock) {
            if (activeOut != null) return@synchronized activeOut
            if (controlOut.isNotEmpty()) {
                activeOut = controlOut.removeFirst()
                if (activeOut!!.isClose) {
                    closeSent = true
                    if (closeDeadline == Long.MAX_VALUE) closeDeadline = nowMs() + grace
                }
                return@synchronized activeOut
            }
            if (!closeSent && dataOut.isNotEmpty()) {
                val next = dataOut.removeFirst()
                next.started = true
                activeOut = next
                return@synchronized activeOut
            }
            null
        }

        fun pumpOutbound() {
            while (true) {
                io.flushNetOut()
                if (io.netOut.position() > 0) return
                val cur = activeOut
                if (cur != null && cur.offset >= cur.bytes.size) {
                    synchronized(lock) {
                        activeOut = null
                        if (cur.call != null) {
                            dataOutBytes -= cur.bytes.size
                            cur.call.done(Unit)
                        }
                    }
                }
                val next = pickNextOutbound() ?: return
                val src = ByteBuffer.wrap(next.bytes, next.offset, next.bytes.size - next.offset)
                io.wrapStep(src)
                next.offset = src.position()
                io.flushNetOut()
                if (io.netOut.position() > 0) return
                if (next.offset >= next.bytes.size) {
                    synchronized(lock) {
                        activeOut = null
                        if (next.call != null) {
                            dataOutBytes -= next.bytes.size
                            next.call.done(Unit)
                        }
                    }
                }
            }
        }

        // First drain any WebSocket bytes pipelined right after HTTP 101.
        drainAppIn()

        while (true) {
            if (cancelled) {
                if (!closeSent) {
                    FrameEncoder.encodeClose(1000, "")?.let {
                        runCatching {
                            io.wrapStep(ByteBuffer.wrap(it))
                            io.flushNetOut()
                        }
                    }
                }
                finishAll(Error.Offline)
                return
            }

            pumpOutbound()

            if (peerClosed) {
                if (io.netOut.position() == 0 && activeOut == null && synchronized(lock) { controlOut.isEmpty() }) {
                    finishAll(endReason ?: Error.Failed("The connection broke off"))
                    return
                }
            }

            val paused = shouldPauseRead()
            if (wasPaused && !paused) {
                // Slow reader resumed: reset silence clock and drain any buffered bytes immediately.
                lastActivity = nowMs()
            }
            wasPaused = paused

            if (!paused && !peerClosed) {
                if (io.appIn.position() > 0) {
                    drainAppIn()
                    continue
                }
                if (io.netIn.position() > 0) {
                    val unwrapped = io.unwrapBuffered()
                    if (unwrapped < 0) {
                        finishAll(endReason ?: if (closeSent) Error.Offline else Error.Failed("The connection broke off"))
                        return
                    }
                    if (io.appIn.position() > 0) {
                        drainAppIn()
                        continue
                    }
                }
            }

            val now = nowMs()
            if (closeSent && now >= closeDeadline) {
                finishAll(endReason ?: Error.Offline)
                return
            }
            if (!closeSent && !paused && pingMs > 0L && now >= nextPingAt) {
                synchronized(lock) {
                    if (controlOut.none { it.isPing }) {
                        controlOut.addLast(Outbound(FrameEncoder.encodeControl(OP_PING, ByteArray(0)), null, isPing = true))
                    }
                }
                nextPingAt = now + pingMs
                continue
            }
            if (!closeSent && !paused && now - lastActivity >= quietMs) {
                FrameEncoder.encodeClose(1001, "")?.let { // fixed: WebSocket close codes
                    runCatching {
                        io.wrapStep(ByteBuffer.wrap(it))
                        io.flushNetOut()
                    }
                }
                finishAll(Error.TimedOut)
                return
            }

            val hasMoreOut = io.netOut.position() > 0 || synchronized(lock) {
                activeOut != null || controlOut.isNotEmpty() || (!closeSent && dataOut.isNotEmpty())
            }
            var ops = 0
            if (hasMoreOut) ops = ops or SelectionKey.OP_WRITE
            if (!paused && !peerClosed) ops = ops or SelectionKey.OP_READ
            io.key.interestOps(ops)

            var nextDeadline = Long.MAX_VALUE
            if (closeSent) nextDeadline = minOf(nextDeadline, closeDeadline)
            if (!closeSent && !paused && pingMs > 0L) nextDeadline = minOf(nextDeadline, nextPingAt)
            if (!closeSent && !paused) nextDeadline = minOf(nextDeadline, lastActivity + quietMs)
            val waitMs = if (nextDeadline == Long.MAX_VALUE) 0L else maxOf(1L, nextDeadline - nowMs())

            io.selector.select(waitMs)
            io.selector.selectedKeys().clear()

            if (!paused && !peerClosed && io.key.isValid && io.key.isReadable) {
                val read = io.readAndUnwrapOnce()
                if (read < 0) {
                    finishAll(endReason ?: if (closeSent) Error.Offline else Error.Failed("The connection broke off"))
                    return
                }
                drainAppIn()
            }
        }
    }
}

/** Minimal non-blocking `SSLEngine` wrapper over one `SocketChannel`. */
private class TlsIo(
    val channel: SocketChannel,
    val selector: Selector,
    val key: SelectionKey,
    val engine: SSLEngine,
    var netIn: ByteBuffer,
    var netOut: ByteBuffer,
    var appIn: ByteBuffer,
) {
    private val empty = ByteBuffer.allocate(0)

    fun handshake(deadline: Long, isCancelled: () -> Boolean) {
        engine.beginHandshake()
        while (true) {
            if (isCancelled()) throw Broken(Error.Offline)
            val left = deadline - nowMs()
            if (left <= 0L) throw Broken(Error.TimedOut)
            when (engine.handshakeStatus) {
                SSLEngineResult.HandshakeStatus.FINISHED,
                SSLEngineResult.HandshakeStatus.NOT_HANDSHAKING -> {
                    flushBlocking(deadline, isCancelled)
                    return
                }
                SSLEngineResult.HandshakeStatus.NEED_TASK -> runTasks()
                SSLEngineResult.HandshakeStatus.NEED_WRAP -> {
                    wrapStep(empty)
                    flushBlocking(deadline, isCancelled)
                }
                SSLEngineResult.HandshakeStatus.NEED_UNWRAP -> {
                    if (!unwrapHandshake(deadline, isCancelled)) {
                        throw SSLException("TLS closed during handshake")
                    }
                }
                else -> return
            }
        }
    }

    fun writeBlocking(bytes: ByteArray, deadline: Long, isCancelled: () -> Boolean) {
        val src = ByteBuffer.wrap(bytes)
        while (src.hasRemaining() || netOut.position() > 0) {
            if (isCancelled()) throw Broken(Error.Offline)
            val left = deadline - nowMs()
            if (left <= 0L) throw Broken(Error.TimedOut)
            if (src.hasRemaining()) wrapStep(src)
            flushNetOut()
            if (netOut.position() > 0) {
                key.interestOps(SelectionKey.OP_WRITE)
                selector.select(left)
                selector.selectedKeys().clear()
            }
        }
        key.interestOps(0)
    }

    fun readMore(deadline: Long, isCancelled: () -> Boolean): Boolean {
        while (appIn.position() == 0) {
            if (isCancelled()) throw Broken(Error.Offline)
            val left = deadline - nowMs()
            if (left <= 0L) throw Broken(Error.TimedOut)
            val u = unwrapBuffered()
            if (u < 0) return false
            if (appIn.position() > 0) return true
            key.interestOps(SelectionKey.OP_READ)
            selector.select(left)
            selector.selectedKeys().clear()
            val n = channel.read(netIn)
            if (n < 0) return false
            if (n > 0 && unwrapBuffered() < 0) return false
        }
        return true
    }

    fun wrapStep(src: ByteBuffer) {
        while (true) {
            val res = engine.wrap(src, netOut)
            when (res.status) {
                SSLEngineResult.Status.OK -> {
                    if (res.handshakeStatus == SSLEngineResult.HandshakeStatus.NEED_TASK) runTasks()
                    return
                }
                SSLEngineResult.Status.BUFFER_OVERFLOW -> netOut = grow(netOut, engine.session.packetBufferSize)
                SSLEngineResult.Status.CLOSED -> throw IOException("TLS closed")
                SSLEngineResult.Status.BUFFER_UNDERFLOW -> return
            }
        }
    }

    fun flushNetOut() {
        if (netOut.position() == 0) return
        netOut.flip()
        channel.write(netOut)
        netOut.compact()
    }

    private fun flushBlocking(deadline: Long, isCancelled: () -> Boolean) {
        while (netOut.position() > 0) {
            if (isCancelled()) throw Broken(Error.Offline)
            val left = deadline - nowMs()
            if (left <= 0L) throw Broken(Error.TimedOut)
            flushNetOut()
            if (netOut.position() > 0) {
                key.interestOps(SelectionKey.OP_WRITE)
                selector.select(left)
                selector.selectedKeys().clear()
            }
        }
    }

    /** Reads encrypted bytes from channel once and unwraps all complete records into [appIn]. Returns -1 on EOF/TLS close. */
    fun readAndUnwrapOnce(): Int {
        if (!netIn.hasRemaining()) netIn = grow(netIn, maxOf(netIn.capacity() * 2, engine.session.packetBufferSize))
        val n = channel.read(netIn)
        if (n < 0) {
            val u = unwrapBuffered()
            return if (appIn.position() > 0 && u >= 0) appIn.position() else -1
        }
        return unwrapBuffered()
    }

    /** Unwraps already-buffered encrypted bytes from [netIn] into [appIn], stopping once plaintext is ready so backpressure stays tight. Returns -1 on TLS close. */
    fun unwrapBuffered(): Int {
        while (netIn.position() > 0 && appIn.position() == 0) {
            netIn.flip()
            val res = engine.unwrap(netIn, appIn)
            netIn.compact()
            when (res.status) {
                SSLEngineResult.Status.OK -> {
                    if (res.handshakeStatus == SSLEngineResult.HandshakeStatus.NEED_TASK) runTasks()
                    if (res.handshakeStatus == SSLEngineResult.HandshakeStatus.NEED_WRAP) {
                        wrapStep(empty)
                        flushNetOut()
                    }
                }
                SSLEngineResult.Status.BUFFER_OVERFLOW -> appIn = grow(appIn, engine.session.applicationBufferSize)
                SSLEngineResult.Status.BUFFER_UNDERFLOW -> {
                    if (netIn.capacity() < engine.session.packetBufferSize) {
                        netIn = grow(netIn, engine.session.packetBufferSize)
                    }
                    return appIn.position()
                }
                SSLEngineResult.Status.CLOSED -> return if (appIn.position() > 0) appIn.position() else -1
            }
        }
        return appIn.position()
    }

    private fun unwrapHandshake(deadline: Long, isCancelled: () -> Boolean): Boolean {
        while (true) {
            netIn.flip()
            val res = engine.unwrap(netIn, appIn)
            netIn.compact()
            when (res.status) {
                SSLEngineResult.Status.OK -> {
                    if (res.handshakeStatus == SSLEngineResult.HandshakeStatus.NEED_TASK) runTasks()
                    return true
                }
                SSLEngineResult.Status.BUFFER_OVERFLOW -> appIn = grow(appIn, engine.session.applicationBufferSize)
                SSLEngineResult.Status.BUFFER_UNDERFLOW -> {
                    if (netIn.capacity() < engine.session.packetBufferSize) {
                        netIn = grow(netIn, engine.session.packetBufferSize)
                    }
                    if (isCancelled()) throw Broken(Error.Offline)
                    val left = deadline - nowMs()
                    if (left <= 0L) throw Broken(Error.TimedOut)
                    key.interestOps(SelectionKey.OP_READ)
                    selector.select(left)
                    selector.selectedKeys().clear()
                    val n = channel.read(netIn)
                    if (n < 0) return false
                }
                SSLEngineResult.Status.CLOSED -> return false
            }
        }
    }

    private fun runTasks() {
        while (true) {
            val task = engine.delegatedTask ?: break
            task.run()
        }
    }

    private fun grow(buf: ByteBuffer, minSize: Int): ByteBuffer {
        val next = ByteBuffer.allocate(maxOf(buf.capacity() * 2, minSize))
        buf.flip()
        next.put(buf)
        return next
    }
}

private fun isIpLiteral(host: String): Boolean =
    ':' in host || host.split('.').let { parts ->
        parts.size == 4 && parts.all { p -> p.isNotEmpty() && p.all { it in '0'..'9' } && (p.toIntOrNull() ?: -1) in 0..255 } // fixed: IPv4 octets
    }

private fun nowMs(): Long = System.nanoTime() / 1_000_000L
