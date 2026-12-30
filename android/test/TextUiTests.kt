package drip.test

import android.widget.EditText
import drip.renderer.TextPart

/** Tests for part A: text looks, shrink_to, multiline input, selection, paragraph pictures and selectable text. */
internal val textUiTests: List<Pair<String, World.() -> Unit>> = listOf(
    "text_ui: slanted, underline, strike and even_digits render and measure on text, paragraph and input" to {
        until("texts") { showing("Slanted") != null && showing("EvenInput") != null }
        val slanted = main { showing("Slanted") as TextPart }
        val underlined = main { showing("Underlined") as TextPart }
        val struck = main { showing("Struck") as TextPart }
        val field = main { showing("EvenInput") as EditText }
        val allTexts = main { renderer.view.parts().filterIsInstance<TextPart>() }
        main {
            same(true, slanted.lines!!.layout.paint.typeface.isItalic, "slanted text is italic")
            same(true, underlined.lines!!.layout.paint.isUnderlineText, "underline bit sets paint")
            same(true, struck.lines!!.layout.paint.isStrikeThruText, "strike bit sets paint")

            same(true, field.typeface.isItalic, "input slanted is italic")
            same("tnum", field.fontFeatureSettings, "input even_digits sets tnum")

            val ones = allTexts.filter { it.lines?.words == "11111111" }
            val eights = allTexts.filter { it.lines?.words == "88888888" }
            same(2, ones.size, "two 11111111 texts")
            same(2, eights.size, "two 88888888 texts")

            // The second pair inherits even_digits: true from its column.
            same("tnum", ones[1].lines!!.layout.paint.fontFeatureSettings, "inherited even_digits sets tnum")
            same("tnum", eights[1].lines!!.layout.paint.fontFeatureSettings, "inherited even_digits sets tnum")
            same(ones[1].lines!!.width, eights[1].lines!!.width, "even_digits measures 11111111 and 88888888 equally wide")
            same(ones[1].width, eights[1].width, "even_digits places 11111111 and 88888888 equally wide")
        }
    },

    "text_ui: shrink_to shrinks text to fit lines or fixed height and clamps at minimum" to {
        until("home") { showing("Shrink") != null }
        press("Shrink")
        until("shrink screen") { showing("Short") != null && showing("Fits by shrinking nicely") != null }
        val unit = main { renderer.view.resources.displayMetrics.density }
        val short = main { showing("Short") as TextPart }
        val shrunk = main { showing("Fits by shrinking nicely") as TextPart }
        val clamped = main { showing("Way too long to fit even when shrunk all the way down to ten units") as TextPart }
        val fixed = main { showing("Two lines inside a fixed box height that shrinks down") as TextPart }
        main {
            val shortSize = short.lines!!.paragraph.style.size
            val shrunkSize = shrunk.lines!!.paragraph.style.size
            val clampedSize = clamped.lines!!.paragraph.style.size
            val fixedSize = fixed.lines!!.paragraph.style.size

            check(kotlin.math.abs(shortSize - 28f * unit) < 1f) { "short should stay 28u: $shortSize" }
            check(shrunkSize < 26f * unit && shrunkSize > 10f * unit) { "shrunk should fit between 10u and 26u: $shrunkSize" }
            same(1, shrunk.lines!!.layout.lineCount, "shrunk fits in 1 line")
            same(0, shrunk.lines!!.layout.getEllipsisCount(0), "shrunk has no ellipsis")
            check(kotlin.math.abs(clampedSize - 10f * unit) < 1f) { "clamped should stop at 10u: $clampedSize" }
            check(fixedSize < 24f * unit && fixedSize >= 10f * unit) { "fixed height should shrink: $fixedSize" }
            check(fixed.lines!!.height <= Math.round(42 * unit) + 2) { "fixed height content=${fixed.lines!!.height} <= ${42 * unit}" }
        }
    },
)
