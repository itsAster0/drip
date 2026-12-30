package drip.renderer

import android.graphics.Canvas
import android.graphics.Path
import android.graphics.RectF
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.style.ClickableSpan
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.SoundEffectConstants
import android.view.View
import android.view.ViewConfiguration
import kotlin.math.abs

/** The links in one text: which one a finger, a key or a screen reader means. */
internal class Links(private val part: TextPart, private val screen: Screen) {
    private val all get() = part.lines?.links.orEmpty()

    /**
     * The one under the finger, by its number and its words. The text can become another one meanwhile, and then this link has moved or is gone.
     */
    private var touched: Pair<Int, String>? = null
    private val held get() = touched?.let { it -> all.firstOrNull { link -> named(link) == it } }

    private fun named(link: Lines.Link) = part.lines!!.layout.text.let {
        link.number to it.subSequence(link.start, minOf(link.end, it.length)).toString()
    }

    /** The one that the keyboard is at. */
    private var at = -1
        get() = minOf(field, all.size - 1)
    private var downX = 0f
    private var downY = 0f
    private val shape = Path()

    /** Letters are smaller than a finger, so a touch this close to a link counts too. */
    private val near get() = 12 * screen.unit

    private fun follow(link: Lines.Link) {
        part.playSoundEffect(SoundEffectConstants.CLICK)
        part.node?.let { screen.events.link(it, link.number) }
    }

    fun touched(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                touched = named(closest(event.x, event.y) ?: return false)
                downX = event.x
                downY = event.y
            }
            MotionEvent.ACTION_MOVE -> {
                val far = ViewConfiguration.get(part.context).scaledTouchSlop
                if (abs(event.x - downX) > far || abs(event.y - downY) > far) touched = null
            }
            MotionEvent.ACTION_UP -> {
                held?.let(::follow)
                touched = null
            }
            MotionEvent.ACTION_CANCEL -> touched = null
            else -> return false
        }
        part.invalidate()
        return true
    }

    private fun closest(x: Float, y: Float): Lines.Link? {
        val lines = part.lines ?: return null
        // A link alone can use all the room that its part has.
        lines.links.singleOrNull()?.let {
            if (it.end - it.start == lines.layout.text.length && !lines.hasPictures) return it
        }
        val left = x - lines.shift(part.width)
        fun far(link: Lines.Link) = places(lines, link).minOf {
            maxOf(it.left - left, left - it.right, 0f) + maxOf(it.top - y, y - it.bottom, 0f)
        }
        return lines.links.minByOrNull(::far)?.takeIf { far(it) <= near }
    }

    /** One for each line that the link is on. */
    private fun places(lines: Lines, link: Lines.Link): List<RectF> {
        val layout = lines.layout
        val end = minOf(link.end, layout.text.length)
        return (layout.getLineForOffset(link.start)..layout.getLineForOffset(end)).map { line ->
            layout.getSelectionPath(maxOf(link.start, layout.getLineStart(line)), minOf(end, layout.getLineVisibleEnd(line)), shape)
            RectF().also { shape.computeBounds(it, true) }.apply { if (isEmpty) set(-1e6f, -1e6f, -1e6f, -1e6f) }
        }
    }

    fun draw(canvas: Canvas, lines: Lines) {
        val link = held ?: all.getOrNull(at) ?: return
        lines.layout.getSelectionPath(link.start, minOf(link.end, lines.layout.text.length), shape)
        val paint = screen.fill
        paint.color = screen.colours.of(lines.paragraph.pieces.first { it.link == link.number }.style.colour)
        paint.alpha = 0x33
        canvas.drawPath(shape, paint)
    }

    fun focused(on: Boolean, direction: Int) {
        at = if (!on) -1 else if (direction == View.FOCUS_BACKWARD) all.size - 1 else 0
        part.invalidate()
    }

    /** Tab goes through all links before it goes on, and Enter follows one. */
    fun pressed(code: Int, event: KeyEvent): Boolean {
        val step = when (code) {
            KeyEvent.KEYCODE_TAB -> if (event.isShiftPressed) -1 else 1
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER, KeyEvent.KEYCODE_SPACE, KeyEvent.KEYCODE_DPAD_CENTER -> 0
            else -> return false
        }
        if (step == 0) {
            if (event.repeatCount == 0) all.getOrNull(at)?.let(::follow)
            return true
        }
        if (at + step !in all.indices) return false
        at += step
        part.invalidate()
        return true
    }

    private var spokenOf: Lines? = null
    private var spoken: CharSequence = ""

    /** A screen reader finds these and lists them by itself. For its tap Android looks for the same span again, so they have to stay. */
    fun spoken(): CharSequence {
        val lines = part.lines ?: return ""
        if (lines === spokenOf) return spoken
        spokenOf = lines
        val text = SpannableStringBuilder()
        var activeLink = 0
        var linkStart = 0
        for (piece in lines.paragraph.pieces) {
            val start = text.length
            text.append(piece.text)
            val end = text.length
            if (piece.link != activeLink) {
                if (activeLink != 0 && start > linkStart) {
                    val found = lines.links.firstOrNull { it.number == activeLink }
                    if (found != null) {
                        val span = object : ClickableSpan() {
                            override fun onClick(view: View) = follow(found)
                        }
                        text.setSpan(span, linkStart, start, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                    }
                }
                activeLink = piece.link
                linkStart = start
            }
            if (piece.link == 0) linkStart = end
        }
        if (activeLink != 0 && text.length > linkStart) {
            val found = lines.links.firstOrNull { it.number == activeLink }
            if (found != null) {
                val span = object : ClickableSpan() {
                    override fun onClick(view: View) = follow(found)
                }
                text.setSpan(span, linkStart, text.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            }
        }
        spoken = text
        return text
    }
}
