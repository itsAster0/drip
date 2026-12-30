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
        val (middleX, startY, upperY) = main {
            val place = IntArray(2).also(scroll::getLocationOnScreen)
            Triple(place[0] + scroll.width / 2, place[1] + scroll.height * 2 / 3, place[1] + scroll.height / 3)
        }

        // 1. Small drag down (smaller than barHeight): bar moves, scroll stays at 0!
        val smallStep = barHeight / 2
        down(middleX, startY)
        move(middleX, startY, middleX, startY - smallStep, steps = 6, rest = true)
        until("bar moved up while dragging down") { bar.translationY < -5f }
        same(0, main { scroll.scrollY }, "scroll moved before first-slip bar finished hiding")

        // 2. Continue dragging past barHeight in the same gesture: bar finishes hiding and remainder scrolls!
        move(middleX, startY - smallStep, middleX, startY - barHeight - (100f * unit).toInt(), steps = 8, rest = true)
        until("bar finished hiding and remainder scrolled list") {
            abs(bar.translationY + barHeight) <= 4f && scroll.scrollY > (40f * unit).toInt()
        }
        up(middleX, startY - barHeight - (100f * unit).toInt())
        settle()

        // Scroll further down so there is plenty of scroll room upward.
        main { scroll.scrollTo(0, (400f * unit).toInt()) }
        settle()
        val scrolledBeforeUp = main { scroll.scrollY }

        // 3. Drag up (finger moves down): bar returns first while scroll stays fixed, then remainder scrolls up!
        down(middleX, upperY)
        move(middleX, upperY, middleX, upperY + smallStep, steps = 6, rest = true)
        until("bar started returning before scroll moved up") { bar.translationY > -barHeight + 5f }
        same(scrolledBeforeUp, main { scroll.scrollY }, "scroll moved up before first-slip bar finished returning")

        move(middleX, upperY + smallStep, middleX, upperY + barHeight + (140f * unit).toInt(), steps = 10, rest = true)
        until("bar returned fully and remainder scrolled up") {
            abs(bar.translationY) <= 4f && scroll.scrollY < scrolledBeforeUp - (30f * unit).toInt()
        }
        up(middleX, upperY + barHeight + (140f * unit).toInt())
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
