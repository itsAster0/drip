package drip.test

import android.graphics.Bitmap
import android.os.Build
import android.os.SystemClock
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import drip.renderer.Part
import java.io.File
import kotlin.math.abs

private fun findByLabel(view: View, label: String): View? {
    val access = (view as? Part)?.access
    if (access != null) {
        @Suppress("DEPRECATION")
        val info = android.view.accessibility.AccessibilityNodeInfo.obtain()
        try {
            view.onInitializeAccessibilityNodeInfo(info)
            if (info.contentDescription?.toString() == label) return view
        } finally {
            @Suppress("DEPRECATION")
            info.recycle()
        }
    }
    if (view is ViewGroup) {
        for (i in 0 until view.childCount) findByLabel(view.getChildAt(i), label)?.let { return it }
    }
    return null
}

private fun allTexts(view: View, out: MutableList<String>) {
    if (view is drip.renderer.TextPart) {
        view.lines?.words?.toString()?.let { out += it }
    } else if (view is TextView) {
        view.text?.toString()?.let { out += it }
    }
    if (view is ViewGroup) {
        for (i in 0 until view.childCount) allTexts(view.getChildAt(i), out)
    }
}

private fun parseGrid(texts: List<String>, prefix: String): List<Triple<Int, Int, Int>> {
    val line = texts.firstOrNull { it.startsWith(prefix) }
        ?: throw Wrong("missing $prefix in texts")
    return line.removePrefix(prefix).split(";").map { entry ->
        val parts = entry.split(",")
        Triple(parts[0].toInt(), parts[1].toInt(), parts[2].toInt())
    }
}

private fun saveShot(world: World, name: String, bmp: Bitmap) {
    val base = world.runner.targetContext.getExternalFilesDir(null) ?: return
    val dir = File(base, "shots").apply { mkdirs() }
    File(dir, name).outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
}

private fun distinctColours(bmp: Bitmap, left: Int, top: Int, width: Int, height: Int): Int {
    val seen = HashSet<Int>()
    val stepX = maxOf(1, width / 16)
    val stepY = maxOf(1, height / 16)
    var y = top + stepY / 2
    while (y < top + height - 2) {
        var x = left + stepX / 2
        while (x < left + width - 2) {
            seen += bmp.getPixel(x, y)
            x += stepX
        }
        y += stepY
    }
    return seen.size
}

val shaderTests: List<Pair<String, World.() -> Unit>> = listOf(
    "demo: app without shaders loads no shader classes" to {
        check(main { renderer.screen.shaders == null }) { "plain demo should never allocate Shaders" }
        check(!drip.renderer.From33.shadersInitialized) { "plain demo should never initialize From33\$Shaders" }
    },

    "shader_verify: interpreter matches Android RuntimeShader at 400+ points" to {
        if (Build.VERSION.SDK_INT >= 33) {
            until("shader_verify ready") {
                val list = ArrayList<String>()
                allTexts(renderer.view, list)
                list.any { it.startsWith("G3:") }
            }
            val shaders = main { renderer.screen.shaders }
                ?: throw Wrong("expected Shaders on shader_verify")
            same(4, shaders.programCount, "program count")
            same(4, shaders.compiledCount, "compiled count")
            same(0, shaders.refusedCount, "refused count")

            val texts = main { ArrayList<String>().also { allTexts(renderer.view, it) } }
            val grids = (0..3).map { parseGrid(texts, "G$it:") }
            val bmp = pixels()

            // Tolerance: 2/255 per channel accounts for 32-bit/16-bit GPU float & half4 rounding vs 64-bit interpreter.
            val tolerance = 2
            var checkedPoints = 0

            fun verifyBox(label: String, expected: List<Triple<Int, Int, Int>>, offsetX: Int = 0, boxW: Int = -1, boxH: Int = -1, circleOnly: Boolean = false) {
                val (left, top, w, h) = main {
                    val v = findByLabel(renderer.view, label) ?: throw Wrong("missing view $label")
                    val pos = IntArray(2).also { v.getLocationInWindow(it) }
                    listOf(pos[0] + offsetX, pos[1], if (boxW > 0) boxW else v.width, if (boxH > 0) boxH else v.height)
                }
                for (j in 0 until 10) {
                    val py = top + ((j + 0.5) * h / 10.0).toInt()
                    for (i in 0 until 10) {
                        if (circleOnly) {
                            val dx = (i + 0.5) / 10.0 - 0.5
                            val dy = (j + 0.5) / 10.0 - 0.5
                            if (dx * dx + dy * dy > 0.16) continue
                        }
                        val px = left + ((i + 0.5) * w / 10.0).toInt()
                        val pixel = bmp.getPixel(px, py)
                        val r = (pixel ushr 16) and 0xFF
                        val g = (pixel ushr 8) and 0xFF
                        val b = pixel and 0xFF
                        val (er, eg, eb) = expected[j * 10 + i]
                        check(abs(r - er) <= tolerance && abs(g - eg) <= tolerance && abs(b - eb) <= tolerance) {
                            "$label ($i,$j) at ($px,$py) in ${w}x$h: got ($r,$g,$b), interpreter gave ($er,$eg,$eb)"
                        }
                        checkedPoints++
                    }
                }
            }

            // 3 well-defined boxes x 100 points = 300 points (gradients, math/loops, alpha blending).
            verifyBox("s0", grids[0])
            verifyBox("s1", grids[1])
            verifyBox("s2", grids[2])

            // Canvas rect (100 points) and canvas circle interior (~52 points) -> 450+ points compared to <= 2/255.
            val (cw, ch) = main {
                val v = findByLabel(renderer.view, "c0") ?: throw Wrong("missing canvas c0")
                v.width to v.height
            }
            val halfW = (ch) // 80 units square in 168x80 canvas
            verifyBox("c0", grids[0], offsetX = 0, boxW = halfW, boxH = ch)
            verifyBox("c0", grids[1], offsetX = cw - halfW, boxW = halfW, boxH = ch, circleOnly = true)
            check(checkedPoints >= 450) { "expected >= 450 checked points, got $checkedPoints" }

            // s3 (odd_numbers: 1/0, 0/0, 1e19*1e19, sqrt(-1), inverted clamp/smoothstep):
            // SkSL guards div-by-zero and sqrt(<0) to finite values instead of IEEE NaN/Inf, so verify it compiles,
            // renders opaque non-fallback pixels (fallback is #000000), and matches the green channel (inverted smoothstep).
            val (s3Left, s3Top, s3W, s3H) = main {
                val v = findByLabel(renderer.view, "s3") ?: throw Wrong("missing view s3")
                val pos = IntArray(2).also { v.getLocationInWindow(it) }
                listOf(pos[0], pos[1], v.width, v.height)
            }
            for (j in 0 until 10) {
                val py = s3Top + ((j + 0.5) * s3H / 10.0).toInt()
                for (i in 0 until 10) {
                    val px = s3Left + ((i + 0.5) * s3W / 10.0).toInt()
                    val pixel = bmp.getPixel(px, py)
                    check(pixel != 0xFF000000.toInt()) { "s3 ($i,$j) fell back to black" }
                    val g = (pixel ushr 8) and 0xFF
                    val (_, eg, _) = grids[3][j * 10 + i]
                    check(abs(g - eg) <= tolerance) {
                        "s3 ($i,$j) green channel mismatch: got $g, expected $eg"
                    }
                }
            }
        } else {
            until("shader_verify fallback ready") {
                val list = ArrayList<String>()
                allTexts(renderer.view, list)
                list.any { it.startsWith("G3:") }
            }
            val shaders = main { renderer.screen.shaders }
                ?: throw Wrong("expected Shaders on shader_verify")
            same(4, shaders.programCount, "program count")
            same(0, shaders.compiledCount, "no RuntimeShader compiled before Android 13")
            val bmp = pixels()
            for (label in listOf("s0", "s1", "s2", "s3")) {
                val (left, top, w, h) = main {
                    val v = findByLabel(renderer.view, label) ?: throw Wrong("missing view $label")
                    val pos = IntArray(2).also { v.getLocationInWindow(it) }
                    listOf(pos[0], pos[1], v.width, v.height)
                }
                same(0xFF000000.toInt(), bmp.getPixel(left + w / 2, top + h / 2), "$label fallback colour")
            }
            val (cLeft, cTop, cH) = main {
                val v = findByLabel(renderer.view, "c0") ?: throw Wrong("missing canvas c0")
                val pos = IntArray(2).also { v.getLocationInWindow(it) }
                listOf(pos[0], pos[1], v.height)
            }
            same(0xFF000000.toInt(), bmp.getPixel(cLeft + cH / 2, cTop + cH / 2), "c0 rect fallback colour")
        }
    },

    "shader_verify, mirrored: RTL mirrors shader coordinates" to {
        if (Build.VERSION.SDK_INT >= 33) {
            until("shader_verify rtl ready") {
                val list = ArrayList<String>()
                allTexts(renderer.view, list)
                list.any { it.startsWith("G0:") }
            }
            val texts = main { ArrayList<String>().also { allTexts(renderer.view, it) } }
            val expected = parseGrid(texts, "G0:")
            val bmp = pixels()
            val (left, top, w, h) = main {
                val v = findByLabel(renderer.view, "s0") ?: throw Wrong("missing s0")
                val pos = IntArray(2).also { v.getLocationInWindow(it) }
                listOf(pos[0], pos[1], v.width, v.height)
            }
            // In RTL, logical u=0 is at the right edge and u=1 at the left edge.
            for (j in 0 until 10) {
                val py = top + ((j + 0.5) * h / 10.0).toInt()
                for (i in 0 until 10) {
                    val px = left + ((9 - i + 0.5) * w / 10.0).toInt()
                    val pixel = bmp.getPixel(px, py)
                    val r = (pixel ushr 16) and 0xFF
                    val g = (pixel ushr 8) and 0xFF
                    val b = pixel and 0xFF
                    val (er, eg, eb) = expected[j * 10 + i]
                    check(abs(r - er) <= 2 && abs(g - eg) <= 2 && abs(b - eb) <= 2) {
                        "RTL s0 ($i,$j): got ($r,$g,$b), expected ($er,$eg,$eb)"
                    }
                }
            }
        } else {
            until("shader_verify rtl fallback ready") {
                val list = ArrayList<String>()
                allTexts(renderer.view, list)
                list.any { it.startsWith("G0:") }
            }
            val bmp = pixels()
            val (left, top, w, h) = main {
                val v = findByLabel(renderer.view, "s0") ?: throw Wrong("missing s0")
                val pos = IntArray(2).also { v.getLocationInWindow(it) }
                listOf(pos[0], pos[1], v.width, v.height)
            }
            same(0xFF000000.toInt(), bmp.getPixel(left + w / 2, top + h / 2), "RTL s0 fallback colour")
        }
    },

    "shader_fuzz: Android accepts 100 random translated functions" to {
        if (Build.VERSION.SDK_INT >= 33) {
            until("fuzz screen") {
                val list = ArrayList<String>()
                allTexts(renderer.view, list)
                list.any { "Fuzz 100 shaders" in it }
            }
            val shaders = main { renderer.screen.shaders }
                ?: throw Wrong("expected Shaders on shader_fuzz")
            same(100, shaders.programCount, "fuzz program count")
            same(100, shaders.compiledCount, "fuzz compiled count")
            same(0, shaders.refusedCount, "fuzz refused count")
            val bmp = pixels()
            check(bmp.width > 0 && bmp.height > 0) { "rendered fuzz screen" }
        } else {
            until("fuzz fallback screen") {
                val list = ArrayList<String>()
                allTexts(renderer.view, list)
                list.any { "Fuzz 100 shaders" in it }
            }
            val shaders = main { renderer.screen.shaders }
                ?: throw Wrong("expected Shaders on shader_fuzz")
            same(100, shaders.programCount, "fuzz program count")
            same(0, shaders.compiledCount, "no fuzz shader compiled before Android 13")
            val bmp = pixels()
            check(bmp.width > 0 && bmp.height > 0) { "rendered fuzz fallback screen" }
        }
    },

    "shaders: demo renders shimmer, backdrop and glowing ring in light mode" to {
        until("shaders demo") {
            val list = ArrayList<String>()
            allTexts(renderer.view, list)
            list.any { it == "Shaders" }
        }
        SystemClock.sleep(250)
        val bmp = pixels()
        saveShot(this, "shaders-light.png", bmp)
        if (Build.VERSION.SDK_INT >= 33) {
            val shaders = main { renderer.screen.shaders } ?: throw Wrong("missing Shaders")
            same(3, shaders.programCount, "demo shader count")
            same(3, shaders.compiledCount, "demo compiled count")
            same(0, shaders.refusedCount, "demo refused count")
            check(distinctColours(bmp, 0, 120, bmp.width, bmp.height - 240) > 20) {
                "expected rich shaded pixels in light demo"
            }
        } else {
            val shaders = main { renderer.screen.shaders } ?: throw Wrong("missing Shaders")
            same(3, shaders.programCount, "demo shader count")
            same(0, shaders.compiledCount, "demo compiled count before Android 13")
            val p = bmp.getPixel(12, bmp.height / 2)
            val luma = ((p ushr 16) and 0xFF) * 299 + ((p ushr 8) and 0xFF) * 587 + (p and 0xFF) * 114
            check(luma > 220_000) { "expected light fallback backdrop (#F4F6FB), got luma=$luma pixel=${p.toUInt().toString(16)}" }
        }
    },

    "shaders, dark: demo renders shimmer, backdrop and glowing ring in dark mode" to {
        until("shaders dark demo") {
            val list = ArrayList<String>()
            allTexts(renderer.view, list)
            list.any { it == "Shaders" }
        }
        SystemClock.sleep(250)
        val bmp = pixels()
        saveShot(this, "shaders-dark.png", bmp)
        if (Build.VERSION.SDK_INT >= 33) {
            val shaders = main { renderer.screen.shaders } ?: throw Wrong("missing Shaders")
            same(3, shaders.compiledCount, "dark demo compiled count")
            // Check top-left backdrop is dark in dark mode.
            val p = bmp.getPixel(bmp.width / 2, bmp.height - 80)
            val luma = ((p ushr 16) and 0xFF) * 299 + ((p ushr 8) and 0xFF) * 587 + (p and 0xFF) * 114
            check(luma < 100_000) { "expected dark backdrop in dark mode, got luma=$luma pixel=${p.toUInt().toString(16)}" }
            check(distinctColours(bmp, 0, 120, bmp.width, bmp.height - 240) > 20) {
                "expected rich shaded pixels in dark demo"
            }
        } else {
            val shaders = main { renderer.screen.shaders } ?: throw Wrong("missing Shaders")
            same(0, shaders.compiledCount, "dark demo compiled count before Android 13")
            val p = bmp.getPixel(12, bmp.height / 2)
            val luma = ((p ushr 16) and 0xFF) * 299 + ((p ushr 8) and 0xFF) * 587 + (p and 0xFF) * 114
            check(luma < 50_000) { "expected dark fallback backdrop (#0D111A), got luma=$luma pixel=${p.toUInt().toString(16)}" }
        }
    },

    "shaders, mirrored: demo renders shimmer, backdrop and glowing ring in RTL" to {
        until("shaders rtl ready") {
            val list = ArrayList<String>()
            allTexts(renderer.view, list)
            list.any { it == "Shaders" }
        }
        SystemClock.sleep(250)
        val bmp = pixels()
        saveShot(this, "shaders-rtl.png", bmp)
        if (Build.VERSION.SDK_INT >= 33) {
            val shaders = main { renderer.screen.shaders } ?: throw Wrong("missing Shaders")
            same(3, shaders.compiledCount, "rtl demo compiled count")
            check(distinctColours(bmp, 0, 120, bmp.width, bmp.height - 240) > 20) {
                "expected rich shaded pixels in rtl demo"
            }
        } else {
            val shaders = main { renderer.screen.shaders } ?: throw Wrong("missing Shaders")
            same(0, shaders.compiledCount, "rtl demo compiled count before Android 13")
            val p = bmp.getPixel(12, bmp.height / 2)
            val luma = ((p ushr 16) and 0xFF) * 299 + ((p ushr 8) and 0xFF) * 587 + (p and 0xFF) * 114
            check(luma > 220_000) { "expected light fallback backdrop in RTL, got luma=$luma pixel=${p.toUInt().toString(16)}" }
        }
    },

    "shader off-screen stops ticking and one-shot invalidates when done" to {
        val agsl = """
            uniform float2 _sz;
            uniform float2 _org;
            uniform float _unit;
            uniform float _rtl;
            uniform float _u0;
            half4 main(float2 _p) {
              return half4(half(clamp(_u0, 0.0, 1.0)), 0.0, 0.0, 1.0);
            }
        """.trimIndent()
        if (Build.VERSION.SDK_INT >= 33) {
            // Repeating shader inside a tall ScrollPart: stops Choreographer when scrolled off-screen, resumes on-screen.
            show {
                shaders(true, agsl)
                paints(1)
                shaderFill(0, Ink.of(0xFF0000FF), 1)
                uniformTrack(0, 1, listOf(0f to 0f, 600f to 1f), again = true)
                make(1, Writer.SCROLL).put(0, 1, 0).place(1, 0, 0, 400, 400).scroll(1, false, 400, 3000)
                make(2, Writer.BOX).put(1, 2, 0).place(2, 0, 0, 400, 200)
                    .look(2, Skin(fill = Ink.shader(0)))
            }
            until("repeating shader active while visible") { renderer.screen.movers.active }
            show { scrollTo(1, 0, 2000, false) }
            until("off-screen shader stops frame callbacks") { !renderer.screen.movers.active }
            show { scrollTo(1, 0, 0, false) }
            until("shader resumes ticking when scrolled back on-screen") { renderer.screen.movers.active }

            // One-shot shader (0 -> 1 over 180ms): starts visible, scrolls off-screen before finishing,
            // finishes while off-screen, then scrolls back into view and must show final red (0xFFFF0000).
            show {
                paints(1)
                shaderFill(0, Ink.of(0xFF0000FF), 1)
                uniformTrack(0, 2, listOf(0f to 0f, 180f to 1f), again = false)
                look(2, Skin(fill = Ink.shader(0)))
            }
            SystemClock.sleep(30)
            show { scrollTo(1, 0, 2000, false) }
            SystemClock.sleep(280)
            show { scrollTo(1, 0, 0, false) }
            SystemClock.sleep(50)
            same(0xFFFF0000.toInt(), pixel(150, 100), "one-shot shader draws final state after finishing off-screen")
        } else {
            show {
                shaders(true, agsl)
                paints(1)
                shaderFill(0, Ink.of(0xFF0000FF), 1)
                uniformTrack(0, 1, listOf(0f to 0f, 600f to 1f), again = true)
                make(1, Writer.BOX).put(0, 1, 0).place(1, 0, 0, 400, 200)
                    .look(1, Skin(fill = Ink.shader(0)))
            }
            same(0xFF0000FF.toInt(), pixel(150, 100), "shader draws fallback blue before Android 13")
            same(false, main { renderer.screen.movers.active }, "fallback shader does not run frame callbacks")
        }
    },

    "shader refuses bad AGSL, falls back to else colour and logs once" to {
        shell("logcat -c")
        val fallback = 0xFF22AA55L
        show {
            shaders(true, "this is not valid AGSL!!!")
            paints(1)
            shaderFill(0, Ink.of(fallback), 0)
            make(1, Writer.BOX).put(0, 1, 0).place(1, 0, 0, 300, 300)
                .look(1, Skin(fill = Ink.shader(0)))
        }
        same(fallback.toInt(), pixel(150, 150), "fallback colour drawn on refused shader")
        // Sending the same bad AGSL again hits the cache and must not log a second line.
        show {
            shaders(true, "this is not valid AGSL!!!")
            paints(1)
            shaderFill(0, Ink.of(fallback), 0)
        }
        if (Build.VERSION.SDK_INT >= 33) {
            val logs = shell("logcat -d -s drip:W")
            val count = logs.lines().count { "refused by Android" in it }
            same(1, count, "refused shader warning logged once (logs: $logs)")
        }
    },

    "shader respects Remove animations and stops when hidden" to {
        val agsl = """
            uniform float2 _sz;
            uniform float2 _org;
            uniform float _unit;
            uniform float _rtl;
            uniform float _u0;
            half4 main(float2 _p) {
              return half4(half(clamp(_u0, 0.0, 1.0)), 0.0, 0.0, 1.0);
            }
        """.trimIndent()
        if (Build.VERSION.SDK_INT >= 33) {
            show {
                shaders(true, agsl)
                paints(1)
                shaderFill(0, Ink.of(0xFF0000FF), 1)
                uniformTrack(0, 1, listOf(0f to 0f, 600f to 1f), again = true)
                make(1, Writer.BOX).put(0, 1, 0).place(1, 0, 0, 300, 300)
                    .look(1, Skin(fill = Ink.shader(0)))
            }
            val first = pixel(150, 150)
            SystemClock.sleep(160)
            val second = pixel(150, 150)
            check(first != second) { "time-tracked shader should animate while visible" }

            // Hiding window stops movers.
            main { renderer.screen.movers.seen = false }
            SystemClock.sleep(60)
            val hiddenA = pixel(150, 150)
            SystemClock.sleep(160)
            val hiddenB = pixel(150, 150)
            same(hiddenA, hiddenB, "hidden shader stops moving")
            main { renderer.screen.movers.seen = true }

            // "Remove animations" holds repeating track at its first point (0.0 -> black) and stops ticking.
            val prevScale = shell("settings get global animator_duration_scale")
                .takeIf { it.isNotEmpty() && it != "null" } ?: "1"
            try {
                runner.uiAutomation.executeShellCommand("settings put global animator_duration_scale 0").close()
                until("animators disabled") { !android.animation.ValueAnimator.areAnimatorsEnabled() }
                show {
                    paints(1)
                    shaderFill(0, Ink.of(0xFF0000FF), 1)
                    uniformTrack(0, 2, listOf(0f to 0f, 600f to 1f), again = true)
                }
                val stillA = pixel(150, 150)
                SystemClock.sleep(150)
                val stillB = pixel(150, 150)
                same(0xFF000000.toInt(), stillA, "repeating shader holds at first point when animations removed")
                same(stillA, stillB, "shader does not tick when animations removed")
            } finally {
                runner.uiAutomation.executeShellCommand("settings put global animator_duration_scale $prevScale").close()
                until("animators restored") { prevScale == "0" || android.animation.ValueAnimator.areAnimatorsEnabled() }
            }
        } else {
            show {
                shaders(true, agsl)
                paints(1)
                shaderFill(0, Ink.of(0xFF0000FF), 1)
                uniformTrack(0, 1, listOf(0f to 0f, 600f to 1f), again = true)
                make(1, Writer.BOX).put(0, 1, 0).place(1, 0, 0, 300, 300)
                    .look(1, Skin(fill = Ink.shader(0)))
            }
            same(0xFF0000FF.toInt(), pixel(150, 150), "fallback colour drawn before Android 13")
            same(false, main { renderer.screen.movers.active }, "no frame callbacks before Android 13")
        }
    },

    "shader wire errors are rejected cleanly" to {
        val valid = "uniform float2 _sz; uniform float2 _org; uniform float _unit; uniform float _rtl; half4 main(float2 _p){return half4(1);}"
        show {
            shaders(true, valid)
            paints(1)
            shaderFill(0, Ink.of(0xFF112233), 0)
            make(1, Writer.BOX).put(0, 1, 0).place(1, 0, 0, 100, 100)
        }
        // Out-of-range program index.
        val badProg = Writer.block().paints(1).shaderFill(5, Ink.of(0xFF112233), 0).take()
        check(mistake(badProg) != null) { "should reject out-of-range shader program" }

        // Out-of-range paint index in look.
        val badPaint = Writer.block().look(1, Skin(fill = Ink.shader(9))).take()
        check(mistake(badPaint) != null) { "should reject out-of-range paint index" }

        // Nested shader colour (kind 3) in fallback.
        val badFallback = Writer.block().paints(1).shaderFill(0, Ink.shader(0), 0).take()
        check(mistake(badFallback) != null) { "should reject shader as fallback colour" }

        // Track referencing a box as a scroll (along = 3 = SCROLLED).
        val badTrack = Writer.block().paints(1).shaderFill(0, Ink.of(0xFF112233), 1)
            .uniformTrack(3, 1, listOf(0f to 0f, 10f to 1f)).take()
        check(mistake(badTrack) != null) { "should reject non-scroll node in scroll shader track" }
    },
)
