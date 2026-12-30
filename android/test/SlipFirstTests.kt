package drip.test

import drip.renderer.BoxPart
import drip.renderer.ScrollPart
import kotlin.math.abs

private fun World.firstBar(): BoxPart = main {
    renderer.view.parts().filterIsInstance<BoxPart>().last {
        it.parts().any { child -> (child as? drip.renderer.TextPart)?.lines?.words?.toString() == "FirstBar" }
    }
}

internal val slipFirstTests: List<Pair<String, World.() -> Unit>> = listOf(
    "slip_first: bar takes finger and fling before scroll in both directions and passes remainder on" to {
        val scroll = main { renderer.view.parts().filterIsInstance<ScrollPart>().single() }
        val bar = firstBar()
        val unit = main { renderer.view.resources.displayMetrics.density }
        val barHeight = Math.round(80f * unit)
        val (middleX, startY) = main {
            val place = IntArray(2).also(scroll::getLocationOnScreen)
            place[0] + scroll.width / 2 to place[1] + scroll.height * 2 / 3
        }

        // 1. Small drag down (smaller than barHeight): bar moves, scroll stays at 0!
        val smallStep = barHeight / 2
        down(middleX, startY)
        move(middleX, startY, middleX, startY - smallStep, steps = 6, rest = true)
        val (midBarY, midScrollY) = main { bar.translationY to scroll.scrollY }
        check(midBarY < -5f) { "expected bar to move up while dragging down, found $midBarY" }
        same(0, midScrollY, "scroll moved before first-slip bar finished hiding")

        // 2. Continue dragging past barHeight in the same gesture: bar finishes hiding and remainder scrolls!
        move(middleX, startY - smallStep, middleX, startY - barHeight - (100f * unit).toInt(), steps = 8, rest = true)
        val (hiddenBarY, afterScrollY) = main { bar.translationY to scroll.scrollY }
        check(abs(hiddenBarY + barHeight) <= 4f) { "expected bar fully hidden (-$barHeight), found $hiddenBarY" }
        check(afterScrollY > (40f * unit).toInt()) { "expected remainder to scroll list, found $afterScrollY" }
        up(middleX, startY - barHeight - (100f * unit).toInt())
        settle()

        // Scroll further down so there is plenty of scroll room upward.
        main { scroll.scrollTo(0, (400f * unit).toInt()) }
        settle()
        val scrolledBeforeUp = main { scroll.scrollY }

        // 3. Drag up (finger moves down): bar returns first while scroll stays fixed, then remainder scrolls up!
        down(middleX, startY - barHeight)
        move(middleX, startY - barHeight, middleX, startY - barHeight + smallStep, steps = 6, rest = true)
        val (revBarY, revScrollY) = main { bar.translationY to scroll.scrollY }
        check(revBarY > -barHeight + 5f) { "expected bar to come back before scroll moved up, found $revBarY" }
        same(scrolledBeforeUp, revScrollY, "scroll moved up before first-slip bar finished returning")

        move(middleX, startY - barHeight + smallStep, middleX, startY - barHeight + barHeight + (100f * unit).toInt(), steps = 8, rest = true)
        val (shownBarY, afterUpScrollY) = main { bar.translationY to scroll.scrollY }
        check(abs(shownBarY) <= 4f) { "expected bar fully back (0), found $shownBarY" }
        check(afterUpScrollY < scrolledBeforeUp - (30f * unit).toInt()) { "expected remainder to scroll up, found $afterUpScrollY vs $scrolledBeforeUp" }
        up(middleX, startY - barHeight + barHeight + (100f * unit).toInt())
        settle()

        // 4. Fling down from top: bar hides and remaining fling scrolls the list!
        main { scroll.scrollTo(0, 0) }
        settle()
        down(middleX, startY)
        move(middleX, startY, middleX, startY - barHeight / 2, steps = 3, rest = false)
        up(middleX, startY - barHeight / 2)
        until("fling hid bar and scrolled list") { abs(bar.translationY + barHeight) <= 4f && scroll.scrollY > (30f * unit).toInt() }
    },
)
