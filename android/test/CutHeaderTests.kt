package drip.test

import drip.renderer.BoxPart
import drip.renderer.ScrollPart
import kotlin.math.abs

private fun World.findBox(label: String): BoxPart = main {
    renderer.view.parts().filterIsInstance<BoxPart>().last {
        it.parts().any { child -> (child as? drip.renderer.TextPart)?.lines?.words?.toString() == label }
    }
}

internal val cutHeaderTests: List<Pair<String, World.() -> Unit>> = listOf(
    "cut_header: cut_top and cut_bottom clip drawing and touches without laying out again" to {
        val unit = main { renderer.view.resources.displayMetrics.density }

        // 1. Static cut_top: top half ignores taps, bottom half takes taps.
        val topCut = findBox("TopCut")
        val (topLeft, topTop, topWidth, topHeight) = main {
            val place = IntArray(2).also(topCut::getLocationOnScreen)
            listOf(place[0], place[1], topCut.width, topCut.height)
        }
        val topBounds = main { topCut.clipBounds }
        check(topBounds != null && abs(topBounds.top - 40f * unit) < 4f) { "unexpected cut_top clipBounds: $topBounds" }
        tap(topLeft + topWidth / 2, topTop + topHeight / 4)
        same("h=0 b=0 t=0", main { renderer.view.words().first() }, "cut_top region should ignore taps")
        tap(topLeft + topWidth / 2, topTop + topHeight * 3 / 4)
        until("visible half of cut_top tapped") { "h=0 b=0 t=1" in renderer.view.words() }

        // 2. Collapsing header following scroll: clips bottom and passes touches in cut region through to content behind.
        val scroll = main { renderer.view.parts().filterIsInstance<ScrollPart>().single() }
        val header = main {
            renderer.view.parts().filterIsInstance<BoxPart>().first {
                it.moves && it.parts().any { child -> (child as? drip.renderer.TextPart)?.lines?.words?.toString() == "Header" }
            }
        }
        val (headerLeft, headerTop, headerWidth, headerHeight) = main {
            val place = IntArray(2).also(header::getLocationOnScreen)
            listOf(place[0], place[1], header.width, header.height)
        }
        // Before scrolling: header has no clipBounds and takes taps near its bottom.
        same(null, main { header.clipBounds }, "no clipBounds before scroll")
        tap(headerLeft + headerWidth / 2, headerTop + headerHeight - (20f * unit).toInt())
        until("unclipped header tapped") { "h=1 b=0 t=1" in renderer.view.words() }

        // Scroll down by 100+ units: clipBounds shrinks bottom by 100 units purely in the renderer.
        val beforeEvents = events.size
        val scrollX = headerLeft + headerWidth / 2
        val scrollStartY = headerTop + headerHeight + (140f * unit).toInt()
        val scrollEndY = scrollStartY - (140f * unit).toInt()
        down(scrollX, scrollStartY)
        move(scrollX, scrollStartY, scrollX, scrollEndY, steps = 8, rest = true)
        same(beforeEvents, events.size, "no engine events while collapsing header")
        up(scrollX, scrollEndY)
        settle()
        check(main { scroll.scrollY } >= (100f * unit).toInt()) { "scroll did not move enough: ${main { scroll.scrollY }}" }
        val shrunkBounds = main { header.clipBounds }
        val expectedBottom = headerHeight - Math.round(100f * unit)
        check(shrunkBounds != null && abs(shrunkBounds.bottom - expectedBottom) <= 4) {
            "expected clipBounds bottom around $expectedBottom, found $shrunkBounds"
        }
        // Layout height of header never changed (no re-layout).
        same(headerHeight, main { header.height }, "header height should not re-layout")

        // Tap inside the cut-away bottom region of the header -> passes through to "Behind"!
        tap(headerLeft + headerWidth / 2, headerTop + headerHeight - (20f * unit).toInt())
        until("tap in cut region hit Behind") { "h=1 b=1 t=1" in renderer.view.words() }

        // Tap inside the remaining visible top strip of the header -> still hits Header!
        tap(headerLeft + headerWidth / 2, headerTop + (20f * unit).toInt())
        until("tap in visible strip hit Header") { "h=2 b=1 t=1" in renderer.view.words() }
    },
)
