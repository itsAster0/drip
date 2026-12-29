package drip.test

import android.os.Build
import android.widget.EditText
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
)
