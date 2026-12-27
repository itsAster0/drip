package drip.renderer

import android.animation.TimeInterpolator
import android.graphics.Path
import android.graphics.Typeface
import android.view.animation.PathInterpolator
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.sin
import kotlin.math.sqrt

// What the bytes of one change turn into. Nothing here changes after it is read, so it can go from the engine's thread to the
// main one.

internal data class Style(
    val font: String,
    val size: Float,
    val weight: Int,
    val slanted: Boolean,
    val lineHeight: Float,
    val spacing: Float,
    val colour: Long,
    val behind: Long,
    val bits: Int,
)

/** Pieces with the same [link] are one, and 0 is none. */
internal data class Piece(val text: String, val style: Style, val link: Int)

internal data class Paragraph(val style: Style, val align: Int, val lines: Int, val pieces: List<Piece>)

internal fun Reader.style() = Style(
    font = text(),
    size = f32(0.01f, 10_000f, "a font size"),
    weight = u16().also { if (it !in 1..1000) fail("a weight can't be $it", at - 2) },
    slanted = bool(),
    lineHeight = f32(0f, 100_000f, "a line height"),
    spacing = f32(-10_000f, 10_000f, "space between letters"),
    colour = colour(),
    behind = colour(),
    bits = u8(3, "the bits of a style"),
)

internal fun Reader.paragraph(): Paragraph {
    val style = style()
    val align = u8(2, "an align")
    val lines = u16()
    val count = u16()
    val pieces = ArrayList<Piece>(minOf(count, 16))
    repeat(count) { pieces += Piece(text(), style(), u16()) }
    return Paragraph(style, align, lines, pieces)
}

/** How a box is drawn. The numbers and colours are in arrays, so that a motion can go over all of them. */
internal class Look(
    val numbers: FloatArray,
    val colours: LongArray,
    val cutOff: Boolean,
    val pressed: Pressed?,
) {
    class Pressed(val opacity: Float, val scale: Float, val fill: Long)

    companion object {
        const val ANGLE = 0
        const val CORNERS = 1 // and the next three
        const val BORDER = 5
        const val BLUR = 6
        const val DOWN = 7
        const val OPACITY = 8
        const val SCALE = 9
        const val BEHIND = 10
        const val RIGHT = 11
        const val BELOW = 12
        const val TURN = 13
        const val COUNT = 14

        const val FILL = 0
        const val SECOND = 1
        const val EDGE = 2
        const val SHADOW = 3

        /** How far a box can be from its place, in pixels and in degrees. */
        const val FAR = 1e6f

        /** A box that was never told how it looks. */
        val PLAIN = Look(FloatArray(COUNT).also { it[OPACITY] = 1f; it[SCALE] = 1f }, LongArray(4), false, null)
    }
}

internal fun Reader.look(): Look {
    val numbers = Look.PLAIN.numbers.copyOf()
    val colours = LongArray(4)
    fun length(place: Int, what: String) { numbers[place] = f32(0f, 100_000f, what) }
    colours[Look.FILL] = colour()
    colours[Look.SECOND] = colour()
    numbers[Look.ANGLE] = f32()
    for (corner in 0..3) length(Look.CORNERS + corner, "a corner")
    length(Look.BORDER, "a border")
    colours[Look.EDGE] = colour()
    length(Look.BLUR, "a shadow")
    numbers[Look.DOWN] = f32()
    colours[Look.SHADOW] = colour()
    numbers[Look.OPACITY] = f32(0f, 1f, "an opacity")
    numbers[Look.SCALE] = f32(0f, 1000f, "a scale")
    for (move in Look.RIGHT..Look.TURN) numbers[move] = f32(-Look.FAR, Look.FAR, "a move")
    length(Look.BEHIND, "a blur")
    val cutOff = bool()
    val pressed = if (bool()) {
        Look.Pressed(f32(0f, 1f, "an opacity"), f32(0f, 1000f, "a scale"), colour())
    } else {
        null
    }
    return Look(numbers, colours, cutOff, pressed)
}

/** One shape of a canvas. A path is made once, when it is read. */
internal class Shape(
    val kind: Int,
    val numbers: FloatArray,
    val path: Path?,
    val fill: Long,
    val line: Long,
    val width: Float,
    val round: Boolean,
)

internal fun Reader.shapes(): List<Shape> {
    val count = i32()
    val shapes = ArrayList<Shape>()
    // A count that is too large fails at the end of the block, so it is never used to ask for memory.
    var read = 0
    while (read != count) {
        val kind = u8()
        var path: Path? = null
        val numbers = when (kind) {
            1 -> FloatArray(4) { f32() }
            2 -> FloatArray(5) { f32() }
            3 -> FloatArray(3) { f32() }
            4 -> FloatArray(0).also { path = path() }
            else -> fail("there is no shape $kind", at - 1)
        }
        shapes += Shape(kind, numbers, path, colour(), colour(), f32(0f, 100_000f, "a line width"), bool())
        read++
    }
    return shapes
}

private fun Reader.path(): Path {
    val path = Path()
    val steps = i32()
    var read = 0
    while (read != steps) {
        when (val step = u8()) {
            0 -> path.moveTo(f32(), f32())
            1 -> path.lineTo(f32(), f32())
            2 -> path.cubicTo(f32(), f32(), f32(), f32(), f32(), f32())
            3 -> path.close()
            else -> fail("a path has no step $step", at - 1)
        }
        read++
    }
    return path
}

/** How long a change takes and how it goes. */
internal sealed class Motion {
    class Timed(val time: Long, val curve: TimeInterpolator) : Motion() {
        fun at(elapsedMs: Long): Float {
            if (time <= 0L || elapsedMs >= time) return 1f
            if (elapsedMs <= 0L) return 0f
            return curve.getInterpolation(elapsedMs.toFloat() / time)
        }

        /** Progress per second at [elapsedMs], so a spring that interrupts it keeps its speed. */
        fun slope(elapsedMs: Long): Float {
            if (time <= 0L || elapsedMs <= 0L || elapsedMs >= time) return 0f
            val u = elapsedMs.toFloat() / time
            val eps = 0.001f
            val a = maxOf(0f, u - eps)
            val b = minOf(1f, u + eps)
            if (b <= a) return 0f
            return (curve.getInterpolation(b) - curve.getInterpolation(a)) / ((b - a) * time / 1000f)
        }
    }

    /** A weight of 1 on a spring. The formula gives place and speed at any time, so late frames don't change the way. */
    class Spring(val stiffness: Float, val damping: Float) : Motion() {
        val pull = sqrt(stiffness)
        val ratio = damping / (2f * pull)

        /** Writes [a, b, a', b'] at [t] seconds into [out]: x(t) = a*x0 + b*v0, v(t) = a'*x0 + b'*v0. */
        fun basis(t: Float, out: FloatArray) {
            val b: Float
            val bp: Float
            if (ratio < 1f) {
                val swing = pull * sqrt(1f - ratio * ratio)
                val e = exp(-ratio * pull * t)
                val c = cos(swing * t)
                val s = sin(swing * t)
                b = e * s / swing
                bp = e * (c - ratio * pull / swing * s)
            } else {
                val spread = pull * sqrt(ratio * ratio - 1f)
                if (spread < 0.001f * pull) {
                    val e = exp(-pull * t)
                    b = t * e
                    bp = (1f - pull * t) * e
                } else {
                    val slow = -stiffness / (ratio * pull + spread)
                    val fast = -ratio * pull - spread
                    val e1 = exp(slow * t)
                    val e2 = exp(fast * t)
                    b = (e1 - e2) / (2f * spread)
                    bp = (slow * e1 - fast * e2) / (2f * spread)
                }
            }
            out[0] = bp + damping * b
            out[1] = b
            out[2] = -stiffness * b
            out[3] = bp
        }
    }
}

internal fun Reader.motion(): Motion = when (val kind = u8()) {
    1 -> {
        val time = f32(0f, 60_000f, "a time")
        val x1 = f32(0f, 1f, "x in a curve")
        // Android cuts the curve into steps of the same height, and a very high one would take forever.
        val y1 = f32(-10f, 10f, "y in a curve")
        val x2 = f32(0f, 1f, "x in a curve")
        val y2 = f32(-10f, 10f, "y in a curve")
        Motion.Timed(time.toLong(), PathInterpolator(x1, y1, x2, y2))
    }
    2 -> Motion.Spring(f32(0.01f, 1e6f, "stiffness"), f32(0.01f, 1e6f, "damping"))
    else -> fail("there is no motion $kind", at - 1)
}

/** What the engine gives a field. The value stays apart from the rest, which the field keeps: it can be a password. */
internal class Field(val run: Int, val value: String, val form: Form)

internal data class Form(
    val hint: String,
    val style: Style,
    val face: Typeface,
    val hintColour: Long,
    val kind: Int,
    val lines: Int,
    val on: Boolean,
    val purpose: Int,
    val bits: Int,
    val most: Int,
    val enter: Int,
) {
    val hidden get() = bits and 1 != 0
    /** The keyboard corrects nothing and learns nothing. */
    val exact get() = bits and 3 != 0
    val capitals get() = bits and 4 != 0

    /** What makes a difference for the keyboard. */
    fun typesLike(other: Form) = kind == other.kind && (lines == 1) == (other.lines == 1) && bits == other.bits &&
        enter == other.enter && purpose == other.purpose
}

internal class Picture(val source: String, val fit: Int, val tint: Long, val corners: FloatArray) {
    val uniform = corners.all { it == corners[0] }
}

internal class Says(val role: Int, val state: Int, val label: String, val value: String) {
    fun has(bit: Int) = state and bit != 0

    companion object {
        const val CHECKABLE = 1
        const val ON = 2
        const val SELECTED = 4
        const val DISABLED = 8
        const val HIDDEN = 16
        /** It lies over the screen, so nothing behind it can be reached. */
        const val OVER = 32
        /** A screen reader says it when it changes. */
        const val LIVE = 64
    }
}

internal class PhoneData(val name: String, val data: ByteArray)

/** Scroll thresholds in pixels, each with whether the engine currently considers it past. */
internal class Marks(val places: IntArray, val past: BooleanArray)
