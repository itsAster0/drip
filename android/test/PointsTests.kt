package drip.test

import android.os.SystemClock
import android.view.View
import drip.demo.DemoActivity
import drip.renderer.BoxPart
import drip.renderer.ImagePart

/** The part that shows this text and takes taps, or null. */
private fun World.widget(text: String): View? = showing(text)

/** The page box around a text of a pager. */
private fun World.pageAround(text: String): BoxPart {
    var view: View? = widget(text)
    while (view != null) {
        if (view is BoxPart) return view
        view = view.parent as? View
    }
    throw Wrong("no box around \"$text\"")
}

/** Units between one view and another along both axes. */
private fun World.gap(below: String, above: String): Pair<Float, Float> = main {
    val lower = widget(below) ?: throw Wrong("no \"$below\"")
    val upper = widget(above) ?: throw Wrong("no \"$above\"")
    val a = IntArray(2).also(lower::getLocationInWindow)
    val b = IntArray(2).also(upper::getLocationInWindow)
    val scale = unit()
    ((a[1] - (b[1] + upper.height)) / scale) to (a[0] - b[0]) / scale
}

internal val pointsTests: List<Pair<String, World.() -> Unit>> = listOf(
    "points: 20 a popover keeps the distances it is told" to {
        press("Distance")
        press("Place")
        until("Inside") { widget("Inside")?.isShown == true }
        settle()
        val (down, _) = gap("Inside", "Place")
        check(down >= 12f) { "expected at least 12 units below the button, got $down" }
        val left = main {
            val inside = widget("Inside") ?: throw Wrong("no Inside")
            val at = IntArray(2).also(inside::getLocationInWindow)
            at[0] / unit()
        }
        check(left >= 24f) { "expected at least 24 units from the start, got $left" }
        press("Inside")
        until("closed") { widget("Inside")?.isShown != true }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "points: 30 a pager gap stands between full pages and is seen while turning" to {
        press("Pages")
        until("Plain 0") { widget("Plain 0")?.isShown == true }
        settle()
        main {
            val scale = unit()
            val width = renderer.view.width
            val plain = pageAround("Plain 0")
            val plainAt = IntArray(2).also(plain::getLocationInWindow)
            check(kotlin.math.abs(plain.width - width) <= 2) {
                "gap without peek: page width ${plain.width}, window $width"
            }
            check(kotlin.math.abs(plainAt[0]) <= 2 && kotlin.math.abs(plainAt[0] + plain.width - width) <= 2) {
                "gap without peek: page at ${plainAt[0]} to ${plainAt[0] + plain.width}, window $width"
            }
            val peek = pageAround("Peek 0")
            val peekAt = IntArray(2).also(peek::getLocationInWindow)
            val peekInset = kotlin.math.round(36 * scale).toInt()
            check(kotlin.math.abs(peek.width - (width - 2 * peekInset)) <= 2) {
                "gap with peek: page width ${peek.width}, window $width, inset $peekInset"
            }
            check(kotlin.math.abs(peekAt[0] - peekInset) <= 2) {
                "gap with peek: page starts at ${peekAt[0]}, expected $peekInset"
            }
        }
        val place = main {
            val view = widget("Plain 0") ?: throw Wrong("no Plain 0")
            val at = IntArray(2).also(view::getLocationInWindow)
            (at[0] + view.width / 2) to (at[1] + view.height / 2)
        }
        val across = main { renderer.view.width / 2 }
        down(place.first, place.second)
        move(place.first, place.second, place.first - across, place.second)
        until("the gap while turning") {
            val width = renderer.view.width
            val gap = kotlin.math.round(12 * unit()).toInt()
            val first = pageAround("Plain 0")
            val second = pageAround("Plain 1")
            val a = IntArray(2).also(first::getLocationInWindow)
            val b = IntArray(2).also(second::getLocationInWindow)
            val right = a[0] + first.width
            right in 1 until width && b[0] > right &&
                kotlin.math.abs(b[0] - right - gap) <= 2
        }
        up(place.first - across, place.second)
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "points: 29 the shade of above fades alone while the body slides" to {
        press("Shade")
        press("Open sheet")
        until("Sheet text") { widget("Sheet text")?.isShown == true }
        SystemClock.sleep(1200)
        settle()
        val panel = main {
            var view: View? = widget("Sheet text")
            while (view != null && view !is BoxPart) view = view.parent as? View
            view as BoxPart
        }
        val before = main { IntArray(2).also(panel::getLocationInWindow)[1] }
        press("Close sheet")
        SystemClock.sleep(180)
        main {
            val above = panel.parent as? BoxPart ?: throw Wrong("the sheet has no above around it")
            check(kotlin.math.abs(above.alpha - 1f) < 0.01f) {
                "the shade faded the whole subtree: above alpha ${above.alpha}"
            }
            check(kotlin.math.abs(panel.alpha - 1f) < 0.01f) {
                "the sheet faded by itself: panel alpha ${panel.alpha}"
            }
            val now = IntArray(2).also(panel::getLocationInWindow)[1]
            check(now > before) { "the sheet did not slide down: $before to $now" }
        }
        until("the sheet gone") { widget("Sheet text")?.isShown != true }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "points: 12 the first visible row key changes only when the row changes" to {
        press("First row")
        until("first row") { widget("top r0 calls 1")?.isShown == true }
        press("Jump far")
        until("far row") { renderer.view.words().any { it.startsWith("top r20 calls ") } }
        val far = main { renderer.view.words().first { it.startsWith("top r20 calls ") }.removePrefix("top r20 calls ").toInt() }
        check(far > 1) { "expected the row changes while gliding, got calls $far" }
        SystemClock.sleep(200)
        same(far, main { renderer.view.words().first { it.startsWith("top r20 calls ") }.removePrefix("top r20 calls ").toInt() }, "calls while resting")
        press("Jump back")
        until("back at the top") { renderer.view.words().any { it.startsWith("top r0 calls ") } }
        val back = main { renderer.view.words().first { it.startsWith("top r0 calls ") }.removePrefix("top r0 calls ").toInt() }
        check(back > far) { "expected calls to grow from $far, got $back" }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "points: 15 a text measures with real fonts and its line limit" to {
        press("Measure")
        until("measured") { widget("measure true")?.isShown == true }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "points: 16 a zoom hears its scale when fingers let go and goes to another" to {
        press("Zoom")
        until("zoom screen") { widget("heard 0 bigger false")?.isShown == true }
        val (x, y) = main {
            val view = widget("Zoom map") ?: throw Wrong("no Zoom map")
            val at = IntArray(2).also(view::getLocationInWindow)
            (at[0] + view.width / 2) to (at[1] + view.height / 2)
        }
        pinch(x, y, 100, 300)
        until("heard scale") { widget("heard 1 bigger true")?.isShown == true }
        press("Zoom 2.5")
        until("set scale") {
            renderer.view.parts().filterIsInstance<BoxPart>().any {
                kotlin.math.abs(it.scaleX - 2.5f) < 0.01f
            }
        }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "points: 17 a base64 picture becomes an Image and bad text is a plain error" to {
        press("Encoded")
        press("Bad base64")
        until("plain error") { widget("error This isn't a picture")?.isShown == true }
        press("Decode")
        until("picture ready") { widget("picture ready")?.isShown == true }
        until("the decoded picture") {
            renderer.view.parts().filterIsInstance<ImagePart>().any { it.contentDescription == "Decoded" && it.isPictured }
        }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
)
