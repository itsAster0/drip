package plugin.switches_android

import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.CharacterCodingException
import plugin.switches.Value

// fixed values: the form of the answer, which the server keeps to as well
internal const val MAX_BYTES = 64 * 1024

private fun ByteBuffer.byte(): Int? = if (hasRemaining()) get().toInt() and 255 else null
private fun ByteBuffer.length(): Int? = if (remaining() >= 2) short.toInt() and 65535 else null
private fun ByteBuffer.take(size: Int): ByteArray? =
    if (size <= remaining()) ByteArray(size).also { get(it) } else null

private fun ByteArray.text() = try {
    decodeToString(throwOnInvalidSequence = true)
} catch (_: CharacterCodingException) {
    null
}

private fun String.identifier() = isNotEmpty() && first().letter() && all { it.letter() || it in '0'..'9' || it == '_' }
private fun Char.letter() = this in 'a'..'z' || this in 'A'..'Z'

private fun ByteBuffer.name(qualified: Boolean = false): String? {
    val size = byte() ?: return null
    if (!qualified && size > 64) return null
    val text = take(size)?.text() ?: return null
    return if (qualified) text.takeIf { '.' in it && it.split('.').all { part -> part.identifier() } }
    else text.takeIf { it.identifier() }
}

private fun value(kind: Int, data: ByteArray): Value? {
    val bytes = ByteBuffer.wrap(data).order(ByteOrder.LITTLE_ENDIAN)
    return when (kind) {
        1 -> when (data.singleOrNull()?.toInt()) {
            0 -> Value.Flag(false)
            1 -> Value.Flag(true)
            else -> null
        }
        2 -> if (data.size == 8) Value.Whole(bytes.long) else null
        3 -> if (data.size == 8) bytes.double.takeIf { it.isFinite() }?.let { Value.Number(it) } else null
        4 -> if (data.size <= 1024) data.text()?.let { Value.Words(it) } else null
        5 -> {
            val type = bytes.name(qualified = true) ?: return null
            val case = bytes.name() ?: return null
            if (bytes.hasRemaining()) null else Value.Choice(type, case)
        }
        else -> null
    }
}

/** A broken frame loses the whole answer. An unknown kind or an invalid value only loses its own entry. */
internal fun readSwitches(body: ByteArray, fits: (ByteArray, Int, ByteArray) -> Boolean): Map<String, Value>? {
    if (body.size > MAX_BYTES) return null
    val bytes = ByteBuffer.wrap(body).order(ByteOrder.LITTLE_ENDIAN)
    if (bytes.take(4)?.decodeToString() != "DSW1") return null
    val count = bytes.length() ?: return null
    if (count > 128) return null
    val answer = mutableMapOf<String, Value>()
    var last = ""
    repeat(count) {
        val name = bytes.name() ?: return null
        if (name <= last) return null
        last = name
        val share = bytes.byte() ?: return null
        val rule = bytes.take(bytes.length() ?: return null) ?: return null
        val kind = bytes.byte() ?: return null
        val data = bytes.take(bytes.length() ?: return null) ?: return null
        if (share in 1..100 && rule.size <= 1024 && fits("switch\u0000$name".encodeToByteArray(), share, rule)) {
            value(kind, data)?.let { answer[name] = it }
        }
    }
    return answer.takeUnless { bytes.hasRemaining() }
}
