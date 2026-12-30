package drip.test

import android.text.Selection
import android.text.Spannable
import android.text.Spanned
import android.view.KeyEvent
import android.widget.EditText
import drip.renderer.InlinePictureSpan
import drip.renderer.SelectableTextPart
import drip.renderer.TextPart

/** Tests for part A: text looks, shrink_to, multiline input, selection, paragraph pictures and selectable text. */
internal val textUiTests: List<Pair<String, World.() -> Unit>> = listOf(
    "text_ui: slanted, underline, strike and even_digits render and measure on text, paragraph and input" to {
        until("texts") { showing("Slanted") != null && showing("EvenInput") != null }
        val slanted = main { showing("Slanted") as TextPart }
        val underlined = main { showing("Underlined") as TextPart }
        val struck = main { showing("Struck") as TextPart }
        val field = main { showing("EvenInput") as EditText }
        val allTexts = main { renderer.view.parts().filterIsInstance<TextPart>() }
        main {
            same(true, slanted.lines!!.layout.paint.typeface.isItalic, "slanted text is italic")
            same(true, underlined.lines!!.layout.paint.isUnderlineText, "underline bit sets paint")
            same(true, struck.lines!!.layout.paint.isStrikeThruText, "strike bit sets paint")

            same(true, field.typeface.isItalic, "input slanted is italic")
            same("tnum", field.fontFeatureSettings, "input even_digits sets tnum")

            val ones = allTexts.filter { it.lines?.words == "11111111" }
            val eights = allTexts.filter { it.lines?.words == "88888888" }
            same(2, ones.size, "two 11111111 texts")
            same(2, eights.size, "two 88888888 texts")

            // The second pair inherits even_digits: true from its column.
            same("tnum", ones[1].lines!!.layout.paint.fontFeatureSettings, "inherited even_digits sets tnum")
            same("tnum", eights[1].lines!!.layout.paint.fontFeatureSettings, "inherited even_digits sets tnum")
            same(ones[1].lines!!.width, eights[1].lines!!.width, "even_digits measures 11111111 and 88888888 equally wide")
            same(ones[1].width, eights[1].width, "even_digits places 11111111 and 88888888 equally wide")
        }
    },

    "text_ui: shrink_to shrinks text to fit lines or fixed height and clamps at minimum" to {
        until("home") { showing("Shrink") != null }
        press("Shrink")
        until("shrink screen") { showing("Short") != null && showing("Fits by shrinking nicely") != null }
        val unit = main { renderer.view.resources.displayMetrics.density }
        val short = main { showing("Short") as TextPart }
        val shrunk = main { showing("Fits by shrinking nicely") as TextPart }
        val clamped = main { showing("Way too long to fit even when shrunk all the way down to ten units") as TextPart }
        val fixed = main { showing("Two lines inside a fixed box height that shrinks down") as TextPart }
        main {
            val shortSize = short.lines!!.paragraph.style.size
            val shrunkSize = shrunk.lines!!.paragraph.style.size
            val clampedSize = clamped.lines!!.paragraph.style.size
            val fixedSize = fixed.lines!!.paragraph.style.size

            check(kotlin.math.abs(shortSize - 28f * unit) < 1f) { "short should stay 28u: $shortSize" }
            check(shrunkSize < 26f * unit && shrunkSize > 10f * unit) { "shrunk should fit between 10u and 26u: $shrunkSize" }
            same(1, shrunk.lines!!.layout.lineCount, "shrunk fits in 1 line")
            same(0, shrunk.lines!!.layout.getEllipsisCount(0), "shrunk has no ellipsis")
            check(kotlin.math.abs(clampedSize - 10f * unit) < 1f) { "clamped should stop at 10u: $clampedSize" }
            check(fixedSize < 24f * unit && fixedSize >= 10f * unit) { "fixed height should shrink: $fixedSize" }
            check(fixed.lines!!.height <= Math.round(42 * unit) + 2) { "fixed height content=${fixed.lines!!.height} <= ${42 * unit}" }
        }
    },

    "text_ui: multiline input grows to 5 lines, scrolls inside, keeps Enter as newline and stays above keyboard" to {
        until("home") { showing("Multiline") != null }
        press("Multiline")
        until("multiline") { showing("Notes") != null }
        press("Notes")
        until("keyboard open") { keyboardOpen() }
        settle()

        fun fieldHeight() = main { (showing("Notes") as EditText).height }
        fun fieldBottomInWindow(): Int = main {
            val field = showing("Notes") as EditText
            val where = IntArray(2)
            field.getLocationInWindow(where)
            where[1] + field.height
        }
        fun visibleBottom(): Int = main {
            val insets = renderer.view.rootWindowInsets
            val keyboard = if (android.os.Build.VERSION.SDK_INT >= 30) {
                insets.getInsets(android.view.WindowInsets.Type.ime()).bottom
            } else {
                @Suppress("DEPRECATION") insets.systemWindowInsetBottom
            }
            renderer.view.height - keyboard
        }

        val oneLine = fieldHeight()
        check(fieldBottomInWindow() <= visibleBottom() + 4) {
            "initial field bottom ${fieldBottomInWindow()} > visible ${visibleBottom()}"
        }

        type("one")
        key(KeyEvent.KEYCODE_ENTER)
        type("two")
        until("two lines") { (showing("Notes") as? EditText)?.text?.toString() == "one\ntwo" }
        settle()
        val twoLines = fieldHeight()
        check(twoLines > oneLine) { "2 lines ($twoLines) should be taller than 1 line ($oneLine)" }
        check(fieldBottomInWindow() <= visibleBottom() + 8) {
            "growing field bottom ${fieldBottomInWindow()} > visible ${visibleBottom()}"
        }

        key(KeyEvent.KEYCODE_ENTER)
        type("three")
        key(KeyEvent.KEYCODE_ENTER)
        type("four")
        key(KeyEvent.KEYCODE_ENTER)
        type("five")
        until("five lines") { (showing("Notes") as? EditText)?.text?.toString() == "one\ntwo\nthree\nfour\nfive" }
        settle()
        val fiveLines = fieldHeight()
        check(fiveLines > twoLines) { "5 lines ($fiveLines) should be taller than 2 lines ($twoLines)" }
        check(fieldBottomInWindow() <= visibleBottom() + 8) {
            "5-line field bottom ${fieldBottomInWindow()} > visible ${visibleBottom()}"
        }
        shows("Submits: 0")

        // Lines 6 and 7 should NOT grow the field past 5 lines, and should scroll inside.
        key(KeyEvent.KEYCODE_ENTER)
        type("six")
        key(KeyEvent.KEYCODE_ENTER)
        type("seven")
        until("seven lines") {
            (showing("Notes") as? EditText)?.text?.toString() == "one\ntwo\nthree\nfour\nfive\nsix\nseven"
        }
        settle()
        val sevenLines = fieldHeight()
        check(kotlin.math.abs(sevenLines - fiveLines) <= 2) { "7 lines ($sevenLines) should cap at 5 lines ($fiveLines)" }
        val scrollsInside = main {
            val field = showing("Notes") as EditText
            field.canScrollVertically(-1) || field.canScrollVertically(1)
        }
        same(true, scrollsInside, "multiline field past 5 lines scrolls inside itself")
        shows("Submits: 0")
    },

    "text_ui: input selection and select handle emoji, joined letters, clamping and secret fields" to {
        until("home") { showing("Cursor") != null }
        press("Cursor")
        until("cursor screen") { showing("CursorField") != null && showing("SecretField") != null }

        // "a😀e\u0301👨‍👩‍👧z":
        // cp 0='a'(u16 0), 1='😀'(u16 1..3), 2='e'(u16 3), 3='\u0301'(u16 4),
        // 4..9="👨‍👩‍👧"(u16 5..13), 9='z'(u16 13), end=10(u16 14).
        press("AfterEmoji")
        until("after emoji") {
            val field = showing("CursorField") as? EditText ?: return@until false
            field.selectionStart == 3 && field.selectionEnd == 3
        }
        shows("Sel: 2..2")

        press("SelectFamily")
        until("select family") {
            val field = showing("CursorField") as? EditText ?: return@until false
            field.selectionStart == 5 && field.selectionEnd == 13
        }
        shows("Sel: 4..9")

        press("PastEnd")
        until("past end clamped") {
            val field = showing("CursorField") as? EditText ?: return@until false
            field.selectionStart == 14 && field.selectionEnd == 14
        }

        // Moving selection in Android reports character places back to script via `select:`.
        main { (showing("CursorField") as EditText).setSelection(1, 5) }
        until("reported selection") { showing("Sel: 1..4") != null }

        // Moving selection in a secret field NEVER triggers `select:`.
        main { (showing("SecretField") as EditText).setSelection(1, 3) }
        settle()
        shows("PinSel: -1")
    },

    "text_ui wire: selection coalesces per message round, drops stale runs, stays quiet without select or on secret" to {
        val black = Font(40f, Ink.of(0xFF000000))
        show {
            make(1, Writer.INPUT).put(0, 1, 0).place(1, 20, 100, 600, 100)
                .input(1, 0, "a😀b", "hint", black, Ink.NONE, bits = 8)
            make(2, Writer.INPUT).put(0, 2, 1).place(2, 20, 250, 600, 100)
                .input(2, 0, "plain", "hint", black, Ink.NONE, bits = 0)
            make(3, Writer.INPUT).put(0, 3, 2).place(3, 20, 400, 600, 100)
                .input(3, 0, "pass", "hint", black, Ink.NONE, bits = 9)
        }
        // Multiple selection changes in one UI message round coalesce to a single `selected` event.
        main {
            val first = find(1) as EditText
            first.setSelection(0, 1)
            first.setSelection(1, 3)
            first.setSelection(1, 4)
            (find(2) as EditText).setSelection(1, 3)
            (find(3) as EditText).setSelection(1, 3)
        }
        heard("selected 1 0 1 3")
        settle()
        same(1, events.count { it.startsWith("selected 1 ") }, "coalesced to at most one selected per round")
        same(0, events.count { it.startsWith("selected 2 ") }, "no selected when bit 8 is off")
        same(0, events.count { it.startsWith("selected 3 ") }, "no selected on secret field")

        // Typing bumps run to 1; a stale change 35 with run 0 is dropped.
        show { focus(1) }
        until("keyboard") { keyboardOpen() }
        settle()
        type("x")
        until("typed run 1") { events.any { it.startsWith("typed 1 1 ") } }
        val placeAfterType = main { (find(1) as EditText).selectionStart }
        show { select(1, 0, 0, 0) }
        settle()
        same(placeAfterType, main { (find(1) as EditText).selectionStart }, "stale run select dropped")

        // Current run 1 select applies cleanly.
        show { select(1, 1, 0, 2) }
        until("current run applied") {
            val first = find(1) as EditText
            first.selectionStart == 0 && first.selectionEnd == Character.offsetByCodePoints(first.text, 0, 2)
        }

        // Damaged change 35 targeting a non-input node or negative index is rejected.
        show { make(4, Writer.BOX).put(0, 4, 3).place(4, 0, 0, 10, 10) }
        check(mistake(Writer.block().select(4, 0, 0, 0).take()) != null) { "expected refusal for change 35 on a box" }
        check(mistake(Writer.block().select(1, 0, -1, 0).take()) != null) { "expected refusal for negative selection" }
    },

    "text_ui: paragraph inline icons and images measure fixed size, speak about and work next to links" to {
        until("home") { showing("Pictures") != null }
        press("Pictures")
        until("pictures screen") { showing("Opened: 0") != null }
        val unit = main { renderer.view.resources.displayMetrics.density }
        val paragraph = main {
            renderer.view.parts().filterIsInstance<TextPart>().first { it.lines?.hasPictures == true }
        }
        main {
            val lines = paragraph.lines!!
            val spanned = lines.layout.text as Spanned
            val spans = spanned.getSpans(0, spanned.length, InlinePictureSpan::class.java)
            same(3, spans.size, "three inline picture spans")
            val letterSize = Math.round(20f * unit)
            check(kotlin.math.abs(spans[0].pixelWidth - letterSize) <= 2) {
                "default icon width ${spans[0].pixelWidth} near letter height $letterSize"
            }
            check(kotlin.math.abs(spans[0].pixelHeight - letterSize) <= 2) {
                "default icon height ${spans[0].pixelHeight} near letter height $letterSize"
            }
            check(kotlin.math.abs(spans[1].pixelWidth - Math.round(32f * unit)) <= 2) {
                "sized icon width ${spans[1].pixelWidth}"
            }
            check(kotlin.math.abs(spans[2].pixelWidth - Math.round(40f * unit)) <= 2) {
                "image width ${spans[2].pixelWidth}"
            }
            check(kotlin.math.abs(spans[2].pixelHeight - Math.round(24f * unit)) <= 2) {
                "image height ${spans[2].pixelHeight}"
            }

            // Screen reader reads `about` for described pictures and nothing for undescribed ones.
            val info = paragraph.createAccessibilityNodeInfo()
            same(" New Alert Badge Open", info.text?.toString(), "spoken text matches about descriptions")
        }
        // Tapping the link next to the inline pictures still fires.
        val tapSpot = main {
            val lines = paragraph.lines!!
            val link = lines.links.single()
            val layout = lines.layout
            val line = layout.getLineForOffset(link.start)
            val centerX = (layout.getPrimaryHorizontal(link.start) + layout.getPrimaryHorizontal(link.end)) / 2f
            val centerY = (layout.getLineTop(line) + layout.getLineBottom(line)) / 2f
            val where = IntArray(2)
            paragraph.getLocationOnScreen(where)
            Pair(
                Math.round(where[0] + centerX + lines.shift(paragraph.width)),
                Math.round(where[1] + centerY),
            )
        }
        tap(tapSpot.first, tapSpot.second)
        until("link tapped") { showing("Opened: 1") != null }
    },

    "text_ui wire: paragraph inline picture loads real bitmap and rejects damaged piece kind or size" to {
        val black = Font(40f, Ink.of(0xFF000000))
        val words = Words(
            font = black,
            pieces = listOf("Hi " to black, "" to black, "!" to black),
            pictures = mapOf(1 to InlinePicture("hills.png", 48f, 36f, fit = 1, corners = floatArrayOf(8f, 8f, 8f, 8f), about = "Hills")),
        )
        show {
            make(1, Writer.TEXT).put(0, 1, 0).place(1, 20, 100, 600, 120).show(1, words)
        }
        main {
            val part = find(1) as TextPart
            same("Hi Hills!", part.lines!!.words, "spoken words include picture about")
            same(true, part.lines!!.hasPictures, "paragraph marks inline pictures")
        }
        // Damaged piece kind 2 is rejected.
        val badKind = Writer.block().u8(6).i32(1).font(black).u8(0).u16(0).bool(false).u16(1).u8(2).take()
        check(mistake(badKind) != null) { "expected refusal for piece kind 2" }
        // Damaged picture width 0 is rejected.
        val badWidth = Writer.block().u8(6).i32(1).font(black).u8(0).u16(0).bool(false).u16(1)
            .u8(1).text("hills.png").f32(0f).f32(20f).u8(0).ink(Ink.NONE)
            .f32(0f).f32(0f).f32(0f).f32(0f).text("").take()
        check(mistake(badWidth) != null) { "expected refusal for zero picture width" }
    },

    "text_ui: selectable text works in scroll and list, next to tap and links, and clears on change or leave" to {
        until("home") { showing("Selectable") != null }
        press("Selectable")
        until("selectable screen") {
            showing("Copy this first line") != null && showing("Row alpha copy") != null
        }

        // Plain label stays lightweight TextPart; selectable texts use SelectableTextPart.
        main {
            check(showing("Plain label") is TextPart) { "plain label must stay TextPart" }
            val copyable = showing("Copy this first line") as SelectableTextPart
            same(true, copyable.isTextSelectable, "selectable text enables Android selection")
            val inList = showing("Row alpha copy") as SelectableTextPart
            same(true, inList.isTextSelectable, "selectable text in list enables Android selection")

            // Select part of the text in the scroll and verify selection is active.
            copyable.requestFocus()
            Selection.setSelection(copyable.text as Spannable, 0, 4)
            same(true, copyable.hasSelection(), "selection is active")
            same(0, copyable.selectionStart, "selection starts at 0")
            same(4, copyable.selectionEnd, "selection ends at 4")
        }

        // Changing the text clears the selection.
        press("ChangeText")
        until("updated text") { showing("Updated second line") != null }
        main {
            val updated = showing("Updated second line") as SelectableTextPart
            same(false, updated.hasSelection(), "selection clears when text changes")
            updated.requestFocus()
            Selection.setSelection(updated.text as Spannable, 0, 7)
            same(true, updated.hasSelection(), "selection active before leaving")
        }

        // Hiding the text clears its selection on detach.
        val beforeHide = main { showing("Updated second line") as SelectableTextPart }
        press("HideText")
        until("hidden text") { showing("Updated second line") == null }
        main {
            same(false, beforeHide.hasSelection(), "selection clears when text leaves")
        }

        // Quick tap on a selectable text inside a tappable card triggers the card's tap.
        press("Card selectable text")
        until("card tapped") { showing("CardTaps: 1") != null }

        // Quick tap on a link inside a selectable paragraph follows the link.
        val paragraph = main {
            renderer.view.parts().filterIsInstance<SelectableTextPart>()
                .first { it.lines?.links?.isNotEmpty() == true }
        }
        val linkSpot = main {
            val lines = paragraph.lines!!
            val link = lines.links.single()
            val textLayout = paragraph.layout!!
            val line = textLayout.getLineForOffset(link.start)
            val centerX = (textLayout.getPrimaryHorizontal(link.start) + textLayout.getPrimaryHorizontal(link.end)) / 2f
            val centerY = (textLayout.getLineTop(line) + textLayout.getLineBottom(line)) / 2f
            val where = IntArray(2)
            paragraph.getLocationOnScreen(where)
            Pair(Math.round(where[0] + centerX), Math.round(where[1] + centerY))
        }
        tap(linkSpot.first, linkSpot.second)
        until("link tapped") { showing("LinkTaps: 1") != null }
    },

    "text_ui wire: selectable flips cleanly between TextPart and SelectableTextPart and rejects damaged bool" to {
        val black = Font(40f, Ink.of(0xFF000000))
        show {
            make(1, Writer.TEXT).put(0, 1, 0).place(1, 20, 100, 600, 100)
                .show(1, Words("First", black, selectable = true))
        }
        main {
            val view = find(1)
            check(view is SelectableTextPart) { "expected SelectableTextPart when selectable=true" }
            same(true, (view as SelectableTextPart).isTextSelectable, "isTextSelectable is true")
        }
        show {
            show(1, Words("First", black, selectable = false))
        }
        main {
            val view = find(1)
            check(view is TextPart) { "expected TextPart when selectable flips to false" }
        }
        // Damaged selectable bool (2) is rejected.
        val badBool = Writer.block().u8(6).i32(1).font(black).u8(0).u16(0).u8(2).u16(0).take()
        check(mistake(badBool) != null) { "expected refusal for selectable bool 2" }
    },
)
