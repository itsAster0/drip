package drip.renderer

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.text.Layout
import android.text.Selection
import android.text.Spannable
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.TextUtils
import android.text.style.ClickableSpan
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.SoundEffectConstants
import android.view.View
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.TextView
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.max

/**
 * A text or paragraph that the user can mark and copy using Android's own selection handles and menu.
 * Allocated only when `selectable: true` is asked for.
 */
internal class SelectableTextPart(private val screen: Screen) : TextView(screen.context), Part {
    override var node: Node? = null
    override val access = Access(this, screen)

    private var fade: Fade? = null
    private var inlineBitmaps: HashMap<String, Bitmap>? = null
    private var downX = 0f
    private var downY = 0f
    private var movedFar = false
    private var hadSelectionOnDown = false
    private val linkShape = Path()
    private var spokenOf: Lines? = null
    private var spokenText: CharSequence = ""

    init {
        setTextIsSelectable(true)
        background = null
        setPadding(0, 0, 0, 0)
        includeFontPadding = false
        isVerticalScrollBarEnabled = false
        isHorizontalScrollBarEnabled = false
        setHorizontallyScrolling(false)
        breakStrategy = Layout.BREAK_STRATEGY_SIMPLE
        hyphenationFrequency = Layout.HYPHENATION_FREQUENCY_NONE
    }

    var lines: Lines? = null
        set(value) {
            val previous = field
            val wordsChanged = previous?.words != value?.words
            val layoutTextChanged = previous?.layout?.text?.toString() != value?.layout?.text?.toString()
            val sameParagraph = previous != null && value != null && previous.paragraph == value.paragraph
            field = value
            if (value == null) {
                clearSelectionNow()
                inlineBitmaps = null
                setText("")
                access.weigh()
                return
            }
            if (layoutTextChanged) {
                clearSelectionNow()
            }
            if (!sameParagraph || layoutTextChanged) {
                applyLines(value)
            }
            loadInlinePictures(value)
            access.weigh()
            if (screen.spoken && wordsChanged) access.changed(AccessibilityEvent.CONTENT_CHANGE_TYPE_TEXT)
        }

    private fun applyLines(value: Lines) {
        val paragraph = value.paragraph
        val only = paragraph.pieces.singleOrNull()?.takeIf { it.picture == null }
        val style = only?.style ?: paragraph.style
        typeface = value.layout.paint.typeface
        setTextSize(TypedValue.COMPLEX_UNIT_PX, style.size)
        letterSpacing = style.spacing / style.size
        paintFlags = (paintFlags and (Paint.UNDERLINE_TEXT_FLAG or Paint.STRIKE_THRU_TEXT_FLAG).inv()) or
            (if (style.bits and 1 != 0) Paint.UNDERLINE_TEXT_FLAG else 0) or
            (if (style.bits and 2 != 0) Paint.STRIKE_THRU_TEXT_FLAG else 0)
        fontFeatureSettings = if (style.bits and 4 != 0) "tnum" else null
        setTextColor(screen.colours.of(value.ink))
        gravity = when (value.lean) {
            0.5f -> Gravity.CENTER_HORIZONTAL or Gravity.TOP
            1f -> Gravity.RIGHT or Gravity.TOP
            else -> Gravity.LEFT or Gravity.TOP
        }
        maxLines = if (paragraph.lines > 0) paragraph.lines else Int.MAX_VALUE
        ellipsize = if (paragraph.lines > 0) TextUtils.TruncateAt.END else null
        setText(value.layout.text, BufferType.SPANNABLE)
        // Parent groups ignore requestLayout(), so rebuild TextView's layout at our exact box right away.
        if (width > 0 && height > 0) fill(left, top, width, height)
    }

    private fun loadInlinePictures(value: Lines) {
        if (!value.hasPictures) {
            inlineBitmaps = null
            return
        }
        val needed = HashMap<String, Int>()
        for (piece in value.paragraph.pieces) {
            val picture = piece.picture ?: continue
            val size = max(1, ceil(max(picture.width, picture.height)).toInt())
            val before = needed[picture.source] ?: 0
            if (size > before) needed[picture.source] = size
        }
        val map = inlineBitmaps ?: HashMap<String, Bitmap>(needed.size).also { inlineBitmaps = it }
        map.keys.retainAll(needed.keys)
        for ((source, size) in needed) {
            val existing = map[source]
            if (existing != null && max(existing.width, existing.height) >= size) continue
            screen.pictures.get(source, size) { found ->
                val current = lines ?: return@get
                if (node == null || !current.hasPictures) return@get
                if (current.paragraph.pieces.none { it.picture?.source == source }) return@get
                if (found != null) {
                    (inlineBitmaps ?: HashMap<String, Bitmap>().also { inlineBitmaps = it })[source] = found.bitmap
                    invalidate()
                }
            }
        }
    }

    private fun clearSelectionNow() {
        (text as? Spannable)?.let { Selection.removeSelection(it) }
        if (hasFocus()) clearFocus()
    }

    fun showOpacity(target: Float, motion: Motion?) {
        if (fade == null && target == 1f && alpha == 1f && motion == null) return
        (fade ?: Fade(this, screen).also { fade = it }).show(target, motion)
    }

    fun followOpacity(list: List<Follow>) {
        if (fade == null && list.none { it.what == Follow.OPACITY }) return
        (fade ?: Fade(this, screen).also { fade = it }).follow(list)
    }

    fun finishMoving() {
        fade?.finishMoving()
    }

    override fun recolour() {
        val current = lines ?: return
        setTextColor(screen.colours.of(current.ink))
        if (current.paragraph.pieces.size > 1 || current.links.isNotEmpty() || Colours.inTable(current.ink)) {
            invalidate()
        } else if (current.paragraph.pieces.any { Colours.inTable(it.style.behind) }) {
            invalidate()
        } else if (current.hasPictures && current.paragraph.pieces.any { it.picture != null && Colours.inTable(it.picture.tint) }) {
            invalidate()
        }
    }

    override fun onDraw(canvas: Canvas) {
        val current = lines
        if (current != null && current.hasPictures) {
            InlinePictureSpan.activeBitmaps = inlineBitmaps
            try {
                super.onDraw(canvas)
            } finally {
                InlinePictureSpan.activeBitmaps = null
            }
        } else {
            super.onDraw(canvas)
        }
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                downX = event.x
                downY = event.y
                movedFar = false
                hadSelectionOnDown = hasSelection()
            }
            MotionEvent.ACTION_MOVE -> {
                val slop = ViewConfiguration.get(context).scaledTouchSlop
                if (abs(event.x - downX) > slop || abs(event.y - downY) > slop) movedFar = true
            }
        }
        val handled = super.onTouchEvent(event)
        if (event.actionMasked == MotionEvent.ACTION_UP && !movedFar && !hadSelectionOnDown && !hasSelection()) {
            val hit = closestLink(event.x, event.y)
            if (hit != null) {
                playSoundEffect(SoundEffectConstants.CLICK)
                node?.let { screen.events.link(it, hit.number) }
            } else {
                tapAround()
            }
        }
        return handled
    }

    private fun closestLink(x: Float, y: Float): Lines.Link? {
        val current = lines ?: return null
        if (current.links.isEmpty()) return null
        val textLayout = layout ?: return null
        val near = 12 * screen.unit
        val localX = x - totalPaddingLeft + scrollX
        val localY = y - totalPaddingTop + scrollY
        fun distance(link: Lines.Link): Float {
            val end = minOf(link.end, textLayout.text.length)
            if (link.start >= end) return Float.POSITIVE_INFINITY
            var best = Float.POSITIVE_INFINITY
            val firstLine = textLayout.getLineForOffset(link.start)
            val lastLine = textLayout.getLineForOffset(end)
            for (line in firstLine..lastLine) {
                val from = maxOf(link.start, textLayout.getLineStart(line))
                val to = minOf(end, textLayout.getLineVisibleEnd(line))
                textLayout.getSelectionPath(from, to, linkShape)
                val bounds = RectF()
                linkShape.computeBounds(bounds, true)
                if (!bounds.isEmpty) {
                    val gap = maxOf(bounds.left - localX, localX - bounds.right, 0f) +
                        maxOf(bounds.top - localY, localY - bounds.bottom, 0f)
                    if (gap < best) best = gap
                }
            }
            return best
        }
        return current.links.minByOrNull(::distance)?.takeIf { distance(it) <= near }
    }

    private fun tapAround(): Boolean {
        var around = parent
        while (around is View && !around.isClickable) around = around.parent
        return (around as? BoxPart)?.performClick() ?: false
    }

    override fun onDetachedFromWindow() {
        clearSelectionNow()
        super.onDetachedFromWindow()
    }

    override fun reset() {
        clearSelectionNow()
        fade?.reset()
        alpha = 1f
        translationX = 0f
        translationY = 0f
        inlineBitmaps = null
        spokenOf = null
        spokenText = ""
        lines = null
        access.says(null)
    }

    override fun getAccessibilityClassName(): CharSequence = access.className ?: "android.widget.TextView"

    override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        access.fill(info)
        val current = lines ?: return
        if (current.links.isNotEmpty()) {
            info.text = spokenLinks(current)
        } else {
            info.text = current.words
        }
    }

    private fun spokenLinks(current: Lines): CharSequence {
        if (current === spokenOf) return spokenText
        spokenOf = current
        val builder = SpannableStringBuilder()
        var activeLink = 0
        var linkStart = 0
        for (piece in current.paragraph.pieces) {
            val start = builder.length
            builder.append(piece.text)
            val end = builder.length
            if (piece.link != activeLink) {
                if (activeLink != 0 && start > linkStart) {
                    val found = current.links.firstOrNull { it.number == activeLink }
                    if (found != null) {
                        val span = object : ClickableSpan() {
                            override fun onClick(view: View) {
                                playSoundEffect(SoundEffectConstants.CLICK)
                                node?.let { screen.events.link(it, found.number) }
                            }
                        }
                        builder.setSpan(span, linkStart, start, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                    }
                }
                activeLink = piece.link
                linkStart = start
            }
            if (piece.link == 0) linkStart = end
        }
        if (activeLink != 0 && builder.length > linkStart) {
            val found = current.links.firstOrNull { it.number == activeLink }
            if (found != null) {
                val span = object : ClickableSpan() {
                    override fun onClick(view: View) {
                        playSoundEffect(SoundEffectConstants.CLICK)
                        node?.let { screen.events.link(it, found.number) }
                    }
                }
                builder.setSpan(span, linkStart, builder.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            }
        }
        spokenText = builder
        return builder
    }
}
