package drip.renderer

import android.animation.ValueAnimator
import android.graphics.BlurMaskFilter
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Shader
import android.os.Build
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.SoundEffectConstants
import android.view.accessibility.AccessibilityEvent
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin

/** A box: fill, border, corners, shadow, taps and drags. */
internal open class BoxPart(screen: Screen) : Group(screen) {
    @Suppress("LeakingThis")
    override val access = Access(this, screen)

    private var look = Look.PLAIN
    private var motion: Motion? = null

    /** What is drawn now, and where it goes: the look, or how that is while pressed. [part] of the way from [from] is done. */
    private val now = Look.PLAIN.numbers.copyOf()
    private val from = FloatArray(now.size)
    private val to = Look.PLAIN.numbers.copyOf()
    private val fromColours = IntArray(4)
    private val toColours = LongArray(4)
    private var part = 1f
    private var moving: ValueAnimator? = null

    // Made from the look and the size when they change, so that drawing makes nothing.
    private var stale = true
    private var even = true
    private val outline = Path()
    private val edge = Path()
    private val inside = Path()
    private val radii = FloatArray(8)
    private var blur: BlurMaskFilter? = null
    private var blurred = 0f
    private var gradient: Shader? = null
    private var gradientColours = -1
    private var glass: Glass? = null

    private var drag: Drag? = null

    init {
        setWillNotDraw(true)
    }

    fun show(new: Look, motion: Motion?) {
        look = new
        this.motion = motion
        val seesThrough = new.numbers[Look.BEHIND] > 0 && Build.VERSION.SDK_INT >= 31
        if (seesThrough != (glass != null)) {
            glass = if (seesThrough) Glass(this) else null
            if (seesThrough) screen.glasses += this else screen.glasses -= this
        }
        go(motion)
    }

    /** Goes to the look from whatever is shown now, also from the middle of another motion. */
    private fun go(motion: Motion?) {
        now.copyInto(from)
        for (i in fromColours.indices) fromColours[i] = colour(i)
        look.numbers.copyInto(to)
        look.colours.copyInto(toColours)
        look.pressed?.takeIf { isPressed }?.let {
            to[Look.OPACITY] = it.opacity
            to[Look.SCALE] = it.scale
            toColours[Look.FILL] = it.fill
        }
        moving?.cancel()
        moving = null
        if (motion == null || !ValueAnimator.areAnimatorsEnabled()) return step(1f)
        step(0f)
        moving = motion.start(::step)
    }

    private fun step(new: Float) {
        part = new
        for (i in now.indices) {
            // A spring goes too far before it comes back, and only these two may be below zero.
            val value = if (new == 1f) to[i] else from[i] + (to[i] - from[i]) * new
            now[i] = if (i == Look.ANGLE || i == Look.DOWN) value else max(0f, value)
        }
        alpha = min(1f, now[Look.OPACITY])
        scaleX = now[Look.SCALE]
        scaleY = now[Look.SCALE]
        stale = true
        gradient = null
        setWillNotDraw(new == 1f && glass == null && toColours.all { it == 0L })
        invalidate()
    }

    private fun colour(which: Int): Int {
        val goal = screen.colours.of(toColours[which])
        return if (part == 1f) goal else mix(fromColours[which], goal, part.coerceIn(0f, 1f))
    }

    fun recordGlass() {
        if (Build.VERSION.SDK_INT >= 31) glass?.record(screen.root, now[Look.BEHIND])
    }

    override fun recolour() {
        if (toColours.any(Colours::inTable)) invalidate()
    }

    override fun onSizeChanged(width: Int, height: Int, oldWidth: Int, oldHeight: Int) {
        stale = true
        gradient = null
    }

    private fun refresh() {
        stale = false
        val c = Look.CORNERS
        even = now[c] == now[c + 1] && now[c] == now[c + 2] && now[c] == now[c + 3]
        if (!even) {
            trace(outline, 0f)
            trace(edge, now[Look.BORDER] / 2)
        }
        if (look.cutOff) trace(inside, now[Look.BORDER])
        if (blurred != now[Look.BLUR]) {
            blurred = now[Look.BLUR]
            // As in CSS, the deviation is half of the blur. Android makes its own number into 0.57735 of it, and a half.
            val radius = (blurred / 2 - 0.5f) / 0.57735f
            blur = if (radius > 0) BlurMaskFilter(radius, BlurMaskFilter.Blur.NORMAL) else null
        }
    }

    private fun trace(path: Path, inset: Float) {
        for (i in 0..3) {
            val radius = max(0f, min(now[Look.CORNERS + i], min(width, height) / 2f) - inset)
            radii[i * 2] = radius
            radii[i * 2 + 1] = radius
        }
        path.rewind()
        path.addRoundRect(inset, inset, max(inset, width - inset), max(inset, height - inset), radii, Path.Direction.CW)
    }

    private fun shape(canvas: Canvas, path: Path, inset: Float, paint: Paint) {
        if (even) {
            val radius = max(0f, min(now[Look.CORNERS], min(width, height) / 2f) - inset)
            canvas.drawRoundRect(inset, inset, width - inset, height - inset, radius, radius, paint)
        } else {
            canvas.drawPath(path, paint)
        }
    }

    override fun onDraw(canvas: Canvas) {
        if (stale) refresh()
        val shadow = colour(Look.SHADOW)
        // Android 8 can't blur while the graphics chip draws, and a hard edge looks worse than no shadow.
        val able = blur == null || Build.VERSION.SDK_INT >= 28
        if (able && shadow ushr 24 != 0 && (now[Look.BLUR] > 0 || now[Look.DOWN] != 0f)) {
            val paint = screen.shadow
            paint.color = shadow
            paint.maskFilter = blur
            canvas.translate(0f, now[Look.DOWN])
            shape(canvas, outline, 0f, paint)
            canvas.translate(0f, -now[Look.DOWN])
        }
        if (Build.VERSION.SDK_INT >= 31) glass?.let { glass ->
            trace(glass.shape, 0f)
            glass.draw(canvas)
        }
        val fill = colour(Look.FILL)
        val second = toColours[Look.SECOND] != 0L
        if (fill ushr 24 != 0 || second) {
            val paint = screen.fill
            paint.color = fill
            if (second) {
                if (gradient == null || gradientColours != screen.colours.version) gradient = gradient(fill)
                paint.alpha = 255
                paint.shader = gradient
            }
            shape(canvas, outline, 0f, paint)
            paint.shader = null
        }
        val border = now[Look.BORDER]
        val line = colour(Look.EDGE)
        if (border > 0 && line ushr 24 != 0) {
            val paint = screen.line
            paint.color = line
            paint.strokeWidth = border
            paint.strokeCap = Paint.Cap.BUTT
            paint.strokeJoin = Paint.Join.MITER
            shape(canvas, edge, border / 2, paint)
        }
    }

    /** The angle is as in CSS: 0 goes up, 90 to the right, and the ends of the line reach the corners. */
    private fun gradient(fill: Int): Shader {
        gradientColours = screen.colours.version
        val angle = Math.toRadians(now[Look.ANGLE].toDouble())
        val x = sin(angle).toFloat()
        val y = -cos(angle).toFloat()
        val second = colour(Look.SECOND)
        val half = (abs(width * x) + abs(height * y)) / 2
        val middleX = width / 2f
        val middleY = height / 2f
        return LinearGradient(
            middleX - x * half, middleY - y * half, middleX + x * half, middleY + y * half,
            mix(fill, second, 0f), mix(fill, second, 1f), Shader.TileMode.CLAMP,
        )
    }

    override fun dispatchDraw(canvas: Canvas) {
        if (!look.cutOff) return super.dispatchDraw(canvas)
        if (stale) refresh()
        val saved = canvas.save()
        canvas.clipPath(inside)
        super.dispatchDraw(canvas)
        canvas.restoreToCount(saved)
    }

    // Taps. Android's own code decides what is one, waits with the press inside a scroll, and answers a keyboard and a screen
    // reader as well.

    fun hears(bits: Int) {
        isClickable = bits and TAP != 0
        isLongClickable = bits and LONG != 0
        // Without this, a box that stops hearing under a finger would never let go.
        if (!isClickable && !isLongClickable) isPressed = false
        val axes = bits and (DRAG_ACROSS or DRAG_DOWN)
        isNestedScrollingEnabled = axes != 0
        drag = if (axes == 0) null else drag?.takeIf { it.axes == axes } ?: Drag(this, screen, axes)
    }

    /** Whether a finger can move something across it, as in a slider. */
    val slides get() = (drag?.axes ?: 0) and DRAG_ACROSS != 0

    override fun shouldDelayChildPressedState() = false

    override fun performClick(): Boolean {
        super.performClick()
        // Android does this only for a listener.
        playSoundEffect(SoundEffectConstants.CLICK)
        node?.let(screen.events::tap)
        return true
    }

    override fun performLongClick(): Boolean {
        sendAccessibilityEvent(AccessibilityEvent.TYPE_VIEW_LONG_CLICKED)
        performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        node?.let(screen.events::long)
        return true
    }

    override fun setPressed(pressed: Boolean) {
        val before = isPressed
        super.setPressed(pressed)
        // It shows at once, and goes back the way the look goes.
        if (before != isPressed && look.pressed != null) go(if (isPressed) null else motion)
    }

    /** The parts inside have no press of their own. */
    override fun dispatchSetPressed(pressed: Boolean) = Unit

    override fun onInterceptTouchEvent(event: MotionEvent) = drag?.follow(event) ?: false

    override fun onTouchEvent(event: MotionEvent): Boolean {
        val drag = drag ?: return super.onTouchEvent(event)
        val before = drag.on
        if (drag.follow(event) || before) {
            if (!before) {
                val end = MotionEvent.obtain(event)
                end.action = MotionEvent.ACTION_CANCEL
                super.onTouchEvent(end)
                end.recycle()
            }
            return true
        }
        super.onTouchEvent(event)
        return true
    }

    override fun reset() {
        super.reset()
        hears(0)
        show(Look.PLAIN, null)
    }

    private companion object {
        fun mix(from: Int, to: Int, part: Float): Int {
            // What can't be seen has no colour, so only the other one counts.
            val a = if (from ushr 24 == 0) to and 0xFFFFFF else from
            val b = if (to ushr 24 == 0) from and 0xFFFFFF else to
            var mixed = 0
            for (shift in 0..24 step 8) {
                val start = a ushr shift and 0xFF
                val end = b ushr shift and 0xFF
                mixed = mixed or ((start + (end - start) * part + 0.5f).toInt() shl shift)
            }
            return mixed
        }
    }
}
