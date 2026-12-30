package drip.test

import android.graphics.BitmapFactory
import android.graphics.Color
import android.view.View
import android.view.ViewGroup
import drip.renderer.ImagePart
import drip.renderer.TextPart
import java.io.File

private fun allShownTexts(view: View, target: MutableList<String>) {
    if (view is TextPart) view.lines?.words?.toString()?.let { target += it }
    if (view is ViewGroup) {
        for (i in 0 until view.childCount) allShownTexts(view.getChildAt(i), target)
    }
}

private fun latestCaptureFile(folder: File, exclude: Set<String> = emptySet()): File =
    folder.listFiles { it.name.startsWith("capture") && it.name.endsWith(".png") && it.path !in exclude }
        ?.maxByOrNull { it.lastModified() }
        ?: throw Wrong("no new capture PNG file found in ${folder.path}")

val captureTests: List<Pair<String, World.() -> Unit>> = listOf(
    "capture_demo: captures real PNG, excludes overlapping views, enforces privacy and secret rules, and handles concurrent captures" to {
        shows("Capture")
        settle()

        // 1. Capture marked ticket card -> PNG file on disk with real blue pixels, yellow seat, words and spots.
        press("Snap ticket")
        shows("snapped:Flight 42, 12A|spots=2")
        val folder = File(activity.cacheDir, "stills")
        val ticketFile = latestCaptureFile(folder)
        check(ticketFile.exists() && ticketFile.length() > 100) { "captured PNG file missing or empty at ${ticketFile.path}" }
        val decoded = BitmapFactory.decodeFile(ticketFile.path) ?: throw Wrong("failed to decode captured PNG at ${ticketFile.path}")
        try {
            check(decoded.width > 50 && decoded.height > 30) { "unexpected bitmap size ${decoded.width}x${decoded.height}" }
            val rightBlue = decoded.getPixel(decoded.width * 3 / 4, decoded.height / 2)
            check(Color.blue(rightBlue) > 150 && Color.red(rightBlue) < 80) {
                "ticket background should be blue, got #${Integer.toHexString(rightBlue)}"
            }
            var yellowPixels = 0
            for (y in 0 until decoded.height step 2) {
                for (x in 0 until decoded.width step 2) {
                    val pixel = decoded.getPixel(x, y)
                    if (Color.red(pixel) > 200 && Color.green(pixel) > 180 && Color.blue(pixel) < 50) {
                        yellowPixels++
                    }
                }
            }
            check(yellowPixels >= 50) { "ticket should include yellow seat box, got $yellowPixels pixels" }
        } finally {
            decoded.recycle()
        }
        // The captured Still's Image renders cleanly inside an `image(...)` part.
        until("captured preview image loaded") {
            renderer.view.parts().filterIsInstance<ImagePart>().any { it.contentDescription == "Captured ticket" && it.width > 0 }
        }
        shot("capture-ticket")

        // 2. Capture marked box covered by red private text, green secret field, and green box behind:
        //    only the marked box's blue pixels appear; zero red or green pixels from outside enter the PNG.
        val beforeCovered = folder.listFiles()?.map { it.path }?.toSet().orEmpty()
        press("Snap covered")
        shows("covered_ok:Safe")
        val coveredFile = latestCaptureFile(folder, beforeCovered)
        val coveredBitmap = BitmapFactory.decodeFile(coveredFile.path) ?: throw Wrong("failed to decode covered PNG")
        try {
            var bluePixels = 0
            var leakedRed = 0
            var leakedGreen = 0
            for (y in 0 until coveredBitmap.height step 2) {
                for (x in 0 until coveredBitmap.width step 2) {
                    val pixel = coveredBitmap.getPixel(x, y)
                    if (Color.alpha(pixel) < 10) continue
                    if (Color.blue(pixel) > 150 && Color.red(pixel) < 80 && Color.green(pixel) < 100) bluePixels++
                    if (Color.red(pixel) > 180 && Color.blue(pixel) < 80) leakedRed++
                    if (Color.green(pixel) > 150 && Color.blue(pixel) < 80) leakedGreen++
                }
            }
            check(bluePixels >= 200) { "covered box should have blue pixels, got $bluePixels" }
            check(leakedRed == 0) { "overlapping red private box leaked $leakedRed pixels into capture" }
            check(leakedGreen == 0) { "overlapping green secret field or behind box leaked $leakedGreen pixels into capture" }
        } finally {
            coveredBitmap.recycle()
        }

        // 3. Missing mark fails cleanly without echoing the mark.
        press("Snap missing")
        shows("missing:no part on the screen has that mark")

        // 4. Private text inside marked box is refused, including one with `exit: .Fade` removed in the same event.
        press("Snap private")
        shows("private:can't capture something that is private")
        press("Hide and snap")
        shows("exit_blocked:can't capture something that is private")

        // 5. Empty secret field is allowed, filled secret field is refused.
        press("Snap pin")
        shows("pin_allowed")
        press("Fill pin")
        settle()
        press("Snap pin")
        shows("pin_blocked:can't capture a secret field")

        // 6. Concurrent captures (`together`) both finish cleanly.
        press("Snap both")
        shows("both:Flight 42, 12A+VIP")

        // 7. Switching page right after starting capture ends cleanly without troubles.
        press("Snap and leave")
        press("Go second")
        shows("Second page")
        until("capture finished after page switch") {
            val shown = ArrayList<String>().also { allShownTexts(renderer.view, it) }
            shown.any { it.startsWith("left_ok:") || it.startsWith("left_err:") }
        }

        same(emptyList<String>(), drip.demo.DemoActivity.troubles.toList(), "troubles")
    },

    "capture wire: isolates view from overlapping siblings and immediate follow-up blocks, double-checks secrets and plugins, and refuses damaged change 39" to {
        show {
            // Node 10: green background behind node 11.
            make(10, Writer.BOX).put(0, 10, 0).place(10, 0, 0, 120, 64)
                .look(10, Skin(fill = Ink.of(0xFF00E040)))
            // Node 11: clean blue rounded marked box to capture.
            make(11, Writer.BOX).put(0, 11, 1).place(11, 0, 0, 120, 64)
                .look(11, Skin(fill = Ink.of(0xFF2040D0), corners = listOf(12f, 12f, 12f, 12f)))
            // Node 12: bright-red box overlapping ON TOP of node 11 with a private text, secret field, and native plugin view.
            make(12, Writer.BOX).put(0, 12, 2).place(12, 0, 0, 120, 64)
                .look(12, Skin(fill = Ink.of(0xFFE02020)))
            make(13, Writer.TEXT).put(12, 13, 0).place(13, 0, 0, 120, 20)
                .show(13, Words("PRIVATE", Font(16f, Ink.of(0xFFFFFF00))))
            make(14, Writer.INPUT).put(12, 14, 1).place(14, 0, 20, 120, 22)
                .input(14, run = 0, value = "secret123", hint = "PIN", font = Font(16f, Ink.of(0xFF000000)), hintInk = Ink.NONE, bits = 1)
            make(15, Writer.PHONE).put(12, 15, 2).place(15, 0, 42, 120, 22)
                .phone(15, "words", "plugin-overlay".encodeToByteArray())

            // Node 1: box containing a secret input (inside -> refused).
            make(1, Writer.BOX).put(0, 1, 3).place(1, 0, 80, 120, 48)
            make(2, Writer.INPUT).put(1, 2, 0).place(2, 0, 0, 120, 48)
            input(2, run = 0, value = "secret123", hint = "PIN", font = Font(16f, Ink.of(0xFF000000)), hintInk = Ink.NONE, bits = 1)

            // Node 3: box containing a native plugin view (inside -> refused).
            make(3, Writer.BOX).put(0, 3, 4).place(3, 0, 140, 120, 48)
            make(4, Writer.PHONE).put(3, 4, 0).place(4, 0, 0, 120, 48)
            phone(4, "words", "native".encodeToByteArray())
        }
        settle()
        events.clear()

        // 1. Capturing node 11 while covered by red box + private text + secret field + plugin view (and over green box 10):
        //    must succeed and contain ONLY node 11's blue pixels, zero red/green/yellow leakage.
        check(mistake(Writer.block().u8(39).i32(50).i32(11).take()) == null) { "capture for node 11 must be accepted" }
        until("overlap capture finished") { events.any { it.startsWith("captured 50 1 ") } }
        val overlapPath = events.first { it.startsWith("captured 50 1 ") }.removePrefix("captured 50 1 ")
        val overlapBitmap = BitmapFactory.decodeFile(overlapPath) ?: throw Wrong("failed to decode overlap PNG at $overlapPath")
        try {
            var bluePixels = 0
            var leakedOther = 0
            for (y in 0 until overlapBitmap.height) {
                for (x in 0 until overlapBitmap.width) {
                    val pixel = overlapBitmap.getPixel(x, y)
                    if (Color.alpha(pixel) < 10) continue
                    if (Color.blue(pixel) > 150 && Color.red(pixel) < 80 && Color.green(pixel) < 100) bluePixels++
                    else if (Color.red(pixel) > 120 || Color.green(pixel) > 120) leakedOther++
                }
            }
            check(bluePixels >= 1000) { "node 11 should be blue, got $bluePixels blue pixels" }
            check(leakedOther == 0) { "overlapping siblings (private text, secret field, plugin view, background) leaked $leakedOther pixels" }
        } finally {
            overlapBitmap.recycle()
        }

        // 2. Back-to-back blocks: Block 1 captures clean blue node 11, and Block 2 IMMEDIATELY mutates node 11
        //    to red and inserts a private text + filled secret input inside it before the main thread drains the queue.
        //    Because recording happens synchronously inside Block 1's show(changes), capture 51 must succeed with ONLY blue pixels.
        val block1 = Writer.block().u8(39).i32(51).i32(11).take()
        val block2 = Writer.block()
            .look(11, Skin(fill = Ink.of(0xFFFF0000)))
            .make(20, Writer.TEXT).put(11, 20, 0).place(20, 0, 0, 120, 32)
            .show(20, Words("PRIVATE AFTER", Font(16f, Ink.of(0xFFFFFF00))))
            .make(21, Writer.INPUT).put(11, 21, 1).place(21, 0, 32, 120, 32)
            .input(21, run = 0, value = "secret999", hint = "PIN", font = Font(16f, Ink.of(0xFF000000)), hintInk = Ink.NONE, bits = 1)
            .take()
        events.clear()
        onEngine {
            renderer.present(block1)
            renderer.present(block2)
        }
        until("back-to-back capture finished") { events.any { it.startsWith("captured 51 ") } }
        val raceEvent = events.first { it.startsWith("captured 51 ") }
        check(raceEvent.startsWith("captured 51 1 ")) { "Block 1 capture must not see Block 2's secret input, got: $raceEvent" }
        val racePath = raceEvent.removePrefix("captured 51 1 ")
        val raceBitmap = BitmapFactory.decodeFile(racePath) ?: throw Wrong("failed to decode race PNG at $racePath")
        try {
            var bluePixels = 0
            var leakedRed = 0
            for (y in 0 until raceBitmap.height) {
                for (x in 0 until raceBitmap.width) {
                    val pixel = raceBitmap.getPixel(x, y)
                    if (Color.alpha(pixel) < 10) continue
                    if (Color.blue(pixel) > 150 && Color.red(pixel) < 80) bluePixels++
                    if (Color.red(pixel) > 150 && Color.blue(pixel) < 80) leakedRed++
                }
            }
            check(bluePixels >= 1000) { "Block 1 capture should have blue pixels, got $bluePixels" }
            check(leakedRed == 0) { "Block 2 red fill / private text leaked $leakedRed pixels into Block 1 capture" }
        } finally {
            raceBitmap.recycle()
        }

        // 3. Exiting child inside a captured box is skipped by the renderer so no pixels of it appear.
        show {
            make(30, Writer.BOX).put(0, 30, 5).place(30, 0, 200, 120, 64)
                .look(30, Skin(fill = Ink.of(0xFF2040D0)))
            make(31, Writer.BOX).put(30, 31, 0).place(31, 0, 0, 120, 64)
                .look(31, Skin(fill = Ink.of(0xFFE02020)))
                .says(31, role = 0, state = 24)
        }
        events.clear()
        check(mistake(Writer.block().u8(39).i32(52).i32(30).take()) == null) { "capture with exiting child must be accepted" }
        until("exiting-child capture finished") { events.any { it.startsWith("captured 52 1 ") } }
        val exitPath = events.first { it.startsWith("captured 52 1 ") }.removePrefix("captured 52 1 ")
        val exitBitmap = BitmapFactory.decodeFile(exitPath) ?: throw Wrong("failed to decode exit PNG at $exitPath")
        try {
            var bluePixels = 0
            var leakedRed = 0
            for (y in 0 until exitBitmap.height) {
                for (x in 0 until exitBitmap.width) {
                    val pixel = exitBitmap.getPixel(x, y)
                    if (Color.alpha(pixel) < 10) continue
                    if (Color.blue(pixel) > 150 && Color.red(pixel) < 80) bluePixels++
                    if (Color.red(pixel) > 150 && Color.blue(pixel) < 80) leakedRed++
                }
            }
            check(bluePixels >= 1000) { "node 30 should be blue, got $bluePixels" }
            check(leakedRed == 0) { "exiting red child leaked $leakedRed pixels into capture" }
        } finally {
            exitBitmap.recycle()
        }

        // 4. Capturing boxes with non-idempotent colour tables (brighter +0.25 -> +64) applies each table
        //    exact-once at root, one level down, and two levels down, and a second capture never reads a stale cache.
        fun Writer.brighterEffect(node: Int, amount: Float) {
            u8(38).i32(node).u8(1).u8(1)
            for (value in floatArrayOf(
                1f, 0f, 0f, 0f, amount,
                0f, 1f, 0f, 0f, amount,
                0f, 0f, 1f, 0f, amount,
                0f, 0f, 0f, 1f, 0f,
            )) f32(value)
        }
        show {
            // Node 32: root with brighter(0.25) on #202020 (32 -> 96; doubled would be 160).
            make(32, Writer.BOX).put(0, 32, 6).place(32, 0, 280, 80, 48)
                .look(32, Skin(fill = Ink.of(0xFF202020)))
                .brighterEffect(32, 0.25f)
            // Node 33: plain root -> 1-level child 34 (#202020, brighter 0.25 -> 96)
            //                     -> 1-level plain mid 35 -> 2-level leaf 36 (#202020, brighter 0.25 -> 96)
            //                     -> 1-level brighter mid 37 -> 2-level brighter leaf 38 (#202020 -> 160)
            //                     -> 1-level brighter box 39 holding mutable child 40 (red -> blue).
            make(33, Writer.BOX).put(0, 33, 7).place(33, 0, 340, 240, 48)
                .look(33, Skin(fill = Ink.of(0xFF000000)))
            make(34, Writer.BOX).put(33, 34, 0).place(34, 0, 0, 60, 48)
                .look(34, Skin(fill = Ink.of(0xFF202020)))
                .brighterEffect(34, 0.25f)
            make(35, Writer.BOX).put(33, 35, 1).place(35, 60, 0, 60, 48)
            make(36, Writer.BOX).put(35, 36, 0).place(36, 0, 0, 60, 48)
                .look(36, Skin(fill = Ink.of(0xFF202020)))
                .brighterEffect(36, 0.25f)
            make(37, Writer.BOX).put(33, 37, 2).place(37, 120, 0, 60, 48)
                .brighterEffect(37, 0.25f)
            make(38, Writer.BOX).put(37, 38, 0).place(38, 0, 0, 60, 48)
                .look(38, Skin(fill = Ink.of(0xFF202020)))
                .brighterEffect(38, 0.25f)
            make(39, Writer.BOX).put(33, 39, 3).place(39, 180, 0, 60, 48)
                .brighterEffect(39, 0.25f)
            make(40, Writer.BOX).put(39, 40, 0).place(40, 0, 0, 60, 48)
                .look(40, Skin(fill = Ink.of(0xFFE02020)))
        }
        settle()
        events.clear()
        check(mistake(Writer.block().u8(39).i32(53).i32(32).take()) == null) { "capture for root brighter box must be accepted" }
        until("root brighter capture finished") { events.any { it.startsWith("captured 53 1 ") } }
        val rootBrightPath = events.first { it.startsWith("captured 53 1 ") }.removePrefix("captured 53 1 ")
        val rootBright = BitmapFactory.decodeFile(rootBrightPath) ?: throw Wrong("failed to decode root brighter PNG")
        try {
            val mid = rootBright.getPixel(rootBright.width / 2, rootBright.height / 2)
            check(Color.red(mid) in 86..106 && Color.green(mid) in 86..106 && Color.blue(mid) in 86..106) {
                "root brighter(0.25) on #202020 should be ~96 (applied once), got #${Integer.toHexString(mid)}"
            }
        } finally {
            rootBright.recycle()
        }

        events.clear()
        check(mistake(Writer.block().u8(39).i32(54).i32(33).take()) == null) { "capture for nested brighter boxes must be accepted" }
        until("nested brighter capture finished") { events.any { it.startsWith("captured 54 1 ") } }
        val nestedPath = events.first { it.startsWith("captured 54 1 ") }.removePrefix("captured 54 1 ")
        val nested = BitmapFactory.decodeFile(nestedPath) ?: throw Wrong("failed to decode nested brighter PNG")
        try {
            val y = nested.height / 2
            val oneDown = nested.getPixel(nested.width / 8, y)
            val twoDown = nested.getPixel(nested.width * 3 / 8, y)
            val bothBright = nested.getPixel(nested.width * 5 / 8, y)
            val firstMutable = nested.getPixel(nested.width * 7 / 8, y)
            check(Color.red(oneDown) in 86..106 && Color.green(oneDown) in 86..106) {
                "1-level child brighter(0.25) should be ~96 (not doubled), got #${Integer.toHexString(oneDown)}"
            }
            check(Color.red(twoDown) in 86..106 && Color.green(twoDown) in 86..106) {
                "2-level child brighter(0.25) should be ~96 (not doubled), got #${Integer.toHexString(twoDown)}"
            }
            check(Color.red(bothBright) in 148..172 && Color.green(bothBright) in 148..172) {
                "nested brighter(0.25)+brighter(0.25) should be ~160 (applied once each), got #${Integer.toHexString(bothBright)}"
            }
            check(Color.red(firstMutable) > 220 && Color.blue(firstMutable) < 120) {
                "first capture of mutable child should be red+bright, got #${Integer.toHexString(firstMutable)}"
            }
        } finally {
            nested.recycle()
        }

        // Replace red child 40 with blue and capture node 33 again: must show blue, never stale red from a cache.
        show { look(40, Skin(fill = Ink.of(0xFF2040D0))) }
        settle()
        events.clear()
        check(mistake(Writer.block().u8(39).i32(55).i32(33).take()) == null) { "second capture after change must be accepted" }
        until("second capture finished") { events.any { it.startsWith("captured 55 1 ") } }
        val updatedPath = events.first { it.startsWith("captured 55 1 ") }.removePrefix("captured 55 1 ")
        val updated = BitmapFactory.decodeFile(updatedPath) ?: throw Wrong("failed to decode updated PNG")
        try {
            val secondMutable = updated.getPixel(updated.width * 7 / 8, updated.height / 2)
            check(Color.blue(secondMutable) > 220 && Color.red(secondMutable) in 80..115) {
                "second capture must reflect changed blue child (no stale red cache), got #${Integer.toHexString(secondMutable)}"
            }
        } finally {
            updated.recycle()
        }

        // 4b. Outlined boxes with non-idempotent colour tables (brighter +0.25 -> +64) also apply each table
        //     exact-once, both as the captured root and nested inside a captured part, while keeping the clip.
        fun Writer.diamondOutline(node: Int, w: Float, h: Float): Writer = apply {
            u8(37).i32(node).f32(0f)
            i32(5)
                .u8(0).f32(w / 2f).f32(0f)
                .u8(1).f32(w).f32(h / 2f)
                .u8(1).f32(w / 2f).f32(h)
                .u8(1).f32(0f).f32(h / 2f)
                .u8(3)
            i32(0)
        }
        show {
            // Node 41: outlined root with brighter(0.25) on #202020 -> center ~96, corner transparent.
            make(41, Writer.BOX).put(0, 41, 8).place(41, 90, 280, 64, 64)
                .look(41, Skin(fill = Ink.of(0xFF202020)))
                .diamondOutline(41, 64f, 64f)
                .brighterEffect(41, 0.25f)
            // Node 42: plain root -> outlined child 43 (#202020, brighter 0.25 -> 96)
            //                     -> brighter parent 44 -> outlined child 45 (#202020, brighter 0.25 -> 160).
            make(42, Writer.BOX).put(0, 42, 9).place(42, 160, 280, 128, 64)
                .look(42, Skin(fill = Ink.of(0xFF000000)))
            make(43, Writer.BOX).put(42, 43, 0).place(43, 0, 0, 64, 64)
                .look(43, Skin(fill = Ink.of(0xFF202020)))
                .diamondOutline(43, 64f, 64f)
                .brighterEffect(43, 0.25f)
            make(44, Writer.BOX).put(42, 44, 1).place(44, 64, 0, 64, 64)
                .brighterEffect(44, 0.25f)
            make(45, Writer.BOX).put(44, 45, 0).place(45, 0, 0, 64, 64)
                .look(45, Skin(fill = Ink.of(0xFF202020)))
                .diamondOutline(45, 64f, 64f)
                .brighterEffect(45, 0.25f)
        }
        settle()
        events.clear()
        check(mistake(Writer.block().u8(39).i32(56).i32(41).take()) == null) { "capture for outlined root must be accepted" }
        until("outlined root capture finished") { events.any { it.startsWith("captured 56 1 ") } }
        val outlinedRootPath = events.first { it.startsWith("captured 56 1 ") }.removePrefix("captured 56 1 ")
        val outlinedRoot = BitmapFactory.decodeFile(outlinedRootPath) ?: throw Wrong("failed to decode outlined root PNG")
        try {
            same(0, Color.alpha(outlinedRoot.getPixel(3, 3)), "outlined root corner outside diamond must be transparent")
            val center = outlinedRoot.getPixel(outlinedRoot.width / 2, outlinedRoot.height / 2)
            check(Color.red(center) in 86..106 && Color.green(center) in 86..106 && Color.blue(center) in 86..106) {
                "outlined root brighter(0.25) on #202020 should be ~96 (applied once), got #${Integer.toHexString(center)}"
            }
        } finally {
            outlinedRoot.recycle()
        }

        events.clear()
        check(mistake(Writer.block().u8(39).i32(57).i32(42).take()) == null) { "capture for nested outlined boxes must be accepted" }
        until("nested outlined capture finished") { events.any { it.startsWith("captured 57 1 ") } }
        val outlinedNestedPath = events.first { it.startsWith("captured 57 1 ") }.removePrefix("captured 57 1 ")
        val outlinedNested = BitmapFactory.decodeFile(outlinedNestedPath) ?: throw Wrong("failed to decode nested outlined PNG")
        try {
            val y = outlinedNested.height / 2
            val oneDown = outlinedNested.getPixel(outlinedNested.width / 4, y)
            val twoDown = outlinedNested.getPixel(outlinedNested.width * 3 / 4, y)
            check(Color.red(oneDown) in 86..106 && Color.green(oneDown) in 86..106) {
                "nested outlined brighter(0.25) should be ~96 (applied once), got #${Integer.toHexString(oneDown)}"
            }
            check(Color.red(twoDown) in 148..172 && Color.green(twoDown) in 148..172) {
                "brighter parent + outlined brighter child should be ~160 (applied once each), got #${Integer.toHexString(twoDown)}"
            }
        } finally {
            outlinedNested.recycle()
        }

        // 5. Directly asking renderer to capture a box with a non-empty secret InputPart must reply ok=0.
        check(mistake(Writer.block().u8(39).i32(42).i32(1).take()) == null) { "valid change 39 for secret box must be accepted" }
        until("renderer refused secret input capture") {
            events.any { it.startsWith("captured 42 0 ") }
        }

        // 6. Directly asking renderer to capture a box with a PhonePart must reply ok=0.
        check(mistake(Writer.block().u8(39).i32(43).i32(3).take()) == null) { "valid change 39 for plugin box must be accepted" }
        until("renderer refused plugin view capture") {
            events.any { it.startsWith("captured 43 0 ") }
        }

        // 7. Damaged change 39 blocks refused: token 0, window node, missing node.
        check(mistake(Writer.block().u8(39).i32(0).i32(1).take()) != null) { "token 0 must be refused" }
        check(mistake(Writer.block().u8(39).i32(1).i32(0).take()) != null) { "window node must be refused" }
        check(mistake(Writer.block().u8(39).i32(1).i32(999).take()) != null) { "missing node must be refused" }
    },
)
