package drip.renderer

import android.view.View
import java.nio.ByteBuffer
import java.nio.ByteOrder

internal const val BOX = 1
internal const val TEXT = 2
internal const val IMAGE = 3
internal const val CANVAS = 4
internal const val INPUT = 5
internal const val SCROLL = 6
internal const val PHONE = 7
internal const val HOLDER = 8
internal const val COUNTING = 9

/** One node. The engine's thread owns the first half and the main thread the second. */
internal class Node(val id: Int, val part: Int) {
    var parent: Node? = null
    val children = ArrayList<Node>(0)
    var paragraph: Paragraph? = null
    val isBox get() = part == BOX || part == HOLDER
    val canFade get() = part == TEXT || part == CANVAS || part == COUNTING

    /** Without a place there is no limit. */
    var width = -1
    var lines: Lines? = null

    var view: View? = null
    var place: Placing? = null
}

/** One change that was read and found good. What the fields mean depends on [kind]. */
internal class Change(
    val kind: Int,
    val node: Node?,
    val value: Any? = null,
    val a: Int = 0,
    val b: Int = 0,
    val c: Int = 0,
    val d: Int = 0,
    val flag: Boolean = false,
    val motion: Motion? = null,
    val other: Node? = null,
)

internal const val MAKE = 1
internal const val PUT = 2
internal const val DROP = 3
internal const val PLACE = 4
internal const val LOOK = 5
internal const val SHOW_TEXT = 6
internal const val SHOW_IMAGE = 7
internal const val SHOW_CANVAS = 8
internal const val SHOW_INPUT = 9
internal const val SHOW_SCROLL = 10
internal const val SCROLL_TO = 11
internal const val HEARS = 12
internal const val SAYS = 13
internal const val COLOURS = 14
internal const val MOTIONS = 15
internal const val FOCUS = 16
internal const val SHOW_PHONE = 17
internal const val SCROLL_BY = 18
internal const val FOLLOW = 19
internal const val REST = 20
internal const val LIGHT = 21
internal const val OFFERS = 22
internal const val ZOOM = 23
internal const val TIP = 24
internal const val SHARE = 25
internal const val MARKS = 26
internal const val REST_TICK = 27
internal const val SCALE = 28
internal const val SHADERS = 29
internal const val PAINTS = 30
internal const val SHOW_COUNT = 31
internal const val TAKES_BACK = 32
internal const val SLIP = 33
internal const val EVENT = 34
internal const val SELECT = 35
internal const val CARRIES = 36
internal const val OUTLINE = 37
internal const val EFFECTS = 38
internal const val CAPTURE = 39
internal const val ABOVE_FLIGHTS = 40

internal const val KEYBOARD_MOTION = 65535

internal const val TAP = 1
internal const val LONG = 2
internal const val DRAG_ACROSS = 4
internal const val DRAG_DOWN = 8
internal const val SCROLLING = 16
internal const val AFTER_SCROLLS = 32
internal const val TOUCH = 64
internal const val TAP_TWICE = 128
internal const val STROKES = 256
internal const val TAKES = 512

/**
 * Reads blocks on the engine's thread, and checks them against the nodes that exist. Everything that can be wrong is found
 * here, where the position is known, so showing a change can't fail.
 */
internal class Tree(private val texts: Texts, private val phones: Set<String>) {
    val window = Node(0, BOX)
    private val nodes = HashMap<Int, Node>().also { it[0] = window }
    private var motions = emptyList<Motion>()
    private var colours = 0
    private var shaders = 0
    private var paints = 0
    private var shaderCompiler: ShaderCompiler? = null
    private var mirrored = false

    /** Texts whose words or width have changed in this block. */
    private val unsettled = LinkedHashSet<Node>()

    /** The changes up to the end or the first mistake, which is given to [failed]. */
    fun read(block: ByteBuffer, failed: (BadBytes) -> Unit): List<Change> {
        val changes = ArrayList<Change>()
        val reader = Reader(block)
        if (texts.direction() != mirrored) {
            mirrored = !mirrored
            nodes.values.filterTo(unsettled) { it.paragraph != null }
        }
        try {
            val version = reader.u8()
            if (version != 1) reader.fail("version $version isn't known here", 0)
            while (!reader.ended) reader.change(changes)
            if (reader.highestColour >= colours) {
                reader.fail("the table of colours has no place ${reader.highestColour}", reader.highestColourAt)
            }
            if (reader.highestPaint >= paints) {
                reader.fail("the table of shaders has no place ${reader.highestPaint}", reader.highestPaintAt)
            }
        } catch (mistake: BadBytes) {
            failed(mistake)
        }
        for (node in unsettled) {
            val paragraph = node.paragraph ?: continue
            val lines = texts.lines(paragraph, node.width)
            if (lines === node.lines) continue
            node.lines = lines
            changes += Change(SHOW_TEXT, node, lines)
        }
        unsettled.clear()
        return changes
    }

    private fun Reader.change(changes: ArrayList<Change>) {
        val start = at
        when (val kind = u8()) {
            MAKE -> {
                val id = i32()
                val part = u8()
                if (part !in BOX..COUNTING) fail("there is no part $part", at - 1)
                if (id in nodes) fail("node ${id.toUInt()} exists already", start + 1)
                val node = Node(id, part)
                nodes[id] = node
                changes += Change(kind, node)
            }
            PUT -> {
                val parent = node()
                val nodeAt = at
                val node = child()
                val index = i32()
                val old = node.parent
                val count = parent.children.size - if (old === parent) 1 else 0
                if (!parent.isBox && parent.part != SCROLL) fail("a part ${parent.part} has no children", start + 1)
                checkPlace(parent, node, nodeAt)
                if (index !in 0..count) fail("the index is ${index.toUInt()}, but there are $count others", at - 4)
                old?.children?.remove(node)
                parent.children.add(index, node)
                node.parent = parent
                changes += Change(kind, node, a = index, other = parent)
            }
            DROP -> {
                val node = child()
                node.parent?.children?.remove(node)
                node.parent = null
                forget(node)
                changes += Change(kind, node)
            }
            PLACE -> {
                val node = child()
                val x = pixels()
                val y = pixels()
                val width = pixels(0)
                val height = pixels(0)
                val motionNumber = u16()
                val alongKeyboard = motionNumber == KEYBOARD_MOTION
                val motion = if (alongKeyboard) {
                    null
                } else {
                    if (motionNumber > motions.size) fail("the table of motions has no $motionNumber", at - 2)
                    if (motionNumber == 0) null else motions[motionNumber - 1]
                }
                if (node.paragraph != null && node.width != width) unsettled += node
                node.width = width
                changes += Change(kind, node, null, x, y, width, height, flag = alongKeyboard, motion = motion)
            }
            LOOK -> {
                val node = node()
                if (!node.isBox && !node.canFade) fail("node ${node.id.toUInt()} is a part ${node.part}, not a box, text or canvas", start + 1)
                changes += Change(kind, node, look(), motion = motionAt())
            }
            SHOW_TEXT -> {
                val node = node(TEXT)
                node.paragraph = paragraph()
                unsettled += node
            }
            SHOW_IMAGE -> changes += Change(kind, node(IMAGE), Picture(
                text(), u8(2, "a fit"), colour(), FloatArray(4) { f32(0f, 100_000f, "a corner") },
            ))
            SHOW_CANVAS -> changes += Change(kind, node(CANVAS), shapes())
            SHOW_INPUT -> {
                val node = node(INPUT)
                val run = i32()
                val value = text()
                val hint = text()
                val style = style()
                val ink = colour()
                val keyboard = u8(6, "a kind").also { if (it == 3) fail("a kind can't be 3", at - 1) }
                val form = Form(
                    hint, style, texts.face(style), ink, keyboard, u16(), bool(), u8(4, "what a field is for"), u8(15, "the bits of a field"), u16(),
                    u8(5, "an enter key"),
                )
                changes += Change(kind, node, Field(run, value, form))
            }
            SHOW_SCROLL -> {
                val node = node(SCROLL)
                val flags = u8(7, "flags for a scroll")
                changes += Change(
                    kind, node,
                    a = pixels(0), b = pixels(0),
                    c = flags and 6,
                    flag = flags and 1 != 0,
                )
            }
            SCROLL_TO -> changes += Change(kind, node(SCROLL), a = pixels(), b = pixels(), c = u8(2, "a scroll way"))
            HEARS -> {
                val node = node()
                val bitsAt = at
                val bits = u16()
                val able = when (node.part) {
                    BOX, HOLDER -> TAP or LONG or DRAG_ACROSS or DRAG_DOWN or AFTER_SCROLLS or TOUCH or TAP_TWICE or STROKES or TAKES
                    SCROLL -> SCROLLING
                    else -> 0
                }
                if (able == 0 || bits and able.inv() != 0) fail("a part ${node.part} can't hear ${bits and able.inv()}", bitsAt)
                changes += Change(kind, node, a = bits)
            }
            SAYS -> changes += Change(kind, child(), Says(u8(10, "a role"), u8(127, "a state"), text(), text()))
            COLOURS -> {
                val table = IntArray(u16())
                for (i in table.indices) table[i] = i32()
                colours = table.size
                changes += Change(kind, null, table)
            }
            MOTIONS -> motions = List(u16()) { motion() }
            SHADERS -> {
                val developing = bool()
                val count = u16()
                val sources = ArrayList<String>(count)
                repeat(count) { sources += text() }
                shaders = count
                val compiler = shaderCompiler ?: ShaderCompiler().also { shaderCompiler = it }
                changes += Change(kind, null, compiler.compileAll(sources, developing))
            }
            PAINTS -> {
                val count = u16()
                val list = ArrayList<ShaderFill>(count)
                repeat(count) {
                    list += shaderFill(shaders) { nodes[it] ?: fail("there is no node ${it.toUInt()}") }
                }
                paints = count
                changes += Change(kind, null, list)
            }
            FOCUS -> changes += Change(kind, node().takeIf { it !== window })
            SHOW_PHONE -> {
                val node = node(PHONE, HOLDER)
                val nameAt = at
                val name = text()
                if (name !in phones) fail("this app has no view \"$name\"", nameAt)
                changes += Change(kind, node, PhoneData(name, raw()))
            }
            LIGHT -> {
                val flagsAt = at
                val flags = u8()
                if (flags > 3) fail("a light byte that isn't 0 to 3", flagsAt)
                changes += Change(kind, null, a = flags)
            }
            TAKES_BACK -> changes += Change(kind, null, flag = bool())
            SCALE -> changes += Change(kind, null, floatArrayOf(f32(0.001f, 100f, "a unit"), f32(0.001f, 100f, "a font scale")))
            ZOOM -> {
                val node = child()
                if (node.part != BOX) fail("a part ${node.part} can't be zoomed", start + 1)
                val most = f32(1f, 100f, "a scale")
                changes += Change(kind, node, floatArrayOf(most, f32(1f, most, "a scale")))
            }
            EFFECTS -> {
                val node = child()
                if (!node.isBox) fail("a part ${node.part} can't have effects", start + 1)
                changes += Change(kind, node, effects())
            }
            CAPTURE -> {
                val tokenAt = at
                val token = i32()
                if (token == 0) fail("a capture token can't be 0", tokenAt)
                val node = child()
                changes += Change(kind, node, a = token)
            }
            ABOVE_FLIGHTS -> {
                val node = child()
                if (!node.isBox) fail("a part ${node.part} can't stay above flights", start + 1)
                changes += Change(kind, node, flag = bool())
            }
            OFFERS -> {
                val node = child()
                if (!node.isBox) fail("a part ${node.part} offers nothing", start + 1)
                changes += Change(kind, node, List(u8()) { text() })
            }
            TIP -> {
                val node = child()
                if (!node.isBox) fail("a part ${node.part} has no tooltip", start + 1)
                changes += Change(kind, node, text())
            }
            CARRIES -> {
                val node = child()
                if (!node.isBox) fail("a part ${node.part} carries nothing", start + 1)
                changes += Change(kind, node, text())
            }
            SHARE -> {
                val to = child()
                if (!to.isBox) fail("a part ${to.part} can't be shared", start + 1)
                val fromAt = at
                val from = child()
                if (!from.isBox) fail("a part ${from.part} can't be shared", fromAt)
                if (from === to) fail("node ${to.id.toUInt()} can't be shared with itself", fromAt)
                val motion = motionAt()
                val along = u8(1, "a shared way")
                changes += Change(kind, to, a = along, motion = motion, other = from)
            }
            MARKS -> {
                val node = node(SCROLL)
                val count = u16()
                val places = IntArray(count)
                val past = BooleanArray(count)
                for (i in 0 until count) {
                    places[i] = pixels()
                    past[i] = bool()
                }
                changes += Change(kind, node, Marks(places, past))
            }
            FOLLOW -> {
                val node = child()
                if (!node.isBox && !node.canFade) fail("a part ${node.part} can't follow anything", start + 1)
                val count = u8()
                val follows = ArrayList<Follow>(count)
                repeat(count) {
                    val follow = follow { nodes[it] ?: fail("there is no node ${it.toUInt()}") }
                    if (!node.isBox && follow.what != Follow.OPACITY) fail("a part ${node.part} follows only opacity", start + 1)
                    follows += follow
                }
                changes += Change(kind, node, follows)
            }
            REST, REST_TICK -> {
                val node = child()
                if (!node.isBox && node.part != SCROLL) fail("a part ${node.part} rests nowhere", start + 1)
                changes += Change(REST, node, rest(kind == REST_TICK) { motionAt() })
            }
            SLIP -> {
                val node = child()
                if (!node.isBox) fail("no bar goes away with a part ${node.part}", start + 1)
                val height = f32(0f, Follow.MOST, "the height of a bar")
                val place = u8(2, "a place for a bar")
                val flags = u8(3, "flags for a bar")
                changes += Change(kind, node, height, a = place, b = flags)
            }
            EVENT -> {
                val event = i32()
                changes += Change(kind, null, f32(-Follow.MOST, Follow.MOST, "the number of an event"), a = event)
            }
            OUTLINE -> {
                val node = child()
                if (!node.isBox) fail("a part ${node.part} can't have an outline", start + 1)
                changes += Change(kind, node, outline())
            }
            SCROLL_BY -> changes += Change(kind, node(SCROLL), a = pixels(), b = pixels())
            SHOW_COUNT -> {
                val node = node(COUNTING)
                node.paragraph = paragraph()
                unsettled += node
                changes += Change(kind, node, count { motionAt() })
            }
            SELECT -> changes += Change(kind, node(INPUT), a = i32(), b = pixels(0), c = pixels(0))
            else -> fail("there is no change $kind", start)
        }
    }

    private fun Reader.node(): Node {
        val id = i32()
        return nodes[id] ?: fail("there is no node ${id.toUInt()}", at - 4)
    }

    private fun Reader.node(part: Int, orElse: Int = part): Node {
        val node = node()
        if (node.part != part && node.part != orElse) fail("node ${node.id.toUInt()} is a part ${node.part}, not $part", at - 4)
        return node
    }

    /** Any node but the window, which stays where it is. */
    private fun Reader.child(): Node {
        val node = node()
        if (node === window) fail("the window can't be moved or dropped", at - 4)
        return node
    }

    private fun Reader.motionAt(): Motion? {
        val number = u16()
        if (number > motions.size) fail("the table of motions has no $number", at - 2)
        return if (number == 0) null else motions[number - 1]
    }

    /** Android draws a tree by calling itself for each level, so one that is too deep would end the app. */
    private fun Reader.checkPlace(parent: Node, node: Node, nodeAt: Int) {
        var above = 1
        var step: Node? = parent
        while (step != null) {
            if (step === node) fail("node ${node.id.toUInt()} can't go into itself", nodeAt)
            above++
            step = step.parent
        }
        if (above + depth(node) > DEEPEST) fail("more than $DEEPEST nodes inside each other", nodeAt)
    }

    private fun depth(node: Node): Int = node.children.maxOfOrNull { 1 + depth(it) } ?: 0

    private fun forget(node: Node) {
        nodes.remove(node.id)
        unsettled.remove(node)
        for (child in node.children) forget(child)
    }

    companion object {
        /** The engine's own limit, and the window. */
        const val DEEPEST = 201
    }
}

/** Answers the questions of `measure`. The answer is good until the next one. */
internal class Measuring(private val texts: Texts) {
    private var answer = ByteBuffer.allocateDirect(1024).order(ByteOrder.LITTLE_ENDIAN)

    fun answer(questions: ByteBuffer): ByteBuffer {
        val reader = Reader(questions)
        texts.direction()
        answer.clear()
        val count = reader.i32()
        var read = 0
        while (read != count) {
            val space = reader.pixels(-2)
            val paragraph = reader.paragraph()
            if (answer.remaining() < 16) {
                answer.flip()
                answer = ByteBuffer.allocateDirect(answer.limit() * 2).order(ByteOrder.LITTLE_ENDIAN).put(answer)
            }
            if (space == -2) {
                answer.putInt(texts.widestWord(paragraph)).putInt(0).putInt(0).putInt(0)
            } else {
                val lines = texts.lines(paragraph, space)
                answer.putInt(lines.width).putInt(lines.height).putInt(lines.baseline).putInt(lines.lineCount)
            }
            read++
        }
        if (!reader.ended) reader.fail("the questions end here, but the bytes go on")
        answer.flip()
        return answer
    }
}
