package drip.test

import android.content.ClipboardManager
import android.graphics.BitmapFactory
import android.graphics.Color
import android.view.accessibility.AccessibilityNodeInfo
import drip.renderer.BoxPart
import drip.renderer.InputPart
import drip.renderer.ScrollPart
import drip.renderer.SelectableTextPart
import java.io.File
import kotlin.math.abs

private fun newestCapture(folder: File, exclude: Set<String> = emptySet()): File =
    folder.listFiles { it.name.startsWith("capture") && it.name.endsWith(".png") && it.path !in exclude }
        ?.maxByOrNull { it.lastModified() }
        ?: throw Wrong("no new capture PNG file found in ${folder.path}")

internal val meetingTests: List<Pair<String, World.() -> Unit>> = listOf(
    "meetings: strokes and touch work beside selectable text and multiline input" to {
        shows("Meetings")
        press("Touch and strokes")
        shows("touch:0/0 strokes:0")
        settle()

        // 1. Tap selectable text inside touch box: both down and up fire once.
        val selectable = main { renderer.view.parts().filterIsInstance<SelectableTextPart>().single() }
        val (selX, selY) = main {
            val place = IntArray(2).also(selectable::getLocationOnScreen)
            place[0] + selectable.width / 2 to place[1] + selectable.height / 2
        }
        tap(selX, selY)
        shows("touch:1/1 strokes:0")

        // 2. Drag vertically starting on selectable text so outer scroll takes the finger: up still fires once.
        val scroll = main { renderer.view.parts().filterIsInstance<ScrollPart>().single() }
        down(selX, selY)
        move(selX, selY, selX, selY - (140 * unit()).toInt(), steps = 10, rest = true)
        up(selX, selY - (140 * unit()).toInt())
        shows("touch:2/2 strokes:0")
        check(main { scroll.scrollY } > 0) { "expected outer scroll to move" }
        main {
            scroll.goTo(0, 0, 0)
            scroll.settle()
        }
        settle()

        // 3. Draw on strokes box: stroke points arrive and outer scroll stays at 0.
        val pad = main { renderer.view.parts().filterIsInstance<BoxPart>().single { it.contentDescription == "stroke_pad" } }
        val (padX, padY) = main {
            val place = IntArray(2).also(pad::getLocationOnScreen)
            place[0] + pad.width / 4 to place[1] + pad.height / 2
        }
        down(padX, padY)
        move(padX, padY, padX + (80 * unit()).toInt(), padY - (50 * unit()).toInt(), steps = 8, rest = false)
        up(padX + (80 * unit()).toInt(), padY - (50 * unit()).toInt())
        until("stroke points delivered") {
            renderer.view.parts().any {
                val words = (it as? drip.renderer.TextPart)?.lines?.words?.toString() ?: ""
                words.startsWith("touch:2/2 strokes:") && words.substringAfter("strokes:").toInt() >= 4
            }
        }
        settle()
        same(0, main { scroll.scrollY }, "strokes should keep outer scroll from moving")

        // 4. Touching the multiline input does not add touch or stroke events.
        val input = main { renderer.view.parts().filterIsInstance<InputPart>().single() }
        val (inX, inY) = main {
            val place = IntArray(2).also(input::getLocationOnScreen)
            place[0] + input.width / 2 to place[1] + input.height / 2
        }
        val before = main {
            renderer.view.parts().filterIsInstance<drip.renderer.TextPart>().first().lines?.words?.toString()
        }
        tap(inX, inY)
        settle()
        same(before, main {
            renderer.view.parts().filterIsInstance<drip.renderer.TextPart>().first().lines?.words?.toString()
        }, "tapping multiline input should not trigger touch or strokes")
    },

    "meetings: slanted swipe on scrollable multiline input and selectable text chooses one direction" to {
        shows("Meetings")
        press("Slanted inputs")
        shows("page:0")
        settle()

        val input = main { renderer.view.parts().filterIsInstance<InputPart>().single() }
        val pager = main { renderer.view.parts().filterIsInstance<ScrollPart>().single { it.sideways } }
        main { input.scrollTo(0, 0) }
        settle()
        val inputInfo = main {
            "lines=${input.lineCount} h=${input.height} sy=${input.scrollY} up=${input.canScrollVertically(-1)} down=${input.canScrollVertically(1)}"
        }
        check(main { input.canScrollVertically(1) }) { "multiline input must be scrollable for this test ($inputInfo)" }

        val (inX, inY) = main {
            val place = IntArray(2).also(input::getLocationOnScreen)
            place[0] + input.width / 2 to place[1] + input.height / 2
        }
        // 1. Slanted vertical swipe on scrollable multiline input -> scrolls input, pager stays on page 0.
        val smallAcross = (30 * unit()).toInt()
        val bigDown = (120 * unit()).toInt()
        down(inX, inY)
        move(inX, inY, inX - smallAcross, inY - bigDown, steps = 12, rest = true)
        up(inX - smallAcross, inY - bigDown)
        settle()
        val scrolledInput = main { input.scrollY }
        check(scrolledInput > 0) { "slanted vertical swipe should scroll multiline input, got scrollY=$scrolledInput" }
        same(0, main { pager.scrollX }, "slanted vertical swipe on input must not move pager")
        shows("page:0")

        // 2. Slanted horizontal swipe on scrollable multiline input -> turns pager to page 1, input scrollY stays put.
        val bigAcross = (180 * unit()).toInt()
        val smallDown = (45 * unit()).toInt()
        down(inX, inY)
        move(inX, inY, inX - bigAcross, inY - smallDown, steps = 12, rest = false)
        up(inX - bigAcross, inY - smallDown)
        shows("page:1")
        settle()
        same(scrolledInput, main { input.scrollY }, "slanted horizontal swipe must not scroll multiline input")

        // 3. On page 1: slanted vertical swipe starting on selectable text scrolls inner scroll, keeps page 1.
        val selectable = main { renderer.view.parts().filterIsInstance<SelectableTextPart>().single() }
        val innerScroll = main { renderer.view.parts().filterIsInstance<ScrollPart>().single { !it.sideways } }
        val (selX, selY) = main {
            val place = IntArray(2).also(selectable::getLocationOnScreen)
            place[0] + selectable.width / 2 to place[1] + selectable.height / 2
        }
        down(selX, selY)
        move(selX, selY, selX + smallAcross, selY - bigDown, steps = 12, rest = true)
        up(selX + smallAcross, selY - bigDown)
        settle()
        val scrolledInner = main { innerScroll.scrollY }
        check(scrolledInner > 0) { "slanted vertical swipe on selectable text should scroll inner list" }
        shows("page:1")

        // 4. Slanted horizontal swipe starting on selectable text turns pager back to page 0, inner scroll stays put.
        val (selX2, selY2) = main {
            val place = IntArray(2).also(selectable::getLocationOnScreen)
            val viewPlace = IntArray(2).also(innerScroll::getLocationOnScreen)
            place[0] + selectable.width / 2 to maxOf(place[1] + selectable.height / 2, viewPlace[1] + (20 * unit()).toInt())
        }
        down(selX2, selY2)
        move(selX2, selY2, selX2 + bigAcross, selY2 - smallDown, steps = 12, rest = false)
        up(selX2 + bigAcross, selY2 - smallDown)
        shows("page:0")
        settle()
        check(abs(main { innerScroll.scrollY } - scrolledInner) <= 4) {
            "slanted horizontal swipe on selectable text must not move inner scroll"
        }
    },

    "meetings: cut_top with effects keeps clip and capture omits cut-off pixels, carry with private refuses capture" to {
        shows("Meetings")
        press("Cut and capture")
        shows("ready")
        settle()

        // 1. Box with both cut_top: 60 and effects: [.Blur(2)] keeps cut_top in clipBounds!
        val cutBox = main { renderer.view.parts().filterIsInstance<BoxPart>().single { it.contentDescription == "cut_effects_box" } }
        val (clipTop, clipBottom, boxHeight) = main {
            val bounds = cutBox.clipBounds ?: throw Wrong("expected clipBounds on box with cut_top and effects")
            Triple(bounds.top, bounds.bottom, cutBox.height)
        }
        check(abs(clipTop - boxHeight / 2) <= 4 && clipBottom == boxHeight) {
            "cut_top with effects should clip top half: got top=$clipTop bottom=$clipBottom height=$boxHeight"
        }

        // 2. Capturing the cut_top box itself omits the cut-off red top half (transparent) and keeps the blue bottom half.
        val folder = File(activity.cacheDir, "stills")
        val beforeCut = folder.listFiles()?.map { it.path }?.toSet().orEmpty()
        press("Snap cut")
        shows("cut_ok:")
        val cutFile = newestCapture(folder, beforeCut)
        val cutBitmap = BitmapFactory.decodeFile(cutFile.path) ?: throw Wrong("failed to decode cut capture")
        try {
            val topPixel = cutBitmap.getPixel(cutBitmap.width / 2, cutBitmap.height / 4)
            val bottomPixel = cutBitmap.getPixel(cutBitmap.width / 2, cutBitmap.height * 3 / 4)
            check(Color.alpha(topPixel) == 0) {
                "cut-off top half must not be in captured PNG, got #${Integer.toHexString(topPixel)}"
            }
            check(Color.blue(bottomPixel) > 150 && Color.red(bottomPixel) < 80) {
                "visible bottom half must be blue in captured PNG, got #${Integer.toHexString(bottomPixel)}"
            }
        } finally {
            cutBitmap.recycle()
        }

        // 3. Capturing a white parent whose child has cut_top: 60 shows white in the cut-off top half (never red) and blue below.
        val beforeParent = folder.listFiles()?.map { it.path }?.toSet().orEmpty()
        press("Snap parent")
        shows("parent_ok:")
        val parentFile = newestCapture(folder, beforeParent)
        val parentBitmap = BitmapFactory.decodeFile(parentFile.path) ?: throw Wrong("failed to decode parent capture")
        try {
            val topPixel = parentBitmap.getPixel(parentBitmap.width / 2, parentBitmap.height / 4)
            val bottomPixel = parentBitmap.getPixel(parentBitmap.width / 2, parentBitmap.height * 3 / 4)
            check(Color.red(topPixel) > 220 && Color.green(topPixel) > 220 && Color.blue(topPixel) > 220) {
                "cut-off child top half should show white parent background, got #${Integer.toHexString(topPixel)}"
            }
            check(Color.blue(bottomPixel) > 150 && Color.red(bottomPixel) < 80) {
                "visible child bottom half should be blue, got #${Integer.toHexString(bottomPixel)}"
            }
        } finally {
            parentBitmap.recycle()
        }

        // 4. Marked box with carry("public note") and private text refuses capture, while Copy carries only the public note.
        press("Snap private")
        shows("priv_err:can't capture something that is private")

        val carryBox = main { renderer.view.parts().filterIsInstance<BoxPart>().single { it.contentDescription == "carry_private_box" } }
        val copied = main {
            @Suppress("DEPRECATION")
            val info = AccessibilityNodeInfo.obtain()
            carryBox.onInitializeAccessibilityNodeInfo(info)
            val copyAction = info.actionList.firstOrNull { it.label?.toString() == "Copy" }
                ?: throw Wrong("expected Copy action on carry box")
            val ok = carryBox.performAccessibilityAction(copyAction.id, null)
            @Suppress("DEPRECATION")
            info.recycle()
            check(ok) { "Copy action should succeed" }
            val clipboard = activity.getSystemService(ClipboardManager::class.java)
            clipboard.primaryClip?.getItemAt(0)?.text?.toString()
        }
        same("public note", copied, "Copy action on carry box should copy only the public carry text")
    },
)
