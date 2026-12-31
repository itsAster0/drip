package drip.test

import android.view.View
import android.view.ViewTreeObserver
import drip.demo.DemoActivity
import drip.renderer.ScrollPart
import java.util.concurrent.CopyOnWriteArrayList

private fun World.turner() = main { renderer.view.parts().filterIsInstance<ScrollPart>().single { it.sideways } }

/** The pages that are in the tree now, by what they show. On the main thread, as `until` asks. */
private fun World.made() = renderer.view.words().mapNotNull { Regex("^(\\d+): line 1$").find(it)?.groupValues?.get(1)?.toInt() }.sorted()

/** Runs this, and gives the pages of each frame of the pager until it rests at this one: which could be seen, and which of those were there. */
private fun World.frames(pager: ScrollPart, to: Int, work: () -> Unit): List<Pair<List<Int>, List<Int>>> {
    val seen = CopyOnWriteArrayList<Pair<List<Int>, List<Int>>>()
    val look = ViewTreeObserver.OnPreDrawListener {
        val (from, width) = pager.scrollX to pager.width
        val inSight = (from / width..(from + width - 1) / width).toList()
        val places = IntArray(2).also(pager::getLocationInWindow)
        val there = pager.parts().filter { it is ScrollPart && it !== pager && it.isShown }.map { page: View ->
            val at = IntArray(2).also(page::getLocationInWindow)
            Math.round((at[0] - places[0] + from).toFloat() / width)
        }
        seen += inSight to there
        true
    }
    main { pager.viewTreeObserver.addOnPreDrawListener(look) }
    work()
    until("page $to") { pager.scrollX == to * pager.width }
    settle()
    main { pager.viewTreeObserver.removeOnPreDrawListener(look) }
    return seen
}

private fun blank(frames: List<Pair<List<Int>, List<Int>>>) = frames.filter { (inSight, there) -> !there.containsAll(inSight) }

/** A pager that makes only the pages near the one that is seen. */
internal val pagerTests: List<Pair<String, World.() -> Unit>> = listOf(
    "turning: a short pull turns a page only when the finger is fast" to {
        val pager = turner()
        val (x, y) = main {
            IntArray(2).also(pager::getLocationOnScreen).let { it[0] + pager.width / 2 to it[1] + pager.height / 2 }
        }
        fun pull(distance: Int, steps: Int, page: Int) {
            val end = x - (distance * unit()).toInt()
            down(x, y)
            move(x, y, end, y, steps = steps, rest = false)
            up(end, y)
            until("rest on page $page") { pager.scrollX == page * pager.width }
            shows("at $page, added 0")
        }
        pull(40, 49, 0)
        pull(90, 6, 1)
    },

    "turning: a jump shows no blank page and lets go of those that it passed" to {
        val pager = turner()
        same(listOf(0, 1), main { made() }, "at first")
        for ((name, to) in listOf("To 6" to 6, "To 0" to 0, "To 40" to 40, "To 1" to 1)) {
            val frames = frames(pager, to) { press(name) }
            check(frames.size > 3) { "$name took only ${frames.size} frames" }
            same(emptyList<Any>(), blank(frames), "$name: blank frames of ${frames.size}")
            until("only the pages near $to") { made() == (maxOf(0, to - 1)..to + 1).toList() }
        }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "turning: a finger that turns page after page shows no blank one" to {
        val pager = turner()
        val (x, y) = main { IntArray(2).also(pager::getLocationOnScreen).let { it[0] + pager.width / 2 to it[1] + pager.height * 3 / 4 } }
        val way = main { pager.width / 3 }
        val frames = frames(pager, 8) {
            var caught = 0
            for (swipe in 1..40) {
                val from = main { pager.scrollX }
                val page = from / pager.width
                if (page >= 7) break
                if (from % pager.width != 0) caught++
                // The next one comes as soon as this one is let go of, and that is before it rests.
                down(x + way, y)
                move(x + way, y, x - way, y, steps = 5, rest = false)
                up(x - way, y)
                // It goes on from where the finger caught it, and the engine hears of it a moment later.
                fun at() = (0..59).single { "at $it, added 0" in renderer.view.words() }
                until("the page after $from") { at() > page }
                val now = main { at() }
                check(now <= page + 2) { "swipe $swipe from $from brought $now" }
            }
            check(caught > 3) { "caught on its way only $caught times" }
            press("To 8")
        }
        same(emptyList<Any>(), blank(frames), "blank frames of ${frames.size}")
        until("only the pages near it") { made() == listOf(7, 8, 9) }
    },

    "turning: a new jump on the way, and a page as it was left" to {
        val pager = turner()
        press("Add 0")
        shows("Day 0 has 1")
        val page = main { pager.parts().filterIsInstance<ScrollPart>().first { it !== pager } }
        main { page.scrollTo(0, 300) }
        settle()
        val frames = frames(pager, 1) {
            press("To 40")
            press("To 6")
            press("To 1")
        }
        same(emptyList<Any>(), blank(frames), "blank frames of ${frames.size}")
        press("To 40")
        until("far away") { made() == listOf(39, 40, 41) }
        press("To 0")
        until("back") { made() == listOf(0, 1) }
        shows("Day 0 has 1")
        val again = main { pager.parts().filterIsInstance<ScrollPart>().first { it !== pager && it.isShown } }
        check(again !== page) { "it was never away" }
        same(300, main { again.scrollY }, "where it was read")
        check(main { !again.isVerticalScrollBarEnabled && !again.isHorizontalScrollBarEnabled }) { "it has a scroll bar" }
    },

    "turning: what a jump passed isn't kept" to {
        val pager = turner()
        val gone = ArrayList<java.lang.ref.WeakReference<android.view.View>>()
        val watch = android.view.ViewTreeObserver.OnPreDrawListener {
            for (page in pager.parts().filterIsInstance<ScrollPart>()) if (page !== pager && gone.none { it.get() === page }) gone += java.lang.ref.WeakReference(page)
            true
        }
        main { pager.viewTreeObserver.addOnPreDrawListener(watch) }
        for ((name, to) in listOf("To 40" to 40, "To 1" to 1, "To 40" to 40)) {
            press(name)
            until("only the pages near $to") { made() == listOf(to - 1, to, to + 1) }
        }
        main { pager.viewTreeObserver.removeOnPreDrawListener(watch) }
        check(gone.size > 10) { "only ${gone.size} pages came" }
        fun kept() = gone.mapNotNull { it.get() }.filter { !it.isAttachedToWindow }
        repeat(5) {
            Runtime.getRuntime().gc()
            Runtime.getRuntime().runFinalization()
            Thread.sleep(100)
        }
        android.util.Log.i("drip", "kept ${kept().size} of ${gone.size}")
        check(kept().size <= 1) { "kept ${kept().size} of ${gone.size}" }
    },

    "turning: another width on the way" to {
        val pager = turner()
        press("To 6")
        turn(true)
        until("the page in the wide window") { pager.width > pager.height && pager.scrollX == 6 * pager.width }
        until("only the pages near it") { made() == listOf(5, 6, 7) }
        turn(false)
        until("the first window") { pager.scrollX == 6 * pager.width && made() == listOf(5, 6, 7) }
    },
)
