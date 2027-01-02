// fixed values: RFC 6455 frame format, close codes and RFC 7692 permessage-deflate
package plugin.sockets_android

import drip.plugin.Error
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.CharBuffer
import java.nio.charset.CodingErrorAction
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64
import java.util.zip.DataFormatException
import java.util.zip.Deflater
import java.util.zip.Inflater

internal const val OP_CONTINUATION = 0x0
internal const val OP_TEXT = 0x1
internal const val OP_BINARY = 0x2
internal const val OP_CLOSE = 0x8
internal const val OP_PING = 0x9
internal const val OP_PONG = 0xA

private const val WS_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
private const val MIN_COMPRESS_BYTES = 128 // fixed: tiny frames rarely shrink after deflate framing
private val DEFLATE_TAIL = byteArrayOf(0x00, 0x00, 0xFF.toByte(), 0xFF.toByte())

private val RESERVED_HEADERS = setOf(
    "host", "upgrade", "connection", "sec-websocket-key", "sec-websocket-version",
    "sec-websocket-accept", "sec-websocket-extensions", "cookie",
    "content-length", "transfer-encoding", "accept-encoding",
)

internal fun isValidHeader(name: String, value: String): Boolean =
    name.isNotEmpty() &&
        name.all { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' || it == '-' || it == '_' } &&
        name.lowercase() !in RESERVED_HEADERS &&
        value.all { it in ' '..'~' }

internal fun expectedAccept(key: String): String {
    val digest = MessageDigest.getInstance("SHA-1")
        .digest((key + WS_GUID).toByteArray(Charsets.US_ASCII))
    return Base64.getEncoder().encodeToString(digest)
}

internal fun isValidWireCloseCode(code: Int): Boolean =
    code in 1000..1003 || code in 1007..1014 || code in 3000..4999

internal fun isValidSendCloseCode(code: Int): Boolean =
    code in 1000..1003 || code in 1007..1011 || code in 3000..4999

/** Negotiated RFC 7692 `permessage-deflate` parameters. */
internal data class DeflateConfig(
    val serverNoContextTakeover: Boolean,
    val clientNoContextTakeover: Boolean = true,
)

/**
 * Validates the server's `Sec-WebSocket-Extensions` response headers.
 * Returns `(true, config)` when valid (`config == null` if uncompressed), or `(false, null)` on protocol error.
 */
internal fun parseDeflateResponse(values: List<String>, offered: Boolean): Pair<Boolean, DeflateConfig?> {
    val nonEmpty = values.filter { it.isNotEmpty() }
    if (nonEmpty.isEmpty()) return true to null
    if (!offered) return false to null
    val elements = nonEmpty.flatMap { it.split(',') }.map { it.trim() }
    if (elements.size != 1 || elements[0].isEmpty()) return false to null
    val parts = elements[0].split(';').map { it.trim() }
    if (parts[0] != "permessage-deflate") return false to null
    val seen = HashSet<String>()
    var serverNoContext = false
    var clientNoContext = false
    for (param in parts.drop(1)) {
        if (param.isEmpty()) return false to null
        val eq = param.indexOf('=')
        val name = if (eq < 0) param else param.substring(0, eq).trim()
        val rawValue = if (eq < 0) null else param.substring(eq + 1).trim()
        if (!seen.add(name)) return false to null
        when (name) {
            "client_no_context_takeover" -> {
                if (rawValue != null) return false to null
                clientNoContext = true
            }
            "server_no_context_takeover" -> {
                if (rawValue != null) return false to null
                serverNoContext = true
            }
            "server_max_window_bits" -> {
                if (rawValue == null) return false to null
                val unquoted = if (rawValue.length >= 2 && rawValue.startsWith('"') && rawValue.endsWith('"')) {
                    rawValue.substring(1, rawValue.length - 1)
                } else {
                    rawValue
                }
                if (unquoted.isEmpty() || !unquoted.all { it in '0'..'9' }) return false to null
                val bits = unquoted.toIntOrNull() ?: return false to null
                if (bits !in 8..15) return false to null // fixed: RFC 7692 LZ77 window bounds
            }
            else -> return false to null
        }
    }
    return true to DeflateConfig(serverNoContextTakeover = serverNoContext, clientNoContextTakeover = clientNoContext)
}

internal sealed interface FrameEvent {
    data class Text(val text: String, val utf8Bytes: Int) : FrameEvent
    data class Binary(val bytes: ByteArray) : FrameEvent
    data class Ping(val payload: ByteArray) : FrameEvent
    data class Pong(val payload: ByteArray) : FrameEvent
    data class Close(val code: Int?, val reason: String) : FrameEvent
    data class ProtocolError(val closeCode: Int, val why: Error) : FrameEvent
}

/**
 * Strict RFC 6455 + RFC 7692 client-side frame decoder.
 * Checks every length before allocating, enforces `maxMessage` on both uncompressed and decompressed bytes
 * (stopping zip bombs immediately), streams UTF-8 incrementally, and rejects illegal RSV bits, masked server
 * frames, fragmented or oversized control frames, non-minimal lengths, invalid UTF-8 and bad close codes.
 */
internal class FrameDecoder(
    private val maxMessage: Int,
    private val deflate: DeflateConfig? = null,
) : AutoCloseable {
    private enum class State { HEADER_0, HEADER_1, LEN_16, LEN_64, PAYLOAD }

    private var state = State.HEADER_0
    private var fin = false
    private var rsv1 = false
    private var opcode = 0
    private var lenNeed = 0
    private var lenHave = 0
    private val lenBuf = ByteArray(8)
    private var payloadLeft = 0L

    private var inFragment = false
    private var messageOpcode = 0
    private var messageCompressed = false
    private var messageBytes = 0L
    private var inflatedBytes = 0
    private val maxCompressedWire = maxMessage.toLong() + maxOf(1024L, maxMessage.toLong() / 100L) // fixed: stored-block framing headroom

    private val utf8 = StreamingUtf8()
    private var binaryOut: ByteArrayOutputStream? = null
    private var inflater: Inflater? = null
    private var inflateBuf: ByteArray? = null

    private val controlBuf = ByteArray(125)
    private var controlLen = 0

    private var failed = false

    override fun close() {
        inflater?.end()
        inflater = null
        inflateBuf = null
        binaryOut = null
    }

    /** Feeds [len] bytes starting at [off] in [data], delivering decoded events to [emit]. Returns false after a protocol error. */
    fun feed(data: ByteArray, off: Int, len: Int, emit: (FrameEvent) -> Unit): Boolean {
        var pos = off
        val end = off + len
        while (pos < end && !failed) {
            when (state) {
                State.HEADER_0 -> {
                    val b0 = data[pos++].toInt() and 0xFF
                    val rsv = (b0 and 0x70) ushr 4
                    // RSV2 and RSV3 are always forbidden; RSV1 is only allowed on the first frame of a data message when permessage-deflate is active.
                    if ((rsv and 0x3) != 0) return fail(1002, "The server broke the web socket rules", emit)
                    rsv1 = (rsv and 0x4) != 0
                    fin = (b0 and 0x80) != 0
                    opcode = b0 and 0x0F
                    val isControl = opcode >= 8
                    val known = opcode == OP_CONTINUATION || opcode == OP_TEXT || opcode == OP_BINARY ||
                        opcode == OP_CLOSE || opcode == OP_PING || opcode == OP_PONG
                    if (!known) return fail(1002, "The server broke the web socket rules", emit)
                    if (isControl && !fin) return fail(1002, "The server broke the web socket rules", emit)
                    if (rsv1 && (deflate == null || (opcode != OP_TEXT && opcode != OP_BINARY))) {
                        return fail(1002, "The server broke the web socket rules", emit)
                    }
                    state = State.HEADER_1
                }

                State.HEADER_1 -> {
                    val b1 = data[pos++].toInt() and 0xFF
                    if ((b1 and 0x80) != 0) return fail(1002, "The server broke the web socket rules", emit)
                    val len7 = b1 and 0x7F
                    if (opcode >= 8 && len7 > 125) return fail(1002, "The server broke the web socket rules", emit)
                    when (len7) {
                        126 -> {
                            lenNeed = 2
                            lenHave = 0
                            state = State.LEN_16
                        }
                        127 -> {
                            lenNeed = 8
                            lenHave = 0
                            state = State.LEN_64
                        }
                        else -> {
                            if (!beginPayload(len7.toLong(), emit)) return false
                        }
                    }
                }

                State.LEN_16 -> {
                    val take = minOf(lenNeed - lenHave, end - pos)
                    System.arraycopy(data, pos, lenBuf, lenHave, take)
                    pos += take
                    lenHave += take
                    if (lenHave == 2) {
                        val size = ((lenBuf[0].toLong() and 0xFF) shl 8) or (lenBuf[1].toLong() and 0xFF)
                        if (size < 126L) return fail(1002, "The server broke the web socket rules", emit)
                        if (!beginPayload(size, emit)) return false
                    }
                }

                State.LEN_64 -> {
                    val take = minOf(lenNeed - lenHave, end - pos)
                    System.arraycopy(data, pos, lenBuf, lenHave, take)
                    pos += take
                    lenHave += take
                    if (lenHave == 8) {
                        if ((lenBuf[0].toInt() and 0x80) != 0) return fail(1002, "The server broke the web socket rules", emit)
                        var size = 0L
                        for (i in 0 until 8) size = (size shl 8) or (lenBuf[i].toLong() and 0xFF)
                        if (size < 65536L) return fail(1002, "The server broke the web socket rules", emit)
                        if (!beginPayload(size, emit)) return false
                    }
                }

                State.PAYLOAD -> {
                    val take = minOf(payloadLeft, (end - pos).toLong()).toInt()
                    if (opcode >= 8) {
                        System.arraycopy(data, pos, controlBuf, controlLen, take)
                        controlLen += take
                    } else if (messageCompressed) {
                        if (!inflateChunk(data, pos, take, emit)) return false
                    } else if (messageOpcode == OP_TEXT) {
                        val isEnd = fin && payloadLeft == take.toLong()
                        if (!utf8.feed(data, pos, take, isEnd)) {
                            return fail(1007, "The server sent invalid text", emit)
                        }
                    } else {
                        binaryOut!!.write(data, pos, take)
                    }
                    pos += take
                    payloadLeft -= take.toLong()
                    if (payloadLeft == 0L) {
                        if (!finishPayload(emit)) return false
                    }
                }
            }
        }
        return !failed
    }

    private fun beginPayload(size: Long, emit: (FrameEvent) -> Unit): Boolean {
        when (opcode) {
            OP_TEXT, OP_BINARY -> {
                if (inFragment) return fail(1002, "The server broke the web socket rules", emit)
                val limit = if (rsv1) maxCompressedWire else maxMessage.toLong()
                if (size > limit) return fail(1009, "A message is too long", emit)
                messageOpcode = opcode
                messageCompressed = rsv1
                messageBytes = size
                inflatedBytes = 0
                inFragment = !fin
                if (opcode == OP_TEXT) {
                    utf8.reset()
                } else {
                    binaryOut = ByteArrayOutputStream(minOf(size, 8192L).toInt()) // fixed: grow incrementally
                }
            }
            OP_CONTINUATION -> {
                if (!inFragment) return fail(1002, "The server broke the web socket rules", emit)
                val limit = if (messageCompressed) maxCompressedWire else maxMessage.toLong()
                if (size > limit - messageBytes) return fail(1009, "A message is too long", emit)
                messageBytes += size
            }
            else -> {
                controlLen = 0
            }
        }
        payloadLeft = size
        if (size == 0L) {
            if (opcode < 8 && fin && !messageCompressed && messageOpcode == OP_TEXT) {
                if (!utf8.feed(EMPTY, 0, 0, true)) return fail(1007, "The server sent invalid text", emit)
            }
            return finishPayload(emit)
        }
        state = State.PAYLOAD
        return true
    }

    private fun inflateChunk(data: ByteArray, off: Int, len: Int, emit: (FrameEvent) -> Unit): Boolean {
        val inf = inflater ?: Inflater(true).also { inflater = it }
        val buf = inflateBuf ?: ByteArray(8192).also { inflateBuf = it } // fixed: bounded inflate chunk buffer
        inf.setInput(data, off, len)
        while (true) {
            val remaining = maxMessage - inflatedBytes
            // Request at most remaining + 1 bytes so any expansion past maxMessage aborts immediately without buffering a zip bomb.
            val want = minOf(buf.size, remaining + 1)
            val n = try {
                inf.inflate(buf, 0, want)
            } catch (_: DataFormatException) {
                return fail(1002, "The server broke the web socket rules", emit)
            }
            if (n > 0) {
                inflatedBytes += n
                if (inflatedBytes > maxMessage) return fail(1009, "A message is too long", emit)
                if (messageOpcode == OP_TEXT) {
                    if (!utf8.feed(buf, 0, n, false)) return fail(1007, "The server sent invalid text", emit)
                } else {
                    binaryOut!!.write(buf, 0, n)
                }
            } else {
                if (inf.needsDictionary()) return fail(1002, "The server broke the web socket rules", emit)
                if (inf.needsInput() || inf.finished()) break
            }
        }
        return true
    }

    private fun finishPayload(emit: (FrameEvent) -> Unit): Boolean {
        state = State.HEADER_0
        when (opcode) {
            OP_TEXT, OP_BINARY, OP_CONTINUATION -> {
                if (fin) {
                    if (messageCompressed) {
                        if (!inflateChunk(DEFLATE_TAIL, 0, DEFLATE_TAIL.size, emit)) return false
                        if (messageOpcode == OP_TEXT && !utf8.feed(EMPTY, 0, 0, true)) {
                            return fail(1007, "The server sent invalid text", emit)
                        }
                        if (deflate?.serverNoContextTakeover == true) inflater?.reset()
                    }
                    inFragment = false
                    val bytes = if (messageCompressed) inflatedBytes else messageBytes.toInt()
                    messageBytes = 0L
                    inflatedBytes = 0
                    messageCompressed = false
                    if (messageOpcode == OP_TEXT) {
                        emit(FrameEvent.Text(utf8.take(), bytes))
                    } else {
                        val out = binaryOut!!.toByteArray()
                        binaryOut = null
                        emit(FrameEvent.Binary(out))
                    }
                }
            }
            OP_PING -> emit(FrameEvent.Ping(controlBuf.copyOf(controlLen)))
            OP_PONG -> emit(FrameEvent.Pong(controlBuf.copyOf(controlLen)))
            OP_CLOSE -> {
                if (controlLen == 1) return fail(1002, "The server broke the web socket rules", emit)
                if (controlLen == 0) {
                    emit(FrameEvent.Close(null, ""))
                } else {
                    val code = ((controlBuf[0].toInt() and 0xFF) shl 8) or (controlBuf[1].toInt() and 0xFF)
                    if (!isValidWireCloseCode(code)) return fail(1002, "The server broke the web socket rules", emit)
                    val reason = decodeStrictUtf8(controlBuf, 2, controlLen - 2)
                        ?: return fail(1007, "The server sent invalid text", emit)
                    emit(FrameEvent.Close(code, reason))
                }
            }
        }
        return true
    }

    private fun fail(closeCode: Int, message: String, emit: (FrameEvent) -> Unit): Boolean {
        failed = true
        utf8.reset()
        close()
        emit(FrameEvent.ProtocolError(closeCode, Error.Failed(message)))
        return false
    }

    private companion object {
        val EMPTY = ByteArray(0)
    }
}

/** Incremental strict UTF-8 decoder carrying incomplete multi-byte sequences across chunk and fragment boundaries. */
private class StreamingUtf8 {
    private val decoder = Charsets.UTF_8.newDecoder()
        .onMalformedInput(CodingErrorAction.REPORT)
        .onUnmappableCharacter(CodingErrorAction.REPORT)
    private val chars = StringBuilder()
    private val carry = ByteArray(4)
    private var carryLen = 0
    private val scratch = ByteArray(8192)
    private val out = CharBuffer.allocate(8192)

    fun reset() {
        decoder.reset()
        chars.setLength(0)
        carryLen = 0
    }

    fun feed(data: ByteArray, off: Int, len: Int, endOfInput: Boolean): Boolean {
        var pos = off
        val end = off + len
        do {
            val avail = scratch.size - carryLen
            val take = minOf(avail, end - pos)
            if (carryLen > 0) System.arraycopy(carry, 0, scratch, 0, carryLen)
            if (take > 0) System.arraycopy(data, pos, scratch, carryLen, take)
            val total = carryLen + take
            carryLen = 0
            pos += take
            val isLast = endOfInput && pos == end
            val inBuf = ByteBuffer.wrap(scratch, 0, total)
            while (true) {
                out.clear()
                val res = decoder.decode(inBuf, out, isLast)
                out.flip()
                if (out.hasRemaining()) chars.append(out)
                if (res.isError) return false
                if (res.isOverflow) continue
                break
            }
            if (isLast) {
                while (true) {
                    out.clear()
                    val res = decoder.flush(out)
                    out.flip()
                    if (out.hasRemaining()) chars.append(out)
                    if (res.isError) return false
                    if (res.isOverflow) continue
                    break
                }
            } else if (inBuf.hasRemaining()) {
                val rem = inBuf.remaining()
                if (rem > carry.size) return false
                inBuf.get(carry, 0, rem)
                carryLen = rem
            }
        } while (pos < end)
        return true
    }

    fun take(): String {
        val result = chars.toString()
        reset()
        return result
    }
}

internal fun decodeStrictUtf8(bytes: ByteArray, off: Int, len: Int): String? {
    if (len == 0) return ""
    val decoder = Charsets.UTF_8.newDecoder()
        .onMalformedInput(CodingErrorAction.REPORT)
        .onUnmappableCharacter(CodingErrorAction.REPORT)
    return runCatching { decoder.decode(ByteBuffer.wrap(bytes, off, len)).toString() }.getOrNull()
}

/** Compresses one message payload per RFC 7692 §7.2.1 (raw DEFLATE with `SYNC_FLUSH` and trailing `00 00 FF FF` stripped). */
internal fun deflateMessage(payload: ByteArray): ByteArray? {
    val deflater = Deflater(Deflater.DEFAULT_COMPRESSION, true)
    try {
        deflater.setInput(payload)
        val out = ByteArrayOutputStream(minOf(payload.size, 8192)) // fixed: initial capacity
        val buf = ByteArray(8192) // fixed: deflate chunk buffer
        while (true) {
            val n = deflater.deflate(buf, 0, buf.size, Deflater.SYNC_FLUSH)
            if (n > 0) out.write(buf, 0, n)
            if (n == 0 || (n < buf.size && deflater.needsInput())) break
        }
        val raw = out.toByteArray()
        if (raw.size < 4 ||
            raw[raw.size - 4] != 0.toByte() ||
            raw[raw.size - 3] != 0.toByte() ||
            raw[raw.size - 2] != 0xFF.toByte() ||
            raw[raw.size - 1] != 0xFF.toByte()
        ) return null
        val stripped = raw.copyOf(raw.size - 4)
        return if (stripped.size < payload.size) stripped else null
    } finally {
        deflater.end()
    }
}

/** Strictly decodes standard padded base64 into bytes bounded by `maxMessage`. */
internal fun decodeBase64Strict(base64: String, maxMessage: Int): Pair<ByteArray?, Error?> {
    if (base64.isEmpty()) return ByteArray(0) to null
    if (base64.length % 4 != 0) return null to Error.Failed("Invalid base64 data")
    val maxChars = ((maxMessage.toLong() + 2L) / 3L) * 4L
    if (base64.length.toLong() > maxChars) return null to Error.Failed("The message is too long")
    val bytes = try {
        Base64.getDecoder().decode(base64)
    } catch (_: IllegalArgumentException) {
        return null to Error.Failed("Invalid base64 data")
    }
    if (bytes.size > maxMessage) return null to Error.Failed("The message is too long")
    return bytes to null
}

/** Encodes client-to-server RFC 6455 frames with fresh 4-byte `SecureRandom` masks. */
internal object FrameEncoder {
    private val random = SecureRandom()

    fun randomKey(): String {
        val bytes = ByteArray(16).also(random::nextBytes)
        return Base64.getEncoder().encodeToString(bytes)
    }

    fun encodeText(text: String, maxMessage: Int, compress: Boolean = false): ByteArray? {
        val payload = text.toByteArray(Charsets.UTF_8)
        return encodeData(OP_TEXT, payload, maxMessage, compress)
    }

    fun encodeBinary(payload: ByteArray, maxMessage: Int, compress: Boolean = false): ByteArray? =
        encodeData(OP_BINARY, payload, maxMessage, compress)

    private fun encodeData(opcode: Int, payload: ByteArray, maxMessage: Int, compress: Boolean): ByteArray? {
        if (payload.size > maxMessage) return null
        if (compress && payload.size >= MIN_COMPRESS_BYTES) {
            val compressed = deflateMessage(payload)
            if (compressed != null) return encode(opcode, compressed, rsv1 = true)
        }
        return encode(opcode, payload, rsv1 = false)
    }

    fun encodeControl(opcode: Int, payload: ByteArray): ByteArray {
        require(payload.size <= 125)
        return encode(opcode, payload, rsv1 = false)
    }

    fun encodeClose(code: Int, reason: String): ByteArray? {
        if (!isValidSendCloseCode(code)) return null
        val reasonBytes = reason.toByteArray(Charsets.UTF_8)
        if (reasonBytes.size > 123) return null
        val payload = ByteArray(2 + reasonBytes.size)
        payload[0] = ((code ushr 8) and 0xFF).toByte()
        payload[1] = (code and 0xFF).toByte()
        System.arraycopy(reasonBytes, 0, payload, 2, reasonBytes.size)
        return encode(OP_CLOSE, payload, rsv1 = false)
    }

    private fun encode(opcode: Int, payload: ByteArray, rsv1: Boolean): ByteArray {
        val len = payload.size
        val headerLen = when {
            len <= 125 -> 2
            len <= 65535 -> 4
            else -> 10
        }
        val frame = ByteArray(headerLen + 4 + len)
        frame[0] = (0x80 or (if (rsv1) 0x40 else 0) or opcode).toByte()
        when {
            len <= 125 -> frame[1] = (0x80 or len).toByte()
            len <= 65535 -> {
                frame[1] = (0x80 or 126).toByte()
                frame[2] = ((len ushr 8) and 0xFF).toByte()
                frame[3] = (len and 0xFF).toByte()
            }
            else -> {
                frame[1] = (0x80 or 127).toByte()
                val longLen = len.toLong()
                for (i in 0 until 8) frame[2 + i] = ((longLen ushr (56 - i * 8)) and 0xFFL).toByte()
            }
        }
        val mask = ByteArray(4).also(random::nextBytes)
        System.arraycopy(mask, 0, frame, headerLen, 4)
        val outOff = headerLen + 4
        for (i in 0 until len) {
            frame[outOff + i] = (payload[i].toInt() xor mask[i and 3].toInt()).toByte()
        }
        return frame
    }
}
