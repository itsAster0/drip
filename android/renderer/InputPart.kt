package drip.renderer

import android.annotation.SuppressLint
import android.graphics.Rect
import android.os.Build
import android.os.SystemClock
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
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.widget.EditText

/** A field. It always shows what was typed, and takes the engine's value only when the engine has seen all of it. */
@SuppressLint("ViewConstructor", "AppCompatCustomView")
internal class InputPart(private val screen: Screen) : EditText(screen.context), Part, TextWatcher {
    override var node: Node? = null
    override val access = Access(this, screen)

    private var form: Form? = null

    /** A password that the user has typed, and not one that only was there. */
    val signsIn get() = form?.purpose in 2..3 && run > 0
    private var run = 0
    private var typed = 0L
    private var byEngine = false
    private val natural = TextPaint()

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
            // Android goes to the next field by itself.
            if (action == EditorInfo.IME_ACTION_NEXT) return@setOnEditorActionListener false
            val oneLine = form?.lines == 1
            // A real keyboard sends the key twice, down and up.
            if (oneLine && (event == null || event.action == KeyEvent.ACTION_DOWN)) node?.let(screen.events::submit)
            oneLine
        }
    }

    fun show(field: Field) {
        val old = form
        val new = field.form
        form = new
        val oneLine = new.lines == 1
        if (old == null || !old.typesLike(new)) setKind(new, oneLine)
        if (old == null || old.style != new.style || !old.typesLike(new) || old.lines != new.lines) setStyle(new, oneLine)
        if (old?.hint != new.hint) hint = new.hint
        if (isEnabled != new.on) isEnabled = new.on
        recolour()
        // Runs count round, so what matters is which one is ahead.
        if (field.run - run >= 0) {
            run = field.run
            setValue(field.value)
        }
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
            // Then Android asks whether there is a field below, and says "next" or "done".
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
        val composed = BaseInputConnection.getComposingSpanStart(text) >= 0
        byEngine = true
        text.replace(start, text.length - same, value, start, value.length - same)
        byEngine = false
        // The word that was being composed is gone. Some keyboards, such as Samsung's, would write all of it again with the
        // next letter, unless they begin anew. That cuts off a letter on its way, so it isn't done while somebody types.
        val gone = composed && BaseInputConnection.getComposingSpanStart(text) < 0
        if (gone && SystemClock.uptimeMillis() - typed > PAUSE) screen.restartInput(this)
    }

    override fun recolour() {
        val form = form ?: return
        val ink = screen.colours.of(form.style.colour)
        if (currentTextColor != ink) {
            setTextColor(ink)
            if (Build.VERSION.SDK_INT >= 29) textCursorDrawable = textCursorDrawable?.mutate()?.apply { setTint(ink) }
        }
        val hint = screen.colours.of(form.hintColour)
        if (currentHintTextColor != hint) setHintTextColor(hint)
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        // The table can have changed while the field was nowhere.
        recolour()
    }

    override fun beforeTextChanged(text: CharSequence, start: Int, count: Int, after: Int) = Unit
    override fun onTextChanged(text: CharSequence, start: Int, before: Int, count: Int) = Unit

    override fun afterTextChanged(text: Editable) {
        if (byEngine) return
        run++
        typed = SystemClock.uptimeMillis()
        node?.let { screen.events.typed(it, run, text) }
    }

    override fun onFocusChanged(on: Boolean, direction: Int, from: Rect?) {
        super.onFocusChanged(on, direction, from)
        if (!screen.quiet) node?.let { screen.events.focus(it, on) }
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
        /** Longer than from one letter to the next, and shorter than the way from the last letter to a button, in ms. */
        const val PAUSE = 200

        /** The names that Android's password managers know, by what a field is for. */
        val HINTS = arrayOf(null, AUTOFILL_HINT_USERNAME, AUTOFILL_HINT_PASSWORD, "newPassword", "smsOTPCode")
    }
}
