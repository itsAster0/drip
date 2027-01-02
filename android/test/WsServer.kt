package drip.test

import java.io.BufferedInputStream
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.EOFException
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.math.BigInteger
import java.net.InetSocketAddress
import java.net.Socket
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.MessageDigest
import java.security.PrivateKey
import java.security.Signature
import java.security.cert.CertificateException
import java.security.cert.CertificateFactory
import java.security.cert.X509Certificate
import java.security.spec.ECGenParameterSpec
import java.util.Base64
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import java.util.zip.Deflater
import java.util.zip.Inflater
import javax.net.ssl.HostnameVerifier
import javax.net.ssl.KeyManagerFactory
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLEngine
import javax.net.ssl.SSLServerSocket
import javax.net.ssl.SSLSocket
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.X509ExtendedTrustManager
import javax.net.ssl.X509TrustManager
import plugin.sockets_android.TlsConfig

internal class WsRequest(
    val path: String,
    val headers: Map<String, String>,
    val key: String,
    val input: InputStream,
    val output: OutputStream,
    val socket: SSLSocket,
)

/**
 * Local TLS WebSocket server exclusively for Android emulator tests.
 * Uses a real X.509 v3 certificate with SAN entries (`chat.example.com`, `a.example.com`) so
 * `SSLEngine` `endpointIdentificationAlgorithm = "HTTPS"` and SNI run for real, while
 * `wrong.example.com` fails certificate hostname verification during the TLS handshake.
 */
internal class WsServer(private val handler: (WsRequest) -> Unit) : AutoCloseable {
    val requests = CopyOnWriteArrayList<String>()
    val accepted = AtomicInteger(0)
    private val context: SSLContext
    private val server: SSLServerSocket
    val port: Int
    @Volatile
    private var running = true

    init {
        val (cert, privateKey) = generateCert(listOf("chat.example.com", "a.example.com"))
        val pass = "test".toCharArray()
        val store = KeyStore.getInstance(KeyStore.getDefaultType()).apply {
            load(null, pass)
            setKeyEntry("ws", privateKey, pass, arrayOf(cert))
        }
        val trusted = KeyStore.getInstance(KeyStore.getDefaultType()).apply {
            load(null)
            setCertificateEntry("ws", cert)
        }
        val kmf = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm()).apply { init(store, pass) }
        val tmf = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm()).apply { init(trusted) }
        val baseTm = tmf.trustManagers.filterIsInstance<X509TrustManager>().first()
        // `Web.begin()` overrides the global default HostnameVerifier to accept only `"localhost"`.
        // Verify the real X.509 chain via `baseTm` and check SAN hostnames directly when `HTTPS` identification is enabled.
        val trust = object : X509ExtendedTrustManager() {
            override fun checkClientTrusted(chain: Array<X509Certificate>, authType: String) = baseTm.checkClientTrusted(chain, authType)
            override fun checkServerTrusted(chain: Array<X509Certificate>, authType: String) = baseTm.checkServerTrusted(chain, authType)
            override fun checkClientTrusted(chain: Array<X509Certificate>, authType: String, socket: Socket) = baseTm.checkClientTrusted(chain, authType)
            override fun checkServerTrusted(chain: Array<X509Certificate>, authType: String, socket: Socket) = baseTm.checkServerTrusted(chain, authType)
            override fun checkClientTrusted(chain: Array<X509Certificate>, authType: String, engine: SSLEngine) = baseTm.checkClientTrusted(chain, authType)
            override fun checkServerTrusted(chain: Array<X509Certificate>, authType: String, engine: SSLEngine) {
                baseTm.checkServerTrusted(chain, authType)
                if (engine.sslParameters.endpointIdentificationAlgorithm.equals("HTTPS", ignoreCase = true)) {
                    val host = engine.peerHost?.lowercase()
                    val sans = chain.firstOrNull()?.subjectAlternativeNames?.mapNotNull { it.getOrNull(1) as? String }.orEmpty()
                    if (host == null || host !in sans) throw CertificateException("Hostname $host does not match SAN $sans")
                }
            }
            override fun getAcceptedIssuers(): Array<X509Certificate> = baseTm.acceptedIssuers
        }
        context = SSLContext.getInstance("TLS").apply { init(kmf.keyManagers, arrayOf(trust), null) }
        server = (context.serverSocketFactory.createServerSocket(0) as SSLServerSocket).apply {
            receiveBufferSize = SOCKET_BUFFER
        }
        port = server.localPort
        Thread({
            while (running) {
                val client = try {
                    server.accept() as SSLSocket
                } catch (_: IOException) {
                    break
                }
                Thread({ serve(client) }, "ws-test-client").apply { isDaemon = true }.start()
            }
        }, "ws-test-accept").apply { isDaemon = true }.start()
    }

    fun tlsConfig(offline: Boolean = false): TlsConfig {
        val targetPort = if (offline) closedPort() else port
        return TlsConfig(
            context = { context },
            verifier = {
                HostnameVerifier { host, session ->
                    val peer = session.peerCertificates.firstOrNull() as? X509Certificate ?: return@HostnameVerifier false
                    val sans = peer.subjectAlternativeNames?.mapNotNull { it.getOrNull(1) as? String }.orEmpty()
                    host.lowercase() in sans
                }
            },
            resolve = { _, _ -> listOf(InetSocketAddress("127.0.0.1", targetPort)) },
            useProxy = false,
            socketBuffer = SOCKET_BUFFER,
        )
    }

    override fun close() {
        running = false
        runCatching { server.close() }.let {}
    }

    private fun serve(socket: SSLSocket) {
        try {
            socket.sendBufferSize = SOCKET_BUFFER
            socket.receiveBufferSize = SOCKET_BUFFER
            socket.use {
                val input = BufferedInputStream(it.inputStream)
                val firstLine = readLine(input)
                val parts = firstLine.split(' ')
                if (parts.size < 2) return
                val path = parts[1]
                val headers = LinkedHashMap<String, String>()
                while (true) {
                    val line = readLine(input)
                    if (line.isEmpty()) break
                    val colon = line.indexOf(':')
                    if (colon > 0) {
                        headers[line.substring(0, colon).trim().lowercase()] = line.substring(colon + 1).trim()
                    }
                }
                requests += "${parts[0]} $path"
                accepted.incrementAndGet()
                val key = headers["sec-websocket-key"] ?: ""
                handler(WsRequest(path, headers, key, input, it.outputStream, it))
            }
        } catch (_: IOException) {
            // Peer closed or rejected TLS handshake.
        }
    }

    companion object {
        private const val SOCKET_BUFFER = 64 * 1024
        private const val WS_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"

        fun acceptFor(key: String): String = Base64.getEncoder().encodeToString(
            MessageDigest.getInstance("SHA-1").digest((key + WS_GUID).toByteArray(Charsets.US_ASCII))
        )

        fun sendUpgrade(out: OutputStream, key: String, extraHeaders: List<String> = emptyList(), acceptOverride: String? = null) {
            val accept = acceptOverride ?: acceptFor(key)
            val lines = buildList {
                add("HTTP/1.1 101 Switching Protocols")
                add("Upgrade: websocket")
                add("Connection: Upgrade")
                add("Sec-WebSocket-Accept: $accept")
                addAll(extraHeaders)
            }
            out.write((lines.joinToString("\r\n") + "\r\n\r\n").toByteArray(Charsets.US_ASCII))
            out.flush()
        }

        fun sendServerFrame(out: OutputStream, opcode: Int, payload: ByteArray, fin: Boolean = true, rsv: Int = 0, masked: Boolean = false) {
            val b0 = (if (fin) 0x80 else 0) or (rsv shl 4) or (opcode and 0x0F)
            val maskBit = if (masked) 0x80 else 0
            val header = ByteArrayOutputStream()
            header.write(b0)
            when {
                payload.size <= 125 -> header.write(maskBit or payload.size)
                payload.size <= 65535 -> {
                    header.write(maskBit or 126)
                    header.write((payload.size ushr 8) and 0xFF)
                    header.write(payload.size and 0xFF)
                }
                else -> {
                    header.write(maskBit or 127)
                    val len = payload.size.toLong()
                    for (i in 0 until 8) header.write(((len ushr (56 - i * 8)) and 0xFFL).toInt())
                }
            }
            if (masked) {
                val mask = byteArrayOf(1, 2, 3, 4)
                header.write(mask)
                val body = ByteArray(payload.size) { i -> (payload[i].toInt() xor mask[i and 3].toInt()).toByte() }
                out.write(header.toByteArray())
                out.write(body)
            } else {
                out.write(header.toByteArray())
                out.write(payload)
            }
            out.flush()
        }

        fun sendServerClose(out: OutputStream, code: Int? = 1000, reason: String = "") {
            val payload = if (code == null) ByteArray(0) else {
                val r = reason.toByteArray(Charsets.UTF_8)
                byteArrayOf(((code ushr 8) and 0xFF).toByte(), (code and 0xFF).toByte()) + r
            }
            sendServerFrame(out, 0x8, payload)
        }

        data class ClientFrame(val fin: Boolean, val opcode: Int, val masked: Boolean, val payload: ByteArray, val rsv: Int = 0)

        fun deflatePayload(payload: ByteArray, deflater: Deflater? = null): ByteArray {
            val own = deflater == null
            val d = deflater ?: Deflater(Deflater.DEFAULT_COMPRESSION, true)
            try {
                d.setInput(payload)
                val out = ByteArrayOutputStream()
                val buf = ByteArray(8192)
                while (true) {
                    val n = d.deflate(buf, 0, buf.size, Deflater.SYNC_FLUSH)
                    if (n > 0) out.write(buf, 0, n)
                    if (n == 0 || (n < buf.size && d.needsInput())) break
                }
                val raw = out.toByteArray()
                return raw.copyOf(raw.size - 4)
            } finally {
                if (own) d.end()
            }
        }

        fun inflatePayload(payload: ByteArray): ByteArray {
            val inf = Inflater(true)
            try {
                val withTail = payload + byteArrayOf(0x00, 0x00, 0xFF.toByte(), 0xFF.toByte())
                inf.setInput(withTail)
                val out = ByteArrayOutputStream()
                val buf = ByteArray(8192)
                while (!inf.needsInput() && !inf.finished()) {
                    val n = inf.inflate(buf)
                    if (n > 0) out.write(buf, 0, n) else break
                }
                return out.toByteArray()
            } finally {
                inf.end()
            }
        }

        fun readClientFrame(input: InputStream): ClientFrame? {
            val b0 = input.read()
            if (b0 < 0) return null
            val b1 = input.read()
            if (b1 < 0) throw EOFException()
            val fin = (b0 and 0x80) != 0
            val rsv = (b0 and 0x70) ushr 4
            val opcode = b0 and 0x0F
            val masked = (b1 and 0x80) != 0
            val len7 = b1 and 0x7F
            val len = when (len7) {
                126 -> {
                    val hi = input.read(); val lo = input.read()
                    if (hi < 0 || lo < 0) throw EOFException()
                    ((hi and 0xFF) shl 8) or (lo and 0xFF)
                }
                127 -> {
                    var v = 0L
                    repeat(8) {
                        val b = input.read()
                        if (b < 0) throw EOFException()
                        v = (v shl 8) or (b.toLong() and 0xFF)
                    }
                    v.toInt()
                }
                else -> len7
            }
            val mask = if (masked) readFully(input, 4) else null
            val payload = readFully(input, len)
            if (mask != null) {
                for (i in payload.indices) payload[i] = (payload[i].toInt() xor mask[i and 3].toInt()).toByte()
            }
            return ClientFrame(fin, opcode, masked, payload, rsv)
        }

        private fun readFully(input: InputStream, n: Int): ByteArray {
            val buf = ByteArray(n)
            var off = 0
            while (off < n) {
                val got = input.read(buf, off, n - off)
                if (got < 0) throw EOFException()
                off += got
            }
            return buf
        }

        private fun readLine(input: InputStream): String {
            val sb = StringBuilder()
            while (true) {
                val b = input.read()
                if (b < 0) throw EOFException()
                if (b == '\n'.code) return sb.toString().trimEnd('\r')
                sb.append(b.toChar())
            }
        }

        private fun closedPort(): Int = java.net.ServerSocket(0).use { it.localPort }
    }
}

/** Builds a minimal self-signed X.509 v3 EC P-256 certificate with `SubjectAlternativeName` DNS entries using only `java.security`. */
private fun generateCert(dnsNames: List<String>): Pair<X509Certificate, PrivateKey> {
    val pair = KeyPairGenerator.getInstance("EC").apply {
        initialize(ECGenParameterSpec("secp256r1"))
    }.generateKeyPair()

    // AlgorithmIdentifier for ecdsa-with-SHA256 (1.2.840.10045.4.3.2)
    val sigAlg = derSeq(derOid(intArrayOf(1, 2, 840, 10045, 4, 3, 2)))
    // CN=<first dnsName>
    val cn = derSet(derSeq(derOid(intArrayOf(2, 5, 4, 3)), derUtf8(dnsNames.first())))
    val name = derSeq(cn)
    // Validity: 2020-01-01 to 2040-01-01
    val validity = derSeq(derUtcTime("200101000000Z"), derUtcTime("400101000000Z"))
    // SubjectAltName extension (2.5.29.17) containing dNSName [2] entries
    val sanEntries = ByteArrayOutputStream()
    for (host in dnsNames) {
        val bytes = host.toByteArray(Charsets.US_ASCII)
        sanEntries.write(derTag(0x82, bytes))
    }
    val sanExt = derSeq(
        derOid(intArrayOf(2, 5, 29, 17)),
        derOctet(derSeq(sanEntries.toByteArray())),
    )
    val extensions = derTag(0xA3, derSeq(sanExt))

    val tbs = derSeq(
        derTag(0xA0, derInt(BigInteger.valueOf(2))), // v3
        derInt(BigInteger.valueOf(1)), // serial
        sigAlg,
        name, // issuer
        validity,
        name, // subject
        pair.public.encoded, // SubjectPublicKeyInfo (already DER SEQUENCE)
        extensions,
    )
    val sig = Signature.getInstance("SHA256withECDSA").run {
        initSign(pair.private)
        update(tbs)
        sign()
    }
    val certDer = derSeq(tbs, sigAlg, derBitString(sig))
    val cert = CertificateFactory.getInstance("X.509")
        .generateCertificate(ByteArrayInputStream(certDer)) as X509Certificate
    return cert to pair.private
}

private fun derTag(tag: Int, body: ByteArray): ByteArray {
    val out = ByteArrayOutputStream()
    out.write(tag)
    val len = body.size
    when {
        len < 128 -> out.write(len)
        len < 256 -> { out.write(0x81); out.write(len) }
        else -> { out.write(0x82); out.write((len ushr 8) and 0xFF); out.write(len and 0xFF) }
    }
    out.write(body)
    return out.toByteArray()
}

private fun derSeq(vararg parts: ByteArray): ByteArray {
    val out = ByteArrayOutputStream()
    for (p in parts) out.write(p)
    return derTag(0x30, out.toByteArray())
}

private fun derSet(vararg parts: ByteArray): ByteArray {
    val out = ByteArrayOutputStream()
    for (p in parts) out.write(p)
    return derTag(0x31, out.toByteArray())
}

private fun derInt(n: BigInteger): ByteArray = derTag(0x02, n.toByteArray())
private fun derOctet(bytes: ByteArray): ByteArray = derTag(0x04, bytes)
private fun derBitString(bytes: ByteArray): ByteArray = derTag(0x03, byteArrayOf(0) + bytes)
private fun derUtf8(s: String): ByteArray = derTag(0x0C, s.toByteArray(Charsets.UTF_8))
private fun derUtcTime(s: String): ByteArray = derTag(0x17, s.toByteArray(Charsets.US_ASCII))

private fun derOid(nodes: IntArray): ByteArray {
    val out = ByteArrayOutputStream()
    out.write(nodes[0] * 40 + nodes[1])
    for (i in 2 until nodes.size) {
        var v = nodes[i]
        val stack = IntArray(5)
        var n = 0
        stack[n++] = v and 0x7F
        v = v ushr 7
        while (v > 0) {
            stack[n++] = (v and 0x7F) or 0x80
            v = v ushr 7
        }
        for (j in n - 1 downTo 0) out.write(stack[j])
    }
    return derTag(0x06, out.toByteArray())
}
