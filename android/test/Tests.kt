package drip.test

import android.os.Build
import android.os.SystemClock
import android.view.KeyEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import drip.renderer.Motion
import drip.renderer.Movers
import drip.renderer.Spring
import drip.renderer.TextPart
import java.nio.ByteBuffer
import java.util.Random
import kotlin.math.abs

private const val RED = 0xFFFF0000
private const val GREEN = 0xFF00FF00
private const val BLUE = 0xFF0000FF

private val black = Font(40f, Ink.of(0xFF000000))
private fun filled(colour: Long) = Skin(fill = Ink.of(colour))

private fun Writer.box(parent: Int, node: Int, index: Int, x: Int, y: Int, width: Int, height: Int, skin: Skin = Skin()) =
    make(node, Writer.BOX).put(parent, node, index).look(node, skin).place(node, x, y, width, height)

private fun Writer.text(parent: Int, node: Int, index: Int, words: Words, x: Int, y: Int, width: Int, height: Int) =
    make(node, Writer.TEXT).put(parent, node, index).show(node, words).place(node, x, y, width, height)

private fun Writer.field(node: Int, y: Int, value: String = "", kind: Int = 0, lines: Int = 1, purpose: Int = 0, bits: Int = 0, most: Int = 0, enter: Int = 0) =
    make(node, Writer.INPUT).put(0, node, 0).place(node, 100, y, 800, 120)
        .input(node, 0, value, "hint", black, Ink.of(0xFF888888), kind, lines, true, purpose, bits, most, enter)

private fun Writer.frame(parent: Int, node: Int, index: Int, x: Int, y: Int, width: Int, height: Int, words: String = "at 0 0") =
    make(node, Writer.HOLDER).put(parent, node, index).place(node, x, y, width, height).phone(node, "frame", words.toByteArray())

private fun Writer.frame(node: Int, words: String) = phone(node, "frame", words.toByteArray())

/** A scroll box with ten boxes of 400 in it, numbered from 100 and all hearing taps. */
private fun Writer.list(node: Int = 1, across: Boolean = false, y: Int = 400) {
    make(node, Writer.SCROLL).put(0, node, 0).place(node, 0, y, 1000, 1000).hears(node, 16)
    scroll(node, across, if (across) 4000 else 1000, if (across) 1000 else 4000)
    for (i in 0 until 10) {
        val x = if (across) i * 400 else 0
        val pressed = Skin(fill = Ink.of(BLUE), pressed = Skin.Press(1f, 1f, Ink.of(RED)))
        box(node, 100 + i, i, x, if (across) 0 else i * 400, 390, 390, pressed).hears(100 + i, 1)
    }
}

/** The words of Android's own views, such as in a tooltip. */
private fun words(view: android.view.View): List<String> = when (view) {
    is android.widget.TextView -> listOf(view.text.toString())
    is android.view.ViewGroup -> (0 until view.childCount).flatMap { words(view.getChildAt(it)) }
    else -> emptyList()
}

/** A new field with the focus. An engine answers so many milliseconds later with what [script] makes of the text. */
private fun World.composes(node: Int, late: Long, script: (String) -> String): EditText {
    val clock = java.util.Timer(true)
    answer = { event ->
        if (event.startsWith("typed $node ")) {
            val (run, text) = event.removePrefix("typed $node ").split(" ", limit = 2)
            val block = Writer.block().input(node, run.toInt(), script(text), "hint", black, Ink.NONE).take()
            clock.schedule(object : java.util.TimerTask() {
                override fun run() = onEngine { renderer.present(block) }
            }, late)
        }
    }
    show { field(node, 300 + 200 * (node % 5)).focus(node) }
    heard("focus $node 1")
    SystemClock.sleep(300)
    return find(node) as EditText
}

/** Waits for the text, and looks whether it stays and the cursor is behind it. */
private fun World.holds(field: EditText, text: String) {
    try { until("\"$text\"", 3) { field.text.toString() == text } } catch (late: Wrong) { }
    SystemClock.sleep(300)
    same("$text ${text.length}", main { "${field.text} ${field.selectionStart}" }, "the field after $events")
}

val tests: List<Pair<String, World.() -> Unit>> = listOf(
    "places are those of the engine, also inside each other" to {
        show {
            box(0, 1, 0, 100, 300, 500, 400)
            box(1, 2, 0, -20, 30, 50, 60)
            text(2, 3, 0, Words("Hi", black), 5, 7, 200, 80)
        }
        same(listOf(100, 300, 500, 400), seen(1), "outer")
        same(listOf(80, 330, 50, 60), seen(2), "inner")
        same(listOf(85, 337, 200, 80), seen(3), "text")
    },

    "put takes a node out and then counts the index" to {
        show { for (i in 1..4) box(0, i, i - 1, 0, 0, 10, 10) }
        show { put(0, 1, 2) }
        same(listOf(2, 3, 1, 4), childrenOf(0))
        show { put(0, 4, 0) }
        same(listOf(4, 2, 3, 1), childrenOf(0))
        show { put(0, 4, 3) }
        same(listOf(2, 3, 1, 4), childrenOf(0))
        show { put(1, 4, 0) }
        same(listOf(2, 3, 1), childrenOf(0))
        same(listOf(4), childrenOf(1))
    },

    "a dropped node can come back as something else" to {
        show {
            box(0, 1, 0, 100, 400, 400, 400, Skin(fill = Ink.of(RED), opacity = 0.5f, scale = 2f)).hears(1, 3).says(1, 1, 8, "Old")
            text(1, 2, 0, Words("Old", black), 0, 0, 100, 60)
        }
        show { drop(1) }
        same(null, main { find(2) }, "the text inside")
        show { box(0, 2, 0, 100, 400, 400, 400) }
        val view = view(2)
        same(listOf(1f, 1f, false, null, 0), main { listOf(view.alpha, view.scaleX, view.isClickable, view.contentDescription, (view as android.view.ViewGroup).childCount) })
        tap(300, 600)
        same(emptyList<String>(), events.filter { it.startsWith("tap") })
    },

    "a field keeps its focus when it moves" to {
        show {
            box(0, 1, 0, 0, 300, 1000, 300)
            field(2, 700)
            focus(2)
        }
        heard("focus 2 1")
        show { put(1, 2, 0) }
        show { put(0, 2, 1) }
        same(true, main { find(2)!!.isFocused })
        same(listOf("focus 2 1"), events.filter { it.startsWith("focus") })
    },

    "taps and long presses" to {
        show {
            box(0, 1, 0, 100, 400, 400, 400).hears(1, 1)
            box(0, 2, 1, 600, 400, 400, 400).hears(2, 3)
            // One inside another: the inner one takes it.
            box(1, 3, 0, 200, 0, 200, 400).hears(3, 1)
        }
        tap(200, 600)
        heard("tap 1")
        tap(400, 600)
        heard("tap 3")
        down(800, 600)
        SystemClock.sleep(800)
        up(800, 600)
        heard("long 2")
        tap(800, 600)
        heard("tap 2")
        same(listOf("tap 1", "tap 3", "long 2", "tap 2"), events.filter { it.startsWith("tap") || it.startsWith("long") })
    },

    "a tooltip comes with a long press, and a tap goes to what is around it" to {
        show {
            box(0, 1, 0, 100, 400, 400, 400).hears(1, 1)
            box(1, 3, 0, 200, 0, 200, 400).tip(3, "Good signal")
            box(0, 2, 1, 600, 400, 400, 400).hears(2, 1).tip(2, "Remove")
        }
        fun tips() = main { android.view.inspector.WindowInspector.getGlobalWindowViews().filter { it !== find(1)!!.rootView }.flatMap(::words) }
        val seen = android.os.Build.VERSION.SDK_INT >= 29
        for ((x, words) in listOf(400 to "Good signal", 800 to "Remove")) {
            down(x, 600)
            SystemClock.sleep(800)
            if (seen) same(listOf(words), tips(), "after a long press")
            up(x, 600)
            settle()
        }
        same(emptyList<String>(), events.filter { it.startsWith("tap") }, "a long press is no tap")
        tap(400, 600)
        heard("tap 1")
        tap(800, 600)
        heard("tap 2")
        // The card says what is in it, and a button without words is called as its tooltip.
        same(listOf("Good signal", "Remove"), spoken().filter { it.isClickable }.map { it.contentDescription.toString() })
        show { tip(2, "").tip(3, "") }
        same(listOf(null, null), main { listOf(find(2)!!.tooltipText, find(3)!!.tooltipText) })
    },

    "a press shows without the engine and ends with the finger" to {
        show {
            colours(intArrayOf(BLUE.toInt(), RED.toInt()))
            val press = Skin.Press(1f, 0.9f, Ink.at(1), List(4) { 200f }, listOf(100f, 0f, 0f))
            box(0, 1, 0, 100, 400, 400, 400, Skin(fill = Ink.at(0), pressed = press)).hears(1, 1)
        }
        same(BLUE.toInt(), pixel(300, 600), "before")
        same(BLUE.toInt(), pixel(110, 410), "its corner before")
        val around = pixel(550, 600)
        down(300, 600)
        settle()
        same(RED.toInt(), pixel(300, 600), "while pressed")
        same(0.9f, main { find(1)!!.scaleX })
        same(RED.toInt(), pixel(550, 600), "it moved to the right")
        same(around, pixel(230, 430), "it's round")
        move(300, 600, 900, 1500)
        settle()
        same(BLUE.toInt(), pixel(300, 600), "after the finger left")
        same(BLUE.toInt(), pixel(110, 410), "its corner after that")
        same(around, pixel(550, 600), "it's back in its place")
        up(900, 1500)
        settle()
        same(emptyList<String>(), events.filter { it.startsWith("tap") })
    },

    "inside a scroll a press waits, and scrolling takes it away" to {
        show { list() }
        down(200, 600)
        same(false, main { find(100)!!.isPressed }, "at once")
        until("the press") { find(100)!!.isPressed }
        move(200, 600, 200, 400)
        same(false, main { find(100)!!.isPressed }, "after scrolling")
        up(200, 400)
        settle()
        same(emptyList<String>(), events.filter { it.startsWith("tap") })
        check(main { find(1)!!.scrollY } > 100) { "it didn't scroll" }
        tap(200, 900)
        check(events.any { it.startsWith("tap") }) { "a tap still works" }
    },

    "scrolling is told once for each frame and stays inside" to {
        show { list() }
        val frames = intArrayOf(0)
        main { renderer.view.viewTreeObserver.addOnPreDrawListener { frames[0]++; true } }
        drag(200, 1300, 200, 700)
        val told = events.filter { it.startsWith("scrolled 1") }
        val place = main { find(1)!!.scrollY }
        same("scrolled 1 0 $place", told.last())
        check(place in 540..600) { "it moved $place for a finger that moved 600: $told" }
        check(told.size <= frames[0]) { "${told.size} events in ${frames[0]} frames" }
        show { scrollTo(1, 0, 99_999, false) }
        same(3000, main { find(1)!!.scrollY })
        show { scrollTo(1, 0, 500, true) }
        until("the smooth scroll") { find(1)!!.scrollY == 500 }
        // Less inside than before
        show { scrollTo(1, 0, 3000, false).scroll(1, false, 1000, 1500) }
        same(500, main { find(1)!!.scrollY })
        heard("scrolled 1 0 500")
    },

    "a fling goes on after the finger, and a finger stops it without a tap" to {
        show { list().let { scroll(1, false, 1000, 200_000) } }
        down(200, 1300)
        move(200, 1300, 200, 700, 8, rest = false)
        up(200, 700)
        val first = main { find(1)!!.scrollY }
        until("the fling") { find(1)!!.scrollY > first + 300 }
        down(200, 700)
        val stopped = main { find(1)!!.scrollY }
        SystemClock.sleep(200)
        up(200, 700)
        same(stopped, main { find(1)!!.scrollY })
        same(emptyList<String>(), events.filter { it.startsWith("tap") })
    },

    // Nothing before Android 15 can be told, and the emulator has 60 Hz: this is what Drip asks for, and not what a phone does.
    "a page tells Android how fast it goes, less at the end of a fling and nothing at rest" to {
        if (Build.VERSION.SDK_INT >= 35) {
            show { list().let { scroll(1, false, 1000, 200_000) } }
            val told = ArrayList<Float>()
            var frames = 0
            main {
                val page = find(1)!!
                page.viewTreeObserver.addOnDrawListener {
                    frames++
                    page.frameContentVelocity.let { if (it > 0) told += it }
                }
            }
            down(200, 1300)
            move(200, 1300, 200, 700, 8, rest = false)
            val finger = main { told.size }
            check(finger > 0) { "a finger told nothing" }
            up(200, 700)
            until("the fling") { told.size > finger + 5 }
            var last = -1
            until("the end") { (find(1)!!.scrollY == last).also { last = find(1)!!.scrollY } }
            settle()
            val speeds = main { told.drop(finger) }
            val unit = main { activity.resources.displayMetrics.density }
            // Android gives the most above 300 units in a second, and 60 Hz below 125.
            check(speeds.max() > 300 * unit && speeds.last() < 125 * unit) { "$speeds" }
            val before = main { told.size to frames }
            main { find(1)!!.invalidate() }
            until("another frame") { frames > before.second }
            same(before.first, main { told.size }, "a page at rest")
        }
    },

    "scroll_by during a fling moves nothing that can be seen" to {
        show {
            make(1, Writer.SCROLL).put(0, 1, 0).place(1, 0, 400, 1000, 1000).hears(1, 16).scroll(1, false, 1000, 100_000)
            box(1, 2, 0, 0, 0, 1000, 10, filled(RED))
            scrollTo(1, 0, 20_000, false)
        }
        // Where the page is on the screen, and when, before each frame.
        val seen = ArrayList<Pair<Long, Int>>()
        main {
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                seen += android.view.animation.AnimationUtils.currentAnimationTimeMillis() to find(2)!!.top - find(1)!!.scrollY
                true
            }
        }
        var top = 0
        for (by in listOf(1500, -2500, 4000)) {
            seen.clear()
            down(200, 1300)
            move(200, 1300, 200, 800, 8, rest = false)
            up(200, 800)
            val until = main { find(1)!!.scrollY } + 300
            until("the fling") { find(1)!!.scrollY > until }
            top += by
            // All rows above got longer together, and the page as well.
            onEngine { renderer.present(Writer.block().scrollBy(1, 0, by).place(2, 0, top, 1000, 10).scroll(1, false, 1000, 100_000 + top).take()) }
            val count = main { seen.size }
            until("more of the fling") { seen.size > count + 5 }
            down(200, 800)
            up(200, 800)
            settle()
            val ways = main { seen.toList() }.zipWithNext { a, b -> (a.second - b.second) to (b.first - a.first) }.filter { it.second > 0 }
            for ((way, time) in ways) check(way >= 0 && way <= time * 12 + 100) { "by $by: $way pixels in $time ms, of $ways" }
        }
    },

    "scroll_by under a finger lets it go on, and scroll_to doesn't" to {
        show { list() }
        down(200, 1300)
        move(200, 1300, 200, 1100)
        settle()
        val before = main { find(1)!!.scrollY }
        check(abs(before - 179) < 3) { "it moved $before, but the finger 200 and 21 to begin" }
        show { scrollBy(1, 0, 700) }
        same(before + 700, main { find(1)!!.scrollY })
        move(200, 1100, 200, 1000)
        settle()
        check(abs(main { find(1)!!.scrollY } - before - 800) < 3) { "it moved from $before to ${main { find(1)!!.scrollY }}" }
        show { scrollTo(1, 0, 50, false) }
        move(200, 1000, 200, 700)
        up(200, 700)
        settle()
        same(50, main { find(1)!!.scrollY })
        // Kept inside only after the whole block, and told.
        show { scrollBy(1, 0, 5000).scroll(1, false, 1000, 9000) }
        same(5050, main { find(1)!!.scrollY })
        show { scrollBy(1, 0, 99_999) }
        heard("scrolled 1 0 8000")
    },

    "pager and sheet motions keep release speed and pause under a finger" to {
        var x = 0f
        val run = Spring(Movers()) { x = it }
        val timed = Motion.Timed(250L, android.view.animation.LinearInterpolator())
        run.go(40f, 140f, 4000f, timed)
        check(run.step(0) && x == 40f)
        check(run.step(1) && x in 43.8f..44f)
        run.hold()
        val held = x
        run.resume()
        check(run.step(501) && x == held)
        check(run.step(625) && x in 130f..140f)
        check(!run.step(750) && x == 140f)
        run.go(40f, 140f, 4000f, Motion.Spring(300f, 30f))
        check(run.step(0) && x == 40f)
        check(run.step(1) && x in 43.9f..44f)
        check(!run.step(2000) && x == 140f)
    },

    "a pager takes its time from rest and a sheet takes its spring" to {
        show {
            motions(2).timed(0f, 0f, 0f, 1f, 1f).spring(300f, 32f)
            make(50, Writer.SCROLL).put(0, 50, 0).place(50, 0, 0, 1000, 400)
                .scroll(50, true, 2000, 400).rest(50, listOf(0f, 1000f), 0)
            box(0, 1, 1, 0, 400, 1000, 1200).hears(1, 8).rest(1, listOf(0f, 500f), 0)
            follows(1, 1).follow(3, 2, 1, emptyList())
            box(1, 2, 0, 0, 0, 1000, 1200).hears(2, 1)
        }
        show {
            rest(50, listOf(0f, 1000f), 1, settle = 1)
            rest(1, listOf(0f, 500f), 1, settle = 2)
        }
        same(1000, main { find(50)!!.scrollX })
        check(main { find(1)!!.translationY < 500f })
        tap(500, 1100)
        heard("tap 2")
        until("the sheet at its place") { find(1)!!.translationY == 500f }
    },

    "a pager settling inside a list gives only the arriving page a tap" to {
        show {
            list()
            make(50, Writer.SCROLL).put(1, 50, 10).place(50, 0, 0, 1000, 600)
                .scroll(50, true, 2000, 600).rest(50, listOf(0f, 1000f), 0)
            box(50, 51, 0, 0, 0, 1000, 600).hears(51, 3)
            box(50, 52, 1, 1000, 0, 1000, 600).hears(52, 3)
        }
        fun swipe() {
            down(900, 700)
            move(900, 700, 250, 700)
            up(250, 700)
            check(main { find(50)!!.scrollX in 500..999 })
        }
        swipe()
        down(600, 700)
        val caught = main { find(50)!!.scrollX }
        move(600, 700, 950, 700)
        check(main { abs(find(50)!!.scrollX - caught + 350) < 5 })
        up(950, 700)
        until("back on the first page") { find(50)!!.scrollX == 0 }

        swipe()
        tap(850, 700)
        until("the arriving page") { find(50)!!.scrollX == 1000 }
        same(listOf("tap 52"), events.filter { it.startsWith("tap") })

        down(100, 700)
        move(100, 700, 750, 700)
        up(750, 700)
        check(main { find(50)!!.scrollX in 100..500 })
        tap(950, 700)
        until("the first page") { find(50)!!.scrollX == 0 }
        same(listOf("tap 52"), events.filter { it.startsWith("tap") })

        swipe()
        down(850, 700)
        until("pressed") { find(52)!!.isPressed }
        heard("long 52")
        up(850, 700)
        until("the second page") { find(50)!!.scrollX == 1000 }
        same(listOf("tap 52"), events.filter { it.startsWith("tap") })
    },

    "a page and a sheet arrive while a list in them already scrolls" to {
        show {
            make(50, Writer.SCROLL).put(0, 50, 0).place(50, 0, 0, 1000, 600)
                .scroll(50, true, 2000, 600).rest(50, listOf(0f, 1000f), 0)
            box(50, 51, 0, 0, 0, 1000, 600)
            make(52, Writer.SCROLL).put(50, 52, 1).place(52, 1000, 0, 1000, 600).scroll(52, false, 1000, 4000)
            box(52, 53, 0, 0, 0, 1000, 4000)
        }
        down(900, 300)
        move(900, 300, 250, 300)
        up(250, 300)
        down(850, 500)
        check(main { find(50)!!.scrollX in 500..999 })
        move(850, 500, 850, 300)
        until("the page at its place under the finger") { find(50)!!.scrollX == 1000 }
        check(main { find(52)!!.scrollY } > 100)
        up(850, 300)

        show {
            drop(50)
            box(0, 1, 0, 0, 400, 1000, 1200).hears(1, 8).rest(1, listOf(0f, 500f), 0)
            follows(1, 1).follow(3, 2, 1, emptyList())
            make(2, Writer.SCROLL).put(1, 2, 0).place(2, 0, 0, 1000, 600).scroll(2, true, 3000, 600)
            box(2, 3, 0, 0, 0, 3000, 600)
        }
        show { rest(1, listOf(0f, 500f), 1) }
        down(800, 960)
        check(main { find(1)!!.translationY } < 500f)
        move(800, 960, 500, 960)
        until("the sheet at its place under the finger") { find(1)!!.translationY == 500f }
        check(main { find(2)!!.scrollX } > 100)
        up(500, 960)
    },

    "a tap inside a settling sheet leaves its destination alone" to {
        show {
            box(0, 1, 0, 0, 400, 1000, 1200).hears(1, 8).rest(1, listOf(0f, 500f), 0)
            follows(1, 1).follow(3, 2, 1, emptyList())
            box(1, 2, 0, 0, 0, 1000, 1200).hears(2, 1)
        }
        show { rest(1, listOf(0f, 500f), 1) }
        check(main { find(1)!!.translationY < 500f })
        tap(500, 1100)
        heard("tap 2")
        until("the sheet at its place") { find(1)!!.translationY == 500f }
        same(emptyList<String>(), events.filter { it.startsWith("rests") })
    },

    "a scroll box inside another goes first and passes on the rest" to {
        show {
            list()
            // Its own 300 go first.
            make(50, Writer.SCROLL).put(1, 50, 10).place(50, 500, 0, 400, 600).scroll(50, false, 400, 900).hears(50, 16)
            box(50, 51, 0, 0, 0, 400, 900)
            make(60, Writer.SCROLL).put(1, 60, 11).place(60, 0, 0, 400, 380).scroll(60, true, 2000, 380).hears(60, 16)
            box(60, 61, 0, 0, 0, 2000, 380, filled(GREEN))
        }
        drag(700, 900, 700, 700)
        val inner = main { find(50)!!.scrollY }
        check(inner in 150..200) { "the inner one moved $inner" }
        same(0, main { find(1)!!.scrollY }, "the outer one")
        drag(700, 900, 700, 500)
        // Together they moved what the finger did. The inner one can have come back a little from Android's guess.
        val (first, rest) = main { find(50)!!.scrollY to find(1)!!.scrollY }
        check(first in 270..300 && abs(first + rest - inner - 379) < 4) { "from $inner to $first, and the outer one $rest" }
        show { scrollTo(1, 0, 0, false) }
        drag(300, 600, 100, 610)
        check(main { find(60)!!.scrollX } in 140..200) { "across it moved ${main { find(60)!!.scrollX }}" }
        same(0, main { find(1)!!.scrollY }, "the outer one")
        drag(200, 700, 210, 500)
        check(main { find(1)!!.scrollY } > 140) { "down over the one that goes across" }
    },

    "a drag across works inside a scroll, and down still scrolls" to {
        show {
            list()
            box(100, 70, 0, 0, 0, 200, 200, filled(GREEN)).hears(70, 1)
            hears(100, 4)
        }
        drag(100, 500, 400, 505)
        val drags = events.filter { it.startsWith("drag 100") }.map { it.split(" ") }
        same("0", drags.first()[2], "the first")
        same("2", drags.last()[2], "the last")
        check(drags.last()[3].toFloat() in 270f..285f) { "it moved ${drags.last()}" }
        same(0, main { find(1)!!.scrollY })
        events.clear()
        drag(100, 700, 100, 500)
        same(emptyList<String>(), events.filter { it.startsWith("drag") || it.startsWith("tap") })
        check(main { find(1)!!.scrollY } > 100) { "it didn't scroll" }
    },

    "a drag down works inside a scroll that has nothing to scroll" to {
        show {
            make(1, Writer.SCROLL).put(0, 1, 0).place(1, 0, 400, 1000, 1000).scroll(1, false, 1000, 600)
            box(1, 2, 0, 0, 0, 1000, 300, filled(RED)).hears(2, 8)
        }
        drag(100, 500, 105, 800)
        val drags = events.filter { it.startsWith("drag 2") }.map { it.split(" ") }
        same("0" to "2", drags.first()[2] to drags.last()[2])
        check(drags.last()[4].toFloat() in 270f..285f) { "it moved ${drags.last()}" }
    },

    "a page still scrolls after something in it went across, below a finger that pulls" to {
        show {
            box(0, 1, 0, 0, 400, 1000, 1200).hears(1, 8 + 32).rest(1, listOf(0f, 80f), 0)
            make(2, Writer.SCROLL).put(1, 2, 0).place(2, 0, 0, 1000, 1200).scroll(2, false, 1000, 3000)
            make(3, Writer.SCROLL).put(2, 3, 0).place(3, 0, 200, 1000, 1500).scroll(3, true, 2500, 1500)
            box(3, 4, 0, 0, 0, 2500, 1500, filled(GREEN))
        }
        for (again in 1..2) {
            drag(800, 1200, 500, 1200)
            check(main { find(3)!!.scrollX } > 200 * again) { "across it moved ${main { find(3)!!.scrollX }}" }
            val was = main { find(2)!!.scrollY }
            drag(500, 1200, 500, 900)
            check(main { find(2)!!.scrollY } > was + 200) { "from $was the page went to ${main { find(2)!!.scrollY }}" }
        }
        show { scrollTo(2, 0, 0, false) }
        drag(800, 1200, 500, 1200)
        events.clear()
        drag(500, 900, 500, 1200)
        heard("rests 1 1")
    },

    "the innermost of two drags takes the finger" to {
        show {
            box(0, 1, 0, 0, 400, 1000, 1000, filled(RED)).hears(1, 4)
            box(1, 2, 0, 100, 100, 700, 200, filled(GREEN)).hears(2, 4)
            box(1, 3, 1, 100, 400, 700, 200, filled(GREEN)).hears(3, 8)
        }
        fun dragged() = events.filter { it.startsWith("drag") }.map { it.split(" ")[1] }.distinct().also { events.clear() }
        drag(200, 600, 500, 605)
        same(listOf("2"), dragged(), "on the inner one")
        drag(200, 1200, 500, 1205)
        same(listOf("1"), dragged(), "next to it, after that")
        drag(200, 900, 500, 905)
        same(listOf("1"), dragged(), "across over one that hears down")
    },

    "typing goes on while an old value arrives" to {
        show { field(1, 500).focus(1) }
        heard("focus 1 1")
        type("abc")
        heard("typed 1 3 abc")
        // The engine knew only the first letter when it wrote these.
        show { input(1, 1, "A", "hint", black, Ink.NONE) }
        same("abc", main { (find(1) as EditText).text.toString() })
        // This one knew all, so it counts.
        show { input(1, 3, "ABC", "hint", black, Ink.NONE) }
        same("ABC", main { (find(1) as EditText).text.toString() })
        same(3, main { (find(1) as EditText).selectionStart }, "the cursor")
        type("d")
        heard("typed 1 4 ABCd")
        same(4, events.count { it.startsWith("typed") })
    },

    "a word that is composed keeps its letters while a slow engine answers" to {
        composing {
            val field = composes(1, 70) { it }
            for (letter in "かんじ") press(field, "letter", "$letter")
            press(field, "word", "漢字")
            for (letter in "です") press(field, "letter", "$letter")
            press(field, "finish")
            press(field, "word", "。")
            holds(field, "漢字です。")
            press(field, "delete")
            press(field, "letter", "か")
            holds(field, "漢字ですか")
        }
    },

    "a script that changes a word while it is composed loses and doubles nothing" to {
        composing {
            for ((node, late, pause) in listOf(Triple(1, 0L, 150L), Triple(2, 70L, 20L))) {
                val field = composes(node, late) { it.uppercase() }
                for (word in listOf("hello ", "you")) {
                    for (letter in word) {
                        press(field, "letter", "$letter")
                        SystemClock.sleep(pause)
                    }
                    press(field, "finish")
                }
                holds(field, "HELLO YOU")
                show { focus(0) }
            }
        }
    },

    "a script that keeps four letters keeps the first four of a word that is composed" to {
        composing {
            for ((node, late, pause) in listOf(Triple(1, 0L, 150L), Triple(2, 70L, 20L))) {
                val field = composes(node, late) { it.take(4) }
                for (letter in "hello") {
                    press(field, "letter", "$letter")
                    SystemClock.sleep(pause)
                }
                holds(field, "hell")
                press(field, "finish")
                press(field, "delete")
                holds(field, "hel")
                show { focus(0) }
            }
        }
    },

    "a field that is emptied after a word stays empty, and the next word is a new one" to {
        composing {
            val field = composes(1, 0) { it }
            for (letter in "hello") press(field, "letter", "$letter")
            holds(field, "hello")
            // As after a tap on "send".
            show { input(1, 5, "", "hint", black, Ink.NONE) }
            holds(field, "")
            for (letter in "you") press(field, "letter", "$letter")
            holds(field, "you")
        }
    },

    "a field that is emptied while somebody types loses no letter that is on its way" to {
        composing {
            for (node in 1..2) {
                val field = composes(node, 0) { if (it == "hello") "" else it }
                press(field, "Listen")
                press(field, "type", "helloyou")
                SystemClock.sleep(400)
                holds(field, "you")
                show { focus(0) }
            }
        }
    },

    "a late engine and a late keyboard bring no old word back and lose no letter" to {
        composing {
            var node = 0
            for (slow in listOf("0", "100")) for (listens in listOf(false, true)) for (late in listOf(0L, 70L, 150L)) {
                val field = composes(++node, late) { if (it == "hello") "" else it }
                if (listens) press(field, "Listen") else press(field, "Deaf")
                press(field, "Slow", slow)
                press(field, "type", "helloyou")
                try { holds(field, "you") } catch (wrong: Wrong) { throw Wrong("engine $late ms, keyboard $slow ms, listens $listens: ${wrong.message}") }
                // The engine has the same as the field.
                val last = events.last { it.startsWith("typed") }
                check(last.startsWith("typed $node ") && last.endsWith(" you")) { "the engine heard \"$last\" last" }
                show { focus(0) }
            }
        }
    },

    "an engine that always answers late loses no letter" to {
        show { field(1, 500).focus(1) }
        heard("focus 1 1")
        val late = android.os.Handler(android.os.Looper.getMainLooper())
        val engine = java.util.concurrent.Executors.newSingleThreadExecutor()
        answer = { event ->
            if (event.startsWith("typed 1")) {
                val (run, text) = event.removePrefix("typed 1 ").split(" ", limit = 2)
                late.postDelayed({
                    engine.execute { onEngine { renderer.present(Writer.block().input(1, run.toInt(), text, "hint", black, Ink.NONE).take()) } }
                }, 70)
            }
        }
        val text = "the quick brown fox jumps over the lazy dog"
        type(text)
        until("the text") { (find(1) as EditText).text.toString() == text }
        SystemClock.sleep(400)
        same(text, main { (find(1) as EditText).text.toString() })
        engine.shutdown()
    },

    "enter submits one line and breaks several" to {
        show { field(1, 500).field(2, 800, lines = 0).focus(1) }
        heard("focus 1 1")
        // Wait for the keyboard to finish opening so keys sent mid-open aren't dropped or split across down/up.
        until("the keyboard") { keyboardOpen() }
        settle()
        type("a")
        heard("typed 1 1 a")
        key(KeyEvent.KEYCODE_ENTER)
        heard("submit 1")
        same(1, events.count { it.startsWith("submit") })
        show { focus(2) }
        heard("focus 1 0")
        heard("focus 2 1")
        settle()
        type("b")
        heard("typed 2 1 b")
        key(KeyEvent.KEYCODE_ENTER)
        type("c")
        until("the lines") { (find(2) as EditText).text.toString() == "b\nc" }
        show { focus(0) }
        heard("focus 2 0")
        same(1, events.count { it.startsWith("submit") })
    },

    "the keyboard opens with the focus and is in the window" to {
        show { field(1, 500).focus(1) }
        until("the keyboard") { events.last { it.startsWith("window") }.split(" ")[9].toInt() > 300 }
        show { focus(0) }
        until("no keyboard") { events.last { it.startsWith("window") }.split(" ")[9].toInt() == 0 }
    },

    "a password isn't spoken" to {
        show { field(1, 500, purpose = 2, bits = 1).says(1, 0, 0, "Password").focus(1) }
        heard("focus 1 1")
        type("s3cret")
        heard("typed 1 6 s3cret")
        val field = spoken().single { it.className == "android.widget.EditText" }
        same(true, field.isPassword)
        same("Password", field.hintText.toString())
        check(spoken().none { "s3cret" in "${it.text} ${it.contentDescription}" }) { "it is" }
    },

    "Next skips buttons and unavailable fields while Tab reaches the button" to {
        show {
            field(1, 100)
            box(0, 2, 1, 100, 250, 300, 100).hears(2, 1).says(2, 1, 0, "Show")
            field(3, 400).input(3, 0, "", "", black, Ink.of(RED), on = false)
            field(4, 550)
            field(5, 700, bits = 1, enter = 1)
            focus(1)
        }
        heard("focus 1 1")
        fun action(node: Int) = main {
            val info = EditorInfo()
            (find(node) as EditText).onCreateInputConnection(info)
            info.imeOptions and EditorInfo.IME_MASK_ACTION
        }
        same(EditorInfo.IME_ACTION_NEXT, action(1))
        // Validation replaces a field with an error while the keyboard is open.
        show { drop(4).text(0, 6, 0, Words("Try again", black), 100, 550, 500, 100) }
        main { (find(1) as EditText).onEditorAction(EditorInfo.IME_ACTION_NEXT) }
        heard("focus 5 1")
        same(EditorInfo.IME_ACTION_DONE, action(5))
        show { focus(1) }
        key(KeyEvent.KEYCODE_TAB)
        until("Tab reaches Show") { find(2)!!.isFocused }
    },

    "one press of enter on a real keyboard goes one field on" to {
        show {
            field(1, 100, enter = 1)
            field(2, 300, bits = 1)
            box(0, 3, 2, 100, 500, 300, 100).hears(3, 1).says(3, 1, 0, "Sign in")
            focus(1)
        }
        heard("focus 1 1")
        until("the keyboard") { keyboardOpen() }
        settle()
        keys("ada")
        heard("typed 1 3 ada")
        // On Android 8 the enter key of a number pad writes a line break.
        val enters = if (Build.VERSION.SDK_INT >= 30) listOf(KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER) else listOf(KeyEvent.KEYCODE_ENTER)
        for (code in enters) {
            key(code)
            heard("focus 2 1")
            settle()
            same(true, main { find(2)!!.isFocused }, "the password has the focus after key $code, and heard $events")
            show { focus(1) }
            until("the first one again") { find(1)!!.isFocused }
            settle()
        }
        // Held down, it goes no further than that, and the script can move the focus while it's down.
        val began = SystemClock.uptimeMillis()
        fun enter(action: Int, repeat: Int) = runner.sendKeySync(KeyEvent(began, SystemClock.uptimeMillis(), action, KeyEvent.KEYCODE_ENTER, repeat))
        enter(KeyEvent.ACTION_DOWN, 0)
        for (repeat in 1..3) enter(KeyEvent.ACTION_DOWN, repeat)
        enter(KeyEvent.ACTION_UP, 0)
        settle()
        same(true, main { find(2)!!.isFocused }, "still the password")
        check(events.none { it.startsWith("submit") || it.startsWith("tap") }) { "$events" }
        // What is typed next lands there, and a press of its own counts again.
        keys("s3cret")
        heard("typed 2 6 s3cret")
        key(KeyEvent.KEYCODE_ENTER)
        heard("submit 2")
        same(1, events.count { it.startsWith("submit") })
    },

    "Next, mirrored: fields in a dialog go right to left and stop there" to {
        show {
            field(1, 700)
            box(0, 2, 1, 0, 0, 1080, 2000).hears(2, 1).says(2, 0, 32)
            for (id in 3..4) {
                make(id, Writer.INPUT).put(2, id, id - 3).place(id, if (id == 3) 600 else 100, 300, 300, 120)
                    .input(id, 0, "", "", black, Ink.of(RED))
            }
            focus(3)
        }
        heard("focus 3 1")
        main { (find(3) as EditText).onEditorAction(EditorInfo.IME_ACTION_NEXT) }
        heard("focus 4 1")
        val info = EditorInfo()
        main { (find(4) as EditText).onCreateInputConnection(info) }
        same(EditorInfo.IME_ACTION_DONE, info.imeOptions and EditorInfo.IME_MASK_ACTION)
    },

    "a field tells the phone what it is for" to {
        show {
            field(1, 300, purpose = 1)
            field(2, 500, purpose = 2, bits = 1, most = 8)
            field(3, 700, kind = 1, purpose = 4, enter = 3)
        }
        val fields = (1..3).map { view(it) as EditText }
        fun edit(node: Int) = fields[node - 1]
        fun hint(node: Int) = main { edit(node).autofillHints?.toList() }
        // Newer versions of Android add another word to a password.
        same(listOf("username", "password", "smsOTPCode"), listOf(hint(1), hint(2), hint(3)).map { it?.first() })
        // The enter key leads from one to the next, and says what it does.
        fun action(node: Int) = main { android.view.inputmethod.EditorInfo().also { edit(node).onCreateInputConnection(it) }.run { imeOptions and 0xFF } }
        same(android.view.inputmethod.EditorInfo.IME_ACTION_NEXT, action(1))
        same(android.view.inputmethod.EditorInfo.IME_ACTION_GO, action(3))
        show { focus(1) }
        heard("focus 1 1")
        main { edit(1).onEditorAction(android.view.inputmethod.EditorInfo.IME_ACTION_NEXT) }
        heard("focus 2 1")
        check(events.none { it.startsWith("submit") }) { "$events" }
        // On Android 8 the keyboard binds asynchronously when focus changes, and keys sent mid-open are lost.
        until("the keyboard") { keyboardOpen() }
        settle()
        // No more letters than fit, and what is hidden can be shown without losing any.
        type("s3cret789")
        heard("typed 2 8 s3cret78")
        same("s3cret78", main { edit(2).text.toString() })
        main { edit(2).setSelection(3) }
        show { input(2, 8, "s3cret78", "hint", black, Ink.of(0xFF888888), 0, 1, true, 2, 0, 8) }
        same(listOf("s3cret78", 3, null), main { edit(2).run { listOf(text.toString(), selectionStart, transformationMethod as? android.text.method.PasswordTransformationMethod) } })
        // A password manager puts it in as if it was typed.
        main { edit(1).autofill(android.view.autofill.AutofillValue.forText("ada")) }
        heard("typed 1 1 ada")
    },

    "new colours are drawn without a layout" to {
        show {
            colours(intArrayOf(RED.toInt(), BLUE.toInt()))
            box(0, 1, 0, 100, 400, 400, 400, Skin(fill = Ink.at(0)))
            box(0, 2, 1, 500, 400, 400, 400, Skin(fill = Ink.at(0), second = Ink.at(0)))
            text(0, 3, 2, Words(Font(400f, Ink.at(0)), listOf("\u2588" to Font(400f, Ink.at(0)), "\u2588" to Font(400f, Ink.at(1)))), 100, 1000, 900, 500)
            make(4, Writer.CANVAS).put(0, 4, 3).place(4, 100, 1600, 400, 200)
            canvas(4, 1).u8(2).f32(0f).f32(0f).f32(400f).f32(200f).f32(0f).ends(Ink.at(0), Ink.NONE, 0f, false)
            make(5, Writer.INPUT).put(0, 5, 4).place(5, 100, 1900, 400, 100).input(5, 0, "x", "", Font(40f, Ink.at(0)), Ink.at(0))
        }
        val places = listOf(300 to 600, 700 to 600, 200 to 1250, 300 to 1700)
        same(List(4) { RED.toInt() }, pixels().let { image -> places.map { image.getPixel(it.first, it.second) } }, "before")
        val lines = main { (find(3) as TextPart).lines }
        var layouts = 0
        main { renderer.view.viewTreeObserver.addOnGlobalLayoutListener { layouts++ } }
        show { colours(intArrayOf(GREEN.toInt(), BLUE.toInt())) }
        same(List(4) { GREEN.toInt() }, pixels().let { image -> places.map { image.getPixel(it.first, it.second) } }, "after")
        same(GREEN.toInt(), main { (find(5) as EditText).currentTextColor })
        same(true, main { (find(3) as TextPart).lines === lines }, "the same layout of the text")
        same(0, layouts, "layouts by Android")
    },

    "changes of the engine start no layout by Android" to {
        show { list() }
        var layouts = 0
        main { renderer.view.viewTreeObserver.addOnGlobalLayoutListener { layouts++ } }
        show {
            for (i in 0 until 50) {
                box(0, 200 + i, 0, 0, i * 20, 500, 20, filled(GREEN))
                text(200 + i, 300 + i, 0, Words("Row $i", black), 0, 0, 200, 20)
            }
        }
        show { for (i in 0 until 50) drop(200 + i) }
        show { field(2, 500, "text").input(2, 0, "other text", "hint", black, Ink.NONE) }
        same(0, layouts)
    },

    "a text is drawn with the layout that was measured" to {
        val words = Words("The quick brown fox jumps over the lazy dog", black)
        val (free, tight, word) = measure(-1 to words, 300 to words, -2 to words)
        check(free[0] > 700 && tight[0] <= 300) { "$free $tight" }
        check(tight[1] >= free[1] * 3) { "$free $tight" }
        check(free[2] in 1 until free[1]) { "the baseline is ${free[2]} of ${free[1]}" }
        check(word[0] in 1 until tight[0] && word[1] == 0 && word[2] == 0) { "widest word $word" }
        show { text(0, 1, 0, words, 0, 300, tight[0], tight[1]).text(0, 2, 1, words, 0, 900, free[0] + 50, free[1]) }
        val shown = main { listOf(1, 2).map { (find(it) as TextPart).lines!! } }
        same(tight.take(3), shown[0].let { listOf(it.width, it.height, it.baseline) })
        same(tight[3], shown[0].layout.lineCount)
        same(1, shown[1].layout.lineCount)
        // Laid out once more with nothing known, the answer is the same.
        val limited = Words("The quick brown fox jumps over the lazy dog", black, lines = 2)
        val short = measure(300 to limited)[0]
        show { text(0, 3, 0, limited, 0, 1200, short[0], short[1]) }
        val cut = main { (find(3) as TextPart).lines!!.layout }
        same(2, cut.lineCount)
        check(cut.getEllipsisCount(1) > 0) { "no … at the end" }
    },

    "line height, an empty text and mixed sizes" to {
        val high = black.copy(height = 90f)
        val (empty, one, two, mixed) = measure(
            -1 to Words(high, emptyList()), -1 to Words("a", high), -1 to Words("a\nb", high),
            -1 to Words(black, listOf("small " to black, "large" to black.copy(size = 100f))),
        )
        same(listOf(0, 90), empty.take(2))
        same(90, one[1])
        same(180, two[1])
        check(mixed[1] > 110) { "$mixed" }
    },

    "centre and end stay right in a wider place" to {
        val block = Font(100f, Ink.of(RED))
        val words = listOf(0, 1, 2).map { Words("\u2588", block, align = it) }
        val size = measure(-1 to words[0])[0]
        show { for (i in 0..2) text(0, i + 1, i, words[i], 100, 400 + i * 200, 800, size[1]) }
        val image = pixels()
        val red = List(3) { row ->
            (0 until image.width).filter { image.getPixel(it, 400 + row * 200 + size[1] / 2) == RED.toInt() }.let { it.first() to it.last() }
        }
        check(abs(red[0].first - 100) < 8) { "start $red" }
        check(abs((red[1].first + red[1].second) / 2 - 500) < 4) { "centre $red" }
        check(abs(red[2].second - 900) < 8) { "end $red" }
    },

    "a motion ends in its place, and a new one starts from where it is" to {
        show {
            motions(2).timed(400f, 0f, 0f, 1f, 1f).spring(300f, 20f)
            box(0, 1, 0, 0, 400, 100, 100, filled(RED))
        }
        onEngine { renderer.present(Writer.block().place(1, 800, 400, 300, 100, 1).take()) }
        until("the middle") { val x = find(1)!!.let { it.left + it.translationX }; x > 200 && x < 700 }
        val turned = main {
            val x = find(1)!!.let { it.left + it.translationX }
            x
        }
        onEngine { renderer.present(Writer.block().place(1, 0, 400, 100, 100, 2).take()) }
        val seen = ArrayList<Float>()
        until("the end") {
            val x = find(1)!!.let { it.left + it.translationX }
            seen += x
            x == 0f && find(1)!!.width == 100 && seen.size > 5
        }
        check(seen.first() > turned - 150) { "it jumped from $turned to ${seen.first()}" }
        show { look(1, Skin(fill = Ink.of(GREEN), opacity = 0.5f), 1) }
        until("the look") { find(1)!!.alpha == 0.5f }
    },

    "a spring keeps its speed when changed in the middle, and clamps overshoot" to {
        show {
            // Gentle bouncy spring (ratio ~0.52) for reversal so the mid-flight window is ~200ms wide; very bouncy (~0.29) for overshoot clamping.
            motions(2).spring(60f, 8f).spring(300f, 10f)
            box(0, 1, 0, 0, 400, 200, 100, Skin(fill = Ink.of(RED), corners = List(4) { 40f }, opacity = 1f))
        }
        onEngine { renderer.present(Writer.block().place(1, 800, 400, 200, 100, 1).take()) }
        until("moving right fast") { val x = find(1)!!.let { it.left + it.translationX }; x in 100f..650f }
        val seen = java.util.Collections.synchronizedList(ArrayList<Float>())
        val turned = main {
            val view = find(1)!!
            view.viewTreeObserver.addOnPreDrawListener { seen += view.left + view.translationX; true }
            view.left + view.translationX
        }
        onEngine { renderer.present(Writer.block().place(1, 0, 400, 200, 100, 1).take()) }
        until("settled back at 0") {
            val view = find(1)!!
            val x = view.left + view.translationX
            x == 0f && seen.size > 6
        }
        val peak = seen.maxOrNull() ?: 0f
        check(peak > turned + 10f) { "expected momentum past $turned, peak was $peak (first 6: ${seen.take(6)})" }

        // Overshoot clamping: shrink width/height to 0, opacity to 0, corners to 0, colour RED -> BLUE.
        val bad = java.util.Collections.synchronizedList(ArrayList<String>())
        main {
            val view = find(1)!!
            view.viewTreeObserver.addOnPreDrawListener {
                if (view.width < 0 || view.height < 0) bad += "size ${view.width}x${view.height}"
                if (view.alpha !in 0f..1f) bad += "alpha ${view.alpha}"
                true
            }
        }
        onEngine {
            renderer.present(
                Writer.block()
                    .place(1, 0, 400, 0, 0, 2)
                    .look(1, Skin(fill = Ink.of(BLUE), corners = List(4) { 0f }, opacity = 0f), 2)
                    .take(),
            )
        }
        until("settled at 0 size and opacity") {
            val view = find(1)!!
            view.width == 0 && view.height == 0 && view.alpha == 0f
        }
        same(emptyList<String>(), bad.toList(), "clamping violations")
    },

    "a look spring keeps its speed when changed in the middle" to {
        show {
            motions(1).spring(60f, 8f)
            box(0, 1, 0, 100, 400, 120, 120, Skin(fill = Ink.of(RED), right = 0f))
        }
        onEngine { renderer.present(Writer.block().look(1, Skin(fill = Ink.of(RED), right = 600f), 1).take()) }
        until("moving right fast") { find(1)!!.translationX in 80f..480f }
        val seen = java.util.Collections.synchronizedList(ArrayList<Float>())
        val turned = main {
            val view = find(1)!!
            view.viewTreeObserver.addOnPreDrawListener { seen += view.translationX; true }
            view.translationX
        }
        onEngine { renderer.present(Writer.block().look(1, Skin(fill = Ink.of(RED), right = 0f), 1).take()) }
        until("settled back at 0") { find(1)!!.translationX == 0f && seen.size > 6 }
        val peak = seen.maxOrNull() ?: 0f
        check(peak > turned + 5f) { "expected look momentum past $turned, peak was $peak (first 6: ${seen.take(6)})" }
    },

    "boxes look as told" to {
        show {
            look(0, filled(0xFFFFFFFF))
            box(0, 1, 0, 100, 400, 300, 300, Skin(fill = Ink.of(RED), corners = listOf(150f, 0f, 0f, 0f)))
            box(0, 2, 1, 500, 400, 300, 300, Skin(fill = Ink.of(RED), second = Ink.of(BLUE), angle = 90f, border = 20f, edge = Ink.of(GREEN)))
            box(0, 3, 2, 100, 900, 300, 300, Skin(cutOff = true, corners = List(4) { 150f }))
            box(3, 4, 0, -50, -50, 400, 400, filled(RED))
            box(0, 5, 3, 500, 900, 300, 300)
            box(5, 6, 0, 200, 200, 200, 200, filled(RED))
            box(0, 7, 4, 100, 1400, 300, 300, Skin(fill = Ink.of(0xFFFFFFFF), blur = 60f, down = 20f, shadow = Ink.of(0xFF000000)))
        }
        val image = pixels()
        val white = -1
        same(white, image.getPixel(110, 410), "the round corner")
        same(RED.toInt(), image.getPixel(390, 410), "the sharp one")
        same(GREEN.toInt(), image.getPixel(510, 550), "the border")
        val left = image.getPixel(530, 550)
        val right = image.getPixel(770, 550)
        check((left shr 16 and 255) > 200 && (right and 255) > 200) { "the gradient goes from ${left.toUInt().toString(16)} to ${right.toUInt().toString(16)}" }
        same(white, image.getPixel(110, 910), "cut off at the corner")
        same(RED.toInt(), image.getPixel(250, 1050), "not cut off in the middle")
        same(white, image.getPixel(250, 1210), "nor outside")
        same(RED.toInt(), image.getPixel(850, 1250), "a box without it")
        val near = image.getPixel(250, 1710) and 255
        val far = image.getPixel(250, 1790) and 255
        // Android 8 draws a thin edge instead of a blurred shadow.
        if (Build.VERSION.SDK_INT >= 28) check(near < 200 && far > near) { "the shadow is $near near and $far far" }
        else check((image.getPixel(250, 1401) and 255) < 240) { "no fallback edge on Android 8: ${image.getPixel(250, 1401) and 255}" }
    },

    "clip cuts off children with round corners and toggles" to {
        show {
            look(0, filled(0xFFFFFFFF))
            box(0, 1, 0, 100, 400, 300, 300, Skin(cutOff = true, corners = List(4) { 120f }))
            box(1, 2, 0, -40, -40, 380, 380, filled(RED))
        }
        val clipped = pixels()
        val white = -1
        same(white, clipped.getPixel(112, 412), "round corner clips child")
        same(RED.toInt(), clipped.getPixel(250, 550), "middle stays visible")
        same(white, clipped.getPixel(250, 720), "overflow below is clipped")

        // Turning clip off reveals the overflowing child.
        show { look(1, Skin(cutOff = false, corners = List(4) { 120f })) }
        val unclipped = pixels()
        same(RED.toInt(), unclipped.getPixel(112, 412), "corner overflows when clip is off")
        same(RED.toInt(), unclipped.getPixel(250, 720), "below overflows when clip is off")

        // Turning clip back on cuts it off again with its round corners.
        show { look(1, Skin(cutOff = true, corners = List(4) { 120f })) }
        val again = pixels()
        same(white, again.getPixel(112, 412), "round corner clips child again")
        same(white, again.getPixel(250, 720), "overflow below is clipped again")
    },

    "what is behind a box is blurred, also in a box like it and in the window" to {
        val glass = Skin(behind = 40f)
        show {
            look(0, Skin(fill = Ink.of(0xFFFFFFFF), behind = 10f))
            box(0, 1, 0, 0, 400, 500, 400, filled(RED))
            box(0, 2, 1, 300, 400, 400, 400, glass)
            box(2, 3, 0, 100, 100, 200, 200, glass)
        }
        val image = pixels()
        same(RED.toInt(), image.getPixel(100, 600), "beside it")
        val edge = image.getPixel(500, 420) and 255
        if (Build.VERSION.SDK_INT >= 31) check(edge in 60..200) { "at the edge of the red one $edge" }
        show { place(1, 0, 400, 100, 400) }
        same(-1, pixel(500, 420), "after it has gone")
    },

    "a screen reader finds roles, states and one label" to {
        show {
            text(0, 9, 0, Words("Title", black), 0, 200, 500, 60).says(9, 5)
            box(0, 1, 1, 0, 400, 1000, 200).hears(1, 1).says(1, 1)
            text(1, 2, 0, Words("Linear algebra", black), 0, 0, 600, 60)
            text(1, 3, 1, Words("82%", black), 700, 0, 200, 60)
            box(0, 4, 2, 0, 700, 1000, 200).hears(4, 1).says(4, 2, 3, "Remind me", "Every day")
            box(0, 5, 3, 0, 1000, 1000, 200).says(5, 1, 8 or 4, "Send")
            text(0, 6, 4, Words("Hidden", black), 0, 1300, 500, 60).says(6, 0, 16)
            make(7, Writer.CANVAS).put(0, 7, 5).place(7, 0, 1500, 500, 100).says(7, 6, 0, "A chart")
            make(8, Writer.CANVAS).put(0, 8, 6).place(8, 0, 1700, 500, 100)
        }
        val nodes = spoken()
        fun one(name: String) = nodes.single { (it.contentDescription ?: it.text)?.toString() == name }
        if (Build.VERSION.SDK_INT >= 28) same(true, one("Title").isHeading)
        one("Linear algebra, 82%").let {
            same("android.widget.Button", it.className)
            same(true, it.isClickable)
            same(0, it.childCount, "stops inside")
        }
        // Before Android 11 the value is a part of the name.
        val state = Build.VERSION.SDK_INT >= 30
        val remind = if (state) "Remind me" else "Remind me, Every day"
        one(remind).let {
            same("android.widget.Switch", it.className)
            @Suppress("DEPRECATION")
            same(true to true, it.isCheckable to it.isChecked)
            if (state) same("Every day", it.stateDescription)
        }
        one("Send").let { same(false to true, it.isEnabled to it.isSelected) }
        same("android.widget.ImageView", one("A chart").className)
        check(nodes.none { it.text == "Hidden" }) { "the hidden text is there" }
        same(1, nodes.count { it.className == "android.widget.ImageView" || it.className == "android.view.View" }, "canvases")

        one(remind).performAction(AccessibilityNodeInfo.ACTION_CLICK)
        heard("tap 4")
        show { says(4, 2, 1, "Remind me") }
        @Suppress("DEPRECATION")
        same(false, spoken().single { it.contentDescription == "Remind me" }.isChecked)
    },

    "a screen reader finds a control that is off, and a name for all that is in a part" to {
        show {
            box(0, 1, 0, 0, 200, 1000, 200).says(1, 2, 1 or 2 or 8)
            text(1, 2, 0, Words("Always on", black), 0, 0, 600, 60)
            box(0, 3, 1, 0, 400, 1000, 200).says(3, 5, 0, "The title")
            text(3, 4, 0, Words("The title", black), 0, 0, 600, 60)
            // The picture of a person next to the name.
            box(0, 5, 2, 0, 600, 1000, 200).hears(5, 1)
            box(5, 6, 0, 0, 0, 100, 100).says(6, 6, 0, "Ada Lovelace")
            text(6, 7, 0, Words("AL", black), 0, 0, 100, 60)
            text(5, 8, 1, Words("Ada Lovelace", black), 200, 0, 600, 60)
            text(5, 9, 2, Words("3", black), 800, 0, 50, 60)
            text(5, 10, 3, Words("3", black), 900, 0, 50, 60)
            // The box around a field takes taps only for the field.
            box(0, 11, 3, 0, 800, 1000, 100).hears(11, 1)
            make(12, Writer.INPUT).put(11, 12, 0).place(12, 10, 10, 900, 80).input(12, 0, "", "Your name", black, Ink.NONE)
        }
        val names = spoken().mapNotNull { (it.contentDescription ?: it.text)?.toString() }
        same(listOf("Always on", "The title", "Ada Lovelace, 3, 3", "Your name"), names)
        val off = spoken().single { it.contentDescription == "Always on" }
        same("android.widget.Switch" to false, off.className to off.isEnabled)
        same(1, spoken().count { it.isClickable && it.className == "android.view.ViewGroup" }, "boxes that can be tapped")
    },

    "a screen reader finds nothing behind a dialog, and can close it" to {
        show {
            text(0, 1, 0, Words("Behind", black), 0, 200, 500, 60)
            box(0, 2, 1, 0, 0, 1080, 2000).hears(2, 1).says(2, 0, 32)
            box(2, 3, 0, 100, 800, 800, 400).hears(3, 1)
            text(3, 4, 0, Words("Delete it?", black), 0, 0, 500, 60)
            box(3, 5, 1, 0, 200, 300, 100).hears(5, 1).says(5, 1, 0, "Keep")
            text(0, 6, 2, Words("A toast", black), 0, 2100, 500, 60)
        }
        fun names() = spoken().mapNotNull { (it.contentDescription ?: it.text)?.toString() }
        same(listOf("Delete it?", "Keep", "A toast"), names())
        same(listOf("Keep"), spoken().filter { it.isClickable }.map { it.contentDescription.toString() })
        if (Build.VERSION.SDK_INT >= 28) same("Delete it?", main { find(2)!!.accessibilityPaneTitle })
        spoken().single { AccessibilityNodeInfo.AccessibilityAction.ACTION_DISMISS in it.actionList }.performAction(AccessibilityNodeInfo.ACTION_DISMISS)
        heard("tap 2")
        show { drop(2) }
        same(listOf("Behind", "A toast"), names())
    },

    "a screen reader moves a slider" to {
        show { box(0, 1, 0, 0, 400, 1000, 200).hears(1, 4).says(1, 8, 0, "Volume", "50%") }
        fun dragged(by: String) = until("a drag by $by") {
            events.takeLast(3) == listOf("0 0.0", "1 $by", "2 $by").map { "drag 1 $it 0.0 0.0 0.0 500.0 100.0" }
        }
        fun move(action: Int) = spoken().single { it.className == "android.widget.SeekBar" }.performAction(action)
        move(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)
        dragged("50.0")
        // The app has rounded that away, so the next step is larger.
        move(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)
        dragged("100.0")
        show { says(1, 8, 0, "Volume", "60%") }
        move(AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD)
        dragged("-50.0")
        show { says(1, 8, 8, "Volume", "60%").hears(1, 0) }
        same(false, move(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD))
    },

    "a screen reader can scroll" to {
        show { list() }
        val list = spoken().single { it.className == "android.widget.ScrollView" }
        same(true, list.isScrollable)
        list.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)
        until("the page") { find(1)!!.scrollY == 1000 }
    },

    "pictures say their size, or that there is none" to {
        // A plugin keeps this one.
        val kept = java.io.File(activity.cacheDir, "kept.png")
        activity.assets.open("hills.png").use { from -> kept.outputStream().use(from::copyTo) }
        show {
            box(0, 9, 0, 0, 400, 1000, 1000)
            for ((node, source) in listOf(1 to "hills.png", 2 to "missing.png", 3 to kept.path, 4 to "$kept.gone")) {
                make(node, Writer.IMAGE).put(9, node, 0).place(node, 100, node * 200, 160, 120).image(node, source, 1)
            }
        }
        for (event in listOf("pictured 1 320 240", "pictured 2 0 0", "pictured 3 320 240", "pictured 4 0 0")) heard(event)
        // Tinted, it is a shape in one colour.
        show { image(1, "hills.png", 2, Ink.of(RED)) }
        same(RED.toInt(), pixel(180, 660))
    },

    "pictures take corners" to {
        val white = -1
        show {
            look(0, filled(0xFFFFFFFF))
            make(1, Writer.IMAGE).put(0, 1, 0).place(1, 100, 400, 300, 300).image(1, "hills.png", 1, Ink.of(RED), 150f)
            make(2, Writer.IMAGE).put(0, 2, 1).place(2, 500, 400, 300, 300).image(2, "hills.png", 1, corner = 150f)
        }
        heard("pictured 1 320 240")
        heard("pictured 2 320 240")
        val rounded = pixels()
        same(white, rounded.getPixel(110, 410), "tinted rounded corner")
        same(RED.toInt(), rounded.getPixel(250, 550), "tinted center")
        same(white, rounded.getPixel(510, 410), "plain rounded corner")
        check(rounded.getPixel(650, 550) != white) { "plain center should show picture" }
        // Setting corner back to 0 draws into the corner again.
        show { image(1, "hills.png", 1, Ink.of(RED), 0f) }
        same(RED.toInt(), pixel(110, 410), "sharp corner")
    },

    "pictures take four different corners" to {
        show {
            look(0, filled(0xFFFFFFFF))
            make(1, Writer.IMAGE).put(0, 1, 0).place(1, 100, 400, 320, 320)
        }
        for (fit in 0..2) {
            show { image(1, "hills.png", fit, Ink.of(RED), corners = floatArrayOf(0f, 40f, 80f, 900f)) }
            if (fit == 0) heard("pictured 1 320 240")
            val shot = pixels()
            val gap = if (fit == 0) 40 else 0
            // Along a diagonal the arc starts about 29% of the radius from the corner.
            for ((step, d) in listOf(5, 16, 28, if (fit == 0) 40 else 52).withIndex()) {
                for (corner in 0..3) {
                    val x = if (corner == 0 || corner == 3) 100 + d else 419 - d
                    val y = if (corner < 2) 400 + gap + d else 719 - gap - d
                    same(if (step < corner) -1 else RED.toInt(), shot.getPixel(x, y), "fit $fit corner $corner at $d")
                }
            }
        }
    },

    "a view from a plugin gets its bytes" to {
        show { make(1, Writer.PHONE).put(0, 1, 0).place(1, 100, 400, 600, 200).phone(1, "words", "one".toByteArray()) }
        show { phone(1, "words", "two two two".toByteArray()) }
        same(listOf("one", "two two two"), plugin.toList())
        val inside = main { (find(1) as android.view.ViewGroup).getChildAt(0) }
        until("its layout") { inside.width == 600 && inside.height == 200 && !inside.isLayoutRequested }
        tap(300, 500)
        heard("called 1 7 0")
        val bad = mistake(Writer.block().phone(1, "camera", ByteArray(0)).take())!!
        same(6, bad.position)
    },

    "a view from a plugin holds parts, wherever it moves them" to {
        show {
            frame(0, 1, 0, 100, 400, 600, 600)
            box(1, 2, 0, 0, 0, 200, 200, filled(RED)).hears(2, 1)
            box(1, 3, 1, 300, 300, 200, 200, filled(GREEN)).hears(1, 1)
        }
        same(listOf(100, 400, 200, 200), seen(2))
        same(RED.toInt(), pixel(150, 450))
        show { frame(1, "at 50 100") }
        same(listOf(150, 500, 200, 200), seen(2))
        tap(160, 690)
        heard("tap 2")
        tap(600, 550)
        heard("tap 1")
        // The plugin leaves less room, and the parts stay as large as the engine said.
        show { frame(1, "at 0 0") }
        show { frame(1, "pad 40") }
        until("its layout") { find(2)!!.let { view -> IntArray(2).also(view::getLocationInWindow).toList() == listOf(140, 440) } }
        same(listOf(140, 440, 200, 200), seen(2))
        val held = main { find(2)!!.parent as android.view.View }
        same(600 to 600, held.width to held.height)
        show { place(1, 100, 400, 700, 800) }
        same(700 to 800, held.width to held.height)
        // What is new goes to its place among the others, and what is gone goes.
        show { box(1, 4, 1, 0, 0, 100, 100, filled(BLUE)).drop(2) }
        same(listOf(4, 3), main { List((held as android.view.ViewGroup).childCount) { ((held as android.view.ViewGroup).getChildAt(it) as drip.renderer.Part).node!!.id } })
        show { colours(intArrayOf(BLUE.toInt())).look(3, Skin(fill = Ink.at(0))) }
        show { colours(intArrayOf(RED.toInt())) }
        same(RED.toInt(), pixel(500, 800), "another colour inside")
        val around = main { held.parent as android.view.ViewGroup }
        show { drop(1) }
        same(listOf(null, 0), listOf(held.parent, around.childCount), "what is left")
        show { box(0, 5, 0, 0, 400, 300, 300, filled(GREEN)) }
        same(GREEN.toInt(), pixel(150, 550), "what was used again")
    },

    "a field in a view from a plugin keeps the focus on its way in and out" to {
        show {
            frame(0, 1, 0, 0, 300, 1000, 300)
            field(2, 700)
            focus(2)
        }
        heard("focus 2 1")
        show { put(1, 2, 0) }
        type("a")
        heard("typed 2 1 a")
        show { put(0, 2, 1) }
        same(true, main { find(2)!!.isFocused })
        same(listOf("focus 2 1"), events.filter { it.startsWith("focus") })
    },

    "a list in a view from a plugin scrolls, also after it was out" to {
        show {
            frame(0, 50, 0, 0, 0, 1000, 1600)
            list()
            put(50, 1, 0)
        }
        drag(200, 1200, 200, 900)
        val far = main { find(1)!!.scrollY }
        check(far in 270..300) { "it moved $far" }
        // It leaves under the finger, which then does nothing any more.
        down(200, 1200)
        move(200, 1200, 200, 1100)
        val held = main { find(1)!!.parent as android.view.View }
        show { frame(50, "out") }
        val then = main { ((held as android.view.ViewGroup).getChildAt(0)).scrollY }
        move(200, 1100, 200, 800)
        up(200, 800)
        same(then, main { ((held as android.view.ViewGroup).getChildAt(0)).scrollY }, "while it's out")
        show { drop(100) }
        show { frame(50, "in") }
        settle()
        same(then, main { find(1)!!.scrollY }, "back again")
        drag(200, 900, 200, 1000)
        check(main { find(1)!!.scrollY } < then - 70) { "it stays at $then" }
    },

    "a screen reader and glass go through a view from a plugin" to {
        show {
            // In a button it's a part of its name, and in a dialog the box that keeps taps away from it stays one.
            box(0, 1, 0, 0, 200, 1000, 200).hears(1, 1)
            frame(1, 2, 0, 0, 0, 1000, 200)
            text(2, 3, 0, Words("Linear algebra", black), 0, 0, 600, 60)
            text(2, 4, 1, Words("82%", black), 700, 0, 200, 60)
            frame(0, 5, 1, 0, 600, 1000, 200)
            box(5, 6, 0, 0, 0, 500, 200, Skin(behind = 20f)).hears(6, 1)
            text(6, 7, 0, Words("Inside", black), 0, 0, 500, 60)
        }
        fun names() = spoken().mapNotNull { (it.contentDescription ?: it.text)?.toString() }
        same(listOf("Linear algebra, 82%", "Inside"), names())
        show {
            box(0, 20, 2, 0, 0, 1080, 2000).hears(20, 1).says(20, 0, 32)
            frame(20, 21, 0, 100, 800, 800, 400)
            box(21, 22, 0, 0, 0, 800, 400).hears(22, 1)
            text(22, 23, 0, Words("Delete it?", black), 0, 0, 500, 60)
            box(22, 24, 1, 0, 200, 300, 100).hears(24, 1).says(24, 1, 0, "Keep")
        }
        same(listOf("Delete it?", "Keep"), names())
        same(listOf("Keep"), spoken().filter { it.isClickable }.map { it.contentDescription.toString() })
        if (Build.VERSION.SDK_INT >= 28) same("Delete it?", main { find(20)!!.accessibilityPaneTitle })
    },

    "as many nodes inside each other as the engine allows" to {
        show {
            for (i in 1..200) box(i - 1, i, 0, 1, 1, 1000 - i, 1500, Skin(fill = Ink.of(RED), opacity = 0.99f)).hears(i, 1)
        }
        val mistake = mistake(Writer.block().make(201, 1).put(200, 201, 0).take())!!
        check("inside each other" in mistake.why) { mistake.why }
        tap(500, 900)
        heard("tap 200")
        check(spoken().size > 200) { "a screen reader finds ${spoken().size}" }
        show { drop(1) }
    },

    "scroll marks tell when a scroll passes a place, once each way" to {
        show {
            make(1, Writer.SCROLL).put(0, 1, 0).place(1, 0, 200, 1000, 800).scroll(1, false, 1000, 3000)
            box(1, 2, 0, 0, 0, 1000, 3000, filled(BLUE))
            marks(1, 200 to false)
        }
        fun passed() = events.filter { it.startsWith("passed ") }
        same(emptyList<String>(), passed(), "at the top")
        // Drag past 200px, then further down: only one event.
        drag(500, 800, 500, 450)
        heard("passed 1 0 1")
        drag(500, 800, 500, 450)
        settle()
        same(listOf("passed 1 0 1"), passed(), "still past")
        // Drag back above 200px: once in the other direction.
        drag(500, 300, 500, 950)
        drag(500, 300, 500, 950)
        heard("passed 1 0 0")
        same(listOf("passed 1 0 1", "passed 1 0 0"), passed(), "back above")
        // Move past again, then raise the mark above where it is, then lower it, then shrink the content.
        show { scrollTo(1, 0, 350, false) }
        until("past again") { passed().size == 3 && passed().last() == "passed 1 0 1" }
        show { marks(1, 500 to true) }
        until("raised above scroll") { passed().size == 4 && passed().last() == "passed 1 0 0" }
        show { marks(1, 100 to false) }
        until("lowered below scroll") { passed().size == 5 && passed().last() == "passed 1 0 1" }
        show { scroll(1, false, 1000, 800) }
        until("content shrank") { passed().size == 6 && passed().last() == "passed 1 0 0" }
        // A non-scroll node is refused, and so is a place further than there can be one. One below 0 is how far a turn has to go.
        check(mistake(Writer.block().marks(2, 100 to false).take()) != null) { "box accepted marks" }
        check(mistake(Writer.block().marks(1, -(1 shl 29) - 1 to false).take()) != null) { "a mark too far accepted" }
        same(null, mistake(Writer.block().marks(1, -24 to false).take()), "a turn")
    },

    "scroll_to ways respect finger drag and refuse invalid way" to {
        show {
            make(1, Writer.SCROLL).put(0, 1, 0).place(1, 0, 200, 1000, 800).scroll(1, false, 1000, 4000).hears(1, 16)
            box(1, 2, 0, 0, 0, 1000, 4000, filled(BLUE))
        }
        // Start a finger drag; way 1 (smooth) and way 2 (refine) must yield to the finger.
        down(200, 800)
        move(200, 800, 200, 550)
        settle()
        val dragged = main { find(1)!!.scrollY }
        check(dragged > 150) { "dragged to $dragged" }
        show { scrollTo(1, 0, 1500, 1) }
        settle()
        same(dragged, main { find(1)!!.scrollY }, "smooth scroll_to yielded to active drag")
        show { scrollTo(1, 0, 1800, 2) }
        settle()
        same(dragged, main { find(1)!!.scrollY }, "refine scroll_to yielded to active drag")
        up(200, 550)
        settle()
        // After finger lifts, way 2 (refine) is still ignored because userTook is true until a fresh way 1.
        show { scrollTo(1, 0, 2000, 2) }
        settle()
        same(dragged, main { find(1)!!.scrollY }, "refine ignored after user touch")
        // Invalid scroll way 3 is refused.
        check(mistake(Writer.block().scrollTo(1, 0, 100, 3).take()) != null) { "scroll_to way 3 accepted" }
    },

    "scale updates renderer unit and native plugin view context" to {
        show {
            scale(2f, 1.5f)
            make(1, Writer.PHONE).put(0, 1, 0).place(1, 0, 200, 400, 120).phone(1, "words", "scaled".toByteArray())
        }
        val firstDensity = main {
            val view = (find(1) as android.view.ViewGroup).getChildAt(0) as android.widget.TextView
            view.resources.displayMetrics.density to view.resources.configuration.fontScale
        }
        check(abs(firstDensity.first - 2f) < 0.05f) { "expected plugin density ~2.0, got ${firstDensity.first}" }
        check(abs(firstDensity.second - 1.5f) < 0.05f) { "expected plugin fontScale ~1.5, got ${firstDensity.second}" }
        // Live rescale updates existing PhonePart immediately.
        show { scale(3f, 1f) }
        val nextDensity = main {
            val view = (find(1) as android.view.ViewGroup).getChildAt(0) as android.widget.TextView
            view.resources.displayMetrics.density to view.resources.configuration.fontScale
        }
        check(abs(nextDensity.first - 3f) < 0.05f) { "expected rescaled density ~3.0, got ${nextDensity.first}" }
        check(abs(nextDensity.second - 1f) < 0.05f) { "expected rescaled fontScale ~1.0, got ${nextDensity.second}" }
        // Invalid scale values are refused.
        check(mistake(Writer.block().scale(0f, 1f).take()) != null) { "zero unit accepted" }
        check(mistake(Writer.block().scale(1f, 0f).take()) != null) { "zero fontScale accepted" }
    },

    "opacity on text and canvas works with static, transition and scroll track" to {
        val white = 0xFFFFFFFFL
        show {
            motions(1).timed(240f, 0f, 0f, 1f, 1f)
            box(0, 1, 0, 0, 200, 1000, 1200, filled(white))
            // Plain text with a link: no opacity set, same layout and touches.
            val linkFont = black.copy(size = 60f)
            text(1, 2, 0, Words(linkFont, listOf("Tap link" to linkFont), links = listOf(1)), 40, 20, 400, 100)
            // Static and transitioning text and canvas.
            text(1, 3, 1, Words("Fade text", linkFont), 40, 140, 400, 100)
            look(3, Skin(opacity = 0.4f))
            make(4, Writer.CANVAS).put(1, 4, 2).place(4, 40, 260, 300, 120).canvas(4, 1)
                .u8(2).f32(0f).f32(0f).f32(300f).f32(120f).f32(0f).ends(Ink.of(RED), Ink.NONE, 0f, false)
            make(5, Writer.CANVAS).put(1, 5, 3).place(5, 380, 260, 300, 120).canvas(5, 1)
                .u8(2).f32(0f).f32(0f).f32(300f).f32(120f).f32(0f).ends(Ink.of(RED), Ink.NONE, 0f, false)
            look(5, Skin(opacity = 0.4f))
            // Scroll with text and canvas following scroll opacity.
            make(6, Writer.SCROLL).put(1, 6, 4).place(6, 40, 420, 900, 600).scroll(6, false, 900, 2400)
            box(6, 7, 0, 0, 0, 900, 2400, filled(BLUE))
            text(1, 8, 5, Words("Tracks", linkFont), 40, 1050, 400, 100)
            follows(8, 1).follow(0, 3, 6, listOf(0f to 1f, 300f to 0f))
            make(9, Writer.CANVAS).put(1, 9, 6).place(9, 460, 1050, 200, 100).canvas(9, 1)
                .u8(2).f32(0f).f32(0f).f32(200f).f32(100f).f32(0f).ends(Ink.of(GREEN), Ink.NONE, 0f, false)
            follows(9, 1).follow(0, 3, 6, listOf(0f to 1f, 300f to 0f))
        }
        // Plain text still takes link taps and has alpha 1.
        same(1f, main { find(2)!!.alpha }, "plain text alpha")
        tap(140, 260)
        heard("link 2 1")
        // Static opacity applied to both text and canvas, and visible in rendered pixels.
        same(0.4f, main { find(3)!!.alpha }, "faded text alpha")
        same(1f, main { find(4)!!.alpha }, "opaque canvas alpha")
        same(0.4f, main { find(5)!!.alpha }, "faded canvas alpha")
        val bmp = pixels()
        val solidPx = bmp.getPixel(190, 520)
        val fadedPx = bmp.getPixel(530, 520)
        check(android.graphics.Color.green(fadedPx) > android.graphics.Color.green(solidPx) + 80) {
            "faded canvas over white should blend lighter: solid=${Integer.toHexString(solidPx)} faded=${Integer.toHexString(fadedPx)}"
        }
        // Transition on text and canvas animates smoothly to new opacity.
        show {
            look(3, Skin(opacity = 1f), 1)
            look(5, Skin(opacity = 0.9f), 1)
        }
        until("text and canvas finished transitioning") {
            abs(find(3)!!.alpha - 1f) < 0.01f && abs(find(5)!!.alpha - 0.9f) < 0.01f
        }
        // Real finger swipe on the scroll drives both text and canvas opacity tracks.
        same(1f, main { find(8)!!.alpha }, "tracked text at top")
        same(1f, main { find(9)!!.alpha }, "tracked canvas at top")
        drag(500, 1100, 500, 650)
        until("tracked leaves faded by scroll") {
            find(6)!!.scrollY >= 300 && find(8)!!.alpha == 0f && find(9)!!.alpha == 0f
        }
        // Recycling a faded TextPart resets alpha to 1 for the next plain text.
        show { drop(8) }
        show { text(1, 10, 5, Words("Fresh", black.copy(size = 60f)), 40, 1050, 400, 100) }
        same(1f, main { find(10)!!.alpha }, "recycled plain text alpha")
        // Non-opacity follow on a leaf is refused.
        check(mistake(Writer.block().follows(3, 1).follow(2, 3, 6, listOf(0f to 0f, 100f to 50f)).take()) != null) {
            "non-opacity follow on text accepted"
        }
    },

    "pager inside sideways drag gets the finger until its end" to {
        fun dragCount(node: Int) = events.count { it.startsWith("drag $node ") }
        // 1. Pager inside plain drag(.Across) without rest.
        show {
            box(0, 1, 0, 0, 200, 1000, 1200, filled(BLUE)).hears(1, 4)
            make(2, Writer.SCROLL).put(1, 2, 0).place(2, 100, 100, 800, 600).scroll(2, true, 2400, 600)
            box(2, 3, 0, 0, 0, 800, 600, filled(RED)).hears(3, 1)
            box(2, 4, 1, 800, 0, 800, 600, filled(GREEN)).hears(4, 1)
            box(2, 5, 2, 1600, 0, 800, 600, filled(BLUE)).hears(5, 1)
            rest(2, listOf(0f, 800f, 1600f), 0)
        }
        // Page 0 -> Page 1 with a slow swipe left: inner pager takes it, outer drag gets nothing.
        events.clear()
        down(750, 600)
        move(750, 600, 250, 600, steps = 15, rest = true)
        up(250, 600)
        until("pager at page 1") { find(2)!!.scrollX == 800 }
        same(0, dragCount(1), "outer drag stayed quiet on slow swipe left from page 0")

        // Page 1 -> Page 2 with a fast swipe left: inner pager takes it.
        events.clear()
        down(750, 600)
        move(750, 600, 250, 600, steps = 3, rest = false)
        up(250, 600)
        until("pager at page 2") { find(2)!!.scrollX == 1600 }
        same(0, dragCount(1), "outer drag stayed quiet on fast swipe left from page 1")

        // At page 2 (end), swiping left goes to outer drag(.Across).
        events.clear()
        drag(750, 600, 250, 600)
        check(dragCount(1) > 0) { "outer drag did not get swipe left at pager end" }
        same(1600, main { find(2)!!.scrollX }, "pager stayed at page 2")

        // Page 2 -> Page 1 with a slightly slanted (15 deg) swipe right: inner pager takes it.
        events.clear()
        down(250, 560)
        move(250, 560, 750, 690, steps = 10, rest = true)
        up(750, 690)
        until("pager back at page 1") { find(2)!!.scrollX == 800 }
        same(0, dragCount(1), "outer drag stayed quiet on slanted swipe right from page 2")

        // Page 1 -> Page 0 with a fast swipe right.
        events.clear()
        down(250, 600)
        move(250, 600, 750, 600, steps = 3, rest = false)
        up(750, 600)
        until("pager back at page 0") { find(2)!!.scrollX == 0 }
        same(0, dragCount(1), "outer drag stayed quiet on fast swipe right from page 1")

        // At page 0 (start), swiping right goes to outer drag(.Across).
        events.clear()
        drag(250, 600, 750, 600)
        check(dragCount(1) > 0) { "outer drag did not get swipe right at pager start" }
        same(0, main { find(2)!!.scrollX }, "pager stayed at page 0")

        // 2. Pager inside drag(.Across, rest: [-400, 0, 400]) (hears DRAG_ACROSS | AFTER_SCROLLS = 36).
        show {
            hears(1, 36)
            rest(1, listOf(-400f, 0f, 400f), 1)
        }
        events.clear()
        drag(750, 600, 250, 600)
        until("rest-wrapped pager turned to page 1") { find(2)!!.scrollX == 800 }
        same(0, dragCount(1), "outer rest drag must not steal swipe left while pager can turn")
        drag(250, 600, 750, 600)
        until("rest-wrapped pager returned to page 0") { find(2)!!.scrollX == 0 }
        events.clear()
        drag(250, 600, 750, 600)
        check(dragCount(1) > 0) { "outer rest drag did not take swipe right at pager start" }

        // 3. Plain sideways scroll inside drag(.Across).
        show {
            drop(1)
            box(0, 10, 0, 0, 200, 1000, 1200, filled(BLUE)).hears(10, 4)
            make(11, Writer.SCROLL).put(10, 11, 0).place(11, 100, 100, 800, 600).scroll(11, true, 1600, 600)
            box(11, 12, 0, 0, 0, 1600, 600, filled(GREEN)).hears(12, 1)
        }
        // At scrollX == 0: swipe right goes to outer drag; swipe left scrolls inner.
        events.clear()
        drag(250, 600, 750, 600)
        check(dragCount(10) > 0) { "outer drag did not get swipe right at sideways scroll start" }
        events.clear()
        drag(750, 600, 250, 600)
        check(main { find(11)!!.scrollX } > 200) { "sideways scroll did not scroll left" }
        same(0, dragCount(10), "outer drag stole swipe left from sideways scroll")
        // Reach the end of sideways scroll, then swipe left goes to outer drag.
        show { scrollTo(11, 800, 0, false) }
        events.clear()
        drag(750, 600, 250, 600)
        check(dragCount(10) > 0) { "outer drag did not get swipe left at sideways scroll end" }
        // Swipe right from end scrolls inner back.
        events.clear()
        drag(250, 600, 750, 600)
        check(main { find(11)!!.scrollX } < 600) { "sideways scroll did not scroll right from end" }
        same(0, dragCount(10), "outer drag stole swipe right from sideways scroll")
    },

    "mirrored: pager and sideways scroll inside sideways drag in right-to-left" to {
        fun dragCount(node: Int) = events.count { it.startsWith("drag $node ") }
        // In RTL, page 0 sits at scrollX == range (1600) and turning forward moves right (scrollX decreases).
        show {
            box(0, 1, 0, 0, 200, 1000, 1200, filled(BLUE)).hears(1, 4)
            make(2, Writer.SCROLL).put(1, 2, 0).place(2, 100, 100, 800, 600).scroll(2, true, 2400, 600)
            box(2, 3, 0, 1600, 0, 800, 600, filled(RED)).hears(3, 1)
            box(2, 4, 1, 800, 0, 800, 600, filled(GREEN)).hears(4, 1)
            box(2, 5, 2, 0, 0, 800, 600, filled(BLUE)).hears(5, 1)
            rest(2, listOf(0f, 800f, 1600f), 2)
        }
        same(1600, main { find(2)!!.scrollX }, "RTL pager starts at right edge")
        // At RTL start (scrollX == 1600), swiping left goes to outer drag.
        events.clear()
        drag(750, 600, 250, 600)
        check(dragCount(1) > 0) { "RTL outer drag did not get swipe left at start" }
        same(1600, main { find(2)!!.scrollX }, "RTL pager stayed at start")
        // Swiping right turns forward to middle page (scrollX == 800).
        events.clear()
        drag(250, 600, 750, 600)
        until("RTL pager turned to middle") { find(2)!!.scrollX == 800 }
        same(0, dragCount(1), "RTL outer drag stole forward swipe")
        // Fast swipe right reaches RTL end (scrollX == 0).
        events.clear()
        down(250, 600)
        move(250, 600, 750, 600, steps = 3, rest = false)
        up(750, 600)
        until("RTL pager turned to last page") { find(2)!!.scrollX == 0 }
        same(0, dragCount(1), "RTL outer drag stole fast forward swipe")
        // At RTL end (scrollX == 0), swiping right goes to outer drag.
        events.clear()
        drag(250, 600, 750, 600)
        check(dragCount(1) > 0) { "RTL outer drag did not get swipe right at end" }
        // Swiping left goes back to middle page.
        events.clear()
        drag(750, 600, 250, 600)
        until("RTL pager returned to middle") { find(2)!!.scrollX == 800 }
        same(0, dragCount(1), "RTL outer drag stole backward swipe")
        // Sideways scroll in RTL starting at scrollX == 800.
        show {
            drop(1)
            box(0, 10, 0, 0, 200, 1000, 1200, filled(BLUE)).hears(10, 4)
            make(11, Writer.SCROLL).put(10, 11, 0).place(11, 100, 100, 800, 600).scroll(11, true, 1600, 600).scrollTo(11, 800, 0, false)
            box(11, 12, 0, 0, 0, 1600, 600, filled(GREEN)).hears(12, 1)
        }
        events.clear()
        drag(750, 600, 250, 600)
        check(dragCount(10) > 0) { "RTL outer drag did not get swipe left at scroll start" }
        events.clear()
        drag(250, 600, 750, 600)
        check(main { find(11)!!.scrollX } < 600) { "RTL sideways scroll did not scroll right" }
        same(0, dragCount(10), "RTL outer drag stole scroll right")
    },

    "slanted swipes scroll an upright list inside a pager or sideways drag" to {
        fun swipeAngle(deg: Double, totalPx: Double = 600.0, steps: Int = 12, durationMs: Long = 120L) {
            val rad = Math.toRadians(deg)
            val dx = -(totalPx * kotlin.math.cos(rad))
            val dy = -(totalPx * kotlin.math.sin(rad))
            val startX = 820f
            val startY = 1050f
            down(startX.toInt(), startY.toInt())
            val pause = maxOf(0L, durationMs / steps - 10L)
            for (i in 1..steps) {
                if (pause > 0L) SystemClock.sleep(pause)
                val x = startX + (dx * i / steps).toFloat()
                val y = startY + (dy * i / steps).toFloat()
                move(x.toInt(), y.toInt(), x.toInt(), y.toInt(), steps = 1, rest = false)
            }
            up((startX + dx).toInt(), (startY + dy).toInt())
            settle()
        }
        // 1. Upright scroll inside a pager.
        show {
            make(1, Writer.SCROLL).put(0, 1, 0).place(1, 0, 200, 1000, 1200).scroll(1, true, 2000, 1200)
            make(2, Writer.SCROLL).put(1, 2, 0).place(2, 0, 0, 1000, 1200).scroll(2, false, 1000, 4000)
            box(2, 3, 0, 0, 0, 1000, 4000, filled(RED)).hears(3, 1)
            box(1, 4, 1, 1000, 0, 1000, 1200, filled(GREEN)).hears(4, 1)
            rest(1, listOf(0f, 1000f), 0)
        }
        // Angles above 45 deg have the larger share vertically and scroll the upright list.
        for ((deg, steps, ms) in listOf(Triple(48.0, 12, 120L), Triple(52.0, 12, 120L), Triple(58.0, 12, 120L), Triple(52.0, 36, 600L))) {
            show { scrollTo(1, 0, 0, false); scrollTo(2, 0, 0, false) }
            swipeAngle(deg, steps = steps, durationMs = ms)
            check(main { find(2)!!.scrollY } > 100) { "pager: ${deg}deg (${ms}ms) did not scroll list (scrollY=${main { find(2)!!.scrollY }}, pagerX=${main { find(1)!!.scrollX }})" }
            same(0, main { find(1)!!.scrollX }, "pager: ${deg}deg (${ms}ms) turned page instead of scrolling")
        }
        // Angles below 45 deg have the larger share sideways and turn the pager.
        for (deg in listOf(20.0, 35.0, 40.0)) {
            show { scrollTo(1, 0, 0, false); scrollTo(2, 0, 0, false) }
            swipeAngle(deg, steps = 12, durationMs = 120L)
            until("pager turned at $deg deg") { find(1)!!.scrollX == 1000 }
            same(0, main { find(2)!!.scrollY }, "pager: ${deg}deg scrolled list")
        }

        // 2. Upright scroll inside a part with drag(.Across).
        show {
            drop(1)
            box(0, 10, 0, 0, 200, 1000, 1200, filled(BLUE)).hears(10, 4)
            make(11, Writer.SCROLL).put(10, 11, 0).place(11, 0, 0, 1000, 1200).scroll(11, false, 1000, 4000)
            box(11, 12, 0, 0, 0, 1000, 4000, filled(RED)).hears(12, 1)
        }
        for ((deg, steps, ms) in listOf(Triple(50.0, 12, 120L), Triple(52.0, 36, 600L), Triple(58.0, 12, 120L))) {
            show { scrollTo(11, 0, 0, false) }
            events.clear()
            swipeAngle(deg, steps = steps, durationMs = ms)
            check(main { find(11)!!.scrollY } > 100) { "drag: ${deg}deg (${ms}ms) did not scroll list" }
            same(0, events.count { it.startsWith("drag 10 ") }, "drag: ${deg}deg (${ms}ms) stole swipe from list")
        }
        for (deg in listOf(20.0, 35.0, 40.0)) {
            show { scrollTo(11, 0, 0, false) }
            events.clear()
            swipeAngle(deg, steps = 12, durationMs = 120L)
            check(events.any { it.startsWith("drag 10 ") }) { "drag: ${deg}deg did not trigger sideways drag" }
            same(0, main { find(11)!!.scrollY }, "drag: ${deg}deg scrolled list")
        }

        // 3. What goes sideways inside an upright scroll is closer to the finger, so there it keeps the slanted swipe.
        show {
            drop(10)
            make(20, Writer.SCROLL).put(0, 20, 0).place(20, 0, 200, 1000, 1200).scroll(20, false, 1000, 4000)
            make(21, Writer.SCROLL).put(20, 21, 0).place(21, 0, 0, 1000, 1200).scroll(21, true, 3000, 1200)
            box(21, 22, 0, 0, 0, 3000, 1200, filled(GREEN)).hears(22, 1)
        }
        for ((deg, steps) in listOf(30.0 to 12, 40.0 to 12, 40.0 to 4)) {
            show { scrollTo(20, 0, 0, false); scrollTo(21, 0, 0, false) }
            swipeAngle(deg, steps = steps)
            check(main { find(21)!!.scrollX } > 100) { "row: ${deg}deg in $steps steps didn't move it" }
            same(0, main { find(20)!!.scrollY }, "row: ${deg}deg in $steps steps went to the page")
        }
        show {
            drop(20)
            make(30, Writer.SCROLL).put(0, 30, 0).place(30, 0, 200, 1000, 1200).scroll(30, false, 1000, 4000)
            box(30, 31, 0, 0, 0, 1000, 1200, filled(BLUE)).hears(31, 4)
        }
        for (steps in listOf(12, 4)) {
            show { scrollTo(30, 0, 0, false) }
            events.clear()
            swipeAngle(40.0, steps = steps)
            check(events.any { it.startsWith("drag 31 ") }) { "card: 40deg in $steps steps didn't drag it" }
            same(0, main { find(30)!!.scrollY }, "card: 40deg in $steps steps went to the page")
        }
    },

    "a dragged sheet slides out from where the finger let go" to {
        show {
            motions(1).timed(350f, 0f, 0f, 1f, 1f)
            box(0, 1, 0, 0, 600, 1000, 720, filled(BLUE)).hears(1, 40)
            rest(1, listOf(0f, 720f), 0)
            follows(1, 1).follow(3, 2, 1, listOf(-10_000f to -10_000f, 10_000f to 10_000f))
        }
        val tops = java.util.concurrent.CopyOnWriteArrayList<Float>()
        var releasedAt = 0f
        var exited = false
        val watch = android.view.ViewTreeObserver.OnPreDrawListener {
            val sheet = find(1)
            if (exited && sheet != null) tops += sheet.top + sheet.translationY
            true
        }
        main { renderer.view.viewTreeObserver.addOnPreDrawListener(watch) }
        answer = { event ->
            if (event.startsWith("rests 1 ") && !exited) {
                exited = true
                // Mirror what Tree::write_exit sends when `on drag.end { close() }` removes the sheet.
                val block = Writer.block().apply {
                    follows(1, 0)
                    place(1, 0, 1320, 1000, 720, 1)
                    says(1, 0, 24)
                    hears(1, 0)
                }.take()
                onEngine { renderer.present(block) }
            }
        }
        // Drag the sheet down by ~360 px (to visual top ~960), then let go.
        down(500, 800)
        move(500, 800, 500, 1180, steps = 12, rest = true)
        releasedAt = main { find(1)!!.let { it.top + it.translationY } }
        check(releasedAt > 900f) { "sheet did not follow finger before release: $releasedAt" }
        up(500, 1180)
        until("sheet slid out to bottom") {
            exited && find(1)!!.let { it.top == 1320 && abs(it.translationY) < 1f }
        }
        main { renderer.view.viewTreeObserver.removeOnPreDrawListener(watch) }
        check(tops.size >= 2) { "too few exit frames recorded: $tops" }
        val minTop = tops.minOrNull()!!
        check(minTop >= releasedAt - 30f) {
            "sheet jumped back up from $releasedAt to $minTop on exit (frames: $tops)"
        }
    },

    "back" to {
        show { takesBack(true) }
        key(KeyEvent.KEYCODE_BACK)
        heard("back")
    },

    "mistakes have their place and leave what came before" to {
        fun at(position: Int, words: String, write: Writer.() -> Unit) {
            val mistake = mistake(Writer.block().apply(write).take()) ?: throw Wrong("no mistake: $words")
            same(position, mistake.position, mistake.why)
            check(words in mistake.why) { mistake.why }
        }
        at(1, "no change 99") { u8(99) }
        at(2, "no node 7") { drop(7) }
        at(6, "no part 99") { make(1, 99) }
        at(8, "there is no node 5") { make(2, 2).drop(5) }
        show { box(0, 1, 0, 0, 400, 100, 100); box(1, 3, 0, 0, 0, 10, 10) }
        at(6, "into itself") { put(3, 1, 0) }
        at(10, "the index is 5") { put(0, 3, 5) }
        at(2, "has no children") { put(2, 3, 0) }
        at(14, "a place or size can't be -1") { place(1, 0, 0, -1, 5) }
        at(22, "the table of motions has no 4") { place(1, 0, 0, 1, 5, 4) }
        at(2, "the window can't") { place(0, 0, 0, 1, 1) }
        at(12, "a part 2 can't hear 0") { make(70, 2).hears(70, 0) }
        at(12, "UTF-8") { u8(13).i32(1).u8(0).u8(0).raw(byteArrayOf(97, 98, 99, -1)) }
        at(13, "y in a curve can't be 1.0E30") { motions(1).timed(9f, 0f, 1e30f, 0f, 0f).let { } }
        at(1, "no change 0") { u8(0).make(50, 1) }
        same(0, mistake(ByteBuffer.wrap(byteArrayOf(9)))!!.position, "the version")
        same(0, mistake(ByteBuffer.wrap(ByteArray(0)))!!.position, "nothing at all")
        // The box before the mistake is there.
        mistake(Writer.block().box(0, 60, 0, 0, 0, 5, 5).u8(200).take())
        settle()
        same(listOf(0, 0, 5, 5), seen(60))
        onEngine {
            try {
                renderer.measure(Writer.questions(2).question(-1, Words("a", black)).take())
                throw Wrong("a missing question")
            } catch (_: drip.renderer.BadBytes) {
            }
        }
    },

    "thousands of damaged blocks do no harm" to {
        val whole = Writer.block().apply {
            colours(intArrayOf(RED.toInt(), BLUE.toInt())).motions(2).timed(100f, 0f, 0f, 1f, 1f).spring(300f, 20f)
            box(0, 1, 0, 100, 400, 400, 400, Skin(fill = Ink.at(0), second = Ink.at(1), blur = 5f, shadow = Ink.at(1), behind = 3f, pressed = Skin.Press(1f, 1f, Ink.at(1)))).hears(1, 15)
            text(1, 2, 0, Words(black, listOf("one" to black, "zwei \u00fc" to black.copy(size = 60f))), 0, 0, 200, 80)
            field(3, 700, "value").says(3, 0, 0, "Name")
            make(4, Writer.SCROLL).put(0, 4, 0).place(4, 0, 900, 500, 500, 1).scroll(4, false, 500, 2000).scrollTo(4, 0, 100, true)
            make(5, Writer.CANVAS).put(4, 5, 0).place(5, 0, 0, 500, 500).canvas(5, 2)
            u8(1).f32(0f).f32(0f).f32(10f).f32(10f).ends(Ink.NONE, Ink.at(0), 2f, true)
            u8(4).i32(3).u8(0).f32(1f).f32(1f).u8(2).f32(1f).f32(1f).f32(1f).f32(1f).f32(9f).f32(9f).u8(3).ends(Ink.at(0), Ink.NONE, 0f, false)
            make(6, Writer.IMAGE).put(4, 6, 0).place(6, 0, 0, 100, 100).image(6, "hills.png", 1)
            make(7, Writer.PHONE).put(4, 7, 0).place(7, 0, 0, 100, 100).phone(7, "words", "x".toByteArray())
            frame(4, 8, 0, 0, 0, 100, 100)
            box(8, 9, 0, 0, 0, 50, 50, filled(RED)).hears(8, 1)
            focus(3).put(4, 1, 0).put(8, 1, 0).share(9, 1, 1, 0).drop(4).drop(3)
        }.take()
        val good = ByteArray(whole.remaining()).also { whole.get(it) }
        same(null, mistake(ByteBuffer.wrap(good)), "the block without damage")
        // Whatever a block left on the screen goes before the next.
        fun clear() {
            for (node in main { childrenOfWindow() }) mistake(Writer.block().drop(node).take())
        }
        for (length in 0 until good.size) {
            mistake(ByteBuffer.wrap(good, 0, length))?.let { check(it.position in 0..length) { "$it in $length bytes" } }
            settleQuickly()
            clear()
        }
        val random = Random(1)
        var refused = 0
        repeat(5000) {
            val bad = good.copyOf()
            repeat(1 + random.nextInt(3)) { bad[random.nextInt(bad.size)] = if (random.nextBoolean()) random.nextInt().toByte() else -1 }
            if (mistake(ByteBuffer.wrap(bad)) != null) refused++
            if (it % 8 == 0) settle()
            settleQuickly()
            clear()
        }
        check(refused > 1000) { "only $refused were refused" }
        show { box(0, 500, 0, 0, 400, 100, 100, filled(GREEN)) }
        same(listOf(0, 400, 100, 100), seen(500), "after all of them")
    },
)

private fun World.childrenOfWindow(): List<Int> {
    val window = renderer.view as android.view.ViewGroup
    return List(window.childCount) { (window.getChildAt(it) as drip.renderer.Part).node!!.id }
}

private fun World.settleQuickly() = main {}
