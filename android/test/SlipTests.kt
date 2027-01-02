package drip.test

import android.accessibilityservice.AccessibilityServiceInfo
import android.animation.ValueAnimator
import android.os.SystemClock
import android.view.KeyEvent
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction
import drip.demo.DemoActivity
import drip.renderer.BoxPart
import drip.renderer.ScrollPart
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.math.abs
import kotlin.math.roundToInt

private fun World.around(text: String): BoxPart {
    var step: View? = showing(text) ?: throw Wrong("no \"$text\"")
    while (!(step is BoxPart && step.moves)) step = step?.parent as? View ?: throw Wrong("nothing moves \"$text\"")
    return step
}

/** How far the bar is away, in units. */
private fun World.slipped() = main { around("Tap the bar").translationY / unit() }

/** The upright scroll that shows this. */
private fun World.page(text: String): ScrollPart = main {
    var step: View? = showing(text) ?: throw Wrong("no \"$text\"")
    var found: ScrollPart? = null
    while (step != null) {
        if (step is ScrollPart && !step.sideways) found = step
        step = step.parent as? View
    }
    found ?: throw Wrong("\"$text\" doesn't scroll")
}

/** Waits until the bar stands still, and says where. */
private fun World.rested(): Float {
    var place = -1f
    var since = 0L
    until("the bar to rest") {
        val now = around("Tap the bar").translationY
        if (now != place) {
            place = now
            since = SystemClock.uptimeMillis()
        }
        SystemClock.uptimeMillis() - since > 250
    }
    return place / unit()
}

private fun World.rests(at: Float, what: String) = rested().let { check(abs(it - at) < 0.6f) { "$what: the bar rests at $it and not at $at" } }

/** A finger in the middle of a page that has moved it so far down in units and stays there. */
private class Finger(val world: World, page: ScrollPart) {
    private val slop = android.view.ViewConfiguration.get(page.context).scaledTouchSlop
    private val at = world.main { IntArray(2).also(page::getLocationOnScreen).let { it[0] + page.width / 2 to it[1] + page.height * 2 / 3 } }
    private val x = at.first
    private var y = at.second
    private var began = false

    init {
        world.down(x, y)
    }

    fun go(units: Int, rest: Boolean = true): Finger {
        // The page only goes along after the slop.
        val way = (units * world.unit()).roundToInt() + if (began) 0 else if (units > 0) slop else -slop
        began = true
        world.move(x, y, x, y - way, rest = rest)
        y -= way
        world.settle()
        return this
    }

    /** Holds still long enough that a lift doesn't fling what the finger dragged. */
    fun still() = apply {
        world.move(x, y, x, y, steps = 20, rest = false)
        world.settle()
    }

    fun up() = world.up(x, y).also { world.settle() }
}

private fun World.finger(page: ScrollPart) = Finger(this, page)

/** Leaves the page in its middle with the bar away. */
private fun World.readOn(text: String) {
    finger(page(text)).run {
        go(200)
        go(20)
        up()
    }
    rests(74f, "after reading on")
}

private fun World.fling(page: ScrollPart, down: Boolean) {
    val (x, y) = main { IntArray(2).also(page::getLocationOnScreen).let { it[0] + page.width / 2 to it[1] + page.height / 2 } }
    val way = main { page.height / 3 } * if (down) -1 else 1
    down(x, y - way / 2)
    move(x, y - way / 2, x, y + way / 2, steps = 4, rest = false)
    up(x, y + way / 2)
}

internal fun World.scaled(work: () -> Unit) {
    val old = shell("settings get global animator_duration_scale").trim().takeIf { it.isNotEmpty() && it != "null" } ?: "1"
    try {
        shell("settings put global animator_duration_scale 0")
        until("no animations") { !ValueAnimator.areAnimatorsEnabled() }
        work()
    } finally {
        shell("settings put global animator_duration_scale $old")
        until("animations") { old == "0" || ValueAnimator.areAnimatorsEnabled() }
    }
}

/** A bar that goes along with the scroll. */
internal val slipTests: List<Pair<String, World.() -> Unit>> = listOf(
    "slips: a bar goes with the finger by the way of the page, and rests at the closer end" to {
        val page = page("Line 1")
        val finger = finger(page)
        finger.go(30)
        val way = main { page.scrollY } / unit()
        check(way in 25f..35f) { "the page went $way" }
        check(abs(slipped() - way) < 0.6f) { "the page went $way and the bar ${slipped()}" }
        // A finger that rests holds the bar where it is.
        SystemClock.sleep(500)
        check(abs(slipped() - way) < 0.6f) { "the bar went by itself to ${slipped()}" }
        // 40 of 100 goes back, 60 goes on.
        finger.up()
        rests(0f, "below the half")
        finger(page).run {
            go(44)
            up()
        }
        rests(74f, "above the half")
        // Far down, 30 back is 30 of the bar, wherever the page is.
        finger(page).run {
            go(300)
            // Android guesses where a finger goes, so one that stops all at once has gone back a little already.
            val (from, before) = slipped() to main { page.scrollY }
            check(from > 50f) { "the bar is at $from" }
            go(-30)
            val back = (before - main { page.scrollY }) / unit()
            check(back in 25f..35f) { "the page went $back back" }
            check(abs(from - slipped() - back) < 0.6f) { "the page went $back back and the bar from $from to ${slipped()}" }
            up()
        }
        rested()
        finger(page).run {
            go(120)
            go(-55)
            up()
        }
        rests(0f, "55 of 74 back")
    },

    "slips: a fling takes it along both ways without the engine" to {
        val page = page("Line 1")
        val came = CopyOnWriteArrayList<String>()
        DemoActivity.watch = { what, bytes -> came += "$what ${bytes.duplicate().get(0)}" }
        fling(page, down = true)
        rests(74f, "a fling down")
        // It says so a frame after the page stands still, and a finger in between would keep it from that.
        until("the end of the fling") { !page.flies && came.isNotEmpty() }
        check(main { page.scrollY } > 100 * unit()) { "no fling" }
        fling(page, down = false)
        rests(0f, "a fling up")
        until("the end of the fling") { !page.flies }
        settle()
        DemoActivity.watch = null
        // Once for each end, and nothing for a frame.
        same(listOf("event 19", "event 19"), came.toList(), "events and blocks")
    },

    "slips: a new scroll stops the spring where it is" to {
        val page = page("Line 1")
        val seen = CopyOnWriteArrayList<Float>()
        val bar = main { around("Tap the bar") }
        main { bar.viewTreeObserver.addOnPreDrawListener { seen += bar.translationY / unit(); true } }
        finger(page).run {
            go(50)
            up()
        }
        until("the spring") { seen.last() in 52f..73f }
        val second = finger(page)
        second.go(-10)
        val at = slipped()
        SystemClock.sleep(400)
        check(abs(slipped() - at) < 0.6f && at < 73.5f) { "it went on from $at to ${slipped()}" }
        second.up()
        // The last steps of a spring come closer and closer, and none of them jumps.
        rested()
        check(seen.zipWithNext().all { (a, b) -> abs(b - a) < 40 }) { "it jumped: $seen" }
    },

    "slips: the end of a page takes nothing along, and at the top it's there" to {
        val page = page("Line 1")
        press("Jump")
        until("the jump") { page.scrollY > 0 && !page.flies }
        rests(0f, "a jump by the script")
        readOn("Line 30")
        // To the very end, and then further. Only what the page moves counts.
        repeat(6) { fling(page, down = true); until("rest") { !page.flies } }
        val end = main { page.scrollY }
        finger(page).run {
            go(120)
            same(end, main { page.scrollY }, "the end")
            check(abs(slipped() - 74) < 0.6f) { "the stretch moved the bar to ${slipped()}" }
            go(-20)
            up()
        }
        rests(74f, "the end")
        // The page gets too short to scroll.
        press("Few")
        rests(0f, "a short page")
        press("Few")
        rests(0f, "a long page again")
    },

    "slips: another page and the script bring it back" to {
        readOn("Line 1")
        press("Again")
        shows("redrawn 1")
        rests(74f, "drawn again")
        press("Undo")
        settle()
        rests(74f, "a show that was undone")
        press("Show")
        rests(0f, "a show")
        readOn("Line 8")
        press("Tall")
        rests(110f, "a taller bar that was away")
        press("Tall")
        rests(74f, "and back")
        // Another screen, and here again, with the page where it was.
        press("Other")
        press("Close")
        shows("redrawn 1")
        rests(74f, "after another screen")
        press("Short")
        rests(0f, "a short page")
        press("Long")
        readOn("Line 1")
        press("None")
        rests(0f, "a page without a scroll")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "slips: two pages side by side have one bar" to {
        press("Pair")
        shows("Left 1")
        val pager = main { renderer.view.parts().filterIsInstance<ScrollPart>().single { it.sideways } }
        readOn("Left 1")
        fun turnTo(right: Boolean) {
            val (x, y) = main { IntArray(2).also(pager::getLocationOnScreen).let { it[0] + pager.width / 2 to it[1] + pager.height / 2 } }
            val way = main { pager.width / 3 } * if (right) -1 else 1
            drag(x - way, y, x + way, y)
            until("the page") { pager.scrollX == if (right) pager.width else 0 }
        }
        // The other page is at its top.
        turnTo(right = true)
        rests(0f, "at the top of the other page")
        readOn("Right 1")
        // This one is where it was, so the bar stays away. Going sideways moves nothing.
        turnTo(right = false)
        rests(74f, "in the middle of the first page")
    },

    "slips: scrolls inside each other count once" to {
        press("Nest")
        shows("Inner 1")
        val outer = page("Inner 1")
        val inner = main { renderer.view.parts().filterIsInstance<ScrollPart>().single { it !== outer } }
        val (x, y) = main { IntArray(2).also(inner::getLocationOnScreen).let { it[0] + inner.width / 2 to it[1] + inner.height * 3 / 4 } }
        val slop = android.view.ViewConfiguration.get(outer.context).scaledTouchSlop
        val way = (40 * unit()).roundToInt()
        down(x, y)
        move(x, y, x, y - way - slop)
        settle()
        val moved = main { inner.scrollY + outer.scrollY } / unit()
        check(moved in 30f..50f) { "they went $moved" }
        check(abs(slipped() - moved) < 0.6f) { "they went $moved and the bar ${slipped()}" }
        up(x, y - way - slop)
        rested()
    },

    "slips: away or faded it takes no taps, and the keyboard brings it back" to {
        press("Tap the bar")
        press("Fades")
        shows("tapped 1 faded 1")
        val bar = middleOf("Tap the bar")
        val faded = middleOf("Fades")
        readOn("Line 1")
        same(0f, main { around("Fades").alpha }, "how much can be seen")
        tap(bar.first, bar.second)
        tap(faded.first, faded.second)
        settle()
        shows("tapped 1 faded 1")
        // The Tab key leads into it, and nobody should be where nothing can be seen.
        for (i in 1..40) {
            key(KeyEvent.KEYCODE_TAB)
            if (main { around("Tap the bar").hasFocus() }) break
        }
        check(main { around("Tap the bar").hasFocus() }) { "the keyboard never got there" }
        rests(0f, "with the focus")
    },

    "slips: without animations it follows the finger and jumps to its end" to {
        scaled {
            val page = page("Line 1")
            finger(page).run {
                go(30)
                check(slipped() in 25f..35f) { "it is at ${slipped()}" }
                up()
            }
            same(0f, slipped(), "the end below the half")
            finger(page).run {
                go(50)
                up()
            }
            check(abs(slipped() - 74) < 0.6f) { "it is at ${slipped()}" }
        }
    },

    "slips: a wheel takes it along, and for a screen reader it stays" to {
        val page = page("Line 1")
        val (x, y) = main { IntArray(2).also(page::getLocationOnScreen).let { it[0] + page.width / 2 to it[1] + page.height / 2 } }
        repeat(3) { wheel(x, y, down = 1f) }
        rests(74f, "a wheel")
        val automation = runner.uiAutomation
        val info = automation.serviceInfo
        val before = info.flags
        info.flags = before or AccessibilityServiceInfo.FLAG_REQUEST_TOUCH_EXPLORATION_MODE
        automation.serviceInfo = info
        try {
            until("touch exploration") { renderer.view.context.getSystemService(android.view.accessibility.AccessibilityManager::class.java).isTouchExplorationEnabled }
            rests(0f, "as soon as somebody listens")
            check(main { page.performAccessibilityAction(AccessibilityAction.ACTION_SCROLL_DOWN.id, null) }) { "no page further" }
            until("the next page") { !page.flies }
            rests(0f, "while somebody listens")
        } finally {
            info.flags = before
            automation.serviceInfo = info
        }
    },

    "slips: a staying bar rests where the finger leaves it" to {
        press("Stay")
        val page = page("Line 1")
        finger(page).run {
            go(30, rest = false)
            val at = slipped()
            check(at in 25f..35f) { "before the finger lifted it was at $at" }
            still()
            up()
            rests(at, "a staying bar")
        }
    },

    "slips: a staying first bar rests partway and returns at the top" to {
        press("Stay")
        press("First")
        val owner = main { renderer.view.parts().filterIsInstance<BoxPart>().first { it.slip != null } }
        until("stay and first") { owner.slip?.stay == true && owner.slip?.first == true }
        val page = page("Line 1")
        val finger = finger(page)
        finger.go(200, rest = false)
        finger.still()
        finger.up()
        rests(74f, "hidden before scrolling back")
        val scrolled = main { page.scrollY }
        check(scrolled > 30 * unit()) { "the page only went to $scrolled" }
        finger(page).run {
            go(-30, rest = false)
            val partway = slipped()
            check(partway > 5f && partway < 69f) { "dragging back put the bar at $partway" }
            still()
            up()
            rests(partway, "partway back")
        }
        same(scrolled, main { page.scrollY }, "the page stayed while the bar came back")
        finger(page).run {
            go(-300, rest = false)
            still()
            up()
        }
        rests(0f, "at the top")
        same(0, main { page.scrollY }, "the page at the top")
    },

    "slips: show brings a staying bar back to zero" to {
        press("Stay")
        val page = page("Line 1")
        val finger = finger(page)
        finger.go(30, rest = false)
        val at = slipped()
        check(at in 25f..35f) { "before the finger lifted it was at $at" }
        finger.still()
        finger.up()
        rests(at, "before a show")
        press("Show")
        rests(0f, "after a show")
    },

    "slips: a bar that doesn't stay still snaps to the nearer end" to {
        val page = page("Line 1")
        finger(page).run {
            go(30, rest = false)
            still()
            up()
        }
        rests(0f, "below the half")
        finger(page).run {
            go(44, rest = false)
            still()
            up()
        }
        rests(74f, "above the half")
    },
)
