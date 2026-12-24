package drip.renderer

import android.annotation.SuppressLint
import android.graphics.Rect
import android.os.Build
import android.text.Editable
import android.text.InputType
import android.text.Layout
import android.text.TextPaint
import android.text.TextWatcher
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.EditorInfo
import android.widget.EditText

/** A field. It always shows what was typed, and takes the engine's value only when the engine has seen all of it. */
@SuppressLint("ViewConstructor", "AppCompatCustomView")
internal class InputPart(private val screen: Screen) : EditText(screen.context), Part, TextWatcher {
    override var node: Node? = null
    override val access = Access(this, screen)

    private var form: Form? = null
    private var run = 0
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
        setOnEditorActionListener { _, _, event ->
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
        if (old == null || old.kind != new.kind || (old.lines == 1) != oneLine) setKind(new.kind, oneLine)
        if (old == null || old.style != new.style || old.kind != new.kind || old.lines != new.lines) setStyle(new, oneLine)
        if (old?.hint != new.hint) hint = new.hint
        if (isEnabled != new.on) isEnabled = new.on
        recolour()
        // Runs count round, so what matters is which one is ahead.
        if (field.run - run >= 0) {
            run = field.run
            setValue(field.value)
        }
    }

    private fun setKind(kind: Int, oneLine: Boolean) {
        val text = InputType.TYPE_CLASS_TEXT
        val from = selectionStart
        val to = selectionEnd
        byEngine = true
        inputType = when (kind) {
            1 -> InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_DECIMAL or InputType.TYPE_NUMBER_FLAG_SIGNED
            2 -> text or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS
            3 -> text or InputType.TYPE_TEXT_VARIATION_PASSWORD
            4 -> text or InputType.TYPE_TEXT_VARIATION_URI
            5 -> InputType.TYPE_CLASS_PHONE
            else -> if (oneLine) text else text or InputType.TYPE_TEXT_FLAG_MULTI_LINE
        }
        imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI or when {
            kind == 6 -> EditorInfo.IME_ACTION_SEARCH
            oneLine -> EditorInfo.IME_ACTION_DONE
            else -> EditorInfo.IME_ACTION_NONE
        } or if (kind == 3) EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING else 0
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
        byEngine = true
        text.replace(start, text.length - same, value, start, value.length - same)
        byEngine = false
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
}
