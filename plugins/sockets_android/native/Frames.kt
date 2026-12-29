// fixed values: RFC 6455 frame format and close codes
package plugin.sockets_android

import drip.plugin.Error
import java.nio.ByteBuffer
import java.nio.CharBuffer
import java.nio.charset.CodingErrorAction
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64

internal const val OP_CONTINUATION = 0x0
internal const val OP_TEXT = 0x1
internal const val OP_BINARY = 0x2
internal const val OP_CLOSE = 0x8
internal const val OP_PING = 0x9
internal const val OP_PONG = 0xA

private const val WS_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"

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

internal sealed interface FrameEvent {
    data class Text(val text: String, val utf8Bytes: Int) : FrameEvent
    data class Ping(val payload: ByteArray) : FrameEvent
    data class Pong(val payload: ByteArray) : FrameEvent
    data class Close(val code: Int?, val reason: String) : FrameEvent
    data class ProtocolError(val closeCode: Int, val why: Error) : FrameEvent
}

/**
 * Strict RFC 6455 client-side frame decoder.
 * Checks every length before allocating, streams UTF-8 incrementally without pre-allocating
 * the full message buffer, and rejects reserved bits, masked server frames, fragmented or
 * oversized control frames, non-minimal lengths, binary frames, invalid UTF-8 and bad close codes.
 */
internal class FrameDecoder(private val maxMessage: Int) {
    private enum class State { HEADER_0, HEADER_1, LEN_16, LEN_64, PAYLOAD }

    private var state = State.HEADER_0
    private var fin = false
    private var opcode = 0
    private var lenNeed = 0
    private var lenHave = 0
    private val lenBuf = ByteArray(8)
    private var payloadLeft = 0L

    private var inFragment = false
    private var messageBytes = 0L
    private val utf8 = StreamingUtf8()

    private val controlBuf = ByteArray(125)
    private var controlLen = 0

    private var failed = false

    /** Feeds [len] bytes starting at [off] in [data], delivering decoded events to [emit]. Returns false after a protocol error. */
    fun feed(data: ByteArray, off: Int, len: Int, emit: (FrameEvent) -> Unit): Boolean {
        var pos = off
        val end = off + len
        while (pos < end && !failed) {
            when (state) {
                State.HEADER_0 -> {
                    val b0 = data[pos++].toInt() and 0xFF
                    if ((b0 and 0x70) != 0) return fail(1002, "The server broke the web socket rules", emit)
                    fin = (b0 and 0x80) != 0
                    opcode = b0 and 0x0F
                    val isControl = opcode >= 8
                    val known = opcode == OP_CONTINUATION || opcode == OP_TEXT || opcode == OP_BINARY ||
                        opcode == OP_CLOSE || opcode == OP_PING || opcode == OP_PONG
                    if (!known) return fail(1002, "The server broke the web socket rules", emit)
                    if (isControl && !fin) return fail(1002, "The server broke the web socket rules", emit)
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
                    } else {
                        val isEnd = fin && payloadLeft == take.toLong()
                        if (!utf8.feed(data, pos, take, isEnd)) {
                            return fail(1007, "The server sent invalid text", emit)
                        }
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
            OP_BINARY -> {
                if (inFragment) return fail(1002, "The server broke the web socket rules", emit)
                return fail(1003, "The server sent binary data", emit)
            }
            OP_TEXT -> {
                if (inFragment) return fail(1002, "The server broke the web socket rules", emit)
                if (size > maxMessage.toLong()) return fail(1009, "A message is too long", emit)
                utf8.reset()
                messageBytes = size
                inFragment = !fin
            }
            OP_CONTINUATION -> {
                if (!inFragment) return fail(1002, "The server broke the web socket rules", emit)
                if (size > maxMessage.toLong() - messageBytes) return fail(1009, "A message is too long", emit)
                messageBytes += size
            }
            else -> {
                controlLen = 0
            }
        }
        payloadLeft = size
        if (size == 0L) {
            if (opcode < 8 && fin) {
                if (!utf8.feed(EMPTY, 0, 0, true)) return fail(1007, "The server sent invalid text", emit)
            }
            return finishPayload(emit)
        }
        state = State.PAYLOAD
        return true
    }

    private fun finishPayload(emit: (FrameEvent) -> Unit): Boolean {
        state = State.HEADER_0
        when (opcode) {
            OP_TEXT, OP_CONTINUATION -> {
                if (fin) {
                    inFragment = false
                    val text = utf8.take()
                    val bytes = messageBytes.toInt()
                    messageBytes = 0L
                    emit(FrameEvent.Text(text, bytes))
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

/** Encodes client-to-server RFC 6455 frames with fresh 4-byte `SecureRandom` masks. */
internal object FrameEncoder {
    private val random = SecureRandom()

    fun randomKey(): String {
        val bytes = ByteArray(16).also(random::nextBytes)
        return Base64.getEncoder().encodeToString(bytes)
    }

    fun encodeText(text: String, maxMessage: Int): ByteArray? {
        val payload = text.toByteArray(Charsets.UTF_8)
        if (payload.size > maxMessage) return null
        return encode(OP_TEXT, payload)
    }

    fun encodeControl(opcode: Int, payload: ByteArray): ByteArray {
        require(payload.size <= 125)
        return encode(opcode, payload)
    }

    fun encodeClose(code: Int, reason: String): ByteArray? {
        if (!isValidSendCloseCode(code)) return null
        val reasonBytes = reason.toByteArray(Charsets.UTF_8)
        if (reasonBytes.size > 123) return null
        val payload = ByteArray(2 + reasonBytes.size)
        payload[0] = ((code ushr 8) and 0xFF).toByte()
        payload[1] = (code and 0xFF).toByte()
        System.arraycopy(reasonBytes, 0, payload, 2, reasonBytes.size)
        return encode(OP_CLOSE, payload)
    }

    private fun encode(opcode: Int, payload: ByteArray): ByteArray {
        val len = payload.size
        val headerLen = when {
            len <= 125 -> 2
            len <= 65535 -> 4
            else -> 10
        }
        val frame = ByteArray(headerLen + 4 + len)
        frame[0] = (0x80 or opcode).toByte()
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
