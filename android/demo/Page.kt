package drip.demo

import drip.renderer.Renderer
import java.nio.ByteBuffer
import kotlin.math.max
import kotlin.math.min

/** Stands in for the engine. It does with fixed code what a script and the engine's layout will do. */
class Page(private val renderer: Renderer, private val leave: () -> Unit, private val dark: (Boolean) -> Unit) {
    var bench: Bench? = null

    /** Without the blur, to see what it costs. */
    var flat = false

    // The window
    private var width = 0
    private var height = 0
    var unit = 1f
    var letters = 1f
    private var top = 0
    private var bottom = 0
    private var keyboard = 0
    private var night = false
    private var mirrored = false

    // The state that a script would hold
    private var built = false
    private var paper = false
    private var on = false
    private var taps = 0
    private var name = ""
    private var nameRun = 0
    private var note = ""
    private var noteRun = 0

    private var scrolled = 0
    private var inside = 0
    private var listTop = 0
    var rowHeight = 0
    private var shown = IntRange.EMPTY

    var out = Writer.block()

    fun hear(event: ByteBuffer) {
        when (event.get().toInt()) {
            1 -> tap(event.getInt())
            2 -> {
                taps = 0
                count()
            }
            4 -> {
                val node = event.getInt()
                event.getInt()
                if (node == SCROLL) {
                    scrolled = event.getInt()
                    rows()
                }
            }
            5 -> {
                val node = event.getInt()
                val run = event.getInt()
                val text = ByteArray(event.getInt()).also { event.get(it) }.decodeToString()
                if (node == NAME) {
                    name = text
                    nameRun = run
                    out.show(HELLO, Words(hello(), font(14, SOFT), lines = 1))
                } else if (node == NOTE) {
                    note = text
                    noteRun = run
                }
            }
            6 -> out.focus(0)
            8 -> leave()
            9 -> window(event)
        }
        if (out.size > 1) send()
    }

    private fun send() {
        renderer.present(out.take())
        out.u8(1)
    }

    private fun window(event: ByteBuffer) {
        val before = listOf(width, unit, letters, top, bottom, mirrored)
        width = event.getInt()
        height = event.getInt()
        unit = event.getFloat()
        letters = event.getFloat()
        event.getInt()
        top = event.getInt()
        event.getInt()
        bottom = event.getInt()
        keyboard = event.getInt()
        val wasNight = night
        night = event.get().toInt() == 1
        event.get()
        mirrored = event.get().toInt() == 1
        if (!built || night != wasNight) colours()
        if (!built || before != listOf(width, unit, letters, top, bottom, mirrored)) {
            if (built) out.drop(SCROLL).drop(BAR)
            build()
            built = true
        }
        out.place(SCROLL, 0, 0, width, height - keyboard)
        rows()
        bench?.start()
    }

    private fun colours() {
        val light = intArrayOf(
            0xFFF4F5F8.toInt(), 0xFFFFFFFF.toInt(), 0xFF16181D.toInt(), 0xFF5D6472.toInt(), 0xFF2B6CFF.toInt(),
            0xFFFFFFFF.toInt(), 0xFF17784A.toInt(), 0xFFC0322B.toInt(), 0x24101828, 0xFFDADDE5.toInt(), 0xCCF4F5F8.toInt(),
            0xFF7C4DFF.toInt(),
        )
        val black = intArrayOf(
            0xFF0F1115.toInt(), 0xFF1A1D24.toInt(), 0xFFF2F3F5.toInt(), 0xFFA3AAB8.toInt(), 0xFF7BA5FF.toInt(),
            0xFF0B1530.toInt(), 0xFF5CCB95.toInt(), 0xFFFF8A80.toInt(), 0x66000000, 0xFF333844.toInt(), 0xB30F1115.toInt(),
            0xFFB79CFF.toInt(),
        )
        val table = if (night) black else light
        if (paper) {
            table[PAGE] = if (night) 0xFF1B1712.toInt() else 0xFFF4ECD8.toInt()
            table[CARD] = if (night) 0xFF28221A.toInt() else 0xFFFBF6E9.toInt()
            table[ACCENT] = if (night) 0xFFFFB870.toInt() else 0xFF9A4B00.toInt()
            table[ON_ACCENT] = if (night) 0xFF2D1600.toInt() else 0xFFFFFFFF.toInt()
            table[GLASS] = if (night) 0xB31B1712.toInt() else 0xCCF4ECD8.toInt()
        }
        out.colours(table)
        dark(night)
    }

    // Layout

    fun px(units: Int) = Math.round(units * unit)
    fun font(size: Int, ink: Int, weight: Int = 400) =
        Font(size * unit * letters, Ink.at(ink), weight, height = Math.round(size * unit * letters * 1.4f).toFloat())

    private class Size(val width: Int, val height: Int)

    private fun size(words: Words, space: Int): Size {
        val answer = renderer.measure(Writer.questions(1).question(space, words).take())
        return Size(answer.getInt(), answer.getInt())
    }

    private var next = 1000

    /** Languages from right to left are mirrored here, and the renderer never knows. */
    fun place(node: Int, parentWidth: Int, x: Int, y: Int, width: Int, height: Int, motion: Int = 0) {
        out.place(node, if (mirrored) parentWidth - x - width else x, y, width, height, motion)
    }

    private var index = HashMap<Int, Int>()
    private fun add(parent: Int, part: Int, node: Int = next++): Int {
        val at = index[parent] ?: 0
        index[parent] = at + 1
        out.make(node, part).put(parent, node, at)
        return node
    }

    private fun box(parent: Int, outer: Int, x: Int, y: Int, width: Int, height: Int, skin: Skin, node: Int = next++): Int {
        add(parent, Writer.BOX, node)
        out.look(node, skin)
        place(node, outer, x, y, width, height)
        return node
    }

    /** Returns where it ends. */
    private fun text(parent: Int, outer: Int, x: Int, y: Int, space: Int, words: Words, node: Int = next++): Int {
        val size = size(words, space)
        add(parent, Writer.TEXT, node)
        out.show(node, words)
        place(node, outer, x, y, if (words.align == 0) size.width else space, size.height)
        return y + size.height
    }

    private fun round(units: Int) = List(4) { px(units).toFloat() }

    private fun card(pressed: Boolean) = Skin(
        fill = Ink.at(CARD), corners = round(16), blur = px(16).toFloat(), down = px(4).toFloat(), shadow = Ink.at(SHADE),
        pressed = if (pressed) Skin.Press(1f, 0.97f, Ink.at(CARD)) else null,
    )

    private fun button(parent: Int, outer: Int, x: Int, y: Int, words: Words, skin: Skin, node: Int, says: Int = 1): Int {
        val size = size(words, -1)
        val width = size.width + px(32)
        val height = max(px(48), size.height + px(16))
        box(parent, outer, x, y, width, height, skin, node)
        text(node, width, px(16), (height - size.height) / 2, size.width, words)
        out.hears(node, 1).says(node, says)
        return x + width
    }

    private fun build() {
        index.clear()
        shown = IntRange.EMPTY
        out.motions(3).timed(200f, 0.2f, 0f, 0f, 1f).spring(500f, 26f).timed(250f, 0.4f, 0f, 0.2f, 1f)
        out.look(0, Skin(fill = Ink.at(PAGE)))
        out.make(SCROLL, Writer.SCROLL).put(0, SCROLL, 0).hears(SCROLL, 16)

        // The bar at the top lets the page shine through.
        val title = Words(say("Attendance", "الحضور"), font(20, INK, 700))
        val titleSize = size(title, -1)
        val barHeight = top + max(px(56), titleSize.height + px(16))
        out.make(BAR, Writer.BOX).put(0, BAR, 1).place(BAR, 0, 0, width, barHeight)
        out.look(BAR, Skin(fill = Ink.at(GLASS), behind = if (flat) 0f else px(18).toFloat()))
        val middle = top + (barHeight - top - titleSize.height) / 2
        text(BAR, width, px(16), middle, titleSize.width, title, TITLE)
        out.says(TITLE, 5)

        val gap = px(16)
        val space = width - 2 * gap
        var y = barHeight + gap

        y = course(y, gap, space, say("Linear algebra", "الجبر الخطي"), "82%", GOOD, first = true) + gap
        y = course(y, gap, space, say("Operating systems and a name that needs two lines", "نظم التشغيل واسم طويل يحتاج إلى سطرين"), "68%", BAD, first = false) + gap

        // Chips, in a scroll box of their own that goes across
        val chips = add(SCROLL, Writer.SCROLL)
        out.hears(chips, 0)
        var x = gap
        var chipHeight = 0
        val plain = Skin(
            fill = Ink.at(CARD), corners = round(99), border = px(1).toFloat(), edge = Ink.at(LINE),
            pressed = Skin.Press(0.6f, 1f, Ink.at(CARD)),
        )
        val names = List(9) { say("Week ${it + 1}", "الأسبوع ${it + 1}") }
        val chipsWidth = 2 * gap + names.sumOf { size(Words(it, font(14, INK)), -1).width + px(32) } + px(8) * 8
        for (name in names) {
            val words = Words(name, font(14, INK))
            chipHeight = max(px(48), size(words, -1).height + px(16))
            x = button(chips, chipsWidth, x, 0, words, plain, next++) + px(8)
        }
        out.place(chips, 0, y, width, chipHeight).scroll(chips, true, chipsWidth, chipHeight)
        if (mirrored) out.scrollTo(chips, chipsWidth, 0, false)
        y += chipHeight + gap

        y = form(y, gap, space) + gap
        y = toggle(y, gap, space) + gap
        y = chart(y, gap, space) + gap
        y = picture(y, gap, space) + gap

        y = text(SCROLL, width, gap, y, space, Words(say("1,000 students", "1,000 طالب"), font(18, INK, 700)), HEADING) + px(8)
        out.says(HEADING, 5)
        rowHeight = size(Words("X", font(16, INK)), -1).height + size(Words("X", font(13, SOFT)), -1).height + px(20)
        listTop = y
        inside = y + rowHeight * ROWS + bottom
        add(SCROLL, Writer.BOX, LIST)
        out.place(LIST, 0, listTop, width, rowHeight * ROWS)
        out.scroll(SCROLL, false, width, inside).scrollTo(SCROLL, 0, scrolled, false)
    }

    private fun course(y: Int, x: Int, space: Int, name: String, percent: String, ink: Int, first: Boolean): Int {
        val pad = px(16)
        val node = if (first) CARD_1 else next++
        add(SCROLL, Writer.BOX, node)
        val number = Words(percent, font(24, ink, 700))
        val numberSize = size(number, -1)
        text(node, space, space - pad - numberSize.width, pad, -1, number)
        var end = text(node, space, pad, pad, space - 3 * pad - numberSize.width, Words(name, font(18, INK, 600)))
        val soft = font(14, SOFT)
        val pieces = listOf(
            say("Attended ", "حضرت ") to soft, "41" to font(14, INK, 700), say(" of ", " من ") to soft,
            "50" to font(14, INK, 700), say(" classes, ", " درسًا، ") to soft,
            say("today", "اليوم") to font(14, ACCENT).copy(bits = 1),
        )
        end = max(end, pad + numberSize.height)
        end = text(node, space, pad, end + px(4), space - 2 * pad, Words(soft, pieces))
        if (first) {
            countTop = end + px(4)
            end = text(node, space, pad, countTop, space - 2 * pad, counted(), COUNT)
        }
        out.look(node, card(true), 1).hears(node, 3).says(node, 1)
        place(node, width, x, y, space, end + pad)
        return y + end + pad
    }

    private fun counted() = Words(say("Tapped $taps times, a long press clears it", "النقرات: $taps"), font(14, SOFT), lines = 1)

    private fun count() {
        val words = counted()
        // The card is as wide as the page without its edges.
        val card = width - 2 * px(16)
        val size = size(words, card - 2 * px(16))
        out.show(COUNT, words)
        place(COUNT, card, px(16), countTop, size.width, size.height)
    }

    private var countTop = 0

    private fun form(y: Int, x: Int, space: Int): Int {
        val pad = px(16)
        val card = add(SCROLL, Writer.BOX)
        out.look(card, card(false))
        val inner = space - 2 * pad
        val field = Skin(corners = round(10), border = px(1).toFloat(), edge = Ink.at(LINE), fill = Ink.at(PAGE))
        val line = size(Words("X", font(16, INK)), -1).height
        var end = pad
        for ((node, label) in listOf(NAME to say("Your name", "اسمك"), PASSWORD to say("Password", "كلمة المرور"), NOTE to say("Note", "ملاحظة"))) {
            end = text(card, space, pad, end, inner, Words(label, font(13, SOFT, 600))) + px(6)
            val tall = if (node == NOTE) line * 3 + px(24) else max(px(48), line + px(24))
            val frame = box(card, space, pad, end, inner, tall, field)
            add(frame, Writer.INPUT, node)
            when (node) {
                NAME -> out.input(node, nameRun, name, say("As on your card", "كما في بطاقتك"), font(16, INK), Ink.at(SOFT))
                PASSWORD -> out.input(node, 0, "", "", font(16, INK), Ink.at(SOFT), kind = 3)
                else -> out.input(node, noteRun, note, say("Several lines", "عدة أسطر"), font(16, INK), Ink.at(SOFT), lines = 0)
            }
            out.says(node, 0, 0, label)
            place(node, inner, px(12), px(12), inner - px(24), tall - px(24))
            end += tall + px(12)
            if (node == NAME) {
                val hello = Words(hello(), font(14, SOFT), lines = 1)
                add(card, Writer.TEXT, HELLO)
                out.show(HELLO, hello)
                val height = size(hello, inner).height
                place(HELLO, space, pad, end - px(6), inner, height)
                end += height
            }
        }
        place(card, width, x, y, space, end + px(4))
        return y + end + px(4)
    }

    private fun hello() = if (name.isEmpty()) say("Nobody yet", "لا أحد بعد") else say("Hello $name", "مرحبًا $name")

    private fun toggle(y: Int, x: Int, space: Int): Int {
        val pad = px(16)
        val words = Words(say("Tell me before a class", "ذكّرني قبل الدرس"), font(16, INK))
        val size = size(words, space - 3 * pad - px(52))
        val height = max(px(56), size.height + 2 * pad)
        box(SCROLL, width, x, y, space, height, card(true), SWITCH)
        text(SWITCH, space, pad, (height - size.height) / 2, space - 3 * pad - px(52), words)
        box(SWITCH, space, space - pad - px(52), (height - px(32)) / 2, px(52), px(32), Skin(), TRACK)
        val knob = Skin(
            fill = Ink.at(CARD), corners = round(99), blur = px(4).toFloat(), down = px(1).toFloat(), shadow = Ink.at(SHADE),
        )
        box(TRACK, px(52), 0, 0, 0, 0, knob, KNOB)
        out.hears(SWITCH, 1)
        switch(0)
        return y + height
    }

    private fun switch(motion: Int) {
        out.look(TRACK, Skin(fill = Ink.at(if (on) ACCENT else LINE), corners = round(99)), motion)
        place(KNOB, px(52), if (on) px(24) else px(4), px(4), px(24), px(24), if (motion == 0) 0 else 2)
        out.says(SWITCH, 2, 1 or if (on) 2 else 0)
    }

    private fun chart(y: Int, x: Int, space: Int): Int {
        val pad = px(16)
        val height = px(160)
        val card = box(SCROLL, width, x, y, space, height + 2 * pad, card(false))
        val inner = space - 2 * pad
        val chart = add(card, Writer.CANVAS)
        val bars = listOf(0.5f, 0.7f, 0.65f, 0.9f, 0.8f, 0.95f, 0.6f)
        val step = inner / 7f
        out.canvas(chart, 1 + bars.size + 1 + bars.size)
        out.u8(1).f32(0f).f32(height - 1f).f32(inner.toFloat()).f32(height - 1f).ends(Ink.NONE, Ink.at(LINE), unit, false)
        for ((i, bar) in bars.withIndex()) {
            out.u8(2).f32(i * step + step * 0.2f).f32(height * (1 - bar)).f32(step * 0.6f).f32(height * bar).f32(4 * unit)
                .ends(Ink.at(if (bar < 0.65f) BAD else ACCENT), Ink.NONE, 0f, false)
        }
        out.u8(4).i32(bars.size)
        for ((i, bar) in bars.withIndex()) out.u8(if (i == 0) 0 else 1).f32(i * step + step / 2).f32(height * (1 - bar * 0.8f))
        out.ends(Ink.NONE, Ink.at(SECOND), 3 * unit, true)
        for ((i, bar) in bars.withIndex()) {
            out.u8(3).f32(i * step + step / 2).f32(height * (1 - bar * 0.8f)).f32(5 * unit).ends(Ink.at(CARD), Ink.at(SECOND), 2 * unit, false)
        }
        out.says(chart, 6, 0, say("Attendance of seven weeks, between 50 and 95 percent", "حضور سبعة أسابيع"))
        place(chart, space, pad, pad, inner, height)
        return y + height + 2 * pad
    }

    private fun picture(y: Int, x: Int, space: Int): Int {
        val half = (space - px(16)) / 2
        val words = Words(say("Colours", "الألوان"), font(15, ACCENT, 600))
        val button = max(px(48), size(words, -1).height + px(16))
        val time = Math.round(32 * unit * letters)
        val tall = 3 * px(16) + button + time
        val left = box(SCROLL, width, x, y, half, tall, Skin(corners = listOf(28, 6, 28, 6).map { px(it).toFloat() }, cutOff = true, fill = Ink.at(LINE)))
        val image = add(left, Writer.IMAGE)
        out.image(image, "hills.png", 1).says(image, 6, 0, say("Green hills", "تلال خضراء")).place(image, 0, 0, half, tall)

        val right = box(
            SCROLL, width, x + half + px(16), y, half, tall,
            Skin(fill = Ink.at(ACCENT), second = Ink.at(SECOND), angle = 135f, corners = round(20)),
        )
        val clock = add(right, Writer.PHONE)
        out.phone(clock, "clock", "HH:mm".toByteArray()).place(clock, px(16), px(16), half - px(32), time)
        val skin = Skin(
            fill = Ink.at(ON_ACCENT), corners = round(12), pressed = Skin.Press(0.8f, 0.97f, Ink.at(ON_ACCENT)),
        )
        button(right, half, px(16), tall - px(16) - button, words, skin, SWAP)
        return y + tall
    }

    // The list. Only rows near the window exist.

    private fun rows() {
        if (rowHeight == 0) return
        val first = max(0, (scrolled - height - listTop) / rowHeight)
        val last = min(ROWS - 1, (scrolled + 2 * height - listTop) / rowHeight)
        val wanted = if (last < 0 || first > last) IntRange.EMPTY else first..last
        if (wanted == shown) return
        for (row in shown) if (row !in wanted) out.drop(ROW + row * 10)
        var at = 0
        for (row in wanted) {
            if (row !in shown) row(LIST, row, at, row * rowHeight)
            at++
        }
        shown = wanted
    }

    fun row(parent: Int, row: Int, index: Int, y: Int) {
        val node = ROW + row * 10
        val pad = px(16)
        val round = px(40)
        out.make(node, Writer.BOX).put(parent, node, index).place(node, 0, y, width, rowHeight)
        out.look(node, Skin(pressed = Skin.Press(1f, 1f, Ink.at(LINE)))).hears(node, 1)
        out.make(node + 1, Writer.BOX).put(node, node + 1, 0).look(node + 1, Skin(fill = Ink.at(if (row % 3 == 0) SECOND else ACCENT), corners = round(99)))
        val letter = Words(('A' + row % 26).toString(), font(16, ON_ACCENT, 600).copy(size = 16 * unit, height = 0f), align = 1)
        val name = Words(say("Student ${row + 1}", "الطالب ${row + 1}"), font(16, INK), lines = 1)
        val more = Words(say("${60 + row * 7 % 40}% in ${3 + row % 5} courses", "${60 + row * 7 % 40}% في ${3 + row % 5} مواد"), font(13, SOFT), lines = 1)
        val answer = renderer.measure(
            Writer.questions(3).question(round, letter).question(width - round - 3 * pad, name).question(width - round - 3 * pad, more).take(),
        )
        val sizes = List(3) { Size(answer.getInt(), answer.getInt()).also { answer.getInt() } }
        out.make(node + 2, Writer.TEXT).put(node + 1, node + 2, 0).show(node + 2, letter)
            .place(node + 2, 0, (round - sizes[0].height) / 2, round, sizes[0].height)
        out.make(node + 3, Writer.TEXT).put(node, node + 3, 1).show(node + 3, name)
        out.make(node + 4, Writer.TEXT).put(node, node + 4, 2).show(node + 4, more)
        place(node + 1, width, pad, (rowHeight - round) / 2, round, round)
        place(node + 3, width, round + 2 * pad, px(10), sizes[1].width, sizes[1].height)
        place(node + 4, width, round + 2 * pad, px(10) + sizes[1].height, sizes[2].width, sizes[2].height)
        out.make(node + 5, Writer.BOX).put(node, node + 5, 3).look(node + 5, Skin(fill = Ink.at(LINE)))
            .place(node + 5, 0, rowHeight - 1, width, 1)
    }

    private fun tap(node: Int) {
        when (node) {
            CARD_1 -> {
                taps++
                count()
            }
            SWITCH -> {
                on = !on
                switch(1)
            }
            SWAP -> {
                paper = !paper
                colours()
            }
        }
    }

    private fun say(english: String, arabic: String) = if (mirrored) arabic else english

    companion object {
        const val PAGE = 0
        const val CARD = 1
        const val INK = 2
        const val SOFT = 3
        const val ACCENT = 4
        const val ON_ACCENT = 5
        const val GOOD = 6
        const val BAD = 7
        const val SHADE = 8
        const val LINE = 9
        const val GLASS = 10
        const val SECOND = 11

        const val ROWS = 1000
        const val SCROLL = 1
        const val BAR = 2
        const val TITLE = 3
        const val HEADING = 4
        const val LIST = 5
        const val CARD_1 = 6
        const val COUNT = 7
        const val NAME = 8
        const val PASSWORD = 9
        const val NOTE = 10
        const val HELLO = 11
        const val SWITCH = 12
        const val TRACK = 13
        const val KNOB = 14
        const val SWAP = 15
        const val ROW = 100_000
    }
}
