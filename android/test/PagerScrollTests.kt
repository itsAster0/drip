package drip.test

import drip.renderer.BoxPart
import drip.renderer.ScrollPart
import kotlin.math.abs

private fun World.dotBox(): BoxPart = main {
    renderer.view.parts().filterIsInstance<BoxPart>().last {
        it.parts().any { child -> (child as? drip.renderer.TextPart)?.lines?.words?.toString() == "Dot" }
    }
}

private fun World.runPagerScrollTest(mirrored: Boolean) {
    val pager = main { renderer.view.parts().filterIsInstance<ScrollPart>().single() }
    val dot = dotBox()
    val unit = main { renderer.view.resources.displayMetrics.density }
    val sign = if (mirrored) -1f else 1f
    val (left, middleY, width) = main {
        val place = IntArray(2).also(pager::getLocationOnScreen)
        Triple(place[0], place[1] + pager.height / 2, pager.width)
    }

    // At page 0: opacity is 1.0 and move_x is 0.
    same(true, main { abs(dot.alpha - 1f) < 0.05f && abs(dot.translationX) < 4f }, "start at page 0 (alpha=${main { dot.alpha }}, tx=${main { dot.translationX }})")

    // Drag past halfway to page 1 without lifting: renderer updates follow directly with zero engine traffic.
    val beforeEvents = events.size
    val startX = if (mirrored) left + width / 6 else left + width * 5 / 6
    val pastHalfX = startX - (if (mirrored) -1 else 1) * (width * 3 / 5)
    down(startX, middleY)
    move(startX, middleY, pastHalfX, middleY, steps = 8, rest = true)
    val (midAlpha, midTx) = main { dot.alpha to dot.translationX }
    same(beforeEvents, events.size, "no engine events while dragging pager")
    check(midAlpha in 0.52f..0.90f) { "expected mid alpha between page 0 and 1, found $midAlpha" }
    check(midTx * sign > 12f * unit) { "expected dot moved along page progress, found tx=$midTx (sign=$sign)" }

    // Finish drag to page 1.
    up(pastHalfX, middleY)
    until("settled on page 1") { abs(dot.alpha - 0.5f) < 0.06f && abs(dot.translationX - sign * 60f * unit) < 8f * unit }

    // Swipe to page 2.
    val endX = startX - (if (mirrored) -1 else 1) * (width * 2 / 3)
    drag(startX, middleY, endX, middleY)
    until("settled on page 2") { dot.alpha < 0.06f && abs(dot.translationX - sign * 120f * unit) < 8f * unit }
}

internal val pagerScrollTests: List<Pair<String, World.() -> Unit>> = listOf(
    "pager_scroll: a track returns to zero when its scroll goes away" to {
        press("Track")
        shows("Title")
        fun opacity(value: Float) = until("opacity $value") {
            abs((showing("Title")!!.parent as BoxPart).alpha - value) < 0.01f
        }
        opacity(0.2f)
        press("Toggle")
        val (x, y, height) = main {
            val scroll = scroller()
            val at = IntArray(2).also(scroll::getLocationOnScreen)
            Triple(at[0] + scroll.width / 2, at[1] + scroll.height / 4, scroll.height)
        }
        drag(x, y + height / 2, x, y)
        opacity(1f)
        press("Toggle")
        opacity(0.2f)
    },
    "pager_scroll: pager scroll follows page progress purely in the renderer" to {
        runPagerScrollTest(mirrored = false)
    },
    "pager_scroll, mirrored: pager scroll follows page progress in right to left" to {
        runPagerScrollTest(mirrored = true)
    },
)
