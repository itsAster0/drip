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

val captureTests: List<Pair<String, World.() -> Unit>> = listOf(
    "capture_demo: captures real PNG, enforces privacy and secret rules, and handles concurrent captures" to {
        shows("Capture")
        settle()

        // 1. Capture marked ticket card -> PNG file on disk with real blue pixels, words and spots.
        press("Snap ticket")
        shows("snapped:Flight 42, 12A|spots=2")
        val folder = File(activity.cacheDir, "stills")
        val file = folder.listFiles { it.name.startsWith("capture") && it.name.endsWith(".png") }
            ?.maxByOrNull { it.lastModified() }
            ?: throw Wrong("no capture PNG file found in ${folder.path}")
        check(file.exists() && file.length() > 100) { "captured PNG file missing or empty at ${file.path}" }
        val decoded = BitmapFactory.decodeFile(file.path) ?: throw Wrong("failed to decode captured PNG at ${file.path}")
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

        // 2. Missing mark fails cleanly.
        press("Snap missing")
        shows("missing:no part on the screen has mark")

        // 3. Private text inside marked box is refused.
        press("Snap private")
        shows("private:can't capture something that is private")

        // 4. Empty secret field is allowed, filled secret field is refused.
        press("Snap pin")
        shows("pin_allowed")
        press("Fill pin")
        settle()
        press("Snap pin")
        shows("pin_blocked:can't capture a secret field")

        // 5. Concurrent captures (`together`) both finish cleanly.
        press("Snap both")
        shows("both:Flight 42, 12A+VIP")

        // 6. Switching page right after starting capture ends cleanly without troubles.
        press("Snap and leave")
        press("Go second")
        shows("Second page")
        until("capture finished after page switch") {
            val shown = ArrayList<String>().also { allShownTexts(renderer.view, it) }
            shown.any { it.startsWith("left_ok:") || it.startsWith("left_err:") }
        }

        same(emptyList<String>(), drip.demo.DemoActivity.troubles.toList(), "troubles")
    },

    "capture wire: renderer double-checks secret fields and plugin views and refuses damaged change 39" to {
        show {
            make(1, Writer.BOX).put(0, 1, 0).place(1, 0, 0, 120, 48)
            make(2, Writer.INPUT).put(1, 2, 0).place(2, 0, 0, 120, 48)
            input(2, run = 0, value = "secret123", hint = "PIN", font = Font(16f, Ink.of(0xFF000000)), hintInk = Ink.NONE, bits = 1)
            make(3, Writer.BOX).put(0, 3, 1).place(3, 0, 60, 120, 48)
            make(4, Writer.PHONE).put(3, 4, 0).place(4, 0, 0, 120, 48)
            phone(4, "words", "native".encodeToByteArray())
        }
        settle()
        events.clear()

        // Directly asking renderer to capture a box with a non-empty secret InputPart must reply ok=0.
        check(mistake(Writer.block().u8(39).i32(42).i32(1).take()) == null) { "valid change 39 for secret box must be accepted" }
        until("renderer refused secret input capture") {
            events.any { it.startsWith("captured 42 0 ") }
        }

        // Directly asking renderer to capture a box with a PhonePart must reply ok=0.
        check(mistake(Writer.block().u8(39).i32(43).i32(3).take()) == null) { "valid change 39 for plugin box must be accepted" }
        until("renderer refused plugin view capture") {
            events.any { it.startsWith("captured 43 0 ") }
        }

        // Damaged change 39 blocks refused: token 0, window node, missing node.
        check(mistake(Writer.block().u8(39).i32(0).i32(1).take()) != null) { "token 0 must be refused" }
        check(mistake(Writer.block().u8(39).i32(1).i32(0).take()) != null) { "window node must be refused" }
        check(mistake(Writer.block().u8(39).i32(1).i32(999).take()) != null) { "missing node must be refused" }
    },
)
