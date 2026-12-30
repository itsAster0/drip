package drip.test

import android.os.SystemClock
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
    "sizes: edges reports bars and keyboard once on open and close" to {
        press("Edges")
        fun edgeLineHere(): String =
            renderer.view.parts().filterIsInstance<TextPart>()
                .mapNotNull { it.lines?.words }
                .first { it.startsWith("top=") }
        fun edgeLine(): String = main { edgeLineHere() }
        fun num(line: String, key: String): Int =
            line.substringAfter("$key=").substringBefore(" ").toInt()

        until("edges screen") { renderer.view.parts().any { it is TextPart && it.lines?.words?.startsWith("top=") == true } }
        val before = edgeLine()
        check(num(before, "top") > 0) { "expected status bar top > 0, got: $before" }
        same(0, num(before, "kb"), "keyboard closed initially: $before")

        // Tap the input field to open the soft keyboard.
        press("Type here")
        val seenKb = LinkedHashSet<Int>()
        until("keyboard opens and edges updates") {
            val kb = num(edgeLineHere(), "kb")
            if (kb > 0) seenKb += kb
            keyboardOpen() && kb > 100
        }
        settle()
        val opened = edgeLine()
        val kbNow = num(opened, "kb")
        check(kbNow > 100) { "expected keyboard > 100 units, got: $opened" }
        check(seenKb.size <= 2) { "expected keyboard to jump to final height once, saw: $seenKb" }

        // Close the keyboard with Back.
        key(android.view.KeyEvent.KEYCODE_BACK)
        until("keyboard closes and edges resets to 0") {
            !keyboardOpen() && num(edgeLineHere(), "kb") == 0
        }
        val closed = edgeLine()
        same(0, num(closed, "kb"), "keyboard closed: $closed")
    },
    "sizes: behind_bars reaches window edges while self-padded stays clear" to {
        press("Behind")
        until("behind_bars screen") { showing("At zero edge") != null && showing("Safe inside") != null }
        val (edgeY, safeY, bgH, winH) = main {
            val edge = showing("At zero edge")!!
            val safe = showing("Safe inside")!!
            val bg = edge.parent as BoxPart
            val eLoc = IntArray(2).also(edge::getLocationInWindow)
            val sLoc = IntArray(2).also(safe::getLocationInWindow)
            listOf(eLoc[1], sLoc[1], bg.height, renderer.view.height)
        }
        same(0, edgeY, "content in behind_bars starts at top edge 0")
        same(winH, bgH, "behind_bars background fills full window height")
        check(safeY > 0) { "self-padded content with edges().top should be below status bar, got y=$safeY" }
    },
    "sizes: in_sight keeps whole part above the keyboard" to {
        press("InSight")
        until("in_sight screen") { showing("Answer") != null && showing("Action below") != null }
        press("Answer")
        until("keyboard opens") { keyboardOpen() }
        settle()
        SystemClock.sleep(450)
        val (actionBottom, keyboardTop) = main {
            val action = showing("Action below")!!.parent as BoxPart
            val place = IntArray(2).also(action::getLocationInWindow)
            val insets = renderer.view.rootWindowInsets!!
            val keyboardHeight = if (android.os.Build.VERSION.SDK_INT >= 30) {
                insets.getInsets(android.view.WindowInsets.Type.ime()).bottom
            } else {
                @Suppress("DEPRECATION")
                insets.systemWindowInsetBottom
            }
            listOf(place[1] + action.height, renderer.view.height - keyboardHeight)
        }
        check(actionBottom <= keyboardTop + 2) {
            "expected Action below ($actionBottom) to stay above keyboard top ($keyboardTop)"
        }
        key(android.view.KeyEvent.KEYCODE_BACK)
        until("keyboard closes") { !keyboardOpen() }
    },
)
