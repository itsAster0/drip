package drip.test

import android.os.SystemClock
import kotlin.math.cos
import kotlin.math.sin

private fun Writer.box(parent: Int, node: Int, index: Int, x: Int, y: Int, width: Int, height: Int, colour: Long) =
    make(node, Writer.BOX).put(parent, node, index).look(node, Skin(fill = Ink.of(colour))).place(node, x, y, width, height)

private fun World.swipeFrom(startX: Int, startY: Int, byX: Int, byY: Int, steps: Int = 12) {
    down(startX, startY)
    for (step in 1..steps) {
        val x = startX + byX * step / steps
        val y = startY + byY * step / steps
        move(x, y, x, y, steps = 1, rest = false)
    }
    up(startX + byX, startY + byY)
    settle()
}

private fun World.curvedSwipe(startX: Int, startY: Int, middleX: Int, middleY: Int, endX: Int, endY: Int) {
    down(startX, startY)
    move(startX, startY, middleX, middleY, steps = 6, rest = false)
    move(middleX, middleY, endX, endY, steps = 12, rest = true)
    up(endX, endY)
    settle()
}

private fun World.runNestedSlantCases(mirrored: Boolean) {
    val side = if (mirrored) 1 else -1
    val startX = if (mirrored) 220 else 820
    val startY = 1050
    fun angle(degrees: Double, total: Double = 550.0) {
        val radians = Math.toRadians(degrees)
        swipeFrom(startX, startY, (side * total * cos(radians)).toInt(), -(total * sin(radians)).toInt())
    }
    val pagerStart = if (mirrored) 1000 else 0
    val pagerNext = if (mirrored) 0 else 1000

    fun resetPager(node: Int, scroll: Int = 0) {
        show {
            rest(node, emptyList(), 0)
            if (scroll != 0) scrollTo(scroll, 0, 0, false)
        }
        show { rest(node, listOf(0f, 1000f), if (mirrored) 1 else 0) }
    }

    // 1. scroll in pager: larger share wins, and curved swipes stay locked to the first winner.
    show {
        make(1, Writer.SCROLL).put(0, 1, 0).place(1, 0, 200, 1000, 1200).scroll(1, true, 2000, 1200)
        make(2, Writer.SCROLL).put(1, 2, 0).place(2, pagerStart, 0, 1000, 1200).scroll(2, false, 1000, 4000)
        box(2, 3, 0, 0, 0, 1000, 4000, 0xFFFF0000).hears(3, 1)
        box(1, 4, 1, pagerNext, 0, 1000, 1200, 0xFF00FF00).hears(4, 1)
        rest(1, listOf(0f, 1000f), if (mirrored) 1 else 0)
    }
    angle(35.0)
    until("scroll in pager: 35deg turned pager") { find(1)!!.scrollX == pagerNext }
    same(0, main { find(2)!!.scrollY }, "scroll in pager: 35deg stayed off scroll")

    resetPager(1, 2)
    angle(55.0)
    check(main { find(2)!!.scrollY } > 100) { "scroll in pager: 55deg did not scroll" }
    same(pagerStart, main { find(1)!!.scrollX }, "scroll in pager: 55deg stayed off pager")

    resetPager(1, 2)
    curvedSwipe(startX, startY, startX + side * 60, startY - 25, startX + side * 80, startY - 400)
    until("scroll in pager: curved horizontal-first stayed on pager") { find(1)!!.scrollX == pagerNext || find(1)!!.scrollX == pagerStart }
    same(0, main { find(2)!!.scrollY }, "scroll in pager: curved horizontal-first moved scroll")

    resetPager(1, 2)
    curvedSwipe(startX, startY, startX + side * 25, startY - 60, startX + side * 420, startY - 120)
    check(main { find(2)!!.scrollY } > 50) { "scroll in pager: curved vertical-first did not scroll" }
    same(pagerStart, main { find(1)!!.scrollX }, "scroll in pager: curved vertical-first turned pager")

    // 2. pager in list: larger share wins, and curved swipes stay locked.
    show {
        drop(1)
        make(10, Writer.SCROLL).put(0, 10, 0).place(10, 0, 200, 1000, 1200).scroll(10, false, 1000, 4000)
        make(11, Writer.SCROLL).put(10, 11, 0).place(11, 0, 0, 1000, 1200).scroll(11, true, 2000, 1200)
        box(11, 12, 0, pagerStart, 0, 1000, 1200, 0xFF0000FF).hears(12, 1)
        box(11, 13, 1, pagerNext, 0, 1000, 1200, 0xFF00FF00).hears(13, 1)
        rest(11, listOf(0f, 1000f), if (mirrored) 1 else 0)
    }
    angle(35.0)
    until("pager in list: 35deg turned pager") { find(11)!!.scrollX == pagerNext }
    same(0, main { find(10)!!.scrollY }, "pager in list: 35deg scrolled list")

    resetPager(11, 10)
    angle(55.0)
    check(main { find(10)!!.scrollY } > 100) { "pager in list: 55deg did not scroll list" }
    same(pagerStart, main { find(11)!!.scrollX }, "pager in list: 55deg turned pager")

    resetPager(11, 10)
    curvedSwipe(startX, startY, startX + side * 60, startY - 25, startX + side * 120, startY - 400)
    same(0, main { find(10)!!.scrollY }, "pager in list: curved horizontal-first moved list")

    // 3. drag(.Across) in list: larger share wins, never both.
    show {
        drop(10)
        make(20, Writer.SCROLL).put(0, 20, 0).place(20, 0, 200, 1000, 1200).scroll(20, false, 1000, 4000)
        box(20, 21, 0, 0, 0, 1000, 1200, 0xFF0000FF).hears(21, 4)
    }
    events.clear()
    angle(35.0)
    check(events.any { it.startsWith("drag 21 ") }) { "drag(.Across) in list: 35deg did not drag" }
    same(0, main { find(20)!!.scrollY }, "drag(.Across) in list: 35deg scrolled list")

    show { scrollTo(20, 0, 0, false) }
    events.clear()
    angle(55.0)
    check(main { find(20)!!.scrollY } > 100) { "drag(.Across) in list: 55deg did not scroll list" }
    same(0, events.count { it.startsWith("drag 21 ") }, "drag(.Across) in list: 55deg dragged card")

    show { scrollTo(20, 0, 0, false) }
    events.clear()
    curvedSwipe(startX, startY, startX + side * 60, startY - 25, startX + side * 120, startY - 400)
    check(events.any { it.startsWith("drag 21 ") }) { "drag(.Across) in list: curved horizontal-first did not drag" }
    same(0, main { find(20)!!.scrollY }, "drag(.Across) in list: curved horizontal-first scrolled list")

    // 4. drag(.Down) with a list inside (without rest and with rest, and inside a pager).
    show {
        drop(20)
        make(30, Writer.SCROLL).put(0, 30, 0).place(30, 0, 200, 1000, 1200).scroll(30, true, 2000, 1200)
        box(30, 31, 0, pagerStart, 0, 1000, 1200, 0xFF0000FF).hears(31, 8)
        make(32, Writer.SCROLL).put(31, 32, 0).place(32, 0, 0, 1000, 1200).scroll(32, false, 1000, 4000)
        box(32, 33, 0, 0, 0, 1000, 4000, 0xFFFF0000).hears(33, 1)
        box(30, 34, 1, pagerNext, 0, 1000, 1200, 0xFF00FF00).hears(34, 1)
        rest(30, listOf(0f, 1000f), if (mirrored) 1 else 0)
    }
    // 35deg turns pager; neither drag(.Down) nor list moves.
    events.clear()
    angle(35.0)
    until("drag(.Down)+list in pager: 35deg turned pager") { find(30)!!.scrollX == pagerNext }
    same(0, main { find(32)!!.scrollY }, "drag(.Down)+list: 35deg scrolled list")
    same(0, events.count { it.startsWith("drag 31 ") }, "drag(.Down)+list: 35deg dragged down")

    // 55deg upward swipe scrolls list down while drag(.Down) and pager stay quiet.
    resetPager(30, 32)
    events.clear()
    angle(55.0)
    check(main { find(32)!!.scrollY } > 100) { "drag(.Down)+list: 55deg up did not scroll list" }
    same(pagerStart, main { find(30)!!.scrollX }, "drag(.Down)+list: 55deg up turned pager")
    same(0, events.count { it.startsWith("drag 31 ") }, "drag(.Down)+list: 55deg up dragged down while list can scroll")

    // At top of list, pulling downward goes to drag(.Down), not pager or list.
    resetPager(30, 32)
    events.clear()
    swipeFrom(startX, 500, side * 120, 360)
    check(events.any { it.startsWith("drag 31 ") }) { "drag(.Down)+list: pull down at top did not trigger drag" }
    same(0, main { find(32)!!.scrollY }, "drag(.Down)+list: pull down moved list")
    same(pagerStart, main { find(30)!!.scrollX }, "drag(.Down)+list: pull down turned pager")

    // With rest (afterScrolls): list still scrolls on 55deg up, sheet takes pull-down at top, pager takes 35deg.
    resetPager(30, 32)
    show {
        hears(31, 40)
        rest(31, listOf(0f, 400f), 0)
    }
    events.clear()
    angle(35.0)
    until("sheet+list in pager: 35deg turned pager") { find(30)!!.scrollX == pagerNext }
    same(0, main { find(32)!!.scrollY }, "sheet+list: 35deg scrolled list")
    same(0, events.count { it.startsWith("drag 31 ") }, "sheet+list: 35deg moved sheet")

    resetPager(30, 32)
    events.clear()
    swipeFrom(startX, 500, side * 120, 360)
    check(events.any { it.startsWith("drag 31 ") }) { "sheet+list: pull down at top did not move sheet" }
    same(pagerStart, main { find(30)!!.scrollX }, "sheet+list: pull down turned pager")
}

internal val swipeTests: List<Pair<String, World.() -> Unit>> = listOf(
    "slanted swipes decide once for nested scrolls, pagers and drags" to {
        runNestedSlantCases(mirrored = false)
    },

    "mirrored: slanted swipes decide once for nested scrolls, pagers and drags" to {
        runNestedSlantCases(mirrored = true)
    },

    "a slightly slanted start in a plain list still scrolls" to {
        show {
            make(1, Writer.SCROLL).put(0, 1, 0).place(1, 0, 200, 1000, 1200).scroll(1, false, 1000, 4000)
            box(1, 2, 0, 0, 0, 1000, 4000, 0xFF0000FF).hears(2, 1)
        }
        // Starts mostly sideways (past touch slop), then goes up: nobody sideways is on the path, so the list must not be dead.
        curvedSwipe(500, 1000, 560, 985, 570, 620)
        check(main { find(1)!!.scrollY } > 150) { "plain list stayed dead after slanted start: scrollY=${main { find(1)!!.scrollY }}" }

        // Even a straight 35-degree drag still scrolls when nothing sideways is on the path.
        show { scrollTo(1, 0, 0, false) }
        swipeFrom(820, 1050, -450, -315)
        check(main { find(1)!!.scrollY } > 150) { "plain list stayed dead on 35deg swipe: scrollY=${main { find(1)!!.scrollY }}" }
        SystemClock.sleep(50)
    },
)
