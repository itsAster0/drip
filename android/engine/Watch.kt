package drip.engine

import java.io.DataInputStream
import java.io.IOException
import java.net.InetSocketAddress
import java.net.Socket
import java.net.URI
import java.net.URL
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64
import javax.net.ssl.SSLSocket
import javax.net.ssl.SSLSocketFactory
import kotlin.random.Random

/** A foreground subscription. Only revision numbers cross it. HTTP still owns every download. */
internal class Watch(private val url: URL, private val changed: () -> Unit) {
    private var worker: Thread? = null
    private var connection: Socket? = null
    @Volatile private var revision: Long? = null

    @Synchronized
    fun start() {
        if (worker != null) return
        worker = Thread(::listen, "release-watch").apply { isDaemon = true }
        worker!!.start()
    }

    @Synchronized
    fun stop() {
        worker?.interrupt()
        worker = null
        try { connection?.close() } catch (_: IOException) {}
        connection = null
    }

    @Synchronized
    private fun current() = worker === Thread.currentThread()

    private fun listen() {
        var delay = 1_000L
        try {
            while (current()) {
                try {
                    Socket().use { raw ->
                        synchronized(this) {
                            if (!current()) return
                            connection = raw
                        }
                        val port = url.port.takeIf { it >= 0 } ?: url.defaultPort
                        raw.connect(InetSocketAddress(url.host, port), 10_000)
                        raw.soTimeout = 10_000
                        val socket = if (url.protocol == "https") {
                            val factory = SSLSocketFactory.getDefault() as SSLSocketFactory
                            (factory.createSocket(raw, url.host, port, true) as SSLSocket).apply {
                                soTimeout = 10_000
                                sslParameters = sslParameters.apply { endpointIdentificationAlgorithm = "HTTPS" }
                                startHandshake()
                            }
                        } else {
                            require(url.protocol == "http" && url.host == "127.0.0.1")
                            raw
                        }
                        socket.use {
                            frames(it) { n ->
                                if (!current()) throw InterruptedException()
                                delay = 1_000L
                                if (revision != n) {
                                    changed()
                                    if (!current()) throw InterruptedException()
                                    revision = n
                                    // A burst of edits must not create a burst of downloads.
                                    Thread.sleep(1_000)
                                }
                            }
                        }
                    }
                } catch (_: IOException) {
                    // Older servers and proxies may only speak HTTP. Ordinary checks continue.
                } catch (_: SecurityException) {
                    return
                } catch (_: IllegalArgumentException) {
                    return
                }
                Thread.sleep(delay + Random.nextLong(delay / 2))
                delay = (delay * 2).coerceAtMost(300_000L)
            }
        } catch (_: InterruptedException) {
            // Background or engine shutdown.
        }
    }

    private fun frames(socket: Socket, receive: (Long) -> Unit) {
        require(url.userInfo == null && url.query == null && url.ref == null)
        val target = URI.create(url.toExternalForm()).rawPath
        val random = SecureRandom()
        val key = Base64.getEncoder().encodeToString(ByteArray(16).also(random::nextBytes))
        val digest = MessageDigest.getInstance("SHA-1").digest((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").toByteArray())
        val accept = Base64.getEncoder().encodeToString(digest)
        val out = socket.getOutputStream()
        out.write(("GET $target HTTP/1.1\r\nHost: ${url.authority}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n" +
            "Sec-WebSocket-Key: $key\r\nSec-WebSocket-Version: 13\r\n\r\n").toByteArray())
        val input = DataInputStream(socket.getInputStream().buffered())
        val header = StringBuilder()
        while (!header.endsWith("\r\n\r\n")) {
            if (header.length >= 8192) throw IOException()
            header.append(input.readUnsignedByte().toChar())
        }
        val lines = header.toString().split("\r\n")
        fun value(name: String) = lines.singleOrNull { it.startsWith("$name:", true) }?.substringAfter(':')?.trim()
        if (lines.first().split(' ').take(2) != listOf("HTTP/1.1", "101") ||
            !value("Upgrade").equals("websocket", true) || value("Sec-WebSocket-Accept") != accept ||
            value("Connection")?.split(',')?.none { it.trim().equals("upgrade", true) } != false ||
            value("Sec-WebSocket-Extensions") != null || value("Sec-WebSocket-Protocol") != null) throw IOException()
        socket.soTimeout = 65_000
        while (true) {
            val op = input.readUnsignedByte()
            val size = input.readUnsignedByte()
            when {
                op == 0x82 && size == 8 -> receive(input.readLong())
                op in 0x88..0x8a && size <= 125 -> {
                    val payload = ByteArray(size).also { input.readFully(it) }
                    if (op == 0x8a) continue
                    val mask = ByteArray(4).also(random::nextBytes)
                    for (i in payload.indices) payload[i] = (payload[i].toInt() xor mask[i % 4].toInt()).toByte()
                    out.write(byteArrayOf((if (op == 0x88) 0x88 else 0x8a).toByte(), (128 + size).toByte()) + mask + payload)
                    if (op == 0x88) return
                }
                else -> throw IOException()
            }
        }
    }
}
