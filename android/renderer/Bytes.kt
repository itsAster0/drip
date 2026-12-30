package drip.renderer

import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.CharBuffer
import java.nio.charset.CodingErrorAction

/** A mistake in the bytes from the engine. [position] counts from the start of the block. */
class BadBytes(val position: Int, val why: String) : Exception("byte $position: $why")

/** Reads one block and checks every step against its end. */
internal class Reader(block: ByteBuffer) {
    private val bytes = block.slice().order(ByteOrder.LITTLE_ENDIAN)
    private val decoder by lazy(LazyThreadSafetyMode.NONE) {
        Charsets.UTF_8.newDecoder().onMalformedInput(CodingErrorAction.REPORT)
    }

    /** The next byte to read. */
    var at = 0
        private set
    val ended get() = at == bytes.limit()

    /** The highest place in the table of colours that was asked for, and where. */
    var highestColour = -1
        private set
    var highestColourAt = 0
        private set

    /** The highest place in the table of shaders that was asked for, and where. */
    var highestPaint = -1
        private set
    var highestPaintAt = 0
        private set

    fun fail(why: String, position: Int = at): Nothing = throw BadBytes(position, why)

    private fun take(size: Int): Int {
        if (size > bytes.limit() - at) fail("$size bytes should follow, but only ${bytes.limit() - at} do")
        at += size
        return at - size
    }

    fun u8(): Int = bytes.get(take(1)).toInt() and 0xFF
    fun u16(): Int = bytes.getShort(take(2)).toInt() and 0xFFFF
    fun i32(): Int = bytes.getInt(take(4))

    fun f32(): Float {
        val value = bytes.getFloat(take(4))
        // Views throw on these, and much later than here.
        if (value.isNaN() || value.isInfinite()) fail("this isn't a number", at - 4)
        return value
    }

    fun f64(): Double {
        val value = bytes.getDouble(take(8))
        if (value.isNaN() || value.isInfinite()) fail("this isn't a number", at - 8)
        return value
    }

    fun f32(least: Float, most: Float, what: String): Float {
        val value = f32()
        if (value < least || value > most) fail("$what can't be $value", at - 4)
        return value
    }

    fun u8(most: Int, what: String): Int {
        val value = u8()
        if (value > most) fail("$what can't be $value", at - 1)
        return value
    }

    fun bool() = u8(1, "a bool") == 1

    /** A place or a size. The limit keeps sums of them inside an Int. Android is exact only up to 16,777,216 pixels. */
    fun pixels(least: Int = -FAR): Int {
        val value = i32()
        if (value < least || value > FAR) fail("a place or size can't be $value", at - 4)
        return value
    }

    /** A `u32` that counts bytes which follow. */
    fun size(): Int {
        val size = i32()
        if (size < 0 || size > bytes.limit() - at) {
            fail("${size.toUInt()} bytes should follow, but only ${bytes.limit() - at} do", at - 4)
        }
        return size
    }

    fun raw(): ByteArray {
        val data = ByteArray(size())
        bytes.position(at)
        bytes.get(data)
        at += data.size
        return data
    }

    fun text(): String {
        val data = raw()
        if (data.all { it >= 0 }) return String(data, Charsets.ISO_8859_1)
        val out = CharBuffer.allocate(data.size)
        val input = ByteBuffer.wrap(data)
        if (decoder.reset().decode(input, out, true).isError || decoder.flush(out).isError || input.hasRemaining()) {
            fail("this text isn't UTF-8", at - data.size)
        }
        out.flip()
        return out.toString()
    }

    /** A `u16` place in the `paints` table, checked against its size at the end of the block. */
    fun paintIndex(): Int {
        val start = at
        val value = u16()
        if (value > highestPaint) {
            highestPaint = value
            highestPaintAt = start
        }
        return value
    }

    /** The kind in the upper half and the value in the lower one, so that a colour isn't an object. */
    fun colour(): Long {
        val kind = u8(2, "the kind of a colour")
        val value = i32()
        if (kind == 0) return 0
        if (kind == 2) {
            if (value !in 0..0xFFFF) fail("the table of colours has no place ${value.toUInt()}", at - 4)
            if (value > highestColour) {
                highestColour = value
                highestColourAt = at - 4
            }
        }
        return (kind.toLong() shl 32) or (value.toLong() and 0xFFFFFFFFL)
    }

    /** A colour or a shader fill (kind 3) for box fill and canvas shapes. */
    fun brush(): Long {
        val kind = u8(3, "the kind of a colour")
        val value = i32()
        if (kind == 0) return 0
        if (kind == 2) {
            if (value !in 0..0xFFFF) fail("the table of colours has no place ${value.toUInt()}", at - 4)
            if (value > highestColour) {
                highestColour = value
                highestColourAt = at - 4
            }
        } else if (kind == 3) {
            if (value !in 0..0xFFFF) fail("the table of shaders has no place ${value.toUInt()}", at - 4)
            if (value > highestPaint) {
                highestPaint = value
                highestPaintAt = at - 4
            }
        }
        return (kind.toLong() shl 32) or (value.toLong() and 0xFFFFFFFFL)
    }

    companion object {
        const val FAR = 1 shl 29
    }
}

/** The table of colours. Only the main thread uses it. */
internal class Colours {
    private var table = IntArray(0)

    /** Goes up with each new table, for what is made from colours and kept. */
    var version = 0
        private set

    fun swap(new: IntArray) {
        table = new
        version++
    }

    fun of(colour: Long): Int = when ((colour ushr 32).toInt()) {
        1 -> colour.toInt()
        2 -> table.getOrElse(colour.toInt()) { 0 }
        else -> 0
    }

    companion object {
        fun inTable(colour: Long) = (colour ushr 32).toInt() == 2
        fun isShader(colour: Long) = (colour ushr 32).toInt() == 3
        fun index(colour: Long) = colour.toInt()
    }
}
