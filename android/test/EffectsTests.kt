package drip.test

import android.graphics.Bitmap
import android.graphics.Color
import android.os.Build
import android.view.View
import android.view.ViewGroup
import drip.renderer.BoxPart
import drip.renderer.Part
import drip.renderer.ScrollPart
import kotlin.math.abs

@Suppress("DEPRECATION")
private fun findTaggedBox(view: View, label: String): View? {
    val access = (view as? Part)?.access
    if (access != null) {
        val info = android.view.accessibility.AccessibilityNodeInfo.obtain()
        try {
            view.onInitializeAccessibilityNodeInfo(info)
            if (info.contentDescription?.toString() == label) return view
        } finally {
            info.recycle()
        }
    }
    if (view is ViewGroup) {
        for (i in 0 until view.childCount) findTaggedBox(view.getChildAt(i), label)?.let { return it }
    }
    return null
}

private fun boxRect(world: World, label: String): IntArray = world.main {
    val view = findTaggedBox(world.renderer.view, label) ?: throw Wrong("missing view $label")
    val where = IntArray(2).also(view::getLocationInWindow)
    intArrayOf(where[0], where[1], view.width, view.height)
}

private fun centerPixel(bitmap: Bitmap, rect: IntArray): Int =
    bitmap.getPixel(rect[0] + rect[2] / 2, rect[1] + rect[3] / 2)

/** Counts how many pixels along the horizontal midline are mid-grey (blurred across a black/white edge). */
private fun midGreyCount(bitmap: Bitmap, rect: IntArray): Int {
    val y = rect[1] + rect[3] / 2
    var count = 0
    for (x in rect[0] + 4 until rect[0] + rect[2] - 4) {
        val value = Color.red(bitmap.getPixel(x, y))
        if (value in 25..230) count++
    }
    return count
}

val effectTests: List<Pair<String, World.() -> Unit>> = listOf(
    "effects_demo: colour tables, blur, effect shader and scroll-tracked blur render cleanly" to {
        shows("Effects")
        until("all effect boxes laid out") {
            val tracked = findTaggedBox(renderer.view, "tracked_blur")
            val shader = findTaggedBox(renderer.view, "shader_box")
            tracked != null && tracked.width > 0 && shader != null && shader.width > 0
        }
        settle()

        // Plain box pays zero effect cost (no layer, no RenderEffect).
        val plainLayer = main {
            val view = findTaggedBox(renderer.view, "plain_box") as BoxPart
            view.layerType
        }
        same(View.LAYER_TYPE_NONE, plainLayer, "plain box layer")

        val before = pixels()
        shot("effects-before")

        // 1. Plain red box stays red.
        val plainPixel = centerPixel(before, boxRect(this, "plain_box"))
        check(Color.red(plainPixel) > 200 && Color.green(plainPixel) < 60 && Color.blue(plainPixel) < 60) {
            "plain_box should be red, got #${Integer.toHexString(plainPixel)}"
        }

        // 2. Greyscale box turns red into neutral grey (R ≈ G ≈ B).
        val greyPixel = centerPixel(before, boxRect(this, "grey_box"))
        check(abs(Color.red(greyPixel) - Color.green(greyPixel)) <= 4 && abs(Color.green(greyPixel) - Color.blue(greyPixel)) <= 4) {
            "grey_box should be greyscale, got #${Integer.toHexString(greyPixel)}"
        }
        check(Color.red(greyPixel) in 30..100) {
            "grey_box luminance out of range, got #${Integer.toHexString(greyPixel)}"
        }

        // 3. Tinted box turns blue into pure green.
        val tintPixel = centerPixel(before, boxRect(this, "tint_box"))
        check(Color.red(tintPixel) < 15 && Color.green(tintPixel) > 240 && Color.blue(tintPixel) < 15) {
            "tint_box should be green, got #${Integer.toHexString(tintPixel)}"
        }

        // 4. Brighter lifts #202020 by ~128 -> ~160.
        val brightPixel = centerPixel(before, boxRect(this, "bright_box"))
        check(Color.red(brightPixel) in 140..185 && Color.green(brightPixel) in 140..185) {
            "bright_box should be lifted, got #${Integer.toHexString(brightPixel)}"
        }

        // 5. Contrast(0) collapses to mid-grey (~128).
        val contrastPixel = centerPixel(before, boxRect(this, "contrast_box"))
        check(Color.red(contrastPixel) in 118..138 && Color.green(contrastPixel) in 118..138 && Color.blue(contrastPixel) in 118..138) {
            "contrast_box should be mid-grey, got #${Integer.toHexString(contrastPixel)}"
        }

        // 6. Saturated(0) turns green into neutral grey.
        val satPixel = centerPixel(before, boxRect(this, "sat_box"))
        check(abs(Color.red(satPixel) - Color.green(satPixel)) <= 4 && abs(Color.green(satPixel) - Color.blue(satPixel)) <= 4) {
            "sat_box should be greyscale, got #${Integer.toHexString(satPixel)}"
        }

        // 7. Static blur softens the black/white edge on API 31+; before API 31 blur is skipped while the box stays sharp.
        val blurRect = boxRect(this, "blur_box")
        val blurredMid = midGreyCount(before, blurRect)
        if (Build.VERSION.SDK_INT >= 31) {
            check(blurredMid >= 8) { "blur_box edge should be blurred (>= 8 grey pixels), got $blurredMid" }
        } else {
            check(blurredMid <= 4) { "blur_box should skip blur before Android 12, got $blurredMid grey pixels" }
            val leftHalf = before.getPixel(blurRect[0] + blurRect[2] / 4, blurRect[1] + blurRect[3] / 2)
            val rightHalf = before.getPixel(blurRect[0] + blurRect[2] * 3 / 4, blurRect[1] + blurRect[3] / 2)
            check(Color.red(leftHalf) < 25 && Color.red(rightHalf) > 230) {
                "blur_box halves should stay black/white, got #${Integer.toHexString(leftHalf)} and #${Integer.toHexString(rightHalf)}"
            }
        }

        // Sibling text outside blur_box has crisp dark ink pixels on white background on every Android.
        val textRect = boxRect(this, "sharp_sibling")
        var darkInk = 0
        var pureWhite = 0
        for (y in textRect[1] until textRect[1] + textRect[3]) {
            for (x in textRect[0] until textRect[0] + textRect[2]) {
                val p = before.getPixel(x, y)
                val lum = (Color.red(p) + Color.green(p) + Color.blue(p)) / 3
                if (lum < 60) darkInk++
                if (lum > 250) pureWhite++
            }
        }
        check(darkInk >= 20 && pureWhite >= 100) { "sibling text must stay crisp, dark=$darkInk white=$pureWhite" }

        // From Android 9 on, sibling box shadow appears below its bottom edge (unclipped).
        if (Build.VERSION.SDK_INT >= 28) {
            val shadowRect = boxRect(this, "shadow_sibling")
            var shadowPixels = 0
            val belowY = shadowRect[1] + shadowRect[3] + 3
            for (x in shadowRect[0] + 4 until shadowRect[0] + shadowRect[2] - 4) {
                if (Color.red(before.getPixel(x, belowY)) < 250) shadowPixels++
            }
            check(shadowPixels >= 4) { "sibling shadow below box must not be clipped, got $shadowPixels" }
        }

        // 8. On API 33+, effect shader inverts red to cyan, and chained [Colors(tinted red), Shader(invert)] yields cyan.
        //    Before API 33, .Shader is skipped while .Colors still tints blue to red.
        val shaderPixel = centerPixel(before, boxRect(this, "shader_box"))
        val chainPixel = centerPixel(before, boxRect(this, "chain_box"))
        if (Build.VERSION.SDK_INT >= 33) {
            check(Color.red(shaderPixel) < 15 && Color.green(shaderPixel) > 240 && Color.blue(shaderPixel) > 240) {
                "shader_box should invert red to cyan, got #${Integer.toHexString(shaderPixel)}"
            }
            check(Color.red(chainPixel) < 15 && Color.green(chainPixel) > 240 && Color.blue(chainPixel) > 240) {
                "chain_box should tint red then invert to cyan, got #${Integer.toHexString(chainPixel)}"
            }
        } else {
            check(Color.red(shaderPixel) > 200 && Color.green(shaderPixel) < 60 && Color.blue(shaderPixel) < 60) {
                "shader_box should stay red before Android 13, got #${Integer.toHexString(shaderPixel)}"
            }
            check(Color.red(chainPixel) > 200 && Color.green(chainPixel) < 60 && Color.blue(chainPixel) < 60) {
                "chain_box should still tint blue to red before Android 13, got #${Integer.toHexString(chainPixel)}"
            }
        }

        // 9. Scroll-tracked blur starts sharp (radius 0); on API 31+ it blurs after scrolling, before API 31 it stays sharp.
        val trackedRect = boxRect(this, "tracked_blur")
        val sharpMid = midGreyCount(before, trackedRect)
        check(sharpMid <= 4) { "tracked_blur should start sharp, got $sharpMid grey pixels" }

        val density = activity.resources.displayMetrics.density
        main {
            val scroller = renderer.view.parts().filterIsInstance<ScrollPart>().first()
            scroller.scrollTo(0, (120f * density).toInt())
        }
        settle()
        val after = pixels()
        shot("effects-scrolled")
        val scrolledMid = midGreyCount(after, trackedRect)
        if (Build.VERSION.SDK_INT >= 31) {
            check(scrolledMid >= 8) { "tracked_blur should blur after scrolling, got $scrolledMid grey pixels" }
        } else {
            check(scrolledMid <= 4) { "tracked_blur should stay sharp before Android 12, got $scrolledMid grey pixels" }
        }

        same(emptyList<String>(), drip.demo.DemoActivity.troubles.toList(), "troubles")
    },

    "effects wire: renderer refuses damaged change 38 and follow 8 blocks" to {
        show { make(1, Writer.BOX).put(0, 1, 0).place(1, 0, 0, 100, 100) }

        // Too many effects (> 8) refused.
        val tooMany = Writer.block().u8(38).i32(1).u8(9)
        check(mistake(tooMany.take()) != null) { "9 effects must be refused" }

        // Blur radius > 200 refused.
        val bigBlur = Writer.block().u8(38).i32(1).u8(1).u8(0).f32(201f)
        check(mistake(bigBlur.take()) != null) { "blur radius 201 must be refused" }

        // Negative blur radius refused.
        val negBlur = Writer.block().u8(38).i32(1).u8(1).u8(0).f32(-1f)
        check(mistake(negBlur.take()) != null) { "negative blur radius must be refused" }

        // Unknown effect kind 3 refused.
        val badKind = Writer.block().u8(38).i32(1).u8(1).u8(3)
        check(mistake(badKind.take()) != null) { "unknown effect kind 3 must be refused" }

        // Out-of-bounds paint index refused.
        val badPaint = Writer.block().u8(38).i32(1).u8(1).u8(2).u16(0)
        check(mistake(badPaint.take()) != null) { "missing shader paint index must be refused" }

        // Follow value 8 with effect index 8 (>= 8) refused.
        val badFollowIndex = Writer.block().u8(19).i32(1).u8(1).u8(8).u8(8).u8(0).i32(0).u8(0).u16(1).f32(0f).f32(0f)
        check(mistake(badFollowIndex.take()) != null) { "follow effect index 8 must be refused" }

        // Follow value 9 (unassigned) refused.
        val badFollowWhat = Writer.block().u8(19).i32(1).u8(1).u8(9).u8(0).i32(0).u8(0).u16(1).f32(0f).f32(0f)
        check(mistake(badFollowWhat.take()) != null) { "follow what 9 must be refused" }
    },
)
