package drip.test

import android.view.ViewConfiguration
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
        val unit = main { unit() }
        val slop = main { ViewConfiguration.get(scroll.context).scaledTouchSlop }
        val barHeight = main { bar.height }
        val (middleX, startY, upperY) = main {
            val place = IntArray(2).also(scroll::getLocationOnScreen)
            Triple(place[0] + scroll.width / 2, place[1] + scroll.height * 2 / 3, place[1] + scroll.height / 3)
        }

        // 1. Small drag down (smaller than barHeight): bar moves, scroll stays at 0.
        val smallStep = barHeight / 2 + slop
        down(middleX, startY)
        move(middleX, startY, middleX, startY - smallStep, steps = 12, rest = false)
        settle()
        val (halfBarY, halfScrollY) = main { bar.translationY to scroll.scrollY }
        check(halfBarY < -barHeight / 4f) {
            "expected bar to move up while dragging down, found barY=$halfBarY scrollY=$halfScrollY barHeight=$barHeight"
        }
        same(0, halfScrollY, "scroll moved before first-slip bar finished hiding")

        // 2. Continue dragging past barHeight in the same gesture: bar finishes hiding and remainder scrolls.
        val endDownY = startY - smallStep - barHeight - (120f * unit).toInt()
        move(middleX, startY - smallStep, middleX, endDownY, steps = 20, rest = false)
        settle()
        val (hiddenBarY, afterScrollY) = main { bar.translationY to scroll.scrollY }
        check(abs(hiddenBarY + barHeight) <= 4f) {
            "expected bar fully hidden (-$barHeight), found barY=$hiddenBarY scrollY=$afterScrollY"
        }
        check(afterScrollY > (40f * unit).toInt()) {
            "expected remainder to scroll list, found scrollY=$afterScrollY barY=$hiddenBarY"
        }
        up(middleX, endDownY)
        settle()

        // Scroll further down (cancelling any leftover fling) so there is plenty of scroll room upward.
        main {
            scroll.goTo(0, (400f * unit).toInt(), 0)
            scroll.settle()
        }
        settle()
        val scrolledBeforeUp = main { scroll.scrollY }

        // 3. Drag up (finger moves down): bar returns first while scroll stays fixed, then remainder scrolls up.
        down(middleX, upperY)
        move(middleX, upperY, middleX, upperY + smallStep, steps = 12, rest = false)
        settle()
        val (backBarY, backScrollY) = main { bar.translationY to scroll.scrollY }
        check(backBarY > -barHeight * 3f / 4f) {
            "expected bar to come back before scroll moved up, found barY=$backBarY scrollY=$backScrollY barHeight=$barHeight"
        }
        same(scrolledBeforeUp, backScrollY, "scroll moved up before first-slip bar finished returning")

        val endUpY = upperY + smallStep + barHeight + (140f * unit).toInt()
        move(middleX, upperY + smallStep, middleX, endUpY, steps = 20, rest = false)
        settle()
        val (shownBarY, afterUpScrollY) = main { bar.translationY to scroll.scrollY }
        check(abs(shownBarY) <= 4f) {
            "expected bar fully back (0), found barY=$shownBarY scrollY=$afterUpScrollY before=$scrolledBeforeUp"
        }
        check(afterUpScrollY < scrolledBeforeUp - (30f * unit).toInt()) {
            "expected remainder to scroll up, found scrollY=$afterUpScrollY vs $scrolledBeforeUp barY=$shownBarY"
        }
        up(middleX, endUpY)
        settle()

        // 4. Fling down from top: bar hides and remaining fling scrolls the list.
        main {
            scroll.goTo(0, 0, 0)
            scroll.settle()
        }
        settle()
        down(middleX, startY)
        move(middleX, startY, middleX, startY - barHeight / 2, steps = 3, rest = false)
        up(middleX, startY - barHeight / 2)
        until("fling hid bar and scrolled list") { abs(bar.translationY + barHeight) <= 4f && scroll.scrollY > (30f * unit).toInt() }
    },
)
