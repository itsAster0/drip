package drip.test

import android.view.View

/** The part that shows this text and takes taps, or null. */
private fun World.widget(text: String): View? = showing(text)

/** Units between one view and another along both axes. */
private fun World.gap(below: String, above: String): Pair<Float, Float> = main {
    val lower = widget(below) ?: throw Wrong("no \"$below\"")
    val upper = widget(above) ?: throw Wrong("no \"$above\"")
    val a = IntArray(2).also(lower::getLocationInWindow)
    val b = IntArray(2).also(upper::getLocationInWindow)
    val scale = unit()
    ((b[1] - (a[1] + lower.height)) / scale) to (b[0] - a[0]) / scale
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
)
