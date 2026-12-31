package drip.test

import android.os.SystemClock
import android.view.View
import drip.renderer.BoxPart
import drip.renderer.ScrollPart
import drip.renderer.TextPart

private fun World.allShowingHere(text: String): List<TextPart> =
    renderer.view.parts().filterIsInstance<TextPart>().filter { it.lines?.words == text }

private fun World.allShowing(text: String): List<TextPart> = main { allShowingHere(text) }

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
            var view: View? = showing("scrolled content")
            while (view != null && view !is ScrollPart) view = view.parent as? View
            view as ScrollPart
        }
        val expectedHeight = (60 * unit()).toInt()
        check(kotlin.math.abs(scroll.height - expectedHeight) <= 2) {
            "expected scroll height ~$expectedHeight, got ${scroll.height}"
        }
    },
    "sizes: edges reports bars and keyboard once on open and close" to {
        press("Edges")
        fun edgeLineHere(): String =
            renderer.view.parts().filterIsInstance<TextPart>()
                .mapNotNull { it.lines?.words }
                .first { it.startsWith("top=") }
        fun edgeLine(): String = main { edgeLineHere() }
        fun number(line: String, key: String): Int =
            line.substringAfter("$key=").substringBefore(" ").toInt()

        until("edges screen") { renderer.view.parts().any { it is TextPart && it.lines?.words?.startsWith("top=") == true } }
        val before = edgeLine()
        check(number(before, "top") > 0) { "expected status bar top > 0, got: $before" }
        same(0, number(before, "keyboard"), "keyboard closed initially: $before")

        // Tap the input field to open the soft keyboard.
        press("Type here")
        val seenKeyboard = LinkedHashSet<Int>()
        until("keyboard opens and edges updates") {
            val keyboard = number(edgeLineHere(), "keyboard")
            if (keyboard > 0) seenKeyboard += keyboard
            keyboardOpen() && keyboard > 100
        }
        settle()
        val opened = edgeLine()
        val keyboardNow = number(opened, "keyboard")
        check(keyboardNow > 100) { "expected keyboard > 100 units, got: $opened" }
        check(seenKeyboard.size <= 2) { "expected keyboard to jump to final height once, saw: $seenKeyboard" }

        // Close the keyboard with Back.
        key(android.view.KeyEvent.KEYCODE_BACK)
        until("keyboard closes and edges resets to 0") {
            !keyboardOpen() && number(edgeLineHere(), "keyboard") == 0
        }
        val closed = edgeLine()
        same(0, number(closed, "keyboard"), "keyboard closed: $closed")
    },
    "sizes: behind_bars reaches window edges while self-padded stays clear" to {
        val contrastBefore = main {
            if (android.os.Build.VERSION.SDK_INT >= 29) activity.window.isNavigationBarContrastEnforced else null
        }
        press("Behind")
        until("behind_bars screen") { showing("At zero edge") != null && showing("Safe inside") != null }
        val (edgeY, safeY, backgroundHeight, windowHeight) = main {
            val edge = showing("At zero edge")!!
            val safe = showing("Safe inside")!!
            val background = edge.parent as BoxPart
            val edgePlace = IntArray(2).also(edge::getLocationInWindow)
            val safePlace = IntArray(2).also(safe::getLocationInWindow)
            if (android.os.Build.VERSION.SDK_INT >= 29) {
                same(false, activity.window.isNavigationBarContrastEnforced, "bar contrast off while behind_bars is shown")
            }
            listOf(edgePlace[1], safePlace[1], background.height, renderer.view.height)
        }
        same(0, edgeY, "content in behind_bars starts at top edge 0")
        same(windowHeight, backgroundHeight, "behind_bars background fills full window height")
        check(safeY > 0) { "self-padded content with edges().top should be below status bar, got y=$safeY" }
        press("Back")
        until("back to home after behind_bars") { showing("Behind") != null }
        if (contrastBefore != null && android.os.Build.VERSION.SDK_INT >= 29) {
            val contrastAfter = main { activity.window.isNavigationBarContrastEnforced }
            same(contrastBefore, contrastAfter, "bar contrast restored when behind_bars leaves")
        }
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
    "sizes: page moves along with the keyboard and lands at the exact pixel" to {
        press("Keyboard")
        until("keyboard screen") { showing("Keyboard note") != null }
        val bottomBar = main {
            val field = showing("Keyboard note")!!
            // `input` wraps the field in its own box, whose parent is the bottom `row`.
            (field.parent as BoxPart).parent as BoxPart
        }
        val windowHeight = main { renderer.view.height }
        fun barBottomNow(): Int = main {
            val place = IntArray(2).also(bottomBar::getLocationInWindow)
            place[1] + bottomBar.height
        }
        fun barBottomHere(): Int {
            val place = IntArray(2).also(bottomBar::getLocationInWindow)
            return place[1] + bottomBar.height
        }
        fun expectedBottomHere(insets: android.view.WindowInsets): Int {
            val keyboard = if (android.os.Build.VERSION.SDK_INT >= 30) {
                insets.getInsets(android.view.WindowInsets.Type.ime()).bottom
            } else {
                @Suppress("DEPRECATION")
                insets.systemWindowInsetBottom
            }
            val edge = if (android.os.Build.VERSION.SDK_INT >= 30) {
                insets.getInsets(
                    android.view.WindowInsets.Type.systemBars() or android.view.WindowInsets.Type.displayCutout(),
                ).bottom
            } else {
                @Suppress("DEPRECATION")
                insets.stableInsetBottom
            }
            return windowHeight - maxOf(keyboard, edge)
        }

        val priorScale = shell("settings get global animator_duration_scale")
        val restoreScale = if (priorScale.isEmpty() || priorScale == "null") "1" else priorScale
        try {
            if (restoreScale != "1" && restoreScale != "1.0") {
                shell("settings put global animator_duration_scale 1")
                SystemClock.sleep(150)
            }
            val startBottom = barBottomNow()
            val gaps = java.util.concurrent.CopyOnWriteArrayList<Int>()
            val ended = java.util.concurrent.atomic.AtomicInteger(0)
            if (android.os.Build.VERSION.SDK_INT >= 30) {
                main {
                    bottomBar.setWindowInsetsAnimationCallback(
                        object : android.view.WindowInsetsAnimation.Callback(DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                            var moved = false
                            override fun onProgress(
                                insets: android.view.WindowInsets,
                                runningAnimations: MutableList<android.view.WindowInsetsAnimation>,
                            ): android.view.WindowInsets {
                                if (runningAnimations.any { it.typeMask and android.view.WindowInsets.Type.ime() != 0 }) {
                                    val nowBottom = barBottomHere()
                                    val expected = expectedBottomHere(insets)
                                    if (nowBottom != startBottom) moved = true
                                    if (moved) gaps += kotlin.math.abs(nowBottom - expected)
                                }
                                return insets
                            }

                            override fun onEnd(animation: android.view.WindowInsetsAnimation) {
                                if (animation.typeMask and android.view.WindowInsets.Type.ime() != 0) {
                                    ended.incrementAndGet()
                                }
                            }
                        },
                    )
                }
            }

            press("Keyboard note")
            until("keyboard opens") { keyboardOpen() }
            if (android.os.Build.VERSION.SDK_INT >= 30) {
                until("keyboard open animation ends") { ended.get() >= 1 }
            }
            settle()
            val (openActual, openExpected) = main {
                barBottomHere() to expectedBottomHere(renderer.view.rootWindowInsets!!)
            }
            same(openExpected, openActual, "bar bottom lands at exact keyboard top")
            if (android.os.Build.VERSION.SDK_INT >= 30) {
                check(gaps.isNotEmpty()) { "expected keyboard animation frames to track the bar" }
                val worst = gaps.maxOrNull() ?: 0
                check(worst <= 6) {
                    "expected bar within 6px of keyboard during animation, worst gap was ${worst}px across ${gaps.size} frames: $gaps"
                }
            }

            val closeStart = ended.get()
            key(android.view.KeyEvent.KEYCODE_BACK)
            until("keyboard closes") { !keyboardOpen() }
            if (android.os.Build.VERSION.SDK_INT >= 30) {
                until("keyboard close animation ends") { ended.get() > closeStart }
            }
            settle()
            val (closedActual, closedExpected) = main {
                barBottomHere() to expectedBottomHere(renderer.view.rootWindowInsets!!)
            }
            same(closedExpected, closedActual, "bar bottom returns to exact resting pixel")

            // With "remove animations", the page jumps to its place at once.
            shell("settings put global animator_duration_scale 0")
            SystemClock.sleep(150)
            press("Keyboard note")
            until("keyboard opens without animation") { keyboardOpen() }
            settle()
            val (stillActual, stillExpected) = main {
                barBottomHere() to expectedBottomHere(renderer.view.rootWindowInsets!!)
            }
            same(stillExpected, stillActual, "bar bottom lands at exact pixel without animations")
            key(android.view.KeyEvent.KEYCODE_BACK)
            until("keyboard closes without animation") { !keyboardOpen() }
        } finally {
            shell("settings put global animator_duration_scale $restoreScale")
            if (android.os.Build.VERSION.SDK_INT >= 30) {
                main { bottomBar.setWindowInsetsAnimationCallback(null) }
            }
        }
    },
    "sizes: a filled sized keeps the foot in place as slides fade" to {
        press("Sized")
        press("Slides")
        fun position() = main {
            val foot = showing("foot")!!
            check(foot.getGlobalVisibleRect(android.graphics.Rect()))
            IntArray(2).also(foot::getLocationInWindow)[1]
        }
        val first = position()
        for (slide in 1..10) {
            press("foot")
            shows("slide $slide")
            same(first, position(), "slide $slide")
        }
        settle()
        same(first, position(), "after the last fade")
    },
    "sizes: sized reports its inner room and rebuilds when its size changes" to {
        press("Sized")
        fun sizeTextHere(): String? =
            renderer.view.parts().filterIsInstance<TextPart>()
                .mapNotNull { it.lines?.words }
                .firstOrNull { it.startsWith("box=") }
        until("sized screen") { sizeTextHere() != null }
        val fullLabel = main { sizeTextHere()!! }
        val fullWidth = fullLabel.substringAfter("box=").substringBefore("x").toInt()
        val fullHeight = fullLabel.substringAfterLast("x").toInt()
        same(100, fullHeight, "120 minus 20 vertical padding is 100 units: $fullLabel")
        check(fullWidth > 200) { "expected wide fill width > 200 units, got $fullLabel" }

        press("Toggle width")
        until("sized narrows to 140x100") { sizeTextHere() == "box=140x100" }
        same("box=140x100", main { sizeTextHere() }, "160 minus 20 horizontal padding is 140 units")

        press("Toggle width")
        until("sized returns to full width") { sizeTextHere() == fullLabel }
    },
    "sizes: clipped cuts drawing and touches by path and morphs between shapes" to {
        press("Clipped")
        until("clipped screen") { showing("Diamond") != null && showing("Morphed") != null && showing("Ring") != null }
        val (diamondBounds, morphBounds, ringBounds) = main {
            val diamond = showing("Diamond")!!.parent as BoxPart
            val morph = showing("Morphed")!!.parent as BoxPart
            val ring = showing("Ring")!!.parent as BoxPart
            val diamondPlace = IntArray(2).also(diamond::getLocationInWindow)
            val morphPlace = IntArray(2).also(morph::getLocationInWindow)
            val ringPlace = IntArray(2).also(ring::getLocationInWindow)
            check(diamond.isHardwareAccelerated) { "clipped box should stay hardware accelerated" }
            same(View.LAYER_TYPE_NONE, diamond.layerType, "clipped box must not fall back to a software layer")
            check(diamond !== morph)
            listOf(
                listOf(diamondPlace[0], diamondPlace[1], diamond.width, diamond.height),
                listOf(morphPlace[0], morphPlace[1], morph.width, morph.height),
                listOf(ringPlace[0], ringPlace[1], ring.width, ring.height),
            )
        }
        val (diamondX, diamondY, diamondWidth, diamondHeight) = diamondBounds
        val (morphX, morphY) = morphBounds
        val (ringX, ringY, ringWidth, ringHeight) = ringBounds

        // Visual clip: corner of the diamond box shows blue background, center shows red fill.
        val firstShot = pixels()
        val cornerPixel = firstShot.getPixel(diamondX + 8, diamondY + 8)
        val centerPixel = firstShot.getPixel(diamondX + diamondWidth / 2, diamondY + diamondHeight / 2)
        val redOf = { colour: Int -> (colour shr 16) and 0xFF }
        val blueOf = { colour: Int -> colour and 0xFF }
        val greenOf = { colour: Int -> (colour shr 8) and 0xFF }
        check(blueOf(cornerPixel) > redOf(cornerPixel) + 80) {
            "expected blue background outside diamond clip at corner, got #${Integer.toHexString(cornerPixel)}"
        }
        check(redOf(centerPixel) > blueOf(centerPixel) + 80) {
            "expected red fill inside diamond clip at center, got #${Integer.toHexString(centerPixel)}"
        }

        // Touch clip: tapping outside the diamond misses; tapping inside increments hits.
        tap(diamondX + 8, diamondY + 8)
        settle()
        same(true, main { showing("hits=0 ring=0") != null }, "tap outside diamond clip must not hit")
        tap(diamondX + diamondWidth / 2, diamondY + diamondHeight / 2)
        until("tap inside diamond hits") { showing("hits=1 ring=0") != null }

        // Multi-part ring morph (curved circle ring -> square ring at at=0.5):
        // Hole center stays blue (no bridging line) and misses taps; ring band is amber and hits taps.
        val ringHole = firstShot.getPixel(ringX + ringWidth / 2, ringY + ringHeight / 2)
        val ringBand = firstShot.getPixel(ringX + ringWidth / 2, ringY + ringHeight / 8)
        check(blueOf(ringHole) > redOf(ringHole) + 80) {
            "expected open blue hole at center of morphed ring, got #${Integer.toHexString(ringHole)}"
        }
        check(redOf(ringBand) > blueOf(ringBand) + 80) {
            "expected amber fill on morphed ring band, got #${Integer.toHexString(ringBand)}"
        }
        tap(ringX + ringWidth / 2, ringY + ringHeight / 2)
        settle()
        same(true, main { showing("hits=1 ring=0") != null }, "tap inside ring hole must not hit")
        tap(ringX + ringWidth / 2, ringY + ringHeight / 8)
        until("tap on ring band hits") { showing("hits=1 ring=1") != null }

        // Morphing between triangle (3 lines) and square (4 lines) via PathMeasure:
        // At at=0 (triangle), top-left corner is clipped (blue); at at=1 (square), top-left corner is green.
        val morphCornerBefore = firstShot.getPixel(morphX + 12, morphY + 12)
        check(blueOf(morphCornerBefore) > greenOf(morphCornerBefore) + 40) {
            "expected blue background outside triangle at morph=0, got #${Integer.toHexString(morphCornerBefore)}"
        }
        press("Morph")
        settle()
        val secondShot = pixels()
        val morphCornerAfter = secondShot.getPixel(morphX + 12, morphY + 12)
        check(greenOf(morphCornerAfter) > blueOf(morphCornerAfter) + 40) {
            "expected green fill inside square at morph=1, got #${Integer.toHexString(morphCornerAfter)}"
        }
    },
    "sizes: in_sight keeps growing multiline input and action above keyboard" to {
        press("Grow")
        until("grow in_sight screen") { showing("Grow note") != null && showing("Action below grow") != null }
        val inputHeightBefore = main {
            renderer.view.parts().filterIsInstance<drip.renderer.InputPart>().first().height
        }
        press("Grow note")
        until("keyboard opens for growing input") { keyboardOpen() }
        settle()
        SystemClock.sleep(450)
        fun actionAndKeyboardTop(): Pair<Int, Int> = main {
            val action = showing("Action below grow")!!.parent as BoxPart
            val place = IntArray(2).also(action::getLocationInWindow)
            val insets = renderer.view.rootWindowInsets!!
            val keyboardHeight = if (android.os.Build.VERSION.SDK_INT >= 30) {
                insets.getInsets(android.view.WindowInsets.Type.ime()).bottom
            } else {
                @Suppress("DEPRECATION")
                insets.systemWindowInsetBottom
            }
            (place[1] + action.height) to (renderer.view.height - keyboardHeight)
        }
        val (firstBottom, firstKeyboardTop) = actionAndKeyboardTop()
        check(firstBottom <= firstKeyboardTop + 2) {
            "expected Action below grow ($firstBottom) above keyboard ($firstKeyboardTop) on open"
        }

        // Grow the multiline input to 4 lines and confirm the whole in_sight part stays above the keyboard.
        main {
            val field = renderer.view.parts().filterIsInstance<drip.renderer.InputPart>().first()
            field.setText("line 1\nline 2\nline 3\nline 4")
            field.setSelection(field.text.length)
        }
        until("multiline input grew taller") {
            renderer.view.parts().filterIsInstance<drip.renderer.InputPart>().first().height > inputHeightBefore + 10
        }
        settle()
        SystemClock.sleep(300)
        val (grownBottom, grownKeyboardTop) = actionAndKeyboardTop()
        check(grownBottom <= grownKeyboardTop + 2) {
            "expected Action below grow ($grownBottom) above keyboard ($grownKeyboardTop) after field grew"
        }
        key(android.view.KeyEvent.KEYCODE_BACK)
        until("keyboard closes after growing input") { !keyboardOpen() }
    },
    "sizes: clipped cuts effects without bleed, capture keeps the clip, and outline and effect follows work together" to {
        press("Effects")
        until("clipped effects screen") { showing("FxClip") != null && showing("BothFollows") != null }
        settle()
        val (effectBounds, followBounds) = main {
            val effectBox = showing("FxClip")!!.parent as BoxPart
            val followBox = showing("BothFollows")!!.parent as BoxPart
            val effectPlace = IntArray(2).also(effectBox::getLocationInWindow)
            val followPlace = IntArray(2).also(followBox::getLocationInWindow)
            listOf(
                listOf(effectPlace[0], effectPlace[1], effectBox.width, effectBox.height),
                listOf(followPlace[0], followPlace[1], followBox.width, followBox.height),
            )
        }
        val (effectX, effectY, effectWidth, effectHeight) = effectBounds
        val (followX, followY, followWidth, _) = followBounds
        val redOf = { colour: Int -> (colour shr 16) and 0xFF }
        val greenOf = { colour: Int -> (colour shr 8) and 0xFF }
        val blueOf = { colour: Int -> colour and 0xFF }
        val alphaOf = { colour: Int -> (colour ushr 24) and 0xFF }

        // 1. Live screen: diamond center is greyscale (from .Colors(grey(1))), corner stays pure blue (blur cut by clip).
        val beforeShot = pixels()
        val effectCorner = beforeShot.getPixel(effectX + 8, effectY + 8)
        val effectCenter = beforeShot.getPixel(effectX + effectWidth / 2, effectY + effectHeight / 2)
        check(blueOf(effectCorner) > redOf(effectCorner) + 80) {
            "expected blue background outside clipped blur at corner, got #${Integer.toHexString(effectCorner)}"
        }
        check(kotlin.math.abs(redOf(effectCenter) - greenOf(effectCenter)) < 25 && kotlin.math.abs(greenOf(effectCenter) - blueOf(effectCenter)) < 25) {
            "expected greyscale effect inside clipped diamond center, got #${Integer.toHexString(effectCenter)}"
        }

        // 2. Capture of a clipped box keeps the clip (transparent outside diamond, opaque greyscale inside).
        val stillsFolder = java.io.File(activity.cacheDir, "stills")
        val existingFiles = stillsFolder.listFiles()?.map { it.path }?.toSet().orEmpty()
        press("Snap clipped")
        until("clipped capture finished") {
            renderer.view.parts().filterIsInstance<TextPart>().any { it.lines?.words?.startsWith("snap=ok:") == true }
        }
        val capturedFile = stillsFolder.listFiles { file ->
            file.name.startsWith("capture") && file.name.endsWith(".png") && file.path !in existingFiles
        }?.maxByOrNull { it.lastModified() }
            ?: throw Wrong("no capture PNG found in ${stillsFolder.path}")
        val decoded = android.graphics.BitmapFactory.decodeFile(capturedFile.path)
            ?: throw Wrong("could not decode captured PNG at ${capturedFile.path}")
        try {
            val capturedCorner = decoded.getPixel(6, 6)
            val capturedCenter = decoded.getPixel(decoded.width / 2, decoded.height / 2)
            same(0, alphaOf(capturedCorner), "captured corner outside diamond clip must be transparent")
            check(alphaOf(capturedCenter) > 200) {
                "captured center inside diamond clip must be opaque, got #${Integer.toHexString(capturedCenter)}"
            }
            check(kotlin.math.abs(redOf(capturedCenter) - greenOf(capturedCenter)) < 25) {
                "captured center should preserve greyscale colour effect, got #${Integer.toHexString(capturedCenter)}"
            }
        } finally {
            decoded.recycle()
        }

        // 3. Follow 7 (outline) and follow 8 (effect blur) active together on BothFollows driven by scroll.
        val followCornerBefore = beforeShot.getPixel(followX + followWidth - 14, followY + 14)
        check(blueOf(followCornerBefore) > greenOf(followCornerBefore) + 40) {
            "expected blue outside triangle before scroll, got #${Integer.toHexString(followCornerBefore)}"
        }
        val scroll = main {
            renderer.view.parts().filterIsInstance<ScrollPart>().first()
        }
        val shift = (140 * unit()).toInt()
        main { scroll.scrollTo(0, shift) }
        settle()
        val afterShot = pixels()
        val followCornerAfter = afterShot.getPixel(followX + followWidth - 14, followY + 14)
        check(greenOf(followCornerAfter) > blueOf(followCornerAfter) + 20) {
            "expected green square corner after scroll drove both outline and blur follows, got #${Integer.toHexString(followCornerAfter)}"
        }
    },
    "sizes: least works with shrink_to text and paragraph with inline picture" to {
        press("Shrink")
        until("least meet screen") { allShowingHere("short superlongword").size == 2 }
        val numbers = main {
            val copies = allShowingHere("short superlongword")
            val shrunk = copies[0]
            val wrapped = copies[1]
            val pictureTexts = renderer.view.parts().filterIsInstance<TextPart>().filter { it.lines?.hasPictures == true }
            same(2, pictureTexts.size, "two inline-picture paragraphs")
            listOf(
                shrunk.lines!!.layout.lineCount,
                shrunk.height,
                wrapped.height,
                pictureTexts[0].width,
                pictureTexts[1].width,
                (72 * unit()).toInt(),
            )
        }
        val shrunkLines = numbers[0]
        val shrunkHeight = numbers[1]
        val wrappedHeight = numbers[2]
        val leastPictureWidth = numbers[3]
        val contentPictureWidth = numbers[4]
        val expectedPictureWidth = numbers[5]
        same(1, shrunkLines, "shrink_to text under .Least stays on 1 line")
        check(shrunkHeight < wrappedHeight) {
            "expected shrunk single-line height ($shrunkHeight) < wrapped height ($wrappedHeight)"
        }
        check(leastPictureWidth >= expectedPictureWidth - 2) {
            "expected .Least paragraph width ($leastPictureWidth) >= inline picture width ($expectedPictureWidth)"
        }
        check(leastPictureWidth < contentPictureWidth) {
            "expected .Least paragraph width ($leastPictureWidth) < .Content ($contentPictureWidth)"
        }
    },
    "sizes wire: widest word joins styled pieces and splits at inline pictures" to {
        val regular = Font(40f, Ink.of(0xFF000000))
        val bold = Font(40f, Ink.of(0xFF000000), weight = 700)
        val joined = Words(font = regular, pieces = listOf("un" to regular, "believable" to bold, " ok" to regular))
        val whole = Words(font = regular, pieces = listOf("un" to regular, "believable" to bold))
        val secondOnly = Words(font = regular, pieces = listOf("believable" to bold))
        val withSmallPicture = Words(
            font = regular,
            pieces = listOf("hi" to regular, "" to regular, "there" to regular),
            pictures = mapOf(1 to InlinePicture("hills.png", 12f, 20f, fit = 1)),
        )
        val withWidePicture = Words(
            font = regular,
            pieces = listOf("hi" to regular, "" to regular, "there" to regular),
            pictures = mapOf(1 to InlinePicture("hills.png", 200f, 20f, fit = 1)),
        )
        val thereOnly = Words("there", regular)
        val merged = Words("hithere", regular)
        val answers = measure(
            -2 to joined,
            -2 to whole,
            -2 to secondOnly,
            -2 to withSmallPicture,
            -2 to withWidePicture,
            -2 to thereOnly,
            -2 to merged,
        )
        val joinedWidth = answers[0][0]
        val wholeWidth = answers[1][0]
        val secondWidth = answers[2][0]
        val smallPicWidth = answers[3][0]
        val widePicWidth = answers[4][0]
        val thereWidth = answers[5][0]
        val mergedWidth = answers[6][0]
        same(wholeWidth, joinedWidth, "split styled word measures as one whole word")
        check(joinedWidth > secondWidth) { "expected un+believable ($joinedWidth) > believable ($secondWidth)" }
        same(thereWidth, smallPicWidth, "inline picture ends preceding word instead of merging hi+there")
        check(smallPicWidth < mergedWidth) { "expected hi+pic+there ($smallPicWidth) < hithere ($mergedWidth)" }
        check(widePicWidth >= 200) { "expected wide inline picture ($widePicWidth) >= 200" }
    },
)
