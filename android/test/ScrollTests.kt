package drip.test

import android.view.View
import drip.demo.DemoActivity
import drip.renderer.ScrollPart
import kotlin.math.abs
import kotlin.math.roundToInt

/** Cross-axis clipping (`clip_cross: false`) and edge clearance (`inset`) on `scroll` and `list`. */
internal val scrollTests: List<Pair<String, World.() -> Unit>> = listOf(
    "scroll_clip: sideways and upright scroll with clip_cross false render overhanging pixels while clipping along scroll axis" to {
        fun channel(color: Int) = Triple((color shr 16) and 0xFF, (color shr 8) and 0xFF, color and 0xFF)
        fun isRed(color: Int) = channel(color).let { (r, g, b) -> r > 200 && g < 50 && b < 50 }
        fun isGreen(color: Int) = channel(color).let { (r, g, b) -> g > 200 && r < 50 && b < 50 }
        fun isWhite(color: Int) = channel(color).let { (r, g, b) -> r > 230 && g > 230 && b > 230 }

        until("sideways scroll ready") {
            renderer.view.parts().filterIsInstance<ScrollPart>().singleOrNull()?.width?.let { it > 0 } == true
        }
        val u = unit()
        fun scrollBounds(): IntArray = main {
            val sc = renderer.view.parts().filterIsInstance<ScrollPart>().single()
            val loc = IntArray(2).also(sc::getLocationInWindow)
            intArrayOf(loc[0], loc[1], sc.width, sc.height)
        }

        // 1. At scrollX == 0 with clip_cross = false: red badge overhangs above, green overhangs below, blue off to right is clipped.
        val b0 = scrollBounds()
        val shot0 = pixels()
        val topAt0 = shot0.getPixel(b0[0] + (120 * u).roundToInt(), b0[1] - (10 * u).roundToInt())
        val botAt0 = shot0.getPixel(b0[0] + (120 * u).roundToInt(), b0[1] + b0[3] + (10 * u).roundToInt())
        val rightAt0 = shot0.getPixel(b0[0] + b0[2] + (20 * u).roundToInt(), b0[1] + b0[3] / 2)
        check(isRed(topAt0)) { "expected red overhang above sideways scroll at x=0, got #${Integer.toHexString(topAt0)}" }
        check(isGreen(botAt0)) { "expected green overhang below sideways scroll at x=0, got #${Integer.toHexString(botAt0)}" }
        check(isWhite(rightAt0)) { "expected horizontal clip to right of sideways scroll at x=0, got #${Integer.toHexString(rightAt0)}" }

        // 2. Scroll right so scrollX > 0: overhang still renders above/below, while scrolled-off blue items on left AND right stay clipped.
        press("ScrollRight")
        until("scrolled right") {
            val sc = renderer.view.parts().filterIsInstance<ScrollPart>().single()
            abs(sc.scrollX - (100 * u).roundToInt()) <= 4 && !sc.flies
        }
        Thread.sleep(100)
        val shot1 = pixels()
        val topAt1 = shot1.getPixel(b0[0] + (20 * u).roundToInt(), b0[1] - (10 * u).roundToInt())
        val botAt1 = shot1.getPixel(b0[0] + (20 * u).roundToInt(), b0[1] + b0[3] + (10 * u).roundToInt())
        val leftAt1 = shot1.getPixel(b0[0] - (20 * u).roundToInt(), b0[1] + b0[3] / 2)
        val rightAt1 = shot1.getPixel(b0[0] + b0[2] + (20 * u).roundToInt(), b0[1] + b0[3] / 2)
        check(isRed(topAt1)) { "expected red overhang above scrolled sideways scroll, got #${Integer.toHexString(topAt1)}" }
        check(isGreen(botAt1)) { "expected green overhang below scrolled sideways scroll, got #${Integer.toHexString(botAt1)}" }
        check(isWhite(leftAt1)) { "expected horizontal clip to left of scrolled sideways scroll, got #${Integer.toHexString(leftAt1)}" }
        check(isWhite(rightAt1)) { "expected horizontal clip to right of scrolled sideways scroll, got #${Integer.toHexString(rightAt1)}" }

        // 3. Toggle clip_cross back to true: overhanging red and green badges are clipped away.
        press("ToggleClip")
        until("clip_cross toggled true") {
            renderer.view.parts().filterIsInstance<ScrollPart>().single().clipsCross
        }
        Thread.sleep(100)
        val shot2 = pixels()
        val topClipped = shot2.getPixel(b0[0] + (20 * u).roundToInt(), b0[1] - (10 * u).roundToInt())
        val botClipped = shot2.getPixel(b0[0] + (20 * u).roundToInt(), b0[1] + b0[3] + (10 * u).roundToInt())
        check(isWhite(topClipped)) { "expected red overhang clipped when clip_cross=true, got #${Integer.toHexString(topClipped)}" }
        check(isWhite(botClipped)) { "expected green overhang clipped when clip_cross=true, got #${Integer.toHexString(botClipped)}" }

        // 4. Upright scroll with clip_cross = false: horizontal red overhang renders left, vertical blue content below stays clipped.
        press("Upright")
        until("upright scroll ready") {
            val sc = renderer.view.parts().filterIsInstance<ScrollPart>().singleOrNull()
            sc != null && !sc.sideways && !sc.clipsCross && sc.height > 0
        }
        Thread.sleep(100)
        val bu = scrollBounds()
        val shot3 = pixels()
        val leftOverhang = shot3.getPixel(bu[0] - (10 * u).roundToInt(), bu[1] + (80 * u).roundToInt())
        val belowClipped = shot3.getPixel(bu[0] + bu[2] / 2, bu[1] + bu[3] + (20 * u).roundToInt())
        check(isRed(leftOverhang)) { "expected red horizontal overhang left of upright scroll, got #${Integer.toHexString(leftOverhang)}" }
        check(isWhite(belowClipped)) { "expected vertical clip below upright scroll, got #${Integer.toHexString(belowClipped)}" }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "scroll_clip: show with inset leaves requested clearance on scroll, sideways scroll and list" to {
        press("Inset")
        until("inset scrolls ready") {
            renderer.view.parts().filterIsInstance<ScrollPart>().size == 3 && showing("Row 0") != null && showing("Item 0") != null
        }
        val u = unit()
        fun scrollers() = renderer.view.parts().filterIsInstance<ScrollPart>()

        // 1. Vertical scroll: .Start with inset 50 leaves 50 units below top of viewport.
        press("ScrollStart")
        until("Row 8 at Start + inset 50") {
            val sc = scrollers()[0]
            val box = showing("Row 8")?.parent as? View ?: return@until false
            val sLoc = IntArray(2).also(sc::getLocationOnScreen)
            val bLoc = IntArray(2).also(box::getLocationOnScreen)
            !sc.flies && abs((bLoc[1] - sLoc[1]) - (50 * u).roundToInt()) <= 4
        }

        // 2. Vertical scroll: .End with inset 50 leaves 50 units above bottom of viewport.
        press("ScrollEnd")
        until("Row 8 at End - inset 50") {
            val sc = scrollers()[0]
            val box = showing("Row 8")?.parent as? View ?: return@until false
            val sLoc = IntArray(2).also(sc::getLocationOnScreen)
            val bLoc = IntArray(2).also(box::getLocationOnScreen)
            val clearance = (sLoc[1] + sc.height) - (bLoc[1] + box.height)
            !sc.flies && abs(clearance - (50 * u).roundToInt()) <= 4
        }

        // 3. Sideways scroll: .Start with inset 40 leaves 40 units from left edge.
        press("SideStart")
        until("H5 at Start + inset 40") {
            val sc = scrollers()[1]
            val box = showing("H5")?.parent as? View ?: return@until false
            val sLoc = IntArray(2).also(sc::getLocationOnScreen)
            val bLoc = IntArray(2).also(box::getLocationOnScreen)
            !sc.flies && abs((bLoc[0] - sLoc[0]) - (40 * u).roundToInt()) <= 4
        }

        // 4. List with unbuilt varying-height rows: .Start with inset 60 leaves 60 units below top.
        press("ListStart")
        until("Item 35 at Start + inset 60") {
            val sc = scrollers()[2]
            val box = showing("Item 35")?.parent as? View ?: return@until false
            val sLoc = IntArray(2).also(sc::getLocationOnScreen)
            val bLoc = IntArray(2).also(box::getLocationOnScreen)
            !sc.flies && abs((bLoc[1] - sLoc[1]) - (60 * u).roundToInt()) <= 4
        }

        // 5. List: .End with inset 60 leaves 60 units above bottom.
        press("ListEnd")
        until("Item 35 at End - inset 60") {
            val sc = scrollers()[2]
            val box = showing("Item 35")?.parent as? View ?: return@until false
            val sLoc = IntArray(2).also(sc::getLocationOnScreen)
            val bLoc = IntArray(2).also(box::getLocationOnScreen)
            val clearance = (sLoc[1] + sc.height) - (bLoc[1] + box.height)
            !sc.flies && abs(clearance - (60 * u).roundToInt()) <= 4
        }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "scroll_clip: bars toggle vertical and horizontal scroll bars on scroll and list while default stays hidden" to {
        press("Bars")
        until("bars scrollers ready") {
            val all = renderer.view.parts().filterIsInstance<ScrollPart>()
            all.size == 4 && all.count { it.sideways } == 1
        }
        settle()
        // [default scroll, dynamic vertical scroll, sideways scroll, dynamic list], called on the main thread.
        fun states(): List<Pair<Boolean, Boolean>> {
            val all = renderer.view.parts().filterIsInstance<ScrollPart>()
            val side = all.single { it.sideways }
            val upright = all.filter { !it.sideways }.sortedBy { it.height }
            return listOf(upright[0], upright[1], side, upright[2]).map {
                it.isVerticalScrollBarEnabled to it.isHorizontalScrollBarEnabled
            }
        }
        fun fading(): List<Boolean> {
            val all = renderer.view.parts().filterIsInstance<ScrollPart>()
            val side = all.single { it.sideways }
            val upright = all.filter { !it.sideways }.sortedBy { it.height }
            return listOf(upright[0], upright[1], side, upright[2]).map { it.isScrollbarFadingEnabled }
        }
        val off = listOf(false to false, false to false, false to false, false to false)
        val on = listOf(false to false, true to false, false to true, true to false)
        val fadeOff = listOf(false, false, false, false)
        val fadeOn = listOf(false, true, true, true)
        same(off, main { states() }, "default bars off")
        same(fadeOff, main { fading() }, "default bars should not fade")
        press("ToggleBars")
        until("bars shown") { states() == on }
        same(fadeOn, main { fading() }, "enabled bars should fade")
        press("ToggleBars")
        until("bars hidden again") { states() == off }
        same(fadeOff, main { fading() }, "bars should not fade once disabled again")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
)
