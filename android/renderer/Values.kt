package drip.renderer

import android.animation.TimeInterpolator
import android.graphics.Path
import android.graphics.RectF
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

/** An inline icon or image inside a paragraph. */
internal class InlinePicture(
    val source: String,
    val width: Float,
    val height: Float,
    val fit: Int,
    val tint: Long,
    val corners: FloatArray,
) {
    val uniform = corners[0] == corners[1] && corners[1] == corners[2] && corners[2] == corners[3]

    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (other !is InlinePicture) return false
        return source == other.source &&
            width == other.width &&
            height == other.height &&
            fit == other.fit &&
            tint == other.tint &&
            corners.contentEquals(other.corners)
    }

    override fun hashCode(): Int {
        var result = source.hashCode()
        result = 31 * result + width.hashCode()
        result = 31 * result + height.hashCode()
        result = 31 * result + fit
        result = 31 * result + tint.hashCode()
        result = 31 * result + corners.contentHashCode()
        return result
    }
}

/** Pieces with the same [link] are one, and 0 is none. A picture piece carries its spoken description in [text]. */
internal data class Piece(val text: String, val style: Style, val link: Int, val picture: InlinePicture? = null)

internal data class Paragraph(
    val style: Style,
    val align: Int,
    val lines: Int,
    val selectable: Boolean = false,
    val pieces: List<Piece>,
)

internal fun Reader.style() = Style(
    font = text(),
    size = f32(0.01f, 10_000f, "a font size"),
    weight = u16().also { if (it !in 1..1000) fail("a weight can't be $it", at - 2) },
    slanted = bool(),
    lineHeight = f32(0f, 100_000f, "a line height"),
    spacing = f32(-10_000f, 10_000f, "space between letters"),
    colour = colour(),
    behind = colour(),
    bits = u8(7, "the bits of a style"),
)

internal fun Reader.inlinePicture() = InlinePicture(
    source = text(),
    width = f32(0.01f, 10_000f, "a picture width"),
    height = f32(0.01f, 10_000f, "a picture height"),
    fit = u8(2, "a picture fit"),
    tint = colour(),
    corners = FloatArray(4) { f32(0f, 100_000f, "a corner") },
)

private val DEFAULT_STYLE = Style("", 16f, 400, false, 0f, 0f, 0L, 0L, 0)

internal fun Reader.paragraph(): Paragraph {
    val style = style()
    val align = u8(2, "an align")
    val lines = u16()
    val selectable = bool()
    val count = u16()
    val pieces = ArrayList<Piece>(minOf(count, 16))
    repeat(count) {
        when (u8(1, "a piece kind")) {
            0 -> pieces += Piece(text(), style(), u16())
            1 -> {
                val picture = inlinePicture()
                val about = text()
                pieces += Piece(about, DEFAULT_STYLE, 0, picture)
            }
        }
    }
    return Paragraph(style, align, lines, selectable, pieces)
}

/** How a box is drawn. The numbers and colours are in arrays, so that a motion can go over all of them. */
internal class Look(
    val numbers: FloatArray,
    val colours: LongArray,
    val cutOff: Boolean,
    val pressed: Pressed?,
) {
    /** The numbers are those from [CORNERS] on, and from [RIGHT] to [TURN]. */
    class Pressed(val opacity: Float, val scale: Float, val fill: Long, val corners: FloatArray, val moves: FloatArray)

    companion object {
        const val ANGLE = 0
        const val CORNERS = 1 // and the next three
        const val BORDER = 5
        const val BORDER_DASH = 6
        const val BLUR = 7
        const val DOWN = 8
        const val OPACITY = 9
        const val SCALE = 10
        const val BEHIND = 11
        const val RIGHT = 12
        const val BELOW = 13
        const val TURN = 14
        const val CUT_TOP = 15
        const val CUT_BOTTOM = 16
        const val COUNT = 17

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
    colours[Look.FILL] = brush()
    colours[Look.SECOND] = colour()
    numbers[Look.ANGLE] = f32()
    for (corner in 0..3) length(Look.CORNERS + corner, "a corner")
    length(Look.BORDER, "a border")
    colours[Look.EDGE] = colour()
    length(Look.BORDER_DASH, "a border dash")
    length(Look.BLUR, "a shadow")
    numbers[Look.DOWN] = f32()
    colours[Look.SHADOW] = colour()
    numbers[Look.OPACITY] = f32(0f, 1f, "an opacity")
    numbers[Look.SCALE] = f32(0f, 1000f, "a scale")
    for (move in Look.RIGHT..Look.TURN) numbers[move] = f32(-Look.FAR, Look.FAR, "a move")
    length(Look.BEHIND, "a blur")
    val cutOff = bool()
    length(Look.CUT_TOP, "a top cut")
    length(Look.CUT_BOTTOM, "a bottom cut")
    val pressed = if (bool()) {
        Look.Pressed(
            f32(0f, 1f, "an opacity"), f32(0f, 1000f, "a scale"), brush(),
            FloatArray(4) { f32(0f, 100_000f, "a corner") }, FloatArray(3) { f32(-Look.FAR, Look.FAR, "a move") },
        )
    } else {
        null
    }
    return Look(numbers, colours, cutOff, pressed)
}

/** A canvas gradient whose stops stay symbolic in the colour table. */
internal class Gradient(
    val kind: Int,
    val numbers: FloatArray,
    val positions: FloatArray,
    val colours: LongArray,
) {
    private var cached: android.graphics.Shader? = null
    private var cachedVersion = -1
    private var cachedFallback = 0

    fun usesTable() = colours.any(Colours::inTable)

    /** Resolves into an Android [android.graphics.Shader], or null with [fallback] colour if degenerate. */
    fun shader(table: Colours): android.graphics.Shader? {
        if (cachedVersion == table.version) return cached
        cachedVersion = table.version
        val resolved = IntArray(colours.size) { table.of(colours[it]) }
        cachedFallback = resolved.last()
        cached = when (kind) {
            1 -> {
                val dx = numbers[2] - numbers[0]
                val dy = numbers[3] - numbers[1]
                if (dx * dx + dy * dy < 1e-6f) null
                else android.graphics.LinearGradient(
                    numbers[0], numbers[1], numbers[2], numbers[3],
                    resolved, positions, android.graphics.Shader.TileMode.CLAMP,
                )
            }
            2 -> android.graphics.RadialGradient(
                numbers[0], numbers[1], numbers[2],
                resolved, positions, android.graphics.Shader.TileMode.CLAMP,
            )
            else -> sweepShader(numbers[0], numbers[1], numbers[2], numbers[3], resolved, positions)
        }
        return cached
    }

    fun fallback(table: Colours): Int {
        if (cachedVersion != table.version) shader(table)
        return cachedFallback
    }

    companion object {
        private fun sweepShader(
            cx: Float,
            cy: Float,
            fromDeg: Float,
            byDeg: Float,
            resolved: IntArray,
            positions: FloatArray,
        ): android.graphics.Shader {
            val cw = byDeg >= 0f
            val startDeg = if (cw) fromDeg else fromDeg + byDeg
            val span = (kotlin.math.abs(byDeg) / 360f).coerceIn(0.0001f, 1f)
            val n = resolved.size
            val colors: IntArray
            val pos: FloatArray
            if (span >= 0.9999f) {
                colors = IntArray(n) { i -> if (cw) resolved[i] else resolved[n - 1 - i] }
                pos = FloatArray(n) { i -> if (cw) positions[i] else 1f - positions[n - 1 - i] }
            } else {
                // Split the unused gap in half so round caps at both ends keep their true end colour.
                val mid = (span + 1f) / 2f
                colors = IntArray(n + 3)
                pos = FloatArray(n + 3)
                for (i in 0 until n) {
                    val idx = if (cw) i else n - 1 - i
                    val p = if (cw) positions[i] else 1f - positions[n - 1 - i]
                    colors[i] = resolved[idx]
                    pos[i] = p * span
                }
                colors[n] = colors[n - 1]
                pos[n] = mid
                colors[n + 1] = colors[0]
                pos[n + 1] = mid
                colors[n + 2] = colors[0]
                pos[n + 2] = 1f
            }
            val shader = android.graphics.SweepGradient(cx, cy, colors, pos)
            if (startDeg != 0f) {
                val matrix = android.graphics.Matrix()
                matrix.setRotate(startDeg, cx, cy)
                shader.setLocalMatrix(matrix)
            }
            return shader
        }
    }
}

/** One shape of a canvas. A path and dash effect are made once, when read. */
internal class Shape(
    val kind: Int,
    val numbers: FloatArray,
    val path: Path?,
    val fill: Long,
    val line: Long,
    val width: Float,
    val round: Boolean,
    val fillGradient: Gradient?,
    val lineGradient: Gradient?,
    val dash: android.graphics.DashPathEffect?,
    val bounds: RectF? = null,
) {
    fun usesTable() = Colours.inTable(fill) || Colours.inTable(line) ||
        fillGradient?.usesTable() == true || lineGradient?.usesTable() == true
}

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
            4 -> FloatArray(0).also { path = path(50_000).first }
            5 -> FloatArray(0).also { path = joined() }
            else -> fail("there is no shape $kind", at - 1)
        }
        val fill = brush()
        val line = brush()
        val width = f32(0f, 100_000f, "a line width")
        val round = bool()
        val fillGradient = gradient()
        val lineGradient = gradient()
        val dash = dash()
        val bounds = if (path != null && (Colours.isShader(fill) || Colours.isShader(line))) {
            RectF().also { path!!.computeBounds(it, true) }
        } else {
            null
        }
        shapes += Shape(
            kind, numbers, path, fill, line, width, round,
            fillGradient, lineGradient, dash, bounds,
        )
        read++
    }
    return shapes
}

private fun Reader.gradient(): Gradient? {
    val kind = u8(3, "a kind of gradient")
    if (kind == 0) return null
    val numbers = when (kind) {
        1 -> FloatArray(4) { f32(-100_000f, 100_000f, "a gradient point") }
        2 -> floatArrayOf(
            f32(-100_000f, 100_000f, "a gradient centre"),
            f32(-100_000f, 100_000f, "a gradient centre"),
            f32(0.001f, 100_000f, "a gradient radius"),
        )
        else -> {
            val cx = f32(-100_000f, 100_000f, "a gradient centre")
            val cy = f32(-100_000f, 100_000f, "a gradient centre")
            val from = f32(-1_000_000f, 1_000_000f, "a gradient angle")
            val by = f32(-360f, 360f, "a gradient sweep")
            if (kotlin.math.abs(by) < 0.001f) fail("a sweep gradient needs a non-zero sweep", at - 4)
            floatArrayOf(cx, cy, from, by)
        }
    }
    val countAt = at
    val count = u8()
    if (count !in 2..32) fail("a gradient needs 2 to 32 stops", countAt)
    val positions = FloatArray(count)
    val colours = LongArray(count)
    var prev = 0f
    for (i in 0 until count) {
        val posAt = at
        val pos = f32(0f, 1f, "a gradient stop")
        if (pos < prev) fail("gradient stops must not go backwards", posAt)
        prev = pos
        positions[i] = pos
        colours[i] = colour()
    }
    return Gradient(kind, numbers, positions, colours)
}

private fun Reader.dash(): android.graphics.DashPathEffect? {
    val countAt = at
    val count = u8()
    if (count == 0) return null
    if (count < 2 || count > 32 || count % 2 != 0) fail("a dash pattern needs an even count from 2 to 32", countAt)
    val lengths = FloatArray(count)
    var any = false
    var total = 0.0
    for (i in 0 until count) {
        val v = f32(0f, 100_000f, "a dash length")
        if (v > 0f) any = true
        total += v
        lengths[i] = v
    }
    if (!any) fail("a dash pattern needs a length above zero", countAt)
    if (total < 1.0) return null
    return android.graphics.DashPathEffect(lengths, 0f)
}

private fun Reader.path(limit: Int): Pair<Path, Int> {
    val path = Path()
    val countAt = at
    val steps = i32()
    if (steps < 0 || steps > limit) fail("a path has too many steps", countAt)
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
    return path to steps
}

private fun Reader.joined(): Path {
    val (first, firstSteps) = path(50_000)
    var total = firstSteps
    val countAt = at
    val count = u8()
    if (count < 1 || count > 64) fail("a joined path needs 1 to 64 operations", countAt)
    val result = Path(first)
    var ok = true
    for (i in 0 until count) {
        val opAt = at
        val op = when (val kind = u8()) {
            0 -> Path.Op.UNION
            1 -> Path.Op.DIFFERENCE
            2 -> Path.Op.INTERSECT
            3 -> Path.Op.XOR
            else -> fail("there is no path op $kind", opAt)
        }
        val (other, otherSteps) = path(50_000 - total)
        total += otherSteps
        if (ok && !result.op(other, op)) ok = false
    }
    return if (ok) result else first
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
    val hearsSelect get() = bits and 8 != 0

    /** What makes a difference for the keyboard. */
    fun typesLike(other: Form) = kind == other.kind && (lines == 1) == (other.lines == 1) && (bits and 7) == (other.bits and 7) &&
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
