package drip.test

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.BufferedInputStream
import java.io.InputStream
import java.io.OutputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.URL
import java.net.URLConnection
import java.net.URLStreamHandler
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.util.concurrent.CopyOnWriteArrayList
import javax.net.ssl.HttpsURLConnection
import javax.net.ssl.KeyManagerFactory
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLSocketFactory
import javax.net.ssl.TrustManagerFactory
import javax.security.auth.x500.X500Principal

internal class Asked(val method: String, val path: String, val body: String, val cookies: String, val headers: Map<String, String> = emptyMap())

/** What the server sends. With [cut] it sends less than it said, and hangs up. [more] goes on sending for as long as it runs. */
internal class Reply(val status: Int, val body: ByteArray = ByteArray(0), val headers: List<String> = emptyList(), val cut: Boolean = false, val more: ((OutputStream) -> Unit)? = null)

/**
 * A web server on this phone. While the tests run, every address with `https` leads here, whatever its host, so no test can ask a real server.
 * Its key is made on the emulator, and only these tests trust it.
 */
internal object Web {
    val asked = CopyOnWriteArrayList<String>()

    /** What it answers. A test sets it before it asks. */
    @Volatile
    var answer: (Asked) -> Reply = { Reply(404) }

    /** Optional streaming handler called right after headers, before buffering the body. Return true if handled. */
    @Volatile
    var raw: ((method: String, path: String, headers: Map<String, String>, body: InputStream, out: OutputStream, socket: Socket) -> Boolean)? = null

    /** For a server that can't be reached. */
    @Volatile
    var online = true

    /** Connections that the other side has given up. */
    val left = CopyOnWriteArrayList<String>()

    fun begin() {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        if (!store.containsAlias("web")) {
            val what = KeyProperties.PURPOSE_SIGN or KeyProperties.PURPOSE_VERIFY
            val key = KeyGenParameterSpec.Builder("web", what).setCertificateSubject(X500Principal("CN=localhost"))
                .setDigests(KeyProperties.DIGEST_NONE, KeyProperties.DIGEST_SHA256).build()
            KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, "AndroidKeyStore").run {
                initialize(key)
                generateKeyPair()
            }
        }
        val trusted = KeyStore.getInstance(KeyStore.getDefaultType()).apply {
            load(null)
            setCertificateEntry("web", store.getCertificate("web"))
        }
        val keys = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm()).apply { init(store, null) }
        val trust = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm()).apply { init(trusted) }
        val context = SSLContext.getInstance("TLS").apply { init(keys.keyManagers, trust.trustManagers, null) }
        val server = context.serverSocketFactory.createServerSocket(0).apply { receiveBufferSize = SOCKET_BUFFER }
        val nobody = ServerSocket(0).run { localPort.also { close() } }
        HttpsURLConnection.setDefaultSSLSocketFactory(SmallBuffers(context.socketFactory))
        // The certificate has no list of hosts. `wrong.` stands for a server with the certificate of another one.
        HttpsURLConnection.setDefaultHostnameVerifier { host, _ -> host == "localhost" }

        val plain = URL("https://localhost/")
        URL.setURLStreamHandlerFactory { kind ->
            if (kind != "https") null else object : URLStreamHandler() {
                // As Android's own. Without it an address has no port, and no plugin follows a server to itself.
                override fun getDefaultPort() = 443

                override fun openConnection(url: URL): URLConnection {
                    val host = if (url.host.startsWith("wrong.")) "127.0.0.1" else "localhost"
                    return URL(plain, "https://$host:${if (online) server.localPort else nobody}${url.file}").openConnection()
                }
            }
        }
        thread { while (true) server.accept().let { thread { serve(it) } } }
    }

    private fun thread(run: () -> Unit) = Thread(run, "web").apply { isDaemon = true }.start()

    private fun serve(socket: Socket): Unit = try {
        socket.sendBufferSize = SOCKET_BUFFER
        socket.use {
            val from = BufferedInputStream(it.getInputStream())
            val (method, path) = from.line().split(" ")
            var length = 0
            var cookies = ""
            val headers = HashMap<String, String>()
            while (true) {
                val header = from.line().ifEmpty { break }
                headers[header.substringBefore(':').lowercase()] = header.substringAfter(':').trim()
                if (header.startsWith("content-length:", true)) length = header.substringAfter(':').trim().toIntOrNull() ?: 0
                if (header.startsWith("cookie:", true)) cookies = header.substringAfter(':').trim()
            }
            val streamHandler = raw
            if (streamHandler != null && streamHandler(method, path, headers, from, it.getOutputStream(), it)) {
                return
            }
            val body = String(ByteArray(length) { from.read().toByte() })
            asked += "$method $path $body".trim()
            val reply = answer(Asked(method, path, body, cookies, headers))
            val size = if (reply.more == null) listOf("Content-Length: ${reply.body.size}") else emptyList()
            val head = listOf("HTTP/1.1 ${reply.status} It", "Connection: close") + size + reply.headers
            val sent = runCatching {
                it.getOutputStream().run {
                    write((head.joinToString("\r\n") + "\r\n\r\n").toByteArray())
                    write(reply.body, 0, if (reply.cut) reply.body.size / 2 else reply.body.size)
                    flush()
                    reply.more?.invoke(this)
                }
            }
            if (path.startsWith("/slow")) {
                // Ends when the other side hangs up, in one way or another. It may have done so before the answer was written.
                if (sent.isSuccess) runCatching { from.read() }.let {}
                left += path
            }
            Unit
        }
    } catch (_: java.io.IOException) {
        // Whoever asked is gone, or didn't trust this server.
    }

    private fun InputStream.line(): String {
        val line = StringBuilder()
        while (true) {
            val byte = read()
            if (byte < 0) throw java.io.EOFException()
            if (byte == '\n'.code) return line.toString().trimEnd('\r')
            line.append(byte.toChar())
        }
    }

    /** Caps loopback TCP buffers so kernel autotuning (`tcp_rmem` up to 16 MB) can't hide client backpressure. */
    private const val SOCKET_BUFFER = 64 * 1024

    private class SmallBuffers(private val inner: SSLSocketFactory) : SSLSocketFactory() {
        private fun Socket.cap(): Socket = apply {
            receiveBufferSize = SOCKET_BUFFER
            sendBufferSize = SOCKET_BUFFER
        }

        override fun getDefaultCipherSuites(): Array<String> = inner.defaultCipherSuites
        override fun getSupportedCipherSuites(): Array<String> = inner.supportedCipherSuites
        override fun createSocket(): Socket = inner.createSocket().cap()
        override fun createSocket(s: Socket, host: String, port: Int, autoClose: Boolean): Socket =
            inner.createSocket(s, host, port, autoClose).cap()
        override fun createSocket(host: String, port: Int): Socket = inner.createSocket(host, port).cap()
        override fun createSocket(host: String, port: Int, localHost: InetAddress, localPort: Int): Socket =
            inner.createSocket(host, port, localHost, localPort).cap()
        override fun createSocket(host: InetAddress, port: Int): Socket = inner.createSocket(host, port).cap()
        override fun createSocket(address: InetAddress, port: Int, localAddress: InetAddress, localPort: Int): Socket =
            inner.createSocket(address, port, localAddress, localPort).cap()
    }
}
