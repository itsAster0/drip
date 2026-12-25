package drip.engine

import drip.plugin.Record
import java.nio.ByteBuffer
import java.nio.ByteOrder

// Values of a script are null, Long, Double, Boolean, String, List, Map and Record. The bytes are those of
// `crates/drip-android/src/values.rs`, and the table is in android/README.md.

/** Bytes with their length before them. */
internal fun ByteBuffer.part() = ByteArray(getInt()).also { get(it) }

internal fun ByteBuffer.text(): String = part().decodeToString()

internal fun ByteBuffer.values(): List<Any?> = List(getInt()) { value() }

/** Values with their names. */
internal fun ByteBuffer.fields(): Map<String, Any?> = buildMap { repeat(getInt()) { put(text(), value()) } }

private fun ByteBuffer.value(): Any? = when (val kind = get().toInt()) {
    0 -> null
    1 -> getLong()
    2 -> getDouble()
    3 -> get().toInt() == 1
    4 -> text()
    5 -> values()
    6 -> buildMap { repeat(getInt()) { put(value(), value()) } }
    7 -> Record(values())
    else -> throw IllegalStateException("no value has the number $kind")
}

/** Collects bytes, and gives them as Rust reads them. */
internal class Bytes {
    private var bytes = room(64)

    private fun room(size: Int) = ByteBuffer.allocateDirect(size).order(ByteOrder.LITTLE_ENDIAN)

    private fun more(size: Int): ByteBuffer {
        if (bytes.remaining() < size) {
            val old = bytes.apply { flip() }
            bytes = room(maxOf(old.limit() * 2, old.limit() + size)).put(old)
        }
        return bytes
    }

    fun byte(value: Int) = apply { more(1).put(value.toByte()) }

    /** Without a length, so nothing can follow. */
    fun bytes(value: ByteArray) = apply { more(value.size).put(value) }
    fun long(value: Long) = apply { more(8).putLong(value) }

    /** With their length before them. */
    fun part(value: ByteArray) = apply { more(4 + value.size).putInt(value.size).put(value) }
    fun text(value: String) = part(value.encodeToByteArray())

    fun values(all: Collection<Any?>) = apply {
        more(4).putInt(all.size)
        for (one in all) value(one)
    }

    private fun value(value: Any?) {
        when (value) {
            null -> byte(0)
            is Long -> byte(1).long(value)
            is Int -> byte(1).long(value.toLong())
            is Double -> byte(2).long(value.toRawBits())
            is Boolean -> byte(3).byte(if (value) 1 else 0)
            is String -> byte(4).text(value)
            is List<*> -> byte(5).values(value)
            is Map<*, *> -> {
                byte(6)
                more(4).putInt(value.size)
                for ((key, one) in value) {
                    value(key)
                    value(one)
                }
            }
            is Record -> byte(7).values(value.fields)
            else -> throw IllegalArgumentException("a script has no value like ${value.javaClass.name}")
        }
    }

    fun take(): ByteBuffer = bytes.apply { flip() }
}
