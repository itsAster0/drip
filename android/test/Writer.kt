package drip.test

import java.nio.ByteBuffer
import java.nio.ByteOrder

// Stands in for the engine, so that a test can write any block. Nothing is checked.

class Ink(val kind: Int, val value: Int) {
    companion object {
        val NONE = Ink(0, 0)
        fun of(argb: Long) = Ink(1, argb.toInt())
        fun at(place: Int) = Ink(2, place)
        fun shader(place: Int) = Ink(3, place)
    }
}

data class Font(
    val size: Float,
    val ink: Ink,
    val weight: Int = 400,
    val height: Float = 0f,
    val slanted: Boolean = false,
    val bits: Int = 0,
    val spacing: Float = 0f,
    val name: String = "",
    val behind: Ink = Ink.NONE,
)

class InlinePicture(
    val source: String,
    val width: Float,
    val height: Float,
    val fit: Int = 0,
    val tint: Ink = Ink.NONE,
    val corners: FloatArray = FloatArray(4),
    val about: String = "",
)

class Words(
    val font: Font,
    val pieces: List<Pair<String, Font>>,
    val align: Int = 0,
    val lines: Int = 0,
    val links: List<Int> = emptyList(),
    val pictures: Map<Int, InlinePicture> = emptyMap(),
    val selectable: Boolean = false,
) {
    constructor(text: String, font: Font, align: Int = 0, lines: Int = 0, selectable: Boolean = false) :
        this(font, listOf(text to font), align, lines, selectable = selectable)
}

class Skin(
    val fill: Ink = Ink.NONE,
    val second: Ink = Ink.NONE,
    val angle: Float = 0f,
    val corners: List<Float> = listOf(0f, 0f, 0f, 0f),
    val border: Float = 0f,
    val edge: Ink = Ink.NONE,
    val borderDash: Float = 0f,
    val blur: Float = 0f,
    val down: Float = 0f,
    val shadow: Ink = Ink.NONE,
    val opacity: Float = 1f,
    val scale: Float = 1f,
    val right: Float = 0f,
    val below: Float = 0f,
    val turn: Float = 0f,
    val behind: Float = 0f,
    val cutOff: Boolean = false,
    val cutTop: Float = 0f,
    val cutBottom: Float = 0f,
    val pressed: Press? = null,
) {
    class Press(
        val opacity: Float,
        val scale: Float,
        val fill: Ink,
        val corners: List<Float> = listOf(0f, 0f, 0f, 0f),
        val moves: List<Float> = listOf(0f, 0f, 0f),
    )
}

class Writer {
    private var bytes = ByteBuffer.allocateDirect(4096).order(ByteOrder.LITTLE_ENDIAN)
    val size get() = bytes.position()

    private fun space(size: Int): ByteBuffer {
        if (bytes.remaining() < size) {
            bytes.flip()
            bytes = ByteBuffer.allocateDirect((bytes.limit() + size) * 2).order(ByteOrder.LITTLE_ENDIAN).put(bytes)
        }
        return bytes
    }

    fun u8(value: Int) = apply { space(1).put(value.toByte()) }
    fun u16(value: Int) = apply { space(2).putShort(value.toShort()) }
    fun i32(value: Int) = apply { space(4).putInt(value) }
    fun f32(value: Float) = apply { space(4).putFloat(value) }
    fun f64(value: Double) = apply { space(8).putDouble(value) }
    fun bool(value: Boolean) = u8(if (value) 1 else 0)
    fun raw(data: ByteArray) = apply { i32(data.size); space(data.size).put(data) }
    fun text(value: String) = raw(value.toByteArray())
    fun ink(ink: Ink) = u8(ink.kind).i32(ink.value)

    fun font(font: Font) = text(font.name).f32(font.size).u16(font.weight).bool(font.slanted).f32(font.height)
        .f32(font.spacing).ink(font.ink).ink(font.behind).u8(font.bits)

    fun words(words: Words) = apply {
        font(words.font).u8(words.align).u16(words.lines).bool(words.selectable).u16(words.pieces.size)
        for ((index, piece) in words.pieces.withIndex()) {
            val picture = words.pictures[index]
            if (picture != null) {
                u8(1).text(picture.source).f32(picture.width).f32(picture.height).u8(picture.fit).ink(picture.tint)
                picture.corners.forEach(::f32)
                text(picture.about)
            } else {
                u8(0).text(piece.first).font(piece.second).u16(words.links.getOrElse(index) { 0 })
            }
        }
    }

    fun make(node: Int, part: Int) = u8(1).i32(node).u8(part)
    fun put(parent: Int, node: Int, index: Int) = u8(2).i32(parent).i32(node).i32(index)
    fun drop(node: Int) = u8(3).i32(node)
    fun place(node: Int, x: Int, y: Int, width: Int, height: Int, motion: Int = 0) =
        u8(4).i32(node).i32(x).i32(y).i32(width).i32(height).u16(motion)

    fun look(node: Int, skin: Skin, motion: Int = 0) = apply {
        u8(5).i32(node).ink(skin.fill).ink(skin.second).f32(skin.angle)
        skin.corners.forEach(::f32)
        f32(skin.border).ink(skin.edge).f32(skin.borderDash).f32(skin.blur).f32(skin.down).ink(skin.shadow)
        f32(skin.opacity).f32(skin.scale).f32(skin.right).f32(skin.below).f32(skin.turn).f32(skin.behind).bool(skin.cutOff).f32(skin.cutTop).f32(skin.cutBottom).bool(skin.pressed != null)
        skin.pressed?.let {
            f32(it.opacity).f32(it.scale).ink(it.fill)
            (it.corners + it.moves).forEach(::f32)
        }
        u16(motion)
    }

    fun show(node: Int, words: Words) = u8(6).i32(node).words(words)
    fun image(node: Int, source: String, fit: Int, tint: Ink = Ink.NONE, corner: Float = 0f,
              corners: FloatArray = FloatArray(4) { corner }) =
        u8(7).i32(node).text(source).u8(fit).ink(tint).apply { corners.forEach { f32(it) } }

    /** The caller writes the shapes. */
    fun canvas(node: Int, shapes: Int) = u8(8).i32(node).i32(shapes)
    fun ends(fill: Ink, line: Ink, width: Float, round: Boolean) =
        ink(fill).ink(line).f32(width).bool(round).u8(0).u8(0).u8(0)

    fun input(
        node: Int, run: Int, value: String, hint: String, font: Font, hintInk: Ink, kind: Int = 0, lines: Int = 1, on: Boolean = true,
        purpose: Int = 0, bits: Int = 0, most: Int = 0, enter: Int = 0,
    ) = u8(9).i32(node).i32(run).text(value).text(hint).font(font).ink(hintInk).u8(kind).u16(lines).bool(on).u8(purpose).u8(bits).u16(most).u8(enter)

    fun scroll(node: Int, across: Boolean, width: Int, height: Int, clipCross: Boolean = true, bars: Boolean = false) =
        u8(10).i32(node).u8((if (across) 1 else 0) or (if (clipCross) 2 else 0) or (if (bars) 4 else 0)).i32(width).i32(height)
    fun scrollTo(node: Int, x: Int, y: Int, smooth: Boolean) = u8(11).i32(node).i32(x).i32(y).u8(if (smooth) 1 else 0)
    fun scrollTo(node: Int, x: Int, y: Int, way: Int) = u8(11).i32(node).i32(x).i32(y).u8(way)
    fun scrollBy(node: Int, x: Int, y: Int) = u8(18).i32(node).i32(x).i32(y)
    fun hears(node: Int, bits: Int) = u8(12).i32(node).u16(bits)
    fun says(node: Int, role: Int, state: Int = 0, label: String = "", value: String = "") =
        u8(13).i32(node).u8(role).u8(state).text(label).text(value)

    fun colours(table: IntArray) = apply { u8(14).u16(table.size); table.forEach(::i32) }
    fun motions(count: Int) = u8(15).u16(count)
    fun timed(ms: Float, x1: Float, y1: Float, x2: Float, y2: Float) = u8(1).f32(ms).f32(x1).f32(y1).f32(x2).f32(y2)
    fun spring(stiffness: Float, damping: Float) = u8(2).f32(stiffness).f32(damping)
    fun focus(node: Int) = u8(16).i32(node)
    /** The caller writes the follows. Each is a value, and what it goes along. */
    fun follows(node: Int, count: Int) = u8(19).i32(node).u8(count)
    fun follow(what: Int, along: Int, source: Int, points: List<Pair<Float, Float>>, again: Boolean = false) = apply {
        u8(what).u8(along).i32(source).bool(again).u16(points.size)
        for ((way, value) in points) f32(way).f32(value)
    }

    fun rest(node: Int, places: List<Float>, at: Int, tick: Boolean = false, settle: Int = 0) = apply {
        u8(if (tick) 27 else 20).i32(node).u16(places.size)
        places.forEach(::f32)
        u16(at).u16(settle)
    }

    fun offers(node: Int, vararg names: String) = apply {
        u8(22).i32(node).u8(names.size)
        names.forEach(::text)
    }

    fun tip(node: Int, words: String) = u8(24).i32(node).text(words)
    fun carries(node: Int, words: String) = u8(36).i32(node).text(words)
    fun aboveFlights(node: Int, above: Boolean) = u8(40).i32(node).bool(above)

    fun share(to: Int, from: Int, motion: Int = 0, along: Int = 0) = u8(25).i32(to).i32(from).u16(motion).u8(along)

    fun takesBack(takes: Boolean) = apply { u8(32).bool(takes) }

    fun select(node: Int, run: Int, from: Int, to: Int) = u8(35).i32(node).i32(run).i32(from).i32(to)

    fun marks(node: Int, vararg items: Pair<Int, Boolean>) = apply {
        u8(26).i32(node).u16(items.size)
        for ((at, past) in items) i32(at).bool(past)
    }

    fun scale(unit: Float, fontScale: Float) = u8(28).f32(unit).f32(fontScale)

    fun shaders(developing: Boolean, vararg sources: String) = apply {
        u8(29).bool(developing).u16(sources.size)
        sources.forEach(::text)
    }

    /** Starts a `paints` change; the caller writes [count] shader fills with [shaderFill]. */
    fun paints(count: Int) = u8(30).u16(count)

    fun shaderFill(program: Int, fallback: Ink, uniformCount: Int) =
        u16(program).ink(fallback).u8(uniformCount)

    fun uniformFloat(value: Float) = u8(0).f32(value)
    fun uniformColor(ink: Ink) = u8(1).ink(ink)
    fun uniformTrack(along: Int, source: Int, points: List<Pair<Float, Float>>, again: Boolean = false) = apply {
        u8(2).u8(along).i32(source).bool(again).u16(points.size)
        for ((way, value) in points) f32(way).f32(value)
    }
    fun uniformInt(value: Int) = u8(3).i32(value)

    fun zoom(node: Int, most: Float, now: Float = 1f) = u8(23).i32(node).f32(most).f32(now)

    fun phone(node: Int, name: String, data: ByteArray) = u8(17).i32(node).text(name).raw(data)

    /** A count in English, which is about the number that [words] ends with. */
    fun counting(
        node: Int, words: Words, from: Double, to: Double, run: Int, motion: Int, decimals: Int = 0, digits: String = "0123456789",
    ) = u8(31).i32(node).words(words).i32(run).u16(motion).f64(from).f64(to).u8(decimals)
        .text(digits).text(".").text(",").u8(3).u8(3).u8(1).text("-").text("").text("")

    fun question(width: Int, words: Words) = i32(width).words(words)

    /** What was written, and an empty writer again. It's good until the next write. */
    fun take(): ByteBuffer {
        bytes.flip()
        val block = bytes.slice()
        bytes.clear()
        return block
    }

    companion object {
        const val BOX = 1
        const val TEXT = 2
        const val IMAGE = 3
        const val CANVAS = 4
        const val INPUT = 5
        const val SCROLL = 6
        const val PHONE = 7
        const val HOLDER = 8
        const val COUNTING = 9

        fun block() = Writer().u8(1)
        fun questions(count: Int) = Writer().i32(count)
    }
}
