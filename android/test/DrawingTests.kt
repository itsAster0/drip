package drip.test

import android.graphics.Color
import drip.renderer.CanvasPart
import kotlin.math.roundToInt

private fun isColoured(pixel: Int): Boolean {
    val red = Color.red(pixel)
    val green = Color.green(pixel)
    val blue = Color.blue(pixel)
    return red < 230 || green < 230 || blue < 230
}

val drawingTests: List<Pair<String, World.() -> Unit>> = listOf(
    "drawing: svg_path and joined boolean operations paint exact regions" to {
        shows("Drawing")
        until("both canvases painted") {
            renderer.view.parts().filterIsInstance<CanvasPart>().count { it.width > 0 && it.shapes.isNotEmpty() } == 2
        }
        settle()

        val bitmap = pixels()
        shot("drawing-joined")
        val density = activity.resources.displayMetrics.density

        val joinedCanvas = main {
            val view = renderer.view.parts().filterIsInstance<CanvasPart>().first { it.contentDescription == "Joined shapes" }
            val where = IntArray(2).also(view::getLocationInWindow)
            intArrayOf(where[0], where[1], view.width, view.height)
        }
        fun pixelAt(unitX: Float, unitY: Float): Int {
            val x = joinedCanvas[0] + (unitX * density).roundToInt()
            val y = joinedCanvas[1] + (unitY * density).roundToInt()
            return bitmap.getPixel(x, y)
        }

        // Cell 1 (0, 0): And (union) -> A-only (15,15), overlap (45,45), B-only (75,75) all filled; outside (75,15) empty
        check(isColoured(pixelAt(15f, 15f))) { "And: A-only should be filled" }
        check(isColoured(pixelAt(45f, 45f))) { "And: overlap should be filled" }
        check(isColoured(pixelAt(75f, 75f))) { "And: B-only should be filled" }
        check(!isColoured(pixelAt(75f, 15f))) { "And: outside should be empty" }

        // Cell 2 (+120, 0): Without (difference) -> A-only (135,15) filled; overlap (165,45) and B-only (195,75) empty
        check(isColoured(pixelAt(135f, 15f))) { "Without: A-only should be filled" }
        check(!isColoured(pixelAt(165f, 45f))) { "Without: overlap should be empty" }
        check(!isColoured(pixelAt(195f, 75f))) { "Without: B-only should be empty" }

        // Cell 3 (0, +120): Common (intersection) -> only overlap (45,165) filled; A-only (15,135) and B-only (75,195) empty
        check(!isColoured(pixelAt(15f, 135f))) { "Common: A-only should be empty" }
        check(isColoured(pixelAt(45f, 165f))) { "Common: overlap should be filled" }
        check(!isColoured(pixelAt(75f, 195f))) { "Common: B-only should be empty" }

        // Cell 4 (+120, +120): Either (xor) -> A-only (135,135) and B-only (195,195) filled; overlap (165,165) empty
        check(isColoured(pixelAt(135f, 135f))) { "Either: A-only should be filled" }
        check(!isColoured(pixelAt(165f, 165f))) { "Either: overlap should be empty" }
        check(isColoured(pixelAt(195f, 195f))) { "Either: B-only should be filled" }

        // Second canvas: SVG arc semicircle above y=40 (at (40, 25)) filled, below (40, 55) empty
        val svgCanvas = main {
            val view = renderer.view.parts().filterIsInstance<CanvasPart>().first { it.contentDescription == "SVG arc" }
            val where = IntArray(2).also(view::getLocationInWindow)
            intArrayOf(where[0], where[1], view.width, view.height)
        }
        val insideArc = bitmap.getPixel(svgCanvas[0] + (40f * density).roundToInt(), svgCanvas[1] + (25f * density).roundToInt())
        val belowArc = bitmap.getPixel(svgCanvas[0] + (40f * density).roundToInt(), svgCanvas[1] + (55f * density).roundToInt())
        check(isColoured(insideArc)) { "SVG arc interior should be filled" }
        check(!isColoured(belowArc)) { "SVG arc exterior should be empty" }

        same(emptyList<String>(), drip.demo.DemoActivity.troubles.toList(), "troubles")
    },

    "drawing wire: renderer refuses damaged kind-5 blocks" to {
        show { make(1, Writer.CANVAS).put(0, 1, 0).place(1, 0, 0, 100, 100) }

        // Write a tiny valid path (Move 0,0 -> Line 10,10 -> Close)
        fun Writer.miniPath() = i32(3).u8(0).f32(0f).f32(0f).u8(1).f32(10f).f32(10f).u8(3)

        // 0 operations refused
        val zeroOps = Writer.block().canvas(1, 1).u8(5).miniPath().u8(0)
            .ends(Ink(1, 0xFF000000.toInt()), Ink.NONE, 0f, false)
        check(mistake(zeroOps.take()) != null) { "0 joined ops must be refused" }

        // 65 operations refused
        val tooMany = Writer.block().canvas(1, 1).u8(5).miniPath().u8(65)
            .ends(Ink(1, 0xFF000000.toInt()), Ink.NONE, 0f, false)
        check(mistake(tooMany.take()) != null) { "65 joined ops must be refused" }

        // Unknown op kind 4 refused
        val badOp = Writer.block().canvas(1, 1).u8(5).miniPath().u8(1).u8(4).miniPath()
            .ends(Ink(1, 0xFF000000.toInt()), Ink.NONE, 0f, false)
        check(mistake(badOp.take()) != null) { "unknown path op 4 must be refused" }

        // Step count > 50,000 refused
        val tooManySteps = Writer.block().canvas(1, 1).u8(5).i32(50_001)
            .ends(Ink(1, 0xFF000000.toInt()), Ink.NONE, 0f, false)
        check(mistake(tooManySteps.take()) != null) { "over 50,000 steps must be refused" }
    },
)
