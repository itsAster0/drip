package drip.test

import android.os.SystemClock
import android.view.accessibility.AccessibilityEvent
import drip.demo.DemoActivity
import drip.renderer.CountingPart
import java.util.concurrent.atomic.AtomicInteger

private val font = Font(48f, Ink.of(0xFF16181D), bits = 4)

private fun World.part(node: Int = 1) = find(node) as CountingPart
private fun World.numbers() = renderer.view.parts().filterIsInstance<CountingPart>()

/** A number of its own on the screen, that begins to count from 0 to 1,000 with the motion [first] of a table. */
private fun World.begins(first: Int, motions: Writer.() -> Writer) {
    val (width, height) = measure(-1 to Words("8,888", font))[0]
    show {
        motions().make(1, Writer.COUNTING).put(0, 1, 0).place(1, 40, 200, width, height)
            .counting(1, Words("1,000", font), 0.0, 1000.0, 0, first)
    }
}

private fun World.pictures(name: String) {
    until("the end of the first count") { numbers().none { it.counts } }
    shot("$name-1")
    press("Play")
    press("Walk")
    press("Pay")
    until("the middle") { numbers()[1].run { counts && number < 0 } }
    shot("$name-2")
    until("the end") { numbers().none { it.counts } }
    shot("$name-3")
    val seen = main { numbers().map { it.seen() } }
    same(listOf("100,005", "-1,148.06", "96.3%"), seen, "the last numbers")
    // Everything is inside its place, also on the way.
    main { for (part in numbers()) check(part.lines!!.width <= part.width) { "${part.seen()} needs ${part.lines!!.width} of ${part.width}" } }
    same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
}

val countingTests: List<Pair<String, World.() -> Unit>> = listOf(
    "counting: a change on the way goes on from what is seen, with the speed of a spring" to {
        begins(1) { motions(2).spring(40f, 12f).spring(40f, 12f) }
        until("the middle") { part().number > 300 }
        val before = main { part().number }
        onEngine { renderer.present(Writer.block().counting(1, Words("50", font), 1000.0, 50.0, 1, 2).take()) }
        var highest = 0.0
        until("the way back") {
            val now = part().number
            check(highest > 0 || now > before - 50) { "it jumped from $before to $now" }
            highest = maxOf(highest, now)
            now < before - 100
        }
        check(highest > before + 10) { "it turned at once at $before, and went up to $highest" }
        until("the end") { !part().counts }
        same("50" to 50.0, main { part().seen() to part().number })
    },

    "counting: another look on the way changes nothing, and less motion ends it" to {
        begins(1) { motions(1).timed(3000f, 0f, 0f, 1f, 1f) }
        until("the way") { part().number > 100 }
        val before = main { part().number }
        show { counting(1, Words("1,000", font.copy(ink = Ink.of(0xFFB3261E))), 0.0, 1000.0, 0, 1) }
        same(true, main { part().counts && part().number >= before }, "it goes on")
        show { counting(1, Words("1,000", font), 0.0, 1000.0, 0, 0) }
        same("1,000" to false, main { part().seen() to part().counts })
    },

    "counting: Remove animations shows the answer at once" to {
        withAnimatorScale("0") {
            begins(1) { motions(1).timed(3000f, 0f, 0f, 1f, 1f) }
            same("1,000" to false, main { part().seen() to part().counts })
        }
    },

    "counting: bad bytes are refused" to {
        show { make(1, Writer.COUNTING).put(0, 1, 0).make(2, Writer.BOX).put(0, 2, 1) }
        val words = Words("10", font)
        fun refuses(why: String, write: Writer.() -> Unit) = check(mistake(Writer.block().apply(write).take()) != null) { why }
        refuses("19 decimals") { counting(1, words, 0.0, 10.0, 0, 0, decimals = 19) }
        refuses("five digits") { counting(1, words, 0.0, 10.0, 0, 0, digits = "12345") }
        refuses("a motion that isn't there") { counting(1, words, 0.0, 10.0, 0, 9) }
        refuses("no number") { counting(1, words, Double.NaN, 10.0, 0, 0) }
        refuses("another part") { counting(2, words, 0.0, 10.0, 0, 0) }
    },

    "numbers: fifty count without a script or a layout, and keep their width" to {
        shows("Points")
        until("the end of the first count") { numbers().none { it.counts } }
        press("Many")
        until("the page") { numbers().size >= 50 }
        settle()
        val blocks = AtomicInteger()
        DemoActivity.watch = { what, _ -> if (what == "block") blocks.incrementAndGet() }
        press("Next")
        until("the first frame") { numbers().any { it.counts } }
        val layouts = AtomicInteger()
        main { renderer.view.viewTreeObserver.addOnGlobalLayoutListener { layouts.incrementAndGet() } }
        fun widths() = main { numbers().map { it.width } }
        val before = widths()
        val seen = LinkedHashSet<String>()
        until("the end") {
            seen += numbers()[5].seen()
            numbers().none { it.counts }
        }
        android.util.Log.i("drip", "count: $seen")
        same(before, widths(), "widths")
        check(seen.size > 5) { "only $seen" }
        same(1 to 0, blocks.get() to layouts.get(), "blocks and layouts")
        DemoActivity.watch = null
    },

    "numbers: each language writes them on the way as `show` does at the end" to {
        for (language in listOf("en", "fa", "fr", "tr", "mr")) {
            press(language)
            press("Many")
            until("the page") { numbers().size >= 50 }
            repeat(6) {
                press("Next")
                SystemClock.sleep(100)
                until("the end") { numbers().none { it.counts } }
                main {
                    for (part in numbers()) {
                        val written = StringBuilder().also { part.count!!.write(part.count!!.to, it) }.toString()
                        same(part.lines!!.words, written, "$language ${part.count!!.to}")
                    }
                    check(numbers().any { it.count!!.to < -1000 }) { "nothing is far below zero" }
                }
            }
            shot("numbers-$language")
            key(android.view.KeyEvent.KEYCODE_BACK)
            until("the first page") { numbers().size == 3 }
        }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "numbers: a screen reader hears the last one, once, and a page that comes back doesn't count" to {
        until("the end of the first count") { numbers().none { it.counts } }
        val told = AtomicInteger()
        runner.uiAutomation.setOnAccessibilityEventListener { event ->
            if (event.contentChangeTypes and AccessibilityEvent.CONTENT_CHANGE_TYPE_TEXT != 0) told.incrementAndGet()
        }
        press("Play")
        until("the way") { numbers()[0].counts }
        same("100,005", main { numbers()[0].createAccessibilityNodeInfo().text.toString() }, "on the way")
        until("the end") { !numbers()[0].counts }
        until("the event") { told.get() > 0 }
        settle()
        runner.uiAutomation.setOnAccessibilityEventListener(null)
        same(1, told.get(), "events")
        press("Many")
        until("the page") { numbers().size >= 50 }
        key(android.view.KeyEvent.KEYCODE_BACK)
        until("the first page") {
            val all = numbers()
            check(all.size != 3 || all.none { it.counts }) { "it counts again" }
            all.size == 3
        }
    },

    "numbers, light: pictures" to { pictures("numbers-light") },
    "numbers, dark: pictures" to { pictures("numbers-dark") },
    "numbers, large: pictures" to { pictures("numbers-large") },
    "numbers, mirrored: pictures" to { pictures("numbers-mirrored") },
)
