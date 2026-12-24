package drip.renderer

import android.animation.ValueAnimator
import android.view.GestureDetector
import android.view.MotionEvent
import android.view.ViewConfiguration
import android.view.animation.DecelerateInterpolator
import android.widget.OverScroller
import kotlin.math.abs
import kotlin.math.hypot

/**
 * Two fingers make what is in a box larger, or two quick taps of one. Then one finger moves it, up to its edges. What it doesn't need goes to a scroll
 * around it. The engine only hears where it came to rest.
 */
internal class Zoom(private val box: BoxPart, private val screen: Screen) : Mover {
    /** The largest scale. */
    var most = 1f
        private set

    /** The scale, and where the left top corner of the content is. */
    private var scale = 1f
    private var x = 0f
    private var y = 0f
    private var told = 1f

    private val content get() = box.getChildAt(0) as? BoxPart
    private val slop = ViewConfiguration.get(box.context).scaledTouchSlop
    private val slowest = ViewConfiguration.get(box.context).scaledMinimumFlingVelocity
    private val scroller = OverScroller(box.context)
    private var moving: ValueAnimator? = null
    private var lastX = 0f
    private var lastY = 0f

    /** The finger or the fingers belong to it. */
    private var on = false

    /** Two fingers were there. When one goes, the other moves the page no further by itself. */
    private var scaled = false

    // Android has a detector for this, but it does nothing while the fingers are closer than 27 mm to each other.
    private var span = 0f
    private var middleX = 0f
    private var middleY = 0f

    /** Where the first two fingers are, without the one that goes. */
    private fun look(event: MotionEvent) {
        val gone = if (event.actionMasked == MotionEvent.ACTION_POINTER_UP) event.actionIndex else -1
        val there = (0 until event.pointerCount).filter { it != gone }
        if (there.size < 2) {
            span = 0f
            return
        }
        val (one, other) = there
        span = hypot(event.getX(one) - event.getX(other), event.getY(one) - event.getY(other))
        middleX = (event.getX(one) + event.getX(other)) / 2
        middleY = (event.getY(one) + event.getY(other)) / 2
    }

    /** The place between the fingers stays between them. */
    private fun pinch(event: MotionEvent) {
        val before = span
        x -= middleX
        y -= middleY
        look(event)
        x += middleX
        y += middleY
        // Fingers that touch each other tremble.
        to(if (before > slop && span > slop) scale * span / before else scale, middleX, middleY)
    }

    private val taps = GestureDetector(box.context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onDoubleTap(event: MotionEvent): Boolean {
            take()
            go(if (scale > 1.01f) 1f else minOf(most, TAPPED), event.x, event.y)
            return true
        }

        override fun onFling(first: MotionEvent?, last: MotionEvent, speedX: Float, speedY: Float): Boolean {
            if (!on || scaled || scale <= 1f || maxOf(abs(speedX), abs(speedY)) < slowest) return false
            scroller.fling(x.toInt(), y.toInt(), speedX.toInt(), speedY.toInt(), left().toInt(), 0, top().toInt(), 0)
            screen.movers.add(this@Zoom)
            return true
        }
    }, screen.main)

    fun show(most: Float, now: Float) {
        this.most = most
        told = now
        stop()
        to(now, box.width / 2f, box.height / 2f)
    }

    private fun left() = minOf(0f, box.width - (content?.width ?: 0) * scale)
    private fun top() = minOf(0f, box.height - (content?.height ?: 0) * scale)

    /** Another scale, for which the place at [atX] and [atY] in the box stays where it is. */
    private fun to(new: Float, atX: Float, atY: Float) {
        val next = new.coerceIn(1f, most)
        x = atX - (atX - x) * next / scale
        y = atY - (atY - y) * next / scale
        scale = next
        put()
    }

    private fun put() {
        x = x.coerceIn(left(), 0f)
        y = y.coerceIn(top(), 0f)
        content?.zoomed(scale, x, y)
    }

    /** The box or what is in it has another size. */
    fun settle() = put()

    private fun stop() {
        moving?.cancel()
        moving = null
        scroller.abortAnimation()
        screen.movers.remove(this)
    }

    private fun go(goal: Float, atX: Float, atY: Float) {
        stop()
        if (!ValueAnimator.areAnimatorsEnabled()) {
            to(goal, atX, atY)
            return rest()
        }
        val from = scale
        moving = ValueAnimator.ofFloat(0f, 1f).apply {
            duration = 250
            interpolator = DecelerateInterpolator()
            addUpdateListener {
                to(from + (goal - from) * it.animatedFraction, atX, atY)
                if (it.animatedFraction == 1f) rest()
            }
            start()
        }
    }

    override fun step(now: Long): Boolean {
        if (!scroller.computeScrollOffset()) return false
        x = scroller.currX.toFloat()
        y = scroller.currY.toFloat()
        put()
        return true
    }

    /** Pictures get as many pixels as they need now, and the engine hears of the scale. */
    private fun rest() {
        content?.sharpen(scale)
        if (scale == told) return
        told = scale
        box.node?.let { screen.events.zoomed(it, scale) }
    }

    private fun take() {
        on = true
        box.parent?.requestDisallowInterceptTouchEvent(true)
    }

    /** Sees each event before anything inside does. True when it is no longer for them. */
    fun watch(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            on = scroller.computeScrollOffset() && !scroller.isFinished
            stop()
            scaled = false
            span = 0f
            lastX = event.x
            lastY = event.y
        }
        taps.onTouchEvent(event)
        when (event.actionMasked) {
            MotionEvent.ACTION_POINTER_DOWN -> {
                // Before the first of them does something else.
                take()
                scaled = true
                look(event)
            }
            MotionEvent.ACTION_POINTER_UP -> look(event)
            MotionEvent.ACTION_MOVE -> if (span > 0f) pinch(event) else if (scale > 1f && !scaled) pan(event)
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                val was = on
                on = false
                if (was && moving == null) rest()
                return was
            }
        }
        return on
    }

    private fun pan(event: MotionEvent) {
        val byX = event.x - lastX
        val byY = event.y - lastY
        if (!on) {
            if (abs(byX) <= slop && abs(byY) <= slop) return
            // At its edge a pager or a page around it goes on.
            val can = if (abs(byX) > abs(byY)) (if (byX > 0) x < 0f else x > left()) else if (byY > 0) y < 0f else y > top()
            if (!can) return
            take()
        }
        lastX = event.x
        lastY = event.y
        x += byX
        y += byY
        put()
    }

    /** The wheel with the control key, as in a browser. */
    fun wheel(event: MotionEvent): Boolean {
        val turned = event.getAxisValue(MotionEvent.AXIS_VSCROLL)
        if (event.metaState and android.view.KeyEvent.META_CTRL_ON == 0 || turned == 0f) return false
        stop()
        to(scale * if (turned > 0) STEP else 1 / STEP, event.x, event.y)
        rest()
        return true
    }

    private companion object {
        /** What two quick taps make of it. */
        const val TAPPED = 2.5f
        const val STEP = 1.25f
    }
}
