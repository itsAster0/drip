package drip.engine

import java.net.InetAddress
import java.net.ServerSocket
import java.net.URL
import java.security.MessageDigest
import java.util.Base64
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/** Run on the JVM with Watch.kt. No Android SDK or live server needed. */
fun main() {
    ServerSocket(0, 4, InetAddress.getByName("127.0.0.1")).use { server ->
        server.soTimeout = 8_000
        val changes = LinkedBlockingQueue<Unit>()
        val watch = Watch(URL("http://127.0.0.1:${server.localPort}/root/in.example/watch")) { changes.add(Unit) }
        fun connect(vararg revisions: Long) = server.accept().apply {
            soTimeout = 5_000
            val input = getInputStream().bufferedReader()
            check(input.readLine() == "GET /root/in.example/watch HTTP/1.1")
            val key = generateSequence { input.readLine() }.takeWhile { it.isNotEmpty() }
                .single { it.startsWith("Sec-WebSocket-Key: ") }.substringAfter(": ")
            val raw = (key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").toByteArray()
            val accept = Base64.getEncoder().encodeToString(MessageDigest.getInstance("SHA-1").digest(raw))
            val out = java.io.DataOutputStream(getOutputStream())
            out.writeBytes("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: $accept\r\n\r\n")
            for (revision in revisions) {
                out.writeShort(0x8208)
                out.writeLong(revision)
            }
        }
        fun expect() = check(changes.poll(5, TimeUnit.SECONDS) != null)
        watch.start()
        watch.start()
        connect(1, 1, 2).use {
            expect()
            expect()
        }
        // Reconnect, skip the duplicate and catch up with the change made offline.
        connect(2, 3).use {
            expect()
            check(changes.poll(1500, TimeUnit.MILLISECONDS) == null)
            watch.stop()
            check(it.getInputStream().read() == -1)
        }
        watch.start()
        connect(4).use { expect() }
        watch.stop()
    }
}
