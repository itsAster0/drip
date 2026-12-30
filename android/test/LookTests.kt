package drip.test

import android.os.Build
import android.widget.EditText
import drip.renderer.ImagePart
import drip.renderer.TextPart
import kotlin.math.abs

/** Font options, image fit, smallest/largest look sizes, and input focus. */
internal val lookTests: List<Pair<String, World.() -> Unit>> = listOf(
    "looks: font weight, line height, letter spacing and slant work on text and input" to {
        until("texts") { showing("Styled") != null && showing("Field") != null }
        val plain = main { showing("Plain") as TextPart }
        val bold = main { showing("Bold") as TextPart }
        val styled = main { showing("Styled") as TextPart }
        val field = main { showing("Field") as EditText }
        val unit = main { renderer.view.resources.displayMetrics.density }
        main {
            val boldPaint = bold.lines!!.layout.paint
            val styledPaint = styled.lines!!.layout.paint
            if (Build.VERSION.SDK_INT >= 28) {
                same(700, boldPaint.typeface.weight, "bold weight")
                same(600, styledPaint.typeface.weight, "styled text weight")
                same(600, field.typeface.weight, "styled input weight")
            } else {
                same(false, plain.lines!!.layout.paint.typeface.isBold, "plain not bold")
                same(true, boldPaint.typeface.isBold, "bold weight fallback")
                same(true, styledPaint.typeface.isBold, "weight 600 fallback")
                same(true, field.typeface.isBold, "input weight 600 fallback")
            }
            same(true, styledPaint.typeface.isItalic, "styled text slanted")
            same(true, field.typeface.isItalic, "styled input slanted")
            check(styledPaint.letterSpacing > 0.2f) { "text letterSpacing=${styledPaint.letterSpacing}" }
            check(field.letterSpacing > 0.2f) { "input letterSpacing=${field.letterSpacing}" }
            check(styled.height > plain.height + (10 * unit).toInt()) {
                "line_height should make styled taller: ${styled.height} vs ${plain.height}"
            }
            check(abs(styled.height - Math.round(40 * unit)) <= 3) {
                "styled height=${styled.height}, expected ~${40 * unit}"
            }
            check(abs(field.height - Math.round(40 * unit)) <= 3) {
                "field height=${field.height}, expected ~${40 * unit}"
            }
            check(styled.lines!!.width > plain.lines!!.width + (15 * unit).toInt()) {
                "letter_spacing should widen text: ${styled.lines!!.width} vs ${plain.lines!!.width}"
            }
        }
    },

    "looks, large: font size, line height and spacing grow with phone letters on text and input" to {
        until("texts") { showing("Styled") != null && showing("Field") != null }
        val styled = main { showing("Styled") as TextPart }
        val field = main { showing("Field") as EditText }
        val unit = main { renderer.view.resources.displayMetrics.density }
        main {
            val style = styled.lines!!.paragraph.style
            check(abs(style.size - 32f * unit) < 1f) { "text size=${style.size}, expected ${32f * unit}" }
            check(abs(style.lineHeight - 80f * unit) < 1f) { "text lineHeight=${style.lineHeight}" }
            check(abs(style.spacing - 8f * unit) < 1f) { "text spacing=${style.spacing}" }
            check(abs(styled.height - Math.round(80 * unit)) <= 4) { "styled height=${styled.height}" }
            check(abs(field.textSize - 32f * unit) < 1f) { "input textSize=${field.textSize}" }
            check(abs(field.height - Math.round(80 * unit)) <= 4) { "field height=${field.height}" }
        }
    },

    "looks: image fit shows the whole picture while default cuts the sides" to {
        press("Pictures")
        until("ready") { showing("Ready") != null }
        until("images") {
            val all = renderer.view.parts().filterIsInstance<ImagePart>()
            all.size == 3 && all.all { it.isPictured && it.width > 0 }
        }
        val shot = pixels()
        fun boxOf(label: String): IntArray = main {
            val part = renderer.view.parts().filterIsInstance<ImagePart>().single { it.contentDescription == label }
            val at = IntArray(2).also(part::getLocationInWindow)
            intArrayOf(at[0], at[1], part.width, part.height)
        }
        fun channel(color: Int) = Triple((color shr 16) and 0xFF, (color shr 8) and 0xFF, color and 0xFF)
        fun isRed(color: Int) = channel(color).let { (r, g, b) -> r > 200 && g < 50 && b < 50 }
        fun isGreen(color: Int) = channel(color).let { (r, g, b) -> g > 200 && r < 50 && b < 50 }
        fun isBlue(color: Int) = channel(color).let { (r, g, b) -> b > 200 && r < 50 && g < 50 }

        val fill = boxOf("Fill")
        check(isRed(shot.getPixel(fill[0] + fill[2] / 2, fill[1] + fill[3] / 10))) { "fill top should be red" }
        check(isRed(shot.getPixel(fill[0] + fill[2] / 12, fill[1] + fill[3] / 2))) { "fill left should cut blue off" }

        val fit = boxOf("Fit")
        check(isGreen(shot.getPixel(fit[0] + fit[2] / 2, fit[1] + fit[3] / 10))) { "fit top should show green background" }
        check(isBlue(shot.getPixel(fit[0] + fit[2] / 12, fit[1] + fit[3] / 2))) { "fit left should show blue strip" }
        check(isRed(shot.getPixel(fit[0] + fit[2] / 2, fit[1] + fit[3] / 2))) { "fit center should be red" }

        val stretch = boxOf("Stretch")
        check(isRed(shot.getPixel(stretch[0] + stretch[2] / 2, stretch[1] + stretch[3] / 10))) { "stretch top should be red" }
        check(isBlue(shot.getPixel(stretch[0] + stretch[2] / 12, stretch[1] + stretch[3] / 2))) { "stretch left should show blue strip" }
    },

    "looks: least and most width and height clamp boxes on screen" to {
        press("Bounds")
        until("bounds") { showing("Min box") != null && showing("Max box") != null }
        val unit = main { renderer.view.resources.displayMetrics.density }
        main {
            val minBox = showing("Min box")!!.parent as android.view.View
            check(abs(minBox.width - Math.round(140 * unit)) <= 3) { "minBox width=${minBox.width}" }
            check(abs(minBox.height - Math.round(64 * unit)) <= 3) { "minBox height=${minBox.height}" }

            val maxBox = showing("Max box")!!.parent.parent as android.view.View
            check(abs(maxBox.width - Math.round(180 * unit)) <= 3) { "maxBox width=${maxBox.width}" }
            check(abs(maxBox.height - Math.round(52 * unit)) <= 3) { "maxBox height=${maxBox.height}" }
        }
    },

    "looks: input focus fires when focused and leave when blurred" to {
        press("Focus")
        until("fields") { showing("First field") != null && showing("Second field") != null }
        shows("Events: ")
        press("First field")
        until("f1") { showing("Events: f1,") != null }
        press("Second field")
        until("f1 l1 f2") { showing("Events: f1,l1,f2,") != null }
        press("First field")
        until("f1 l1 f2 l2 f1") { showing("Events: f1,l1,f2,l2,f1,") != null }
    },
)
