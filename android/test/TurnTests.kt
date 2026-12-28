package drip.test

import android.os.SystemClock
import drip.demo.DemoActivity
import drip.renderer.ScrollPart
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.roundToInt

internal fun World.scroller() = renderer.view.parts().filterIsInstance<ScrollPart>().single()

/**
 * Moves a finger over the only scroll so far in units, where down shows what is above. Without [rest] it flies on. One that stops from full speed
 * would turn it: Android guesses where a finger goes, and takes that back.
 */
internal fun World.swipe(by: Int, rest: Boolean = true) {
    val (x, y) = main { IntArray(2).also(scroller()::getLocationOnScreen).let { it[0] + scroller().width / 2 to it[1] + scroller().height / 2 } }
    val way = main { (by * unit()).roundToInt() }
    down(x, y - way / 2)
    move(x, y - way / 2, x, y - way / 2 + way, steps = if (rest) max(10, abs(by) / 4) else 4, rest = rest)
    up(x, y - way / 2 + way)
    settle()
}

/** Waits until nothing scrolls any more. */
internal fun World.still() {
    var place = -1
    var since = 0L
    until("the end of the scroll") {
        val now = scroller().scrollY
        if (now != place) {
            place = now
            since = SystemClock.uptimeMillis()
        }
        SystemClock.uptimeMillis() - since > 200
    }
}

/** What the app has heard so far: `d` for down and `u` for up. */
private fun World.turned(all: String) {
    val found = { main { renderer.view.words() }.first { it.startsWith("said ") } }
    for (i in 1..40) if (found() != "said $all.") SystemClock.sleep(50)
    settle()
    check(found() == "said $all.") { "expected $all, found ${found()} at ${main { scroller().scrollY } / unit()}" }
}

/** When a scroll says that it goes the other way. */
internal val turnTests: List<Pair<String, World.() -> Unit>> = listOf(
    "turns: a scroll says it once when a finger or a fling turns it" to {
        shows("Line 1")
        settle()
        val sent = java.util.concurrent.CopyOnWriteArrayList<Int>()
        DemoActivity.watch = { what, bytes -> if (what == "event") sent += bytes.duplicate().get(0).toInt() }
        // The finger itself moves by its slop first, so 60 units are more than 24 for the page.
        swipe(-60)
        check(main { scroller().scrollY } > 24 * unit()) { "the page went ${main { scroller().scrollY }}" }
        turned("d")
        swipe(-200)
        turned("d")
        // Less than 24 units back is no turn.
        swipe(24)
        settle()
        turned("d")
        // With what comes now it's more than that. The first part counts, because the page went no further meanwhile.
        swipe(26)
        turned("du")
        swipe(-300, rest = false)
        still()
        turned("dud")
        // A fling to the top turns it once, and arriving there says nothing more.
        repeat(3) { swipe(300, rest = false) }
        still()
        turned("dudu")
        same(0, main { scroller().scrollY }, "the top")
        same(4, sent.count { it == 18 }, "events for four turns")
        DemoActivity.watch = null
    },

    "turns: a jump and shorter content turn nothing, but the top is up" to {
        press("Far")
        until("line 60") { "Line 60" in renderer.view.words() && scroller().scrollY > 0 }
        still()
        turned("")
        press("Near")
        still()
        turned("")
        swipe(-100)
        turned("d")
        press("Far")
        still()
        press("Near")
        still()
        turned("d")
        // The page is shorter now, and the scroll goes back as far as it has to.
        press("Far")
        still()
        press("Shorter")
        until("the shorter list") { "Line 60" !in renderer.view.words() }
        still()
        check(main { scroller().scrollY } > 0) { "it isn't at the top" }
        turned("d")
        press("Top")
        turned("du")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
)
