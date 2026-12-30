package drip.test

import android.os.SystemClock
import drip.renderer.BoxPart

private fun World.pad(): BoxPart = main {
    renderer.view.parts().filterIsInstance<BoxPart>().first { it.width in 300..1200 && it.height == it.width }
}

private fun parseDrag(prefix: String, words: List<String>): List<Int>? {
    val line = words.firstOrNull { it.startsWith(prefix) } ?: return null
    val parts = line.removePrefix(prefix).split(":")
    if (parts.size != 2) return null
    val a = parts[0].split(",")
    val b = parts[1].split(",")
    if (a.size != 2 || b.size != 2) return null
    return listOf(a[0].toInt(), a[1].toInt(), b[0].toInt(), b[1].toInt())
}

internal val dragInfoTests: List<Pair<String, World.() -> Unit>> = listOf(
    "drags: origin and speed work on fast fling and still release" to {
        val pad = pad()
        val (left, top, size) = main {
            val place = IntArray(2).also(pad::getLocationOnScreen)
            Triple(place[0], place[1], pad.width)
        }
        val startX = left + size / 4
        val startY = top + size / 3
        // Fast swipe right and down: moved has 0 speed, ended has positive speed_x and speed_y and exact from_x/from_y.
        down(startX, startY)
        move(startX, startY, startX + 260, startY + 180, steps = 5, rest = false)
        up(startX + 260, startY + 180)
        until("ended info updated") { renderer.view.words().any { it.startsWith("e:") } }
        val words = main { renderer.view.words() }
        val moved = parseDrag("m:", words)!!
        val ended = parseDrag("e:", words)!!
        same(0, moved[2], "speed_x while moving")
        same(0, moved[3], "speed_y while moving")
        check(ended[0] in 45..75 && ended[1] in 65..95) { "unexpected origin: $ended (words=$words)" }
        check(ended[2] > 150 && ended[3] > 100) { "expected positive release speed: $ended" }

        // Drag then hold finger still before lifting: speed_x and speed_y must be 0.
        settle()
        down(startX, startY)
        move(startX, startY, startX + 220, startY + 160, steps = 8, rest = true)
        up(startX + 220, startY + 160)
        until("still release speed is zero (words=${main { renderer.view.words() }})") {
            val ended = parseDrag("e:", renderer.view.words())
            ended != null && ended[2] == 0 && ended[3] == 0
        }
    },

    "drags, mirrored: origin and speed mirror in right-to-left" to {
        val pad = pad()
        val (left, top, size) = main {
            val place = IntArray(2).also(pad::getLocationOnScreen)
            Triple(place[0], place[1], pad.width)
        }
        // Start near the physical left (25% from left = 75% from RTL reading start, i.e. ~180 units of 240).
        val startX = left + size / 4
        val startY = top + size / 3
        // Fast swipe physically right -> in RTL that is negative speed_x.
        down(startX, startY)
        move(startX, startY, startX + 260, startY + 40, steps = 5, rest = false)
        up(startX + 260, startY + 40)
        until("rtl ended info") { renderer.view.words().any { it.startsWith("e:") } }
        val ended = parseDrag("e:", main { renderer.view.words() })!!
        check(ended[0] in 165..195) { "RTL from_x not mirrored: $ended" }
        check(ended[2] < -150) { "RTL speed_x not negated: $ended" }
    },
)
