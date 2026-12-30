package drip.test

import android.content.ClipboardManager
import android.graphics.BitmapFactory
import android.graphics.Color
import android.os.Build
import android.os.SystemClock
import android.view.KeyEvent
import android.view.WindowInsets
import android.view.WindowInsetsAnimation
import android.view.accessibility.AccessibilityNodeInfo
import drip.renderer.BoxPart
import drip.renderer.InputPart
import drip.renderer.ScrollPart
import drip.renderer.SelectableTextPart
import drip.renderer.TextPart
import java.io.File
import java.util.concurrent.atomic.AtomicInteger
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

    "meetings: clipped with cut_top keeps both clips for eye, finger, effects and capture" to {
        shows("Meetings")
        press("Clip cut capture")
        shows("ready taps:0")
        settle()

        val clipCutBox = main {
            renderer.view.parts().filterIsInstance<BoxPart>().single { it.contentDescription == "clip_cut_box" }
        }
        val clipBlurBox = main {
            renderer.view.parts().filterIsInstance<BoxPart>().single { it.contentDescription == "clip_cut_effects_box" }
        }
        val expectedTop = (40 * unit()).toInt()
        for ((name, box) in listOf("clip_cut_box" to clipCutBox, "clip_cut_effects_box" to clipBlurBox)) {
            val (clipTop, clipBottom, boxHeight) = main {
                val bounds = box.clipBounds ?: throw Wrong("expected clipBounds on $name")
                Triple(bounds.top, bounds.bottom, box.height)
            }
            check(abs(clipTop - expectedTop) <= 4 && clipBottom == boxHeight) {
                "$name should keep cut_top in clipBounds: top=$clipTop expected=$expectedTop bottom=$clipBottom height=$boxHeight"
            }
        }

        // Touches outside clipped path (bottom-left) or inside cut_top (top-right) are ignored; bottom-right taps.
        val (leftX, topY, boxWidth, boxHeight) = main {
            val place = IntArray(2).also(clipCutBox::getLocationOnScreen)
            listOf(place[0], place[1], clipCutBox.width, clipCutBox.height)
        }
        tap(leftX + boxWidth * 3 / 4, topY + expectedTop / 2)
        settle()
        shows("ready taps:0")
        tap(leftX + boxWidth / 4, topY + expectedTop + (boxHeight - expectedTop) / 2)
        settle()
        shows("ready taps:0")
        tap(leftX + boxWidth * 3 / 4, topY + expectedTop + (boxHeight - expectedTop) / 2)
        shows("ready taps:1")

        // Captures omit both cut_top and clipped-off regions for plain and effects boxes.
        val folder = File(activity.cacheDir, "stills")
        for ((button, prefix) in listOf("Snap clip cut" to "clip_cut_ok:", "Snap clip blur" to "clip_blur_ok:")) {
            val before = folder.listFiles()?.map { it.path }?.toSet().orEmpty()
            press(button)
            shows(prefix)
            val file = newestCapture(folder, before)
            val bitmap = BitmapFactory.decodeFile(file.path) ?: throw Wrong("failed to decode $button capture")
            try {
                val topRight = bitmap.getPixel(bitmap.width * 3 / 4, bitmap.height / 6)
                val bottomLeft = bitmap.getPixel(bitmap.width / 4, bitmap.height * 2 / 3)
                val bottomRight = bitmap.getPixel(bitmap.width * 3 / 4, bitmap.height * 2 / 3)
                check(Color.alpha(topRight) == 0) {
                    "$button: cut_top region must be transparent, got #${Integer.toHexString(topRight)}"
                }
                check(Color.alpha(bottomLeft) == 0) {
                    "$button: clipped-off left half must be transparent, got #${Integer.toHexString(bottomLeft)}"
                }
                check(Color.alpha(bottomRight) == 255 && Color.blue(bottomRight) > 150 && Color.red(bottomRight) < 80) {
                    "$button: visible bottom-right quadrant must be blue, got #${Integer.toHexString(bottomRight)}"
                }
            } finally {
                bitmap.recycle()
            }
        }
    },

    "meetings: sized inside pager with scroll reports size, drives track and rebuilds on resize" to {
        shows("Meetings")
        press("Sized pager")
        shows("sized_page:0")
        fun labelHere(prefix: String): String? =
            renderer.view.parts().filterIsInstance<TextPart>()
                .mapNotNull { it.lines?.words?.toString() }
                .firstOrNull { it.startsWith(prefix) }
        until("first sized page") { labelHere("First:") != null }
        val firstSize = main { labelHere("First:")!! }
        val initialWidth = firstSize.substringAfter("First:").substringBefore("x").toInt()
        check(initialWidth > 260) { "expected wide initial pager width, got $firstSize" }

        val dot = main { renderer.view.parts().filterIsInstance<BoxPart>().single { it.contentDescription == "pager_dot" } }
        val pager = main { renderer.view.parts().filterIsInstance<ScrollPart>().single { it.sideways } }
        check(abs(main { dot.translationX }) <= 2f) { "dot should start at 0" }

        val (midX, midY) = main {
            val place = IntArray(2).also(pager::getLocationOnScreen)
            place[0] + pager.width / 2 to place[1] + pager.height / 2
        }
        val swipe = (180 * unit()).toInt()
        down(midX + swipe / 2, midY)
        move(midX + swipe / 2, midY, midX - swipe / 2, midY, steps = 10, rest = false)
        up(midX - swipe / 2, midY)
        shows("sized_page:1")
        until("second sized page") { labelHere("Second:") != null }
        val expectedDot = 80f * unit()
        until("pager scroll track settled on page 1") { abs(dot.translationX - expectedDot) <= 6f }
        settle()
        val movedDot = main { dot.translationX }
        check(abs(movedDot - expectedDot) <= 6f) {
            "expected pager scroll track to move dot to ~$expectedDot, got $movedDot"
        }

        press("Narrow pager")
        until("narrowed sized page") {
            val text = labelHere("Second:") ?: return@until false
            val width = text.substringAfter("Second:").substringBefore("x").toIntOrNull() ?: return@until false
            width in 215..225
        }
        settle()
        shows("sized_page:1")
        val dotAfterResize = main { dot.translationX }
        check(abs(dotAfterResize - expectedDot) <= 6f) {
            "expected pager scroll track to stay at ~$expectedDot after resize, got $dotAfterResize"
        }
    },

    "meetings: in_sight keeps growing multiline input and action above keyboard inside pager" to {
        shows("Meetings")
        press("Pager in sight")
        until("pager editor") { showing("Pager notes") != null && showing("Pager action") != null }
        press("Pager notes")
        until("keyboard opens inside pager") { keyboardOpen() }
        settle()
        val innerScroll = main { renderer.view.parts().filterIsInstance<ScrollPart>().single { !it.sideways } }
        until("pager scroll finished gliding") { !innerScroll.flies }
        settle()

        fun boundsHere(): List<Int> {
            val field = showing("Pager notes") as InputPart
            val action = showing("Pager action")!!.parent as BoxPart
            val fieldPlace = IntArray(2).also(field::getLocationInWindow)
            val actionPlace = IntArray(2).also(action::getLocationInWindow)
            val insets = renderer.view.rootWindowInsets!!
            val keyboardHeight = if (Build.VERSION.SDK_INT >= 30) {
                insets.getInsets(WindowInsets.Type.ime()).bottom
            } else {
                @Suppress("DEPRECATION")
                insets.systemWindowInsetBottom
            }
            return listOf(
                field.height,
                fieldPlace[1] + field.height,
                actionPlace[1] + action.height,
                renderer.view.height - keyboardHeight,
            )
        }

        val initial = main { boundsHere() }
        check(initial[1] <= initial[3] + 4 && initial[2] <= initial[3] + 4) {
            "initial pager field (${initial[1]}) and action (${initial[2]}) must stay above keyboard (${initial[3]})"
        }

        key(KeyEvent.KEYCODE_ENTER)
        type("line 2")
        key(KeyEvent.KEYCODE_ENTER)
        type("line 3")
        key(KeyEvent.KEYCODE_ENTER)
        type("line 4")
        until("pager multiline grew") {
            val field = showing("Pager notes") as? InputPart ?: return@until false
            field.text?.toString()?.contains("line 4") == true && field.height > initial[0]
        }
        settle()
        until("pager scroll finished gliding after grow") { !innerScroll.flies }
        settle()
        val grown = main { boundsHere() }
        check(grown[0] > initial[0]) { "expected multiline input to grow (${grown[0]} vs ${initial[0]})" }
        check(grown[1] <= grown[3] + 8 && grown[2] <= grown[3] + 8) {
            "grown pager field (${grown[1]}) and action (${grown[2]}) must stay above keyboard (${grown[3]})"
        }

        key(KeyEvent.KEYCODE_BACK)
        until("keyboard closes inside pager") { !keyboardOpen() }
    },

    "meetings: keyboard move preserves drag rest stop and stays draggable above keyboard" to {
        shows("Meetings")
        press("Keyboard drag rest")
        shows("drag_end:-1")
        settle()

        val bar = main { renderer.view.parts().filterIsInstance<BoxPart>().single { it.contentDescription == "rest_bar" } }
        val (barX, barY, barWidth, barHeight) = main {
            val place = IntArray(2).also(bar::getLocationOnScreen)
            listOf(place[0], place[1], bar.width, bar.height)
        }
        val expectedRest = barWidth / 2f

        // 1. Drag bar horizontally on its handle to rest stop .Part(0.5).
        val handleY = barY + barHeight / 4
        down(barX + barWidth / 4, handleY)
        move(barX + barWidth / 4, handleY, barX + barWidth * 3 / 4, handleY, steps = 10, rest = true)
        up(barX + barWidth * 3 / 4, handleY)
        until("drag settled at half") {
            renderer.view.parts().filterIsInstance<TextPart>().any {
                val words = it.lines?.words?.toString() ?: ""
                words.startsWith("drag_end:") && abs((words.substringAfter("drag_end:").toIntOrNull() ?: -1) - 120) <= 4
            } && abs(bar.translationX - expectedRest) <= 4f
        }
        settle()
        val restBeforeKeyboard = main { bar.translationX }
        check(abs(restBeforeKeyboard - expectedRest) <= 6f) {
            "expected bar at rest stop ~$expectedRest before keyboard, got $restBeforeKeyboard"
        }

        val padBottom = (12 * unit()).toInt()
        val windowHeight = main { renderer.view.height }
        fun barBottomHere(): Int {
            val place = IntArray(2).also(bar::getLocationInWindow)
            return place[1] + bar.height
        }
        fun expectedBottomHere(insets: WindowInsets): Int {
            val covered = if (Build.VERSION.SDK_INT >= 30) {
                val edge = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()).bottom
                val keyboard = insets.getInsets(WindowInsets.Type.ime()).bottom
                maxOf(edge, keyboard)
            } else {
                @Suppress("DEPRECATION")
                insets.systemWindowInsetBottom
            }
            return windowHeight - covered - padBottom
        }

        val ended = AtomicInteger(0)
        val gaps = ArrayList<Int>()
        val restDuringMove = ArrayList<Float>()
        val startBottom = main { barBottomHere() }
        if (Build.VERSION.SDK_INT >= 30) {
            main {
                bar.setWindowInsetsAnimationCallback(
                    object : WindowInsetsAnimation.Callback(DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                        private var moved = false
                        override fun onProgress(
                            insets: WindowInsets,
                            runningAnimations: MutableList<WindowInsetsAnimation>,
                        ): WindowInsets {
                            if (runningAnimations.any { it.typeMask and WindowInsets.Type.ime() != 0 }) {
                                val nowBottom = barBottomHere()
                                val expected = expectedBottomHere(insets)
                                if (nowBottom != startBottom) moved = true
                                if (moved) {
                                    gaps += abs(nowBottom - expected)
                                    restDuringMove += bar.translationX
                                }
                            }
                            return insets
                        }

                        override fun onEnd(animation: WindowInsetsAnimation) {
                            if (animation.typeMask and WindowInsets.Type.ime() != 0) ended.incrementAndGet()
                        }
                    },
                )
            }
        }

        try {
            // 2. Open keyboard: bar moves along with keyboard while keeping its .Part(0.5) rest offset.
            press("Drag note")
            until("keyboard opens on drag rest screen") { keyboardOpen() }
            if (Build.VERSION.SDK_INT >= 30) {
                until("keyboard open animation ends on drag rest screen") { ended.get() >= 1 }
            }
            settle()
            val (openActual, openExpected, restAfterKeyboard) = main {
                Triple(barBottomHere(), expectedBottomHere(renderer.view.rootWindowInsets!!), bar.translationX)
            }
            check(abs(openActual - openExpected) <= 2) {
                "expected rest bar bottom at $openExpected above keyboard, got $openActual"
            }
            check(abs(restAfterKeyboard - expectedRest) <= 6f) {
                "expected rest offset ~$expectedRest preserved above keyboard, got $restAfterKeyboard"
            }
            if (Build.VERSION.SDK_INT >= 30 && gaps.isNotEmpty()) {
                val worstGap = gaps.maxOrNull() ?: 0
                check(worstGap <= 8) { "expected bar within 8px of keyboard during animation, worst gap $worstGap" }
                val worstDrift = restDuringMove.maxOf { abs(it - expectedRest) }
                check(worstDrift <= 8f) { "expected drag rest offset preserved during keyboard animation, worst drift $worstDrift" }
            }

            // 3. Drag back on the handle to rest stop 0 while keyboard is open.
            val (openX, openY) = main {
                val place = IntArray(2).also(bar::getLocationOnScreen)
                place[0] to place[1]
            }
            val openHandleY = openY + barHeight / 4
            down(openX + barWidth * 3 / 4, openHandleY)
            move(openX + barWidth * 3 / 4, openHandleY, openX + barWidth / 8, openHandleY, steps = 10, rest = true)
            up(openX + barWidth / 8, openHandleY)
            shows("drag_end:0")
            until("bar spring settled at 0") { abs(bar.translationX) <= 4f }
            settle()
            val (afterDragBottom, afterDragX) = main { barBottomHere() to bar.translationX }
            check(abs(afterDragX) <= 4f) { "expected bar back at rest stop 0, got $afterDragX" }
            check(abs(afterDragBottom - openExpected) <= 2) {
                "expected bar bottom to stay at $openExpected after dragging back, got $afterDragBottom"
            }

            key(KeyEvent.KEYCODE_BACK)
            until("keyboard closes on drag rest screen") { !keyboardOpen() }
            settle()
            val (closedActual, closedExpected) = main {
                barBottomHere() to expectedBottomHere(renderer.view.rootWindowInsets!!)
            }
            check(abs(closedActual - closedExpected) <= 2) {
                "expected bar bottom to return to $closedExpected after keyboard closes, got $closedActual"
            }
        } finally {
            if (Build.VERSION.SDK_INT >= 30) {
                main { bar.setWindowInsetsAnimationCallback(null) }
            }
        }
    },
)
