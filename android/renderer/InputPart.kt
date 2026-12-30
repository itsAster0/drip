package drip.renderer

import android.annotation.SuppressLint
import android.graphics.Rect
import android.os.Build
import android.text.Editable
import android.text.InputFilter
import android.text.InputType
import android.text.Layout
import android.text.TextPaint
import android.text.TextWatcher
import android.text.method.PasswordTransformationMethod
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.widget.EditText

/** A field. It always shows what was typed, and takes the engine's value only when the engine has seen all of it. */
@SuppressLint("ViewConstructor", "AppCompatCustomView")
internal class InputPart(private val screen: Screen) : EditText(screen.context), Part, TextWatcher {
    override var node: Node? = null
    override val access = Access(this, screen)

    private var form: Form? = null

    /** A password that the user has typed, and not one that only was there. */
    val signsIn get() = form?.purpose in 2..3 && run > 0

    /** Whether this field hides its text and currently holds at least one character. */
    val hasSecretText get() = form?.hidden == true && !text.isNullOrEmpty()
    private var run = 0

    /** How long the text was after each of the last runs, or -1 when that part of it isn't as it was any more. */
    private val lengths = IntArray(16) { -1 }
    private var composing: Composing? = null
    private var byEngine = false
    private var editing = false
    private var selectQueued = false
    private var lastRun = Int.MIN_VALUE
    private var lastFrom = -1
    private var lastTo = -1
    private val natural = TextPaint()
    private val touchSlop = ViewConfiguration.get(screen.context).scaledTouchSlop
    private var touchX = 0f
    private var touchY = 0f
    private var touchAxis = 0

    private val sendSelect = Runnable {
        selectQueued = false
        val currentNode = node ?: return@Runnable
        val currentForm = form ?: return@Runnable
        if (!currentForm.hearsSelect || currentForm.hidden || byEngine || editing) return@Runnable
        val words = text ?: return@Runnable
        val from = TextPlaces.fromUtf16(words, selectionStart)
        val to = TextPlaces.fromUtf16(words, selectionEnd)
        if (run == lastRun && from == lastFrom && to == lastTo) return@Runnable
        lastRun = run
        lastFrom = from
        lastTo = to
        screen.events.selected(currentNode, run, from, to)
    }

    /** True when this focused field just grew taller and needs to be kept above the keyboard. */
    var grew = false

    init {
        background = null
        setPadding(0, 0, 0, 0)
        includeFontPadding = false
        // As every other text, it leans to where reading starts, whatever is typed.
        textAlignment = TEXT_ALIGNMENT_VIEW_START
        breakStrategy = Layout.BREAK_STRATEGY_SIMPLE
        // The engine keeps the state. Android would also write a password into the app's saved state.
        isSaveEnabled = false
        addTextChangedListener(this)
        filters = arrayOf(InputFilter { text, start, end, all, from, to ->
            val most = form?.most ?: 0
            // What the engine says is always shown.
            if (byEngine || most == 0) return@InputFilter null
            val left = maxOf(0, most - (all.length - (to - from)))
            if (left >= end - start) return@InputFilter null
            // Never half of a letter that takes two places.
            val cut = if (left > 0 && text[start + left - 1].isHighSurrogate()) left - 1 else left
            text.subSequence(start, start + cut)
        })
        setOnEditorActionListener { _, action, event ->
            val oneLine = form?.let { it.lines == 1 || it.hidden } ?: true
            // For a real keyboard, older Androids don't say what the key of this field does.
            val isNext = action == EditorInfo.IME_ACTION_NEXT || (action == EditorInfo.IME_NULL && oneLine && form?.enter == 1)
            if (isNext) {
                // A real keyboard sends the key twice, down and up.
                if (event == null || event.action == KeyEvent.ACTION_DOWN) {
                    // The form may have changed since the keyboard opened.
                    if (isFocused && nextField()?.requestFocus() != true) restart()
                }
                return@setOnEditorActionListener true
            }
            // A real keyboard sends the key twice, down and up.
            if (oneLine && (event == null || event.action == KeyEvent.ACTION_DOWN)) node?.let(screen.events::submit)
            oneLine
        }
    }

    fun show(field: Field) {
        val old = form
        val new = field.form
        form = new
        if (new.hidden || !new.hearsSelect) {
            removeCallbacks(sendSelect)
            selectQueued = false
        } else if (old == null || !old.hearsSelect) {
            lastRun = Int.MIN_VALUE
        }
        val oneLine = new.lines == 1 || new.hidden
        if (old == null || !old.typesLike(new)) setKind(new, oneLine)
        if (old == null || old.style != new.style || !old.typesLike(new) || old.lines != new.lines) setStyle(new, oneLine)
        if (old?.hint != new.hint) hint = new.hint
        if (isEnabled != new.on) isEnabled = new.on
        recolour()
        // Runs count round, so what matters is which one is ahead.
        if (field.run - run >= 0) {
            run = field.run
            setValue(field.value)
            remember()
        } else if (field.value.isEmpty() && run - field.run < lengths.size) {
            empty(lengths[field.run and lengths.size - 1])
        }
    }

    /** Sets the cursor or marked range from the engine, dropping older runs and moving out-of-range places to the end. */
    fun select(askedRun: Int, from: Int, to: Int) {
        val currentForm = form ?: return
        if (currentForm.hidden) return
        if (askedRun - run < 0) return
        val words = text ?: return
        val start = TextPlaces.toUtf16(words, from)
        val end = TextPlaces.toUtf16(words, to)
        lastRun = run
        lastFrom = TextPlaces.fromUtf16(words, start)
        lastTo = TextPlaces.fromUtf16(words, end)
        if (selectionStart == start && selectionEnd == end) return
        val was = byEngine
        byEngine = true
        setSelection(start, end)
        byEngine = was
    }

    /**
     * The engine has emptied the field, as after a tap on "send", and more letters came before that was here. Those stay. Any other
     * value would be out of date, but nobody would empty it again.
     */
    private fun empty(first: Int) {
        if (first <= 0) return
        change(0, first, "", true)
        run++
        remember()
        node?.let { screen.events.typed(it, run, text) }
    }

    private fun setKind(form: Form, oneLine: Boolean) {
        val text = InputType.TYPE_CLASS_TEXT
        val from = selectionStart
        val to = selectionEnd
        byEngine = true
        inputType = when (form.kind) {
            1 -> InputType.TYPE_CLASS_NUMBER or
                if (form.hidden) InputType.TYPE_NUMBER_VARIATION_PASSWORD else InputType.TYPE_NUMBER_FLAG_DECIMAL or InputType.TYPE_NUMBER_FLAG_SIGNED
            5 -> InputType.TYPE_CLASS_PHONE
            else -> text or when {
                form.hidden -> InputType.TYPE_TEXT_VARIATION_PASSWORD
                form.purpose == 2 || form.purpose == 3 -> InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
                form.kind == 2 -> InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS
                form.kind == 4 -> InputType.TYPE_TEXT_VARIATION_URI
                else -> 0
            } or (if (form.exact) InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS else 0) or
                (if (form.capitals) InputType.TYPE_TEXT_FLAG_CAP_SENTENCES else 0) or
                if (oneLine || form.hidden) 0 else InputType.TYPE_TEXT_FLAG_MULTI_LINE
        }
        // Without the text, a hidden phone number would be in sight.
        if (form.hidden && form.kind == 5) transformationMethod = PasswordTransformationMethod.getInstance()
        imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI or when {
            !oneLine -> EditorInfo.IME_ACTION_NONE
            form.enter == 1 -> EditorInfo.IME_ACTION_NEXT
            form.enter == 2 -> EditorInfo.IME_ACTION_DONE
            form.enter == 3 -> EditorInfo.IME_ACTION_GO
            form.enter == 4 || form.kind == 6 -> EditorInfo.IME_ACTION_SEARCH
            form.enter == 5 -> EditorInfo.IME_ACTION_SEND
            else -> EditorInfo.IME_ACTION_UNSPECIFIED
        } or if (form.exact) EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING else 0
        val hint = HINTS[form.purpose]
        if (hint != null) setAutofillHints(hint) else setAutofillHints(*emptyArray<String>())
        importantForAutofill = if (hint != null) IMPORTANT_FOR_AUTOFILL_YES else IMPORTANT_FOR_AUTOFILL_AUTO
        byEngine = false
        if (from >= 0 && to <= length()) setSelection(from, to)
    }

    private fun setStyle(form: Form, oneLine: Boolean) {
        val style = form.style
        Texts.setUp(natural, style, form.face)
        typeface = form.face
        setTextSize(TypedValue.COMPLEX_UNIT_PX, style.size)
        letterSpacing = style.spacing / style.size
        fontFeatureSettings = if (style.bits and 4 != 0) "tnum" else null
        isVerticalScrollBarEnabled = !oneLine
        if (!oneLine) scrollBarStyle = SCROLLBARS_INSIDE_OVERLAY
        setHorizontallyScrolling(oneLine)
        gravity = if (oneLine) Gravity.CENTER_VERTICAL or Gravity.START else Gravity.TOP or Gravity.START
        // As in a measured text, the letters are in the middle of their line.
        val more = if (style.lineHeight > 0) style.lineHeight - natural.fontMetricsInt.run { descent - ascent } else 0f
        setLineSpacing(more, 1f)
        setPadding(0, if (oneLine) 0 else maxOf(0, (more / 2).toInt()), 0, 0)
    }

    /** Changes only what differs, so that the cursor and the keyboard's own marks stay around it. */
    private fun setValue(value: String) {
        val text = text
        if (value.contentEquals(text)) return
        val start = value.commonPrefixWith(text).length
        var same = 0
        while (same < minOf(value.length, text.length) - start && value[value.length - 1 - same] == text[text.length - 1 - same]) {
            same++
        }
        change(start, text.length - same, value.substring(start, value.length - same), false)
    }

    private fun change(from: Int, to: Int, new: String, emptied: Boolean) {
        val change = {
            byEngine = true
            text.replace(from, to, new)
            byEngine = false
        }
        composing?.around(emptied, change) ?: change()
        lengths.fill(-1)
    }

    private fun remember() {
        lengths[run and lengths.size - 1] = text.length
    }

    /** The keyboard begins anew with what the field holds now. */
    fun restart() = screen.restartInput(this)

    // Use the same reading order and dialog boundary as Tab, but skip buttons and never wrap.
    private fun nextField(): InputPart? {
        val stops = screen.root.getFocusables(FOCUS_FORWARD)
        val here = stops.indexOf(this)
        if (here < 0) return null
        for (i in here + 1 until stops.size) {
            val field = stops[i] as? InputPart ?: continue
            if (field.isEnabled && field.isShown) return field
        }
        return null
    }

    override fun onCreateInputConnection(info: EditorInfo): InputConnection? {
        composing?.letGo()
        composing = super.onCreateInputConnection(info)?.let { Composing(it, this) }
        val action = imeOptions and EditorInfo.IME_MASK_ACTION
        if (action == EditorInfo.IME_ACTION_UNSPECIFIED || action == EditorInfo.IME_ACTION_NEXT) {
            val next = nextField() != null
            val flags = info.imeOptions and (EditorInfo.IME_MASK_ACTION or EditorInfo.IME_FLAG_NAVIGATE_NEXT).inv()
            info.imeOptions = flags or if (next) EditorInfo.IME_ACTION_NEXT or EditorInfo.IME_FLAG_NAVIGATE_NEXT
                else EditorInfo.IME_ACTION_DONE
        }
        return composing
    }

    // Android ends what it holds back in these two, and would count wrong if it was ended later.

    override fun onWindowFocusChanged(on: Boolean) {
        composing?.letGo()
        super.onWindowFocusChanged(on)
    }

    override fun onDetachedFromWindow() {
        removeCallbacks(sendSelect)
        selectQueued = false
        composing?.letGo()
        super.onDetachedFromWindow()
    }

    override fun reset() {
        super.reset()
        removeCallbacks(sendSelect)
        selectQueued = false
        lastRun = Int.MIN_VALUE
    }

    override fun recolour() {
        val form = form ?: return
        val ink = screen.colours.of(form.style.colour)
        if (currentTextColor != ink) {
            setTextColor(ink)
            if (Build.VERSION.SDK_INT >= 29) From29.cursor(this, ink)
        }
        val hint = screen.colours.of(form.hintColour)
        if (currentHintTextColor != hint) setHintTextColor(hint)
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        // The table can have changed while the field was nowhere.
        recolour()
    }

    /** The part that changes and where it is, only until it has changed. */
    private var old = ""
    private var oldAt = 0

    override fun beforeTextChanged(text: CharSequence, start: Int, count: Int, after: Int) {
        if (byEngine) return
        editing = true
        old = text.substring(start, start + count)
        oldAt = start
    }

    // `TextView` has one with this name too, so it's called twice.
    override fun onTextChanged(text: CharSequence, start: Int, before: Int, count: Int) = Unit

    override fun afterTextChanged(text: Editable) {
        if (byEngine) return
        run++
        // A keyboard writes the whole word again for each letter. What comes before the first other letter is as it was.
        var same = oldAt
        while (same < text.length && same - oldAt < old.length && old[same - oldAt] == text[same]) same++
        old = ""
        for (i in lengths.indices) if (lengths[i] > same) lengths[i] = -1
        remember()
        node?.let { screen.events.typed(it, run, text) }
        editing = false
    }

    override fun onSelectionChanged(start: Int, end: Int) {
        super.onSelectionChanged(start, end)
        val currentForm = form ?: return
        if (!currentForm.hearsSelect || currentForm.hidden || byEngine) return
        if (!selectQueued) {
            selectQueued = true
            post(sendSelect)
        }
    }

    /** The enter key of a real keyboard went down in this field, and hasn't come up again. */
    private var entering = false

    private fun isEnter(code: Int) = code == KeyEvent.KEYCODE_ENTER || code == KeyEvent.KEYCODE_NUMPAD_ENTER

    // It moves the focus when it goes down, so the rest of the same press comes to another field. There Android would go on once more.
    override fun onKeyDown(code: Int, event: KeyEvent): Boolean {
        if (isEnter(code)) {
            if (event.repeatCount == 0) entering = true else if (!entering) return true
        }
        return super.onKeyDown(code, event)
    }

    override fun onKeyUp(code: Int, event: KeyEvent): Boolean {
        if (isEnter(code)) {
            if (!entering) return true
            entering = false
        }
        return super.onKeyUp(code, event)
    }

    override fun onFocusChanged(on: Boolean, direction: Int, from: Rect?) {
        entering = false
        if (!on) grew = false
        composing?.letGo()
        super.onFocusChanged(on, direction, from)
        if (!screen.quiet) node?.let { screen.events.focus(it, on) }
    }

    override fun onSizeChanged(w: Int, h: Int, oldW: Int, oldH: Int) {
        super.onSizeChanged(w, h, oldW, oldH)
        if (isFocused && oldH > 0 && h > oldH) grew = true
    }

    /** Brings the field (or its cursor line if taller than the viewport) into sight above the keyboard. */
    fun keepInSight(immediate: Boolean = true) {
        val target = (parent as? BoxPart) ?: this
        val scroll = generateSequence(parent) { it.parent }.filterIsInstance<ScrollPart>().firstOrNull { !it.across }
        if (scroll != null && target.height > scroll.height && layout != null) {
            val cursor = selectionEnd.coerceIn(0, text.length)
            val line = layout.getLineForOffset(cursor)
            val top = (layout.getLineTop(line) + totalPaddingTop - scrollY).coerceIn(0, height)
            val bottom = (layout.getLineBottom(line) + totalPaddingTop - scrollY).coerceIn(top, height)
            requestRectangleOnScreen(Rect(0, top, width, bottom), immediate)
        } else {
            target.requestRectangleOnScreen(Rect(0, 0, target.width, target.height), immediate)
        }
    }

    private fun hasAcrossParent(): Boolean {
        var step = parent
        while (step != null) {
            if (step is ScrollPart && step.sideways && step.canMove) return true
            if (step is BoxPart && step.dragAxes and DRAG_ACROSS != 0) return true
            step = step.parent
        }
        return false
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        val multi = form?.let { it.lines != 1 && !it.hidden } == true
        if (multi && (canScrollVertically(-1) || canScrollVertically(1))) {
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    touchX = event.rawX
                    touchY = event.rawY
                    touchAxis = 0
                    parent?.requestDisallowInterceptTouchEvent(true)
                }
                MotionEvent.ACTION_MOVE -> {
                    if (touchAxis == 0) {
                        val moveX = event.rawX - touchX
                        val moveY = event.rawY - touchY
                        val across = kotlin.math.abs(moveX)
                        val down = kotlin.math.abs(moveY)
                        if (across > touchSlop && across > down && hasAcrossParent()) {
                            touchAxis = 1
                            parent?.requestDisallowInterceptTouchEvent(false)
                            return true
                        }
                        if (down > touchSlop && (down >= across || !hasAcrossParent())) {
                            if ((moveY > 0f && !canScrollVertically(-1)) || (moveY < 0f && !canScrollVertically(1))) {
                                parent?.requestDisallowInterceptTouchEvent(false)
                            } else {
                                touchAxis = 2
                            }
                        }
                    } else if (touchAxis == 1) {
                        parent?.requestDisallowInterceptTouchEvent(false)
                        return true
                    }
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    touchAxis = 0
                    parent?.requestDisallowInterceptTouchEvent(false)
                }
            }
        }
        return super.onTouchEvent(event)
    }

    // `EditText` asks for a layout when its text or its style changes. The engine has given it a place already, so it only
    // needs to do its own part again, once for each frame, and nobody above it has to know.
    private var waiting = false

    override fun requestLayout() {
        forceLayout()
        if (!waiting && isLaidOut) {
            waiting = true
            postOnAnimation(again)
        }
    }

    private val again = Runnable {
        waiting = false
        if (isLayoutRequested) fill(left, top, width, height)
    }

    override fun getAccessibilityClassName(): CharSequence = "android.widget.EditText"

    override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        access.fill(info)
        // A description would hide what is typed. The name of a field belongs where its hint is.
        val label = contentDescription
        if (!label.isNullOrEmpty()) {
            info.contentDescription = null
            info.hintText = label
            if (text.isEmpty()) info.text = label
        }
    }

    private companion object {
        /** The names that Android's password managers know, by what a field is for. */
        val HINTS = arrayOf(null, AUTOFILL_HINT_USERNAME, AUTOFILL_HINT_PASSWORD, "newPassword", "smsOTPCode")
    }
}
