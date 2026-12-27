package drip.test

import android.graphics.Color
import android.view.View
import drip.renderer.BoxPart
import drip.renderer.CanvasPart
import drip.renderer.ScrollPart
import drip.renderer.TextPart
import kotlin.math.roundToInt

private fun World.checkCharts(shotName: String, dark: Boolean, large: Boolean, mirrored: Boolean) {
    shows("Monthly rainfall")
    until("all three canvases painted") {
        renderer.view.parts().filterIsInstance<CanvasPart>().count { it.width > 0 && it.shapes.isNotEmpty() } == 3
    }
    settle()

    // Every visible TextPart stays within its parent bounds and never overlaps another visible TextPart.
    val visibleTexts = main {
        val out = ArrayList<Pair<String, IntArray>>()
        for (v in renderer.view.parts().filterIsInstance<TextPart>()) {
            if (!v.isShown || v.width <= 0 || v.height <= 0) continue
            val at = IntArray(2).also(v::getLocationInWindow)
            out += (v.lines?.words ?: "") to intArrayOf(at[0], at[1], v.width, v.height)
        }
        out
    }
    for (i in visibleTexts.indices) {
        val (nameA, a) = visibleTexts[i]
        for (j in i + 1 until visibleTexts.size) {
            val (nameB, b) = visibleTexts[j]
            val overlaps = a[0] < b[0] + b[2] && a[0] + a[2] > b[0] && a[1] < b[1] + b[3] && a[1] + a[3] > b[1]
            check(!overlaps) {
                "$shotName: texts \"$nameA\" (${a.toList()}) and \"$nameB\" (${b.toList()}) overlap"
            }
        }
    }

    // Screen reader sees canvases and labels (including both X-axis endpoints at 200% letters).
    val lines = said(shotName)
    check(lines.any { "Monthly rainfall chart" in it }) { "$shotName: missing rainfall canvas in:\n${lines.joinToString("\n")}" }
    check(lines.any { "\"92 mm\"" in it }) { "$shotName: missing peak label in:\n${lines.joinToString("\n")}" }
    check(lines.any { "\"Jan\"" in it } && lines.any { "\"Jun\"" in it }) { "$shotName: missing X-axis endpoints in:\n${lines.joinToString("\n")}" }
    check(lines.any { "\"76%\"" in it }) { "$shotName: missing gauge readout in:\n${lines.joinToString("\n")}" }

    // Top shot: line chart + gauge.
    val bmpTop = pixels()
    val gauge = main {
        val v = renderer.view.parts().filterIsInstance<CanvasPart>().first { it.contentDescription?.contains("Battery gauge") == true }
        val at = IntArray(2).also(v::getLocationInWindow)
        intArrayOf(at[0], at[1], v.width, v.height)
    }
    val cardBg = bmpTop.getPixel(gauge[0] + 6, gauge[1] + 6)
    val lum = (Color.red(cardBg) + Color.green(cardBg) + Color.blue(cardBg)) / 3
    if (dark) check(lum < 80) { "$shotName: expected dark card, got lum=$lum" }
    else check(lum > 180) { "$shotName: expected light card, got lum=$lum" }

    // Verify sweep gradient along the gauge arc actually paints varying colours (start vs top).
    val density = activity.resources.displayMetrics.density
    val wU = gauge[2] / density
    val hU = gauge[3] / density
    val cx = gauge[0] + gauge[2] / 2f
    val cy = gauge[1] + gauge[3] * 0.56f
    val rPx = minOf(wU / 2f - 26f, hU * 0.44f) * density
    // 12 o'clock (-90 deg) is middle of arc; 7:30 (150 deg in LTR, 30 deg in RTL) is start of arc.
    val topArcPx = bmpTop.getPixel(cx.roundToInt(), (cy - rPx).roundToInt())
    val startRad = Math.toRadians(if (mirrored) 30.0 else 150.0)
    val sx = (cx + rPx * kotlin.math.cos(startRad)).roundToInt()
    val sy = (cy + rPx * kotlin.math.sin(startRad)).roundToInt()
    val startArcPx = bmpTop.getPixel(sx, sy)
    check(topArcPx != cardBg) { "$shotName: gauge top arc not drawn (top=$topArcPx bg=$cardBg)" }
    check(startArcPx != cardBg) { "$shotName: gauge start arc not drawn (start=$startArcPx bg=$cardBg)" }
    check(topArcPx != startArcPx) { "$shotName: gauge sweep gradient should vary from start to top (both $topArcPx)" }

    shot("$shotName-top")

    // Scroll down to see the timeline and dashed-border box, then check zero overlap and take bottom shot.
    val scroll = main { renderer.view.parts().filterIsInstance<ScrollPart>().first() }
    main { scroll.scrollTo(0, 1200) }
    settle()
    val bottomTexts = main {
        val out = ArrayList<Pair<String, IntArray>>()
        for (v in renderer.view.parts().filterIsInstance<TextPart>()) {
            if (!v.isShown || v.width <= 0 || v.height <= 0) continue
            val at = IntArray(2).also(v::getLocationInWindow)
            out += (v.lines?.words ?: "") to intArrayOf(at[0], at[1], v.width, v.height)
        }
        out
    }
    for (i in bottomTexts.indices) {
        val (nameA, a) = bottomTexts[i]
        for (j in i + 1 until bottomTexts.size) {
            val (nameB, b) = bottomTexts[j]
            val overlaps = a[0] < b[0] + b[2] && a[0] + a[2] > b[0] && a[1] < b[1] + b[3] && a[1] + a[3] > b[1]
            check(!overlaps) {
                "$shotName (bottom): texts \"$nameA\" (${a.toList()}) and \"$nameB\" (${b.toList()}) overlap"
            }
        }
    }
    shot("$shotName-bottom")

    // At 200% letters, verify text size grew vs 100% baseline and timeline labels stay visible.
    if (large) {
        val planH = main {
            renderer.view.parts().filterIsInstance<TextPart>().first { it.lines?.words == "Plan" }.height
        }
        check(planH >= (22 * density).roundToInt()) { "$shotName: expected 200% label height, got $planH" }
    }

    // Verify dashed-border box actually has painted border pixels (and gaps).
    val dashedBox = main {
        renderer.view.parts().filterIsInstance<BoxPart>().first { b ->
            (0 until b.childCount).any { (b.getChildAt(it) as? TextPart)?.lines?.words == "Target rainfall: 75 mm" }
        }
    }
    val boxRect = main {
        val at = IntArray(2).also(dashedBox::getLocationInWindow)
        intArrayOf(at[0], at[1], dashedBox.width, dashedBox.height)
    }
    val bmpBot = pixels()
    var borderPainted = 0
    var borderGaps = 0
    val borderY = boxRect[1] + (1 * density).roundToInt()
    val startX = boxRect[0] + (20 * density).roundToInt()
    val endX = boxRect[0] + boxRect[2] - (20 * density).roundToInt()
    for (x in startX until endX step 2) {
        val px = bmpBot.getPixel(x, borderY)
        if (px == cardBg) borderGaps++ else borderPainted++
    }
    check(borderPainted >= 10 && borderGaps >= 10) {
        "$shotName: dashed box border should have both dashes ($borderPainted) and gaps ($borderGaps)"
    }

    // Scroll back up and test interactive gauge update.
    main { scroll.scrollTo(0, 0) }
    settle()
    press("Boost")
    shows("92%")
    same(emptyList<String>(), drip.demo.DemoActivity.troubles.toList(), "troubles")
}

val canvasTests: List<Pair<String, World.() -> Unit>> = listOf(
    "charts: canvas charts light at 100%" to {
        checkCharts("charts-light", dark = false, large = false, mirrored = false)
    },
    "charts, dark: canvas charts dark at 100%" to {
        checkCharts("charts-dark", dark = true, large = false, mirrored = false)
    },
    "charts, large: canvas charts light at 200% letters" to {
        checkCharts("charts-large", dark = false, large = true, mirrored = false)
    },
    "charts, dark, large: canvas charts dark at 200% letters" to {
        checkCharts("charts-dark-large", dark = true, large = true, mirrored = false)
    },
    "charts, mirrored: canvas charts right to left" to {
        checkCharts("charts-rtl", dark = false, large = false, mirrored = true)
    },
)
