package drip.test

import android.view.View
import drip.renderer.BoxPart
import drip.renderer.ScrollPart
import drip.renderer.TextPart

private fun World.allShowing(text: String): List<TextPart> = main {
    renderer.view.parts().filterIsInstance<TextPart>().filter { it.lines?.words == text }
}

val sizesTests = listOf<Pair<String, World.() -> Unit>>(
    "sizes: least narrows text to its longest word and keeps row words unbroken" to {
        val texts = allShowing("short superlongword")
        same(2, texts.size, "two copies of the sample text")
        val leastBox = main { texts[0].parent as BoxPart }
        val contentBox = main { texts[1].parent as BoxPart }
        check(leastBox.width < contentBox.width) {
            "expected .Least (${leastBox.width}) < .Content (${contentBox.width})"
        }
        check(texts[0].height > texts[1].height) {
            "expected .Least text to wrap taller (${texts[0].height} vs ${texts[1].height})"
        }
        val one = showing("one two")!!
        val elephant = showing("elephant ant")!!
        check(elephant.width > one.width) {
            "expected wider word to get more room (${elephant.width} vs ${one.width})"
        }
        val scroll = main {
            var v: View? = showing("scrolled content")
            while (v != null && v !is ScrollPart) v = v.parent as? View
            v as ScrollPart
        }
        val expectedH = (60 * unit()).toInt()
        check(kotlin.math.abs(scroll.height - expectedH) <= 2) {
            "expected scroll height ~$expectedH, got ${scroll.height}"
        }
    },
)
