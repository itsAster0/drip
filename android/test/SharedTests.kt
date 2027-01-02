package drip.test

import android.graphics.Bitmap
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.PixelCopy
import drip.renderer.BoxPart
import drip.renderer.Look
import drip.renderer.SharedFlight
import drip.renderer.TextPart
import java.io.File
import java.util.Collections
import java.util.concurrent.SynchronousQueue
import kotlin.math.abs

private const val S_RED = 0xFFFF0000
private const val S_GREEN = 0xFF00FF00
private const val S_BLUE = 0xFF0000FF
private const val S_WHITE = 0xFFFFFFFF

private val sBlack = Font(40f, Ink.of(0xFF000000))
private fun sFilled(colour: Long) = Skin(fill = Ink.of(colour))

private fun Writer.sBox(parent: Int, node: Int, index: Int, x: Int, y: Int, width: Int, height: Int, skin: Skin = Skin()) =
    make(node, Writer.BOX).put(parent, node, index).look(node, skin).place(node, x, y, width, height)

private fun Writer.sText(parent: Int, node: Int, index: Int, words: Words, x: Int, y: Int, width: Int, height: Int) =
    make(node, Writer.TEXT).put(parent, node, index).show(node, words).place(node, x, y, width, height)

/** Captures the window right now without waiting for [World.settle], for mid-flight pixel checks and pictures. */
private fun World.rawPixels(): Bitmap {
    val bitmap = main { Bitmap.createBitmap(renderer.view.width, renderer.view.height, Bitmap.Config.ARGB_8888) }
    val result = SynchronousQueue<Int>()
    val handler = Handler(Looper.getMainLooper())
    PixelCopy.request(activity.window, bitmap, { result.put(it) }, handler)
    same(PixelCopy.SUCCESS, result.take(), "mid-flight pixel copy")
    return bitmap
}

private fun World.savePng(name: String, bitmap: Bitmap) {
    File(shots(), "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
}

private fun World.flightOf(node: Int): SharedFlight? = (find(node) as? BoxPart)?.flight

internal fun World.withAnimatorScale(scale: String, work: () -> Unit) {
    fun set(value: String) = runner.uiAutomation.executeShellCommand("settings put global animator_duration_scale $value").close()
    val old = shell("settings get global animator_duration_scale").takeIf { it.isNotEmpty() && it != "null" } ?: "1"
    try {
        set(scale)
        until("animator scale $scale") {
            if (scale == "0") !android.animation.ValueAnimator.areAnimatorsEnabled()
            else android.animation.ValueAnimator.areAnimatorsEnabled()
        }
        work()
    } finally {
        set(old)
        until("animator scale restored") {
            if (old == "0") !android.animation.ValueAnimator.areAnimatorsEnabled()
            else android.animation.ValueAnimator.areAnimatorsEnabled()
        }
    }
}

val sharedTests: List<Pair<String, World.() -> Unit>> = listOf(
    "shared: back gesture tracks live pages, returns and hands off without a jump" to {
        if (android.os.Build.VERSION.SDK_INT >= 34) {
            val back = renderer.screen.back
            show {
                motions(1).timed(1200f, 0f, 0f, 1f, 1f)
                sBox(0, 1, 0, 0, 0, 1000, 1800, sFilled(S_WHITE))
                sBox(1, 10, 0, 100, 100, 200, 200, sFilled(S_RED))
                sText(10, 11, 0, Words("Old", sBlack), 20, 40, 150, 60)
            }
            main { back.begin(false) }
            show {
                sBox(0, 2, 0, 0, 0, 1000, 1800, sFilled(S_GREEN))
                sBox(2, 20, 0, 600, 1100, 400, 300, Skin(fill = Ink.of(S_BLUE), corners = List(4) { 60f }))
                sText(20, 21, 0, Words("New", sBlack), 20, 40, 150, 60)
                follows(1, 2).follow(1, 4, 0, listOf(0f to 1f, 1f to 0.9f))
                    .follow(2, 4, 0, listOf(0f to 0f, 1f to 100f))
                share(20, 10, 1, 1)
            }
            val f = main { flightOf(20)!! }
            main {
                same(f, flightOf(10))
                same(100f, f.curLeft)
                same(android.view.View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS, find(20)!!.importantForAccessibility)
                back.go(1f)
                f.syncLive()
                same(600f, f.curLeft)
                same(400f, f.curWidth)
                back.go(0.5f)
            }
            settle()
            val middle = rawPixels()
            savePng("shared-back", middle)
            same(0xFF800080.toInt(), middle.getPixel(500, 800), "one blended part")
            same(S_WHITE.toInt(), middle.getPixel(250, 220), "no source ghost")
            main {
                same(385f, f.curLeft)
                same(295f, f.curWidth)
                same(30f, f.curNumbers[Look.CORNERS])
                back.giveUp()
            }
            until("returning with the page") { f.curLeft in 101f..384f }
            main { back.begin(true) }
            show { place(10, 200, 100, 200, 200).place(20, 700, 1100, 300, 300) }
            main {
                same(200f, f.curLeft)
                back.go(0.5f)
            }
            settle()
            val x = main { back.goThrough(); f.curLeft }
            var first = -1f
            main {
                renderer.view.viewTreeObserver.addOnPreDrawListener {
                    val next = flightOf(20)
                    if (first < 0f && next != null && next !== f) first = next.curLeft
                    true
                }
            }
            show { share(20, 10, 1).drop(1) }
            same(x, main { first }, "first frame after commit")
            until("landed") { flightOf(20) == null }
        }
    },

    "shared: back gesture follows both scrolls and restores input after cancellation" to {
        if (android.os.Build.VERSION.SDK_INT >= 34) {
            val back = renderer.screen.back
            show {
                motions(1).timed(800f, 0f, 0f, 1f, 1f)
                make(1, Writer.SCROLL).put(0, 1, 0).place(1, 0, 300, 1000, 500).scroll(1, false, 1000, 3000)
                sBox(1, 10, 0, 80, 700, 300, 160, sFilled(S_RED)).hears(10, 1).says(10, 1, 0, "Card")
                scrollTo(1, 0, 600, false)
            }
            main { back.begin(false); back.go(0.5f) }
            show {
                make(2, Writer.SCROLL).put(0, 2, 0).place(2, 0, 900, 1000, 500).scroll(2, false, 1000, 3000)
                sBox(2, 20, 0, 400, 950, 300, 160, sFilled(S_BLUE)).hears(20, 1).says(20, 1, 0, "Card")
                share(20, 10, 1, 1)
                scrollTo(2, 0, 800, false)
            }
            same(725f, main { flightOf(20)!!.curTop })
            show {
                scrollTo(1, 0, 500, false)
                scrollTo(2, 0, 600, false)
                says(20, 1, 0, "Card")
            }
            same(875f, main { flightOf(20)!!.curTop })
            same(1, spoken().count { it.contentDescription == "Card" })
            tap(300, 940)
            tap(450, 1300)
            same(emptyList<String>(), events.filter { it.startsWith("tap ") })
            main { back.giveUp() }
            until("returned") { flightOf(10) == null && flightOf(20) == null }
            show { drop(2) }
            tap(150, 560)
            heard("tap 10")
        }
    },

    "shared: back gesture begins where a flight still lands, or loses its page" to {
        if (android.os.Build.VERSION.SDK_INT >= 34) {
            val back = renderer.screen.back
            // `show` waits for a rest, and then the flight would be over.
            fun now(write: Writer.() -> Unit) {
                val block = Writer.block().apply(write).take()
                onEngine { renderer.present(block) }
                main {}
            }
            show {
                motions(1).timed(3000f, 0f, 0f, 1f, 1f)
                look(0, sFilled(S_WHITE))
                sBox(0, 10, 0, 100, 200, 200, 200, sFilled(S_RED))
            }
            now {
                sBox(0, 20, 0, 700, 1200, 300, 300, sFilled(S_BLUE))
                share(20, 10, 1)
                drop(10)
            }
            until("on its way") { flightOf(20)!!.curLeft > 200f }
            val landing = main { flightOf(20)!! }
            main { back.begin(false) }
            now {
                sBox(0, 30, 0, 100, 200, 200, 200, sFilled(S_RED))
                share(30, 20, 1, 1)
            }
            main {
                val f = flightOf(30)!!
                same(f, flightOf(20))
                same(listOf(f), renderer.screen.flights.toList(), "seen once")
                f.syncLive()
                same(landing.curLeft, f.curLeft, "begins where it was seen")
                check(f.curLeft < 690f) { "it jumped to its end" }
                back.go(0.5f)
                f.syncLive()
                same((landing.curLeft + 100f) / 2, f.curLeft)
            }
            savePng("shared-back-landing", rawPixels())
            // Dropping only the page below gives the first flight back.
            now { drop(30) }
            main {
                same(landing, flightOf(20))
                same(listOf(landing), renderer.screen.flights.toList())
                same(0, back.shared)
            }
            until("landed") { flightOf(20) == null }
            same(true, main { renderer.screen.flights.isEmpty() })

            now {
                sBox(0, 40, 0, 100, 200, 200, 200, sFilled(S_RED))
                share(40, 20, 1)
                drop(20)
            }
            until("on its way again") { flightOf(40)!!.curTop < 1100f }
            main { back.begin(false) }
            now {
                sBox(0, 50, 0, 700, 1200, 300, 300, sFilled(S_BLUE))
                share(50, 40, 1, 1)
            }
            main { back.go(0.3f) }
            now { drop(40) }
            main {
                same(null, flightOf(50))
                same(true, renderer.screen.flights.isEmpty(), "nothing is left of either flight")
                same(0, back.shared)
            }
        }
    },

    "shared: a closed page hands over a part that still landed, and the app can close" to {
        if (android.os.Build.VERSION.SDK_INT >= 34) {
            val back = renderer.screen.back
            fun now(write: Writer.() -> Unit) {
                val block = Writer.block().apply(write).take()
                onEngine { renderer.present(block) }
                main {}
            }
            show {
                motions(1).timed(3000f, 0f, 0f, 1f, 1f)
                look(0, sFilled(S_WHITE))
                sBox(0, 10, 0, 100, 200, 200, 200, sFilled(S_RED))
                sBox(10, 11, 0, 0, 0, 100, 100, sFilled(S_GREEN))
            }
            now {
                sBox(0, 20, 0, 700, 1200, 300, 300, sFilled(S_BLUE))
                share(20, 10, 1)
                drop(10)
            }
            until("on its way") { flightOf(20)!!.curLeft > 200f }
            main { back.begin(false) }
            now {
                sBox(0, 30, 0, 100, 900, 200, 200, sFilled(S_RED))
                share(30, 20, 1, 1)
            }
            main { back.go(0.2f) }
            fun seen() = main {
                flightOf(30)!!.let { it.sample(SystemClock.uptimeMillis()); listOf(it.curLeft, it.curTop, it.curWidth, it.curHeight) }
            }
            val before = seen()
            main { back.goThrough() }
            now {
                share(30, 20, 1)
                drop(20)
            }
            val after = seen()
            // The first flight and the new one both move a little between the two looks.
            for (i in before.indices) check(abs(before[i] - after[i]) < 60f) { "jumped from $before to $after" }
            same(1, main { renderer.screen.flights.size })
            same(0, main { back.shared })
            // It goes on moving, so where it is counts right before and right after the picture.
            var then = seen()
            var picture = rawPixels()
            var at = seen()
            for (i in 0 until 5) {
                if (at.indices.all { abs(at[it] - then[it]) < 40f }) break
                then = at
                picture = rawPixels()
                at = seen()
            }
            savePng("shared-back-handed", picture)
            val inside = picture.getPixel(at[0].toInt() + 40, at[1].toInt() + 40)
            check(inside ushr 8 and 0xFF > 60) { "the first part's content is gone: ${Integer.toHexString(inside)}" }

            main { back.begin(false) }
            now {
                sBox(0, 40, 0, 700, 1200, 300, 300, sFilled(S_BLUE))
                share(40, 30, 1, 1)
            }
            main {
                back.go(0.5f)
                renderer.screen.close()
                same(true, renderer.screen.flights.isEmpty(), "closed with nothing left")
                same(null, flightOf(30))
                same(null, flightOf(40))
            }
        }
    },

    "shared: back gesture ends in the first frame or loses a partner" to {
        if (android.os.Build.VERSION.SDK_INT >= 34) {
            val back = renderer.screen.back
            show {
                motions(1).timed(800f, 0f, 0f, 1f, 1f)
                sBox(0, 10, 0, 80, 350, 240, 140, sFilled(S_RED))
                sBox(0, 20, 0, 600, 1200, 320, 200, sFilled(S_BLUE))
            }
            main { back.begin(false); back.giveUp() }
            onEngine { renderer.present(Writer.block().share(20, 10, 1, 1).take()) }
            heard("backs 0 0")
            same(true, main { renderer.screen.flights.isEmpty() })
            main { back.begin(false) }
            show { share(20, 10, 1, 1) }
            show { drop(20) }
            same(null, main { flightOf(10) })
            same(0, main { back.shared })
        }
    },

    "shared: first frame matches old part even when parent moves, then middle and end" to {
        show {
            look(0, sFilled(S_WHITE))
            motions(1).timed(1000f, 0f, 0f, 1f, 1f)
            sBox(0, 1, 0, 0, 300, 1000, 600)
            sBox(
                1, 10, 0, 60, 80, 260, 140,
                Skin(fill = Ink.of(S_RED), corners = List(4) { 12f }, border = 8f, edge = Ink.of(S_GREEN), opacity = 0.85f),
            )
            sText(10, 11, 0, Words("Old", sBlack), 20, 40, 200, 60)
        }
        same(listOf(60, 380, 260, 140), seen(10), "initial window bounds")

        // Record every frame's bounds, look and colour from the very first frame drawn.
        val frames = Collections.synchronizedList(ArrayList<FloatArray>())
        val fills = Collections.synchronizedList(ArrayList<Int>())
        main {
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                flightOf(20)?.let { f ->
                    frames += floatArrayOf(
                        f.curLeft,
                        f.curTop,
                        f.curWidth,
                        f.curHeight,
                        f.curNumbers[Look.CORNERS],
                        f.curNumbers[Look.BORDER],
                        f.curNumbers[Look.OPACITY],
                    )
                    fills += f.curColours[Look.FILL]
                }
                true
            }
        }
        // Move surviving parent 1 up by 180px in the SAME block as share(20, 10): first frame must still be y=380!
        onEngine {
            renderer.present(
                Writer.block()
                    .place(1, 0, 120, 1000, 600)
                    .sBox(
                        0, 20, 1, 500, 1100, 440, 260,
                        Skin(fill = Ink.of(S_BLUE), corners = List(4) { 40f }, border = 16f, edge = Ink.of(S_RED), opacity = 1f),
                    )
                    .sText(20, 21, 0, Words("New", sBlack), 20, 40, 200, 60)
                    .share(20, 10, 1)
                    .drop(10)
                    .take(),
            )
        }
        until("mid-flight") {
            val f = flightOf(20)
            f != null && f.curTop in 520f..940f
        }
        val midBitmap = rawPixels()
        until("flight ended") { find(20) != null && flightOf(20) == null }
        savePng("shared-mid-basic", midBitmap)

        check(frames.size >= 3) { "expected multiple frames, got ${frames.size}" }
        val first = frames.first()
        check(
            abs(first[0] - 60f) < 1f && abs(first[1] - 380f) < 1f &&
                abs(first[2] - 260f) < 1f && abs(first[3] - 140f) < 1f,
        ) { "first frame jumped: ${first.toList()}" }
        check(
            abs(first[4] - 12f) < 1f && abs(first[5] - 8f) < 1f && abs(first[6] - 0.85f) < 0.02f,
        ) { "first frame look jumped: ${first.toList()}" }
        same(S_RED.toInt(), fills.first(), "first frame fill")

        val mid = frames.firstOrNull { it[1] in 560f..940f } ?: throw Wrong("no mid frame in ${frames.map { it[1] }}")
        check(mid[0] in 100f..460f && mid[2] in 280f..420f && mid[3] in 155f..245f) { "mid bounds: ${mid.toList()}" }
        check(mid[4] in 14f..38f && mid[5] in 9f..15f) { "mid corners/border: ${mid.toList()}" }
        val midFill = fills[frames.indexOf(mid)]
        check((midFill ushr 16 and 0xFF) > 30 && (midFill and 0xFF) > 30) {
            "mid fill did not blend red->blue: ${midFill.toUInt().toString(16)}"
        }

        same(listOf(500, 1100, 440, 260), seen(20), "end bounds")
        same(S_BLUE.toInt(), pixel(720, 1230), "end pixel at destination")
        same(S_WHITE.toInt(), pixel(190, 450), "old spot is clear")
    },

    "shared: crossfade without new line breaks and transparent box leaves no destination ghost" to {
        val phrase = Words("Operating Systems Room 423", sBlack)
        val (wide, narrow) = measure(880 to phrase, 210 to phrase)
        check(narrow[1] > wide[1] * 2) { "expected narrow text to wrap more lines: wide=$wide narrow=$narrow" }
        show {
            look(0, sFilled(S_WHITE))
            motions(1).timed(1100f, 0f, 0f, 1f, 1f)
            sBox(0, 10, 0, 40, 320, 960, 240, Skin(fill = Ink.of(0xFFE2DFFF), corners = List(4) { 32f }))
            sText(10, 11, 0, phrase, 30, 30, wide[0], wide[1])
        }
        onEngine {
            renderer.present(
                Writer.block()
                    .sBox(0, 20, 1, 40, 960, 270, 280, Skin(fill = Ink.of(0xFFBEF7D6), corners = List(4) { 16f }))
                    .sText(20, 21, 0, phrase, 30, 30, narrow[0], narrow[1])
                    .share(20, 10, 1)
                    .drop(10)
                    .take(),
            )
        }
        until("flight started") { flightOf(20) != null }
        val initialLines = main { (find(21) as TextPart).lines!! }
        val initialWidth = main { find(21)!!.width }
        val violations = Collections.synchronizedList(ArrayList<String>())
        main {
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                val tp = find(21) as? TextPart
                if (tp != null && (tp.lines !== initialLines || tp.width != initialWidth)) {
                    violations += "rewrapped width=${tp.width}"
                }
                true
            }
        }
        var crossTop = 0
        var crossWidth = 0
        until("crossfade middle") {
            val f = flightOf(20) ?: return@until false
            if (f.curTop in 480f..740f) {
                crossTop = f.curTop.toInt()
                crossWidth = f.curWidth.toInt()
                true
            } else {
                false
            }
        }
        val crossShot = rawPixels()
        until("crossfade ended") { flightOf(20) == null }
        savePng("shared-crossfade", crossShot)
        same(emptyList<String>(), violations.toList(), "text layout stayed fixed during crossfade")
        // Old single-line text must actually be visible fading out to the right of the narrow wrapped text (x > 300)!
        var oldTextDarkPixels = 0
        val scanRight = minOf(40 + crossWidth - 20, 580)
        for (x in 310 until scanRight step 2) {
            for (y in (crossTop + 20) until (crossTop + 140) step 2) {
                val p = crossShot.getPixel(x, y)
                val lum = (p ushr 16 and 0xFF) + (p ushr 8 and 0xFF) + (p and 0xFF)
                if (lum < 560) oldTextDarkPixels++
            }
        }
        check(oldTextDarkPixels > 15) { "old single-line text missing during crossfade (only $oldTextDarkPixels dark pixels in x=310..$scanRight, y=${crossTop + 20}..${crossTop + 140})" }

        // A transparent box (WILL_NOT_DRAW) must NOT draw a ghost at its destination while flying.
        show {
            drop(20)
            sBox(0, 30, 0, 40, 320, 500, 120)
            sText(30, 31, 0, Words("Ghost Check", Font(60f, Ink.of(S_RED))), 0, 0, 500, 100)
        }
        onEngine {
            renderer.present(
                Writer.block()
                    .sBox(0, 40, 1, 40, 1500, 500, 120)
                    .sText(40, 41, 0, Words("\u2588\u2588\u2588\u2588", Font(80f, Ink.of(S_BLUE))), 0, 0, 500, 120)
                    .share(40, 30, 1)
                    .drop(30)
                    .take(),
            )
        }
        until("transparent flight near start") {
            val f = flightOf(40)
            f != null && f.curTop < 900f
        }
        val shot = rawPixels()
        var blueAtDest = 0
        for (x in 40 until 440 step 8) {
            for (y in 1500 until 1600 step 8) {
                if (shot.getPixel(x, y) == S_BLUE.toInt()) blueAtDest++
            }
        }
        same(0, blueAtDest, "no destination ghost for transparent shared box")
        until("transparent flight ended") { flightOf(40) == null }
        val settled = pixels()
        var blueAfter = 0
        for (x in 40 until 440 step 8) {
            for (y in 1500 until 1600 step 8) {
                if (settled.getPixel(x, y) == S_BLUE.toInt()) blueAfter++
            }
        }
        check(blueAfter > 10) { "destination drew after flight ended ($blueAfter blue samples)" }
    },

    "shared: drawn above neighbours and unclipped by scroll and clip on the way, cut again at end" to {
        show {
            look(0, sFilled(S_WHITE))
            motions(1).timed(1200f, 0f, 0f, 1f, 1f)
            // Source inside a scroll box.
            make(1, Writer.SCROLL).put(0, 1, 0).place(1, 100, 300, 320, 320).scroll(1, false, 320, 1200)
            sBox(1, 10, 0, 40, 40, 220, 220, sFilled(S_RED))
            // Destination clip box with rounded corners.
            sBox(0, 2, 1, 560, 1100, 300, 300, Skin(cutOff = true, corners = List(4) { 100f }))
            // Neighbour drawn AFTER both 1 and 2, directly in the flight path.
            sBox(0, 3, 2, 100, 620, 820, 440, sFilled(S_GREEN))
        }
        onEngine {
            renderer.present(
                Writer.block()
                    // Destination overflows its clip box on all sides (-60..360 inside 300x300).
                    .sBox(2, 20, 0, -60, -60, 420, 420, sFilled(S_RED))
                    .share(20, 10, 1)
                    .drop(10)
                    .take(),
            )
        }
        var midX = 0
        var midY = 0
        until("crossing over green neighbour") {
            val f = flightOf(20) ?: return@until false
            val cy = (f.curTop + f.curHeight / 2f).toInt()
            if (cy in 650..1020) {
                midX = (f.curLeft + f.curWidth / 2f).toInt()
                midY = cy
                true
            } else {
                false
            }
        }
        val midShot = rawPixels()
        until("clip flight ended") { flightOf(20) == null }
        savePng("shared-above-unclipped", midShot)
        // Right in the middle of the green neighbour and outside scroll 1 and clip 2: flying red box must be on top!
        same(S_RED.toInt(), midShot.getPixel(midX, midY), "flying box draws above green neighbour and unclipped")

        val endShot = pixels()
        same(S_RED.toInt(), endShot.getPixel(710, 1250), "inside clip box stays red")
        same(S_WHITE.toInt(), endShot.getPixel(520, 1250), "overflow left of clip box is cut again")
        same(S_WHITE.toInt(), endShot.getPixel(572, 1112), "round corner of clip box cuts again")

        // Also check cutting by a scroll at the end.
        show {
            make(4, Writer.SCROLL).put(0, 4, 3).place(4, 100, 1500, 300, 260).scroll(4, false, 300, 1200)
            scrollTo(4, 0, 200, false)
            sBox(4, 30, 0, 20, 100, 260, 260, sFilled(S_BLUE))
            share(30, 20, 1)
            drop(20)
        }
        until("scroll flight ended") { flightOf(30) == null }
        val scrollEnd = pixels()
        // At scrollY=200, node 30 (top=100, height=260) spans y=1400..1660, so y=1450 is ABOVE scroll 4 (top=1500) and must be clipped!
        same(S_WHITE.toInt(), scrollEnd.getPixel(220, 1450), "overflow above scroll is cut again at end")
        same(S_BLUE.toInt(), scrollEnd.getPixel(220, 1560), "visible part inside scroll draws")
    },

    "shared: both sides scrolled" to {
        show {
            look(0, sFilled(S_WHITE))
            motions(1).timed(500f, 0f, 0f, 1f, 1f)
            make(1, Writer.SCROLL).put(0, 1, 0).place(1, 0, 300, 1000, 500).scroll(1, false, 1000, 3000)
            sBox(1, 10, 0, 80, 700, 300, 160, sFilled(S_RED))
            scrollTo(1, 0, 600, false)
        }
        // Visual window y of 10 is 300 + 700 - 600 = 400.
        same(listOf(80, 400, 300, 160), seen(10), "scrolled source visual bounds")

        val frames = Collections.synchronizedList(ArrayList<Pair<Float, Float>>())
        main {
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                flightOf(20)?.let { frames += it.curLeft to it.curTop }
                true
            }
        }
        onEngine {
            renderer.present(
                Writer.block()
                    .make(2, Writer.SCROLL).put(0, 2, 1).place(2, 0, 900, 1000, 500).scroll(2, false, 1000, 3000)
                    .sBox(2, 20, 0, 400, 950, 300, 160, sFilled(S_BLUE))
                    .share(20, 10, 1)
                    .drop(10)
                    .scrollTo(2, 0, 800, false)
                    .take(),
            )
        }
        // Visual window y of 20 after scrollTo(800) is 900 + 950 - 800 = 1050.
        until("scrolled flight ended") { find(20) != null && flightOf(20) == null }
        check(frames.size >= 4) { "too few frames: ${frames.size}" }
        val first = frames.first()
        check(abs(first.first - 80f) < 1f && abs(first.second - 400f) < 1f) { "first frame ignored old scroll: $first" }
        check(frames.all { it.second in 395f..1055f }) { "jumped outside scrolled range 400..1050: $frames" }
        same(listOf(400, 1050, 300, 160), seen(20), "scrolled target visual bounds")
        same(S_BLUE.toInt(), pixel(550, 1130), "blue at scrolled destination")
    },

    "shared: second and third mid-flight changes continue from what is seen" to {
        show {
            look(0, sFilled(S_WHITE))
            motions(1).timed(1000f, 0f, 0f, 1f, 1f)
            sBox(0, 10, 0, 80, 300, 200, 120, sFilled(S_RED))
        }
        val firstFrames = Collections.synchronizedList(ArrayList<Pair<Float, Float>>())
        val secondFrames = Collections.synchronizedList(ArrayList<Pair<Float, Float>>())
        val thirdFrames = Collections.synchronizedList(ArrayList<Pair<Float, Float>>())
        main {
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                flightOf(20)?.let { firstFrames += it.curLeft to it.curTop }
                flightOf(30)?.let { secondFrames += it.curLeft to it.curTop }
                flightOf(40)?.let { thirdFrames += it.curLeft to it.curTop }
                true
            }
        }
        onEngine {
            renderer.present(
                Writer.block().sBox(0, 20, 1, 700, 1300, 260, 180, sFilled(S_BLUE)).share(20, 10, 1).drop(10).take(),
            )
        }
        until("mid first flight") {
            val f = flightOf(20)
            f != null && f.curTop in 520f..1000f
        }
        // Second change mid-flight: must start from where flight 1 was actually seen last, NOT from (80, 300) or (700, 1300).
        onEngine {
            renderer.present(
                Writer.block().sBox(0, 30, 1, 80, 1650, 300, 200, sFilled(S_GREEN)).share(30, 20, 1).drop(20).take(),
            )
        }
        until("mid second flight") {
            val f = flightOf(30)
            f != null && secondFrames.size >= 3 && f.curTop < 1520f
        }
        // Third change mid-flight: must start from where flight 2 was actually seen last!
        onEngine {
            renderer.present(
                Writer.block().sBox(0, 40, 1, 600, 400, 220, 140, sFilled(S_RED)).share(40, 30, 1).drop(30).take(),
            )
        }
        until("third flight ended") { find(40) != null && flightOf(40) == null }
        check(firstFrames.isNotEmpty() && secondFrames.isNotEmpty() && thirdFrames.isNotEmpty()) {
            "missing frames: f1=${firstFrames.size} f2=${secondFrames.size} f3=${thirdFrames.size}"
        }
        val last1 = firstFrames.last()
        val start2 = secondFrames.first()
        check(abs(start2.first - last1.first) < 90f && abs(start2.second - last1.second) < 140f) {
            "2nd flight jumped from $last1 to $start2"
        }
        val last2 = secondFrames.last()
        val start3 = thirdFrames.first()
        check(abs(start3.first - last2.first) < 90f && abs(start3.second - last2.second) < 140f) {
            "3rd flight jumped from $last2 to $start3"
        }
        same(listOf(600, 400, 220, 140), seen(40), "final resting bounds after 3 changes")
    },

    "shared: interrupted flight keeps old picture visible in pixels after turn" to {
        show {
            look(0, sFilled(S_WHITE))
            motions(1).timed(1200f, 0f, 0f, 1f, 1f)
            // Start box 10 has a bright RED child on its left half.
            sBox(0, 10, 0, 100, 400, 400, 240, sFilled(S_WHITE))
            sBox(10, 11, 0, 20, 40, 140, 160, sFilled(S_RED))
        }
        same(S_RED.toInt(), pixel(190, 520), "initial red child on left half")

        // Flight 1: move down to box 20 whose child is BLUE on the RIGHT half (left half is white).
        onEngine {
            renderer.present(
                Writer.block()
                    .sBox(0, 20, 1, 100, 800, 400, 240, sFilled(S_WHITE))
                    .sBox(20, 21, 0, 220, 40, 140, 160, sFilled(S_BLUE))
                    .share(20, 10, 1)
                    .drop(10)
                    .take(),
            )
        }
        // Wait until roughly halfway (~35-55%): red old content is still strongly visible (~50% alpha).
        until("halfway through flight 1") {
            val f = flightOf(20)
            f != null && f.curTop in 520f..640f
        }

        // Turn back halfway to box 30 whose child is GREEN on the RIGHT half (left half is white).
        // The ONLY source of red in the left half is box 10's old RenderNode nested inside flight 2's snapshot!
        onEngine {
            renderer.present(
                Writer.block()
                    .sBox(0, 30, 1, 100, 400, 400, 240, sFilled(S_WHITE))
                    .sBox(30, 31, 0, 220, 40, 140, 160, sFilled(S_GREEN))
                    .share(30, 20, 1)
                    .drop(20)
                    .take(),
            )
        }
        var sampleY = 0
        until("first frame after turn") {
            val f = flightOf(30) ?: return@until false
            sampleY = (f.curTop + 120f).toInt()
            true
        }
        val afterTurn = rawPixels()
        savePng("shared-mid-turn", afterTurn)
        val p = afterTurn.getPixel(190, sampleY)
        val r = (p ushr 16) and 0xFF
        val g = (p ushr 8) and 0xFF
        val b = p and 0xFF
        check(r > 200 && r - g > 30 && r - b > 30) {
            "old red picture disappeared after mid-flight turn at (190,$sampleY): rgb=($r,$g,$b)"
        }

        // Turn a second time while still early in flight 2 -> box 40 (no left-half child): old red must STILL survive!
        onEngine {
            renderer.present(
                Writer.block()
                    .sBox(0, 40, 1, 100, 800, 400, 240, sFilled(S_WHITE))
                    .sBox(40, 41, 0, 220, 40, 140, 160, sFilled(S_BLUE))
                    .share(40, 30, 1)
                    .drop(30)
                    .take(),
            )
        }
        var sampleY2 = 0
        until("first frame after second turn") {
            val f = flightOf(40) ?: return@until false
            sampleY2 = (f.curTop + 120f).toInt()
            true
        }
        val afterTurn2 = rawPixels()
        val p2 = afterTurn2.getPixel(190, sampleY2)
        val r2 = (p2 ushr 16) and 0xFF
        val g2 = (p2 ushr 8) and 0xFF
        val b2 = p2 and 0xFF
        check(r2 > 200 && r2 - g2 > 15 && r2 - b2 > 15) {
            "old red picture disappeared after second mid-flight turn at (190,$sampleY2): rgb=($r2,$g2,$b2)"
        }
        until("interrupted turns settled") { find(40) != null && flightOf(40) == null }
        same(S_WHITE.toInt(), pixel(190, 920), "left half is white once settled")
        same(S_BLUE.toInt(), pixel(390, 920), "right half is blue once settled")
    },

    "shared: tap in the first moment reaches the new part, and screen reader sees one part" to {
        show {
            look(0, sFilled(S_WHITE))
            motions(1).timed(1000f, 0f, 0f, 1f, 1f)
            sBox(0, 10, 0, 100, 400, 360, 200, sFilled(S_RED)).hears(10, 1).says(10, 1, 0, "Class card")
        }
        onEngine {
            renderer.present(
                Writer.block()
                    .sBox(0, 20, 1, 600, 1500, 360, 200, sFilled(S_BLUE)).hears(20, 1).says(20, 1, 0, "Class card")
                    .share(20, 10, 1)
                    .drop(10)
                    .take(),
            )
        }
        until("flight active near old spot") {
            val f = flightOf(20)
            f != null && f.curTop < 700f
        }
        val (tx, ty) = main {
            val f = flightOf(20)!!
            (f.curLeft + f.curWidth / 2f).toInt() to (f.curTop + f.curHeight / 2f).toInt()
        }
        down(tx, ty)
        SystemClock.sleep(30)
        up(tx, ty)
        heard("tap 20")
        same(emptyList<String>(), events.filter { it.startsWith("tap 10") }, "old node never tapped")

        // While still flying, a screen reader sees only ONE part, never two.
        check(main { flightOf(20) != null }) { "flight already ended before accessibility check" }
        same(1, spoken().count { it.contentDescription == "Class card" }, "screen reader sees one part mid-flight")

        until("flight ended") { flightOf(20) == null }
        same(1, spoken().count { it.contentDescription == "Class card" }, "screen reader sees one part at end")
    },

    "shared: remove animations jumps straight to the end" to {
        withAnimatorScale("0") {
            show {
                look(0, sFilled(S_WHITE))
                motions(1).timed(800f, 0f, 0f, 1f, 1f)
                sBox(0, 10, 0, 80, 350, 240, 140, sFilled(S_RED))
            }
            show {
                sBox(0, 20, 1, 600, 1200, 320, 200, sFilled(S_BLUE))
                share(20, 10, 1)
                drop(10)
            }
            same(null, main { flightOf(20) }, "no flight with remove animations")
            show {
                sBox(0, 30, 0, 80, 350, 240, 140, sFilled(S_RED))
                share(30, 20, 1, 1)
            }
            same(null, main { flightOf(30) }, "no gesture flight with remove animations")
            show { drop(30) }
            same(listOf(600, 1200, 320, 200), seen(20), "at destination at once")
            same(S_BLUE.toInt(), pixel(760, 1300), "blue at destination at once")
        }
    },

    "shared: spring keeps speed on reversal, overshoots end, and clamps size >= 0" to {
        show {
            look(0, sFilled(S_WHITE))
            // Spring 1: gentle bouncy (ratio ~0.46, ~450ms travel) for reversal momentum & overshoot.
            // Spring 2: very bouncy (ratio ~0.29) to test clamping to >= 0 when shrinking to 0.
            motions(2).spring(30f, 5f).spring(300f, 10f)
            sBox(0, 10, 0, 50, 500, 200, 120, Skin(fill = Ink.of(S_RED), corners = List(4) { 30f }))
        }
        // 1. Mid-flight reversal: spring must carry rightward velocity past the turn point before curving back!
        onEngine {
            renderer.present(
                Writer.block()
                    .sBox(0, 20, 1, 750, 500, 200, 120, Skin(fill = Ink.of(S_BLUE), corners = List(4) { 30f }))
                    .share(20, 10, 1)
                    .drop(10)
                    .take(),
            )
        }
        until("moving right fast") {
            val f = flightOf(20)
            f != null && f.curLeft in 120f..640f
        }
        val revSeen = Collections.synchronizedList(ArrayList<Float>())
        val turned = main {
            val f = flightOf(20)!!
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                flightOf(30)?.let { revSeen += it.curLeft }
                true
            }
            f.curLeft
        }
        onEngine {
            renderer.present(
                Writer.block()
                    .sBox(0, 30, 1, 50, 500, 200, 120, Skin(fill = Ink.of(S_RED), corners = List(4) { 30f }))
                    .share(30, 20, 1)
                    .drop(20)
                    .take(),
            )
        }
        until("settled back at 50") { find(30) != null && flightOf(30) == null }
        val peak = revSeen.maxOrNull() ?: 0f
        check(peak > turned + 15f) { "spring lost speed on reversal: turned=$turned peak=$peak first6=${revSeen.take(6)}" }

        // 2. Overshoot past destination: 50 -> 650 with bouncy spring 1 must exceed 650 before settling!
        val overSeen = Collections.synchronizedList(ArrayList<Float>())
        main {
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                flightOf(40)?.let { overSeen += it.curLeft }
                true
            }
        }
        onEngine {
            renderer.present(
                Writer.block()
                    .sBox(0, 40, 1, 650, 500, 200, 120, Skin(fill = Ink.of(S_GREEN), corners = List(4) { 30f }))
                    .share(40, 30, 1)
                    .drop(30)
                    .take(),
            )
        }
        until("overshoot settled") { find(40) != null && flightOf(40) == null }
        val overPeak = overSeen.maxOrNull() ?: 0f
        check(overPeak > 670f) { "spring did not overshoot 650: max=$overPeak" }

        // 3. Shrinking toward 0 with very bouncy spring 2 must NEVER let size/corners/border < 0 or opacity outside 0..1.
        val bad = Collections.synchronizedList(ArrayList<String>())
        show {
            drop(40)
            sBox(0, 45, 0, 100, 500, 400, 300, Skin(fill = Ink.of(S_RED), corners = List(4) { 60f }, border = 16f, edge = Ink.of(S_BLUE), opacity = 1f))
        }
        main {
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                flightOf(50)?.let { f ->
                    if (f.curWidth < 0f || f.curHeight < 0f) bad += "size ${f.curWidth}x${f.curHeight}"
                    if (f.curNumbers[Look.OPACITY] !in 0f..1f) bad += "opacity ${f.curNumbers[Look.OPACITY]}"
                    if (f.curNumbers[Look.BORDER] < 0f) bad += "border ${f.curNumbers[Look.BORDER]}"
                    for (c in 0..3) if (f.curNumbers[Look.CORNERS + c] < 0f) bad += "corner ${f.curNumbers[Look.CORNERS + c]}"
                }
                true
            }
        }
        onEngine {
            renderer.present(
                Writer.block()
                    .sBox(0, 50, 1, 100, 500, 0, 0, Skin(fill = Ink.of(S_BLUE), corners = List(4) { 0f }, border = 0f, edge = Ink.of(S_BLUE), opacity = 0f))
                    .share(50, 45, 2)
                    .drop(45)
                    .take(),
            )
        }
        until("shrink settled") { find(50) != null && flightOf(50) == null }
        same(emptyList<String>(), bad.toList(), "no negative size or out-of-range look during spring overshoot")
    },

    "shared: bad share bytes are refused with position" to {
        show {
            motions(1).timed(200f, 0f, 0f, 1f, 1f)
            sBox(0, 1, 0, 0, 0, 100, 100)
            sBox(0, 2, 1, 0, 200, 100, 100)
            sText(0, 3, 2, Words("Hi", sBlack), 0, 400, 100, 60)
        }
        fun at(pos: Int, words: String, write: Writer.() -> Unit) {
            val m = mistake(Writer.block().apply(write).take()) ?: throw Wrong("no mistake: $words")
            same(pos, m.position, m.why)
            check(words in m.why) { m.why }
        }
        at(2, "the window can't") { share(0, 1, 1, 0) }
        at(6, "the window can't") { share(1, 0, 1, 0) }
        at(6, "with itself") { share(1, 1, 1, 0) }
        at(2, "can't be shared") { share(3, 1, 1, 0) }
        at(6, "can't be shared") { share(1, 3, 1, 0) }
        at(10, "table of motions has no 5") { share(1, 2, 5, 0) }
        at(12, "a shared way") { share(1, 2, 1, 2) }
        at(2, "the window can't") { aboveFlights(0, true) }
        at(2, "can't stay above flights") { aboveFlights(3, true) }
        at(6, "a bool can't be 2") { u8(40).i32(1).u8(2) }
    },

    "shared: above_flights keeps a bar drawn and tappable on top of a crossing flight" to {
        // 1. Without above_flights, a red shared card crossing a blue bar draws ON TOP of the bar.
        show {
            motions(1).timed(1200f, 0f, 0f, 1f, 1f)
            sBox(0, 1, 0, 0, 0, 1000, 1800, sFilled(S_WHITE))
            sBox(1, 10, 0, 100, 100, 400, 200, sFilled(S_RED))
            sBox(1, 20, 1, 0, 500, 1000, 200, sFilled(S_BLUE))
        }
        onEngine {
            renderer.present(
                Writer.block()
                    .sBox(1, 11, 0, 100, 900, 400, 200, sFilled(S_RED))
                    .share(11, 10, 1, 0)
                    .drop(10)
                    .take(),
            )
        }
        until("red card crossing over bar without above_flights") {
            val f = flightOf(11)
            f != null && f.curTop in 450f..650f
        }
        val without = rawPixels()
        same(S_RED.toInt(), without.getPixel(300, 600), "without above_flights, flight covers bar")
        until("first flight done") { flightOf(11) == null }

        // 2. With above_flights: true on the bar (plus a nested above_flights translucent child),
        // the bar draws ON TOP of the crossing flight without double-drawing, and taps on the overlap reach the bar.
        show {
            aboveFlights(20, true)
            hears(20, 1)
            // Nested above_flights box on the right side (x=600..900) with 50% green over blue bar:
            // single draw yields ~0xFF00807F, double draw would yield ~0xFF00C040.
            sBox(20, 21, 0, 600, 0, 300, 200, sFilled(0x8000FF00))
            aboveFlights(21, true)
            hears(11, 1)
        }
        events.clear()
        onEngine {
            renderer.present(
                Writer.block()
                    .sBox(1, 12, 0, 100, 100, 400, 200, sFilled(S_RED))
                    .hears(12, 1)
                    .share(12, 11, 1, 0)
                    .drop(11)
                    .take(),
            )
        }
        until("red card crossing behind above_flights bar") {
            val f = flightOf(12)
            f != null && f.curTop in 420f..480f
        }
        val during = rawPixels()
        savePng("shared-above-flights", during)
        // Inside the bar (y=550) where the red card (curTop=420..480, height=200 -> y=420..680) crosses behind it: BLUE bar wins!
        same(S_BLUE.toInt(), during.getPixel(300, 550), "above_flights bar stays on top of crossing flight")
        // Just above the bar (y=485) where the same red card sticks out: RED flight is visible!
        same(S_RED.toInt(), during.getPixel(300, 485), "crossing flight stays visible outside bar")
        // Nested above_flights translucent child drawn once (green channel ~128, not ~192 from double-draw).
        val nestedGreen = (during.getPixel(750, 600) ushr 8) and 0xFF
        check(nestedGreen in 115..142) { "nested above_flights child should draw once, got green=$nestedGreen" }
        // Tap inside the overlap region -> bar (node 20) gets the tap, NOT the flying card (node 12)!
        down(300, 550)
        SystemClock.sleep(25)
        up(300, 550)
        heard("tap 20")
        same(emptyList<String>(), events.filter { it.startsWith("tap 12") }, "flying card must not steal tap from above_flights bar")
        // Tap the exposed portion of the flying card above the bar -> flying card (node 12) gets the tap!
        val cardTapY = main { (flightOf(12)?.curTop?.toInt() ?: 380) + 20 }
        if (cardTapY < 485) {
            down(300, cardTapY)
            SystemClock.sleep(25)
            up(300, cardTapY)
            heard("tap 12")
        }
        until("second flight done") { flightOf(12) == null }
        settle()
        // After flight ends, bar must still render cleanly in its normal parent!
        val after = rawPixels()
        same(S_BLUE.toInt(), after.getPixel(300, 550), "bar renders normally after flight finishes")
    },

    "shared: spring flight lands crisply without a long sub-pixel tail" to {
        // Motion 1: spring(300, damping: 0.9) -> wire damping = 2 * 0.9 * sqrt(300) = 31.1769
        // Motion 2: spring(300, damping: 0.8) -> wire damping = 2 * 0.8 * sqrt(300) = 27.7128
        show {
            motions(2).spring(300f, 31.1769f).spring(300f, 27.7128f)
            sBox(0, 1, 0, 0, 0, 1000, 1800, sFilled(S_WHITE))
            sBox(1, 10, 0, 100, 100, 300, 200, sFilled(S_RED))
        }

        // 1. 300px move with spring(300, 0.9): old tight epsilons lingered ~484ms; crisp landing settles ~348ms.
        var lastTop = -1f
        var firstAt1 = 0L
        var lastAt1 = 0L
        val watcher1 = android.view.ViewTreeObserver.OnPreDrawListener {
            flightOf(11)?.let {
                val now = SystemClock.uptimeMillis()
                if (firstAt1 == 0L) firstAt1 = now
                lastAt1 = now
                lastTop = it.curTop
            }
            true
        }
        main { renderer.view.viewTreeObserver.addOnPreDrawListener(watcher1) }
        onEngine {
            renderer.present(
                Writer.block()
                    .sBox(1, 11, 0, 100, 400, 300, 200, sFilled(S_BLUE))
                    .share(11, 10, 1, 0)
                    .drop(10)
                    .take(),
            )
        }
        until("first spring flight active") { flightOf(11) != null }
        until("first spring flight settled") { flightOf(11) == null }
        main { renderer.view.viewTreeObserver.removeOnPreDrawListener(watcher1) }
        val elapsed1 = lastAt1 - firstAt1
        check(firstAt1 > 0L && elapsed1 in 200L..440L) { "spring(300, 0.9) flight should land crisply without ~0.2s tail, took ${elapsed1}ms" }
        check(abs(lastTop - 400f) <= 6f) { "no visible jump at handoff: lastTop=$lastTop goal=400" }
        settle()
        same(S_BLUE.toInt(), rawPixels().getPixel(250, 500), "destination rendered cleanly after handoff")

        // 2. 100px move with default spring(300, 0.8): old mix=0.001 held flight until ~518ms; crisp landing settles ~367ms.
        var firstAt2 = 0L
        var lastAt2 = 0L
        val watcher2 = android.view.ViewTreeObserver.OnPreDrawListener {
            flightOf(12)?.let {
                val now = SystemClock.uptimeMillis()
                if (firstAt2 == 0L) firstAt2 = now
                lastAt2 = now
            }
            true
        }
        main { renderer.view.viewTreeObserver.addOnPreDrawListener(watcher2) }
        onEngine {
            renderer.present(
                Writer.block()
                    .sBox(1, 12, 0, 100, 500, 300, 200, sFilled(S_RED))
                    .share(12, 11, 2, 0)
                    .drop(11)
                    .take(),
            )
        }
        until("second spring flight active") { flightOf(12) != null }
        until("second spring flight settled") { flightOf(12) == null }
        main { renderer.view.viewTreeObserver.removeOnPreDrawListener(watcher2) }
        val elapsed2 = lastAt2 - firstAt2
        check(firstAt2 > 0L && elapsed2 in 200L..450L) { "spring(300, 0.8) flight should not linger past visual landing, took ${elapsed2}ms" }
        settle()
        same(S_RED.toInt(), rawPixels().getPixel(250, 600), "second destination rendered cleanly after handoff")
    },

    "week: day to week, rapid reversals, next class, row open and tap in week" to {
        shows("Operating Systems")
        shows("Data Structures")
        shows("Computer Networks")
        settle()
        savePng("week-day", rawPixels())

        fun activeFlightsNow(): List<SharedFlight> {
            val found = ArrayList<SharedFlight>()
            fun walk(view: android.view.View) {
                if (view is BoxPart) view.flight?.let { found += it }
                if (view is android.view.ViewGroup) {
                    for (i in 0 until view.childCount) walk(view.getChildAt(i))
                }
            }
            walk(renderer.view)
            return found
        }
        fun activeFlights(): List<SharedFlight> = main { activeFlightsNow() }
        fun textView(label: String): android.view.View? {
            fun walk(view: android.view.View): android.view.View? {
                if (view is TextPart && view.lines?.words == label) return view
                if (view is android.view.ViewGroup) {
                    for (i in 0 until view.childCount) walk(view.getChildAt(i))?.let { return it }
                }
                return null
            }
            return walk(renderer.view)
        }
        fun tapLabel(label: String) {
            val (x, y) = main {
                val v = textView(label) ?: throw Wrong("missing $label")
                IntArray(2).also(v::getLocationOnScreen).let { it[0] + v.width / 2 to it[1] + v.height / 2 }
            }
            down(x, y)
            SystemClock.sleep(25)
            up(x, y)
        }
        fun boxHeightOf(label: String): Int = main {
            val v = textView(label) ?: throw Wrong("missing $label")
            (v.parent as android.view.View).height
        }
        fun topOf(label: String): Int = main {
            val v = textView(label) ?: throw Wrong("missing $label")
            IntArray(2).also(v::getLocationOnScreen)[1]
        }

        // 1. Day -> Week: 3 shared cards fly (mon1, mon2, mon3), zero extra engine blocks during flight.
        val blocks = java.util.concurrent.atomic.AtomicInteger()
        drip.demo.DemoActivity.watch = { what, _ -> if (what == "block") blocks.incrementAndGet() }
        tapLabel("Week")
        until("week flights active") { activeFlightsNow().size >= 3 }
        SystemClock.sleep(60)
        savePng("week-mid-flip", rawPixels())
        until("week settled") { activeFlightsNow().isEmpty() && textView("118") != null }
        drip.demo.DemoActivity.watch = null
        same(1, blocks.get(), "exactly 1 engine block for day -> week")
        savePng("week-week", rawPixels())

        // 2. Rapid day <-> week reversals mid-flight: 4 quick taps, no negative sizes, no troubles.
        val badSizes = Collections.synchronizedList(ArrayList<String>())
        main {
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                for (f in activeFlightsNow()) {
                    if (f.curWidth < 0f || f.curHeight < 0f) badSizes += "${f.curWidth}x${f.curHeight}"
                }
                true
            }
        }
        tapLabel("Week") // back to Day
        SystemClock.sleep(65)
        savePng("week-mid-back", rawPixels())
        tapLabel("Week") // mid-flight back to Week
        SystemClock.sleep(65)
        tapLabel("Week") // mid-flight back to Day
        SystemClock.sleep(65)
        tapLabel("Week") // mid-flight back to Week
        SystemClock.sleep(65)
        tapLabel("Week") // settle back to Day
        until("rapid reversals settled on Day") { activeFlightsNow().isEmpty() && textView("Computer Networks") != null }
        same(emptyList<String>(), badSizes.toList(), "no negative flight sizes on rapid day/week taps")

        // 3. "Next class": mon1 (Top) and mon2 (Day) cross each other in opposite directions!
        tapLabel("Next class")
        until("next class flights active") { activeFlightsNow().size >= 2 }
        SystemClock.sleep(70)
        savePng("week-mid-next", rawPixels())
        until("next class settled") { activeFlightsNow().isEmpty() }
        savePng("week-next-end", rawPixels())
        val dsTop = topOf("Data Structures")
        val osTop = topOf("Operating Systems")
        val dsHeight = boxHeightOf("Data Structures")
        val osHeight = boxHeightOf("Operating Systems")
        check(dsTop < osTop && dsHeight > osHeight + 100) {
            "Data Structures should be big card on top: dsTop=$dsTop osTop=$osTop dsH=$dsHeight osH=$osHeight"
        }

        // 4. Tap row in Day() to open and grow, then tap again to close.
        val beforeOpenH = boxHeightOf("Operating Systems")
        tapLabel("Operating Systems")
        SystemClock.sleep(70)
        savePng("week-mid-open", rawPixels())
        shows("Prof. Somebody, slot A1")
        settle()
        savePng("week-opened", rawPixels())
        val afterOpenH = boxHeightOf("Operating Systems")
        check(afterOpenH > beforeOpenH + 20) { "opened row should grow: before=$beforeOpenH after=$afterOpenH" }
        tapLabel("Operating Systems")
        SystemClock.sleep(70)
        savePng("week-mid-close", rawPixels())
        until("closed row details gone") { textView("Prof. Somebody, slot A1") == null }
        settle()
        val afterCloseH = boxHeightOf("Operating Systems")
        check(abs(afterCloseH - beforeOpenH) <= 2) { "closed row should return to original height: before=$beforeOpenH after=$afterCloseH" }

        // 5. Switch to Week, tap "118" (Tuesday) -> Day 1 with Probability and Statistics.
        tapLabel("Week")
        until("week open for tap") { activeFlightsNow().isEmpty() && textView("118") != null }
        tapLabel("118")
        until("tuesday day settled") { activeFlightsNow().isEmpty() && textView("Probability and Statistics") != null }
        same(emptyList<String>(), drip.demo.DemoActivity.troubles.toList(), "week troubles")
    },

    "flights: shared back gesture restores a far row and releases taps after both endings" to {
        if (android.os.Build.VERSION.SDK_INT >= 34) {
            shows("Far row")
            fun list() = renderer.view.parts().filterIsInstance<drip.renderer.ScrollPart>().single()
            until("the row has a place") { list().height > 0 && list().getChildAt(0).height > 0 }
            main {
                renderer.view.parts().filterIsInstance<TextPart>().single { it.lines?.words == "Far row" }.run {
                    requestRectangleOnScreen(android.graphics.Rect(0, 0, width, height), true)
                }
            }
            settle()
            val offset = main { list().scrollY }
            val height = main { list().height }
            check(offset > height) { "far row offset=$offset viewport=$height" }
            press("Far row")
            shows("Far page")
            until("detail alone") { "Far row" !in renderer.view.words() && renderer.screen.flights.isEmpty() }

            val gesture = drip.renderer.Gesture(renderer.screen.back)
            fun at(part: Float) = android.window.BackEvent(40f, 900f, part, android.window.BackEvent.EDGE_LEFT)
            fun begin() {
                main { gesture.onBackStarted(at(0f)) }
                until("one shared part following the finger") { renderer.screen.back.shared == 1 }
                same(offset, main { list().scrollY }, "restored scroll position")
                main { gesture.onBackProgressed(at(0.6f)) }
            }
            begin()
            main { gesture.onBackCancelled() }
            until("preview gone") { "Far row" !in renderer.view.words() && renderer.screen.back.shared == 0 }
            press("FarHit")
            shows("far hits=1")

            begin()
            main { gesture.onBackInvoked() }
            until("row landed") { "Far page" !in renderer.view.words() && renderer.screen.flights.isEmpty() }
            same(offset, main { list().scrollY })
            press("HomeHit")
            shows("home=1 detail=1")
            same(emptyList<String>(), drip.demo.DemoActivity.troubles.toList())
        }
    },

    "flights: go, back, first frame, mid-flight, touch in first moment, accessibility, remove animations" to {
        shows("Operating Systems")
        shows("Data Structures")
        settle()

        fun activeFlightsNow(): List<SharedFlight> {
            val found = ArrayList<SharedFlight>()
            fun walk(view: android.view.View) {
                if (view is BoxPart) view.flight?.let { found += it }
                if (view is android.view.ViewGroup) for (i in 0 until view.childCount) walk(view.getChildAt(i))
            }
            walk(renderer.view)
            return found
        }
        fun textView(label: String): android.view.View? {
            fun walk(view: android.view.View): android.view.View? {
                if (view is TextPart && view.lines?.words == label) return view
                if (view is android.view.ViewGroup) for (i in 0 until view.childCount) walk(view.getChildAt(i))?.let { return it }
                return null
            }
            return walk(renderer.view)
        }
        fun tapLabel(label: String) {
            val (x, y) = main {
                val v = textView(label) ?: throw Wrong("missing $label")
                IntArray(2).also(v::getLocationOnScreen).let { it[0] + v.width / 2 to it[1] + v.height / 2 }
            }
            down(x, y)
            SystemClock.sleep(20)
            up(x, y)
        }
        fun cardBounds(label: String): FloatArray = main {
            val v = textView(label) ?: throw Wrong("missing $label")
            val box = v.parent as BoxPart
            val out = FloatArray(4)
            drip.renderer.windowRect(renderer.screen.root, box, out)
            out
        }

        // 1. Measure row bounds on Home before go(Detail).
        val rowBefore = cardBounds("Data Structures")
        val goFrames = Collections.synchronizedList(ArrayList<FloatArray>())
        main {
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                activeFlightsNow().firstOrNull()?.let { f ->
                    goFrames += floatArrayOf(f.curLeft, f.curTop, f.curWidth, f.curHeight)
                }
                true
            }
        }
        val blocks = java.util.concurrent.atomic.AtomicInteger()
        drip.demo.DemoActivity.watch = { what, _ -> if (what == "block") blocks.incrementAndGet() }

        tapLabel("Data Structures")
        until("go flight started") { activeFlightsNow().size == 1 }
        // Tap DetailHit in the very first moment while Home is still fading out above Detail!
        val detailHit = main {
            val v = textView("DetailHit") ?: throw Wrong("missing DetailHit")
            IntArray(2).also(v::getLocationOnScreen).let { it[0] + v.width / 2 to it[1] + v.height / 2 }
        }
        down(detailHit.first, detailHit.second)
        SystemClock.sleep(20)
        up(detailHit.first, detailHit.second)
        SystemClock.sleep(160)
        savePng("flights-go-mid", rawPixels())
        // Screen reader mid-flight: only Detail's card is visible, never Home's rows!
        val midSpoken = said("flights-go-access")
        check(midSpoken.any { "Detailed schedule and notes" in it }) { "Detail missing in accessibility: $midSpoken" }
        check(midSpoken.none { "Computer Networks" in it }) { "Departing Home leaked into accessibility: $midSpoken" }
        until("go flight ended") { activeFlightsNow().isEmpty() && textView("Detailed schedule and notes") != null }
        drip.demo.DemoActivity.watch = null
        savePng("flights-detail", rawPixels())

        // Verify first frame matched rowBefore with zero jump, and DetailHit registered without hitting HomeHit.
        check(goFrames.size >= 3) { "expected multiple go frames, got ${goFrames.size}" }
        val firstGo = goFrames.first()
        check(
            abs(firstGo[0] - rowBefore[0]) < 2f && abs(firstGo[1] - rowBefore[1]) < 2f &&
                abs(firstGo[2] - rowBefore[2]) < 2f && abs(firstGo[3] - rowBefore[3]) < 2f,
        ) { "first go frame jumped: first=${firstGo.toList()} rowBefore=${rowBefore.toList()}" }
        shows("hits=1 home=0")
        val detailRect = cardBounds("Data Structures")
        check(detailRect[3] > rowBefore[3] + 150f) { "Detail card should be taller: detail=${detailRect.toList()} row=${rowBefore.toList()}" }
        // At most 3 blocks: go, DetailHit tap, and 200ms fade drop (zero per-frame blocks!).
        check(blocks.get() <= 3) { "unexpected engine blocks during flight: ${blocks.get()}" }

        // 2. Back flight (with hardware Back key): first frame matches detailRect, mid-flight screenshot, settles at rowBefore.
        goFrames.clear()
        key(android.view.KeyEvent.KEYCODE_BACK)
        until("back flight started") { activeFlightsNow().size == 1 }
        SystemClock.sleep(100)
        savePng("flights-back-mid", rawPixels())
        until("back flight ended") { activeFlightsNow().isEmpty() && textView("Computer Networks") != null }
        check(goFrames.size >= 2) { "expected multiple back frames, got ${goFrames.size}" }
        val firstBack = goFrames.first()
        check(
            abs(firstBack[0] - detailRect[0]) < 2f && abs(firstBack[1] - detailRect[1]) < 2f &&
                abs(firstBack[2] - detailRect[2]) < 2f && abs(firstBack[3] - detailRect[3]) < 2f,
        ) { "first back frame jumped: first=${firstBack.toList()} detail=${detailRect.toList()}" }
        val rowAfter = cardBounds("Data Structures")
        check(abs(rowAfter[1] - rowBefore[1]) < 2f && abs(rowAfter[3] - rowBefore[3]) < 2f) {
            "row changed after back: before=${rowBefore.toList()} after=${rowAfter.toList()}"
        }

        // 3. Remove animations: no flight on go or back!
        withAnimatorScale("0") {
            goFrames.clear()
            tapLabel("Data Structures")
            shows("Detailed schedule and notes")
            same(0, goFrames.size, "no flight with remove animations on go")
            key(android.view.KeyEvent.KEYCODE_BACK)
            shows("Computer Networks")
            same(0, goFrames.size, "no flight with remove animations on back")
        }
        same(emptyList<String>(), drip.demo.DemoActivity.troubles.toList(), "flights troubles")
    },

    "flights: open, dialog, twice, two go, offscreen, removed row, interrupted and rotation" to {
        shows("Operating Systems")
        settle()

        fun activeFlightsNow(): List<SharedFlight> {
            val found = ArrayList<SharedFlight>()
            fun walk(view: android.view.View) {
                if (view is BoxPart) view.flight?.let { found += it }
                if (view is android.view.ViewGroup) for (i in 0 until view.childCount) walk(view.getChildAt(i))
            }
            walk(renderer.view)
            return found
        }
        fun textView(label: String): android.view.View? {
            fun walk(view: android.view.View): android.view.View? {
                if (view is TextPart && view.lines?.words == label) return view
                if (view is android.view.ViewGroup) for (i in 0 until view.childCount) walk(view.getChildAt(i))?.let { return it }
                return null
            }
            return walk(renderer.view)
        }
        fun tapLabel(label: String) {
            val (x, y) = main {
                val v = textView(label) ?: throw Wrong("missing $label")
                IntArray(2).also(v::getLocationOnScreen).let { it[0] + v.width / 2 to it[1] + v.height / 2 }
            }
            down(x, y)
            SystemClock.sleep(20)
            up(x, y)
        }

        // 1. No key on both sides (Plain): zero flights.
        tapLabel("Plain")
        shows("Plain screen")
        same(0, main { activeFlightsNow().size }, "Plain has no flight")
        key(android.view.KeyEvent.KEYCODE_BACK)
        shows("Operating Systems")
        same(0, main { activeFlightsNow().size }, "Back from Plain has no flight")

        // 2. `open` (TabTwo) pairs across screens and back.
        tapLabel("Tab")
        until("open TabTwo flight") { activeFlightsNow().size == 1 }
        until("TabTwo settled") { activeFlightsNow().isEmpty() && textView("TabTwo OS") != null }
        tapLabel("HomeTab")
        until("open Home flight") { activeFlightsNow().size == 1 }
        until("Home settled") { activeFlightsNow().isEmpty() && textView("Computer Networks") != null }

        // 3. Dialog over Home: opening/closing does NOT fly; DlgGo flies from Home -> Detail!
        tapLabel("Dlg")
        shows("Dlg card")
        same(0, main { activeFlightsNow().size }, "opening dialog does not fly")
        tapLabel("CloseDlg")
        until("dialog closed") { textView("Dlg card") == null }
        same(0, main { activeFlightsNow().size }, "closing dialog does not fly")
        tapLabel("Dlg")
        shows("DlgGo")
        tapLabel("DlgGo")
        until("DlgGo flight") { activeFlightsNow().size == 1 }
        until("Detail from Dlg settled") { activeFlightsNow().isEmpty() && textView("Detailed schedule and notes") != null }
        key(android.view.KeyEvent.KEYCODE_BACK)
        until("back to Dlg settled") { activeFlightsNow().isEmpty() && textView("CloseDlg") != null }
        tapLabel("CloseDlg")
        until("back on Home") { textView("Dlg card") == null }

        // 4. Two `go` in one block (TwoGo -> Middle -> Detail) and Twice (screen opened twice).
        tapLabel("TwoGo")
        until("TwoGo flight") { activeFlightsNow().size == 1 }
        until("TwoGo Detail settled") { activeFlightsNow().isEmpty() && textView("Detailed schedule and notes") != null }
        tapLabel("Twice")
        until("Twice flight") { activeFlightsNow().size == 1 }
        until("Twice settled") { activeFlightsNow().isEmpty() }
        key(android.view.KeyEvent.KEYCODE_BACK) // -> first Detail
        until("back 1 settled") { activeFlightsNow().isEmpty() }
        key(android.view.KeyEvent.KEYCODE_BACK) // -> Middle
        until("back to Middle flight") { activeFlightsNow().size == 1 }
        until("Middle settled") { activeFlightsNow().isEmpty() && textView("Middle OS") != null }
        key(android.view.KeyEvent.KEYCODE_BACK) // -> Home
        until("back to Home settled") { activeFlightsNow().isEmpty() && textView("Computer Networks") != null }

        // 5. Scrolled out of sight ("far"): zero flights on go and back.
        tapLabel("Far")
        shows("Far page")
        same(0, main { activeFlightsNow().size }, "offscreen row must not fly on go")
        key(android.view.KeyEvent.KEYCODE_BACK)
        shows("Computer Networks")
        same(0, main { activeFlightsNow().size }, "offscreen row must not fly on back")

        // 6. Interrupted mid-flight: back while flying in, go again while flying back (with spring!).
        tapLabel("Spring")
        tapLabel("Data Structures")
        until("spring go active") { activeFlightsNow().size == 1 }
        val goFlight = main { activeFlightsNow().first() }
        val goTo = main { goFlight.target.height.toFloat() }
        // The height of the flight back and that of the flight it takes over from, both as they are in the same frame. The first one
        // may still land for some frames, and the other one follows it until then.
        val revFrames = Collections.synchronizedList(ArrayList<Pair<Float, Float>>())
        main {
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                activeFlightsNow().firstOrNull()?.let { f ->
                    if (f !== goFlight && revFrames.isEmpty()) {
                        f.syncLive()
                        revFrames += f.curHeight to goFlight.curHeight
                    }
                }
                true
            }
        }
        until("spring go moved") { goFlight.curHeight > 200f }
        key(android.view.KeyEvent.KEYCODE_BACK)
        until("spring back active") {
            val f = activeFlightsNow().firstOrNull()
            f != null && f !== goFlight && revFrames.isNotEmpty()
        }
        val revFlight = main { activeFlightsNow().first() }
        val (revH, handoffH) = revFrames.first()
        check(handoffH > 200f && abs(handoffH - goTo) > 1f) { "expected mid-flight handoff height, got $handoffH of $goTo" }
        check(abs(revH - handoffH) < 2f) { "mid-flight reversal jumped: handoffH=$handoffH revH=$revH" }
        savePng("flights-rev-mid", rawPixels())
        SystemClock.sleep(40)
        // Tap the flying card itself while still flying back to go again!
        val (fx, fy) = main {
            val f = activeFlightsNow().first()
            val rootLoc = IntArray(2).also(renderer.view::getLocationOnScreen)
            (rootLoc[0] + f.curLeft + f.curWidth / 2f).toInt() to (rootLoc[1] + f.curTop + f.curHeight / 2f).toInt()
        }
        down(fx, fy)
        SystemClock.sleep(20)
        up(fx, fy)
        until("re-go active") {
            val f = activeFlightsNow().firstOrNull()
            f != null && f !== revFlight && textView("Detailed schedule and notes") != null
        }
        // 7. Turn phone mid-flight: active flight cancels cleanly and settles in landscape.
        turn(true)
        until("landscape settled") { renderer.view.width > renderer.view.height && activeFlightsNow().isEmpty() }
        turn(false)
        until("portrait settled") { renderer.view.height > renderer.view.width && activeFlightsNow().isEmpty() }

        // 8. Script removes partner row below before back(): no flight!
        tapLabel("DropBack")
        shows("Computer Networks")
        same(0, main { activeFlightsNow().size }, "removed row must not fly")
        same(emptyList<String>(), drip.demo.DemoActivity.troubles.toList(), "flights edge troubles")
    },
)
