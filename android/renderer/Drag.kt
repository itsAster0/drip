package drip.renderer

import android.animation.ValueAnimator
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.sign

/** A finger that moves over a box which hears drags on [axes], and where the box comes to rest after that. */
internal class Drag(private val box: BoxPart, private val screen: Screen, val axes: Int) {
    private val slop = ViewConfiguration.get(box.context).scaledTouchSlop
    private val slowest = ViewConfiguration.get(box.context).scaledMinimumFlingVelocity.toFloat()
    private var speed: VelocityTracker? = null
    private var finger = 0
    private var downTime = -1L
    private var startX = 0f
    private var startY = 0f
    private var downLocalX = 0f
    private var downLocalY = 0f
    private var lastScreenX = 0f
    private var lastScreenY = 0f
    private var lastMoveTime = 0L
    var on = false
        private set

    /** It only gets what a scroll inside doesn't need. */
    var afterScrolls = false
    private var tick = false
    private var settling: Motion? = null

    // Where the box is, to the right and down. A box with places to rest hears one way.

    var x = 0f
        private set
    var y = 0f
        private set
    private var fromX = 0f
    private var fromY = 0f
    private val across = axes == DRAG_ACROSS
    private val backX = Spring(screen.movers, ::arrive) { put(it, y) }
    private val backY = Spring(screen.movers, ::arrive) { put(x, it) }

    /** A finger let go of it, and it isn't in its place yet. */
    private var goes = false

    private fun arrive() {
        if (!goes || backX.on || backY.on) return
        goes = false
        box.node?.let(screen.events::arrives)
    }

    private var places = FloatArray(0)
    private var at = 0

    /** Axes claimed by a drag inside. The innermost goes first on each axis, as with scrolls. */
    private var leavesAxes = 0

    /** A sideways pager or scroll inside gets the finger while it can still move that way. */
    private var sidewaysScroll: ScrollPart? = null

    /** An upright scroll inside gets the finger while it can still move that way. */
    private var uprightScroll: ScrollPart? = null

    /** Something inside asks before a finger moves, after this one has seen it. */
    fun asked(axes: Int) {
        leavesAxes = leavesAxes or axes
    }

    fun askedScroll(scroll: ScrollPart, axes: Int) {
        if (axes and View.SCROLL_AXIS_HORIZONTAL != 0 && scroll.sideways) {
            sidewaysScroll = scroll
        }
        if (axes and View.SCROLL_AXIS_VERTICAL != 0 && !scroll.sideways) {
            uprightScroll = scroll
        }
    }

    private fun put(newX: Float, newY: Float) {
        x = newX
        y = newY
        val all = box.followers
        for (i in all.indices) all[i].moved()
    }

    fun rest(new: Rest) {
        settling = new.settle
        tick = new.tick
        val same = places.contentEquals(new.places)
        if (same && at == new.at) return
        val glides = same && places.isNotEmpty()
        places = new.places
        at = new.at
        // A finger that holds it goes first, and then it rests in one of the new places.
        if (on || nested) return
        if (glides) return glide(0f, 0f)
        backX.stop()
        backY.stop()
        val place = places.getOrElse(at) { 0f }
        if (across) put(place, 0f) else put(0f, place)
    }

    /** Goes to its place, from where it is. */
    private fun glide(speedX: Float, speedY: Float) {
        val place = places.getOrElse(at) { 0f }
        val toX = if (across) place else 0f
        val toY = if (across) 0f else place
        // Nobody sees it without anything that follows.
        backX.stop()
        backY.stop()
        if (box.followers.isEmpty() || !ValueAnimator.areAnimatorsEnabled()) put(toX, toY)
        if (x != toX) backX.go(x, toX, speedX, settling)
        if (y != toY) backY.go(y, toY, speedY, settling)
        arrive()
    }

    /** The finger is gone, or never moved it. */
    private fun settle(speedX: Float, speedY: Float, released: Boolean = true) {
        if (places.isNotEmpty()) {
            val next = places.next(if (across) x else y, if (across) speedX else speedY, slowest)
            if (tick && released && next != at) box.selectionTick()
            at = next
            box.node?.let { screen.events.rests(it, at) }
        }
        goes = true
        glide(speedX, speedY)
    }

    private fun limited(place: Float) = if (places.isEmpty()) place else place.coerceIn(places.first(), places.last())

    fun stop() {
        freeze()
        put(0f, 0f)
    }

    /** Stops further motion without resetting where it stood, for a part that is leaving. */
    fun freeze() {
        goes = false
        on = false
        downTime = -1L
        sidewaysScroll = null
        uprightScroll = null
        backX.stop()
        backY.stop()
    }

    private fun startNested() {
        box.startNestedScroll(
            (if (axes and DRAG_ACROSS != 0) View.SCROLL_AXIS_HORIZONTAL else 0) or
                (if (axes and DRAG_DOWN != 0) View.SCROLL_AXIS_VERTICAL else 0),
        )
    }

    /** Sees each event before the parts inside do. True once the drag has begun. */
    fun follow(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                if (event.downTime == downTime && speed != null) {
                    // View.dispatchTouchEvent calls stopNestedScroll on ACTION_DOWN before onTouchEvent.
                    startNested()
                    return on
                }
                downTime = event.downTime
                finger = event.getPointerId(0)
                start(event)
                downLocalX = event.x
                downLocalY = event.y
                lastScreenX = startX
                lastScreenY = startY
                lastMoveTime = event.eventTime
                speed?.recycle()
                speed = VelocityTracker.obtain()
                leavesAxes = 0
                sidewaysScroll = null
                uprightScroll = null
                backX.hold()
                backY.hold()
                fromX = x
                fromY = y
                // A scroll around the box now leaves this direction to it.
                startNested()
            }
            MotionEvent.ACTION_POINTER_UP -> if (event.getPointerId(event.actionIndex) == finger) {
                // Another finger goes on from where this one was.
                val beforeX = event.screenX(finger) - startX
                val beforeY = event.screenY(finger) - startY
                finger = event.getPointerId(if (event.actionIndex == 0) 1 else 0)
                startX = event.screenX(finger) - beforeX
                startY = event.screenY(finger) - beforeY
                lastScreenX = event.screenX(finger)
                lastScreenY = event.screenY(finger)
                lastMoveTime = event.eventTime
                speed?.clear()
            }
        }
        speed?.addOnScreen(event)
        when (event.actionMasked) {
            MotionEvent.ACTION_MOVE -> {
                val screenX = event.screenX(finger)
                val screenY = event.screenY(finger)
                val still = 2f * screen.unit
                if (abs(screenX - lastScreenX) > still || abs(screenY - lastScreenY) > still) {
                    lastScreenX = screenX
                    lastScreenY = screenY
                    lastMoveTime = event.eventTime
                }
                if (on) {
                    carry(event)
                    tell(1, 0f, 0f)
                } else if (canIntercept(event)) {
                    backX.stop()
                    backY.stop()
                    on = true
                    screen.cancelTouchedInside(box)
                    // It begins at the edge of the slop, so that only this much is lost however quick the finger is.
                    val wayX = screenX - startX
                    val wayY = screenY - startY
                    start(event)
                    if (axes == (DRAG_ACROSS or DRAG_DOWN)) {
                        val distance = hypot(wayX, wayY)
                        if (distance > slop) {
                            val keep = (distance - slop) / distance
                            startX -= wayX * keep
                            startY -= wayY * keep
                        }
                    } else if (axes == DRAG_ACROSS) {
                        startX -= wayX - slop * sign(wayX)
                    } else {
                        startY -= wayY - slop * sign(wayY)
                    }
                    box.parent?.requestDisallowInterceptTouchEvent(true)
                    carry(event)
                    tell(0, 0f, 0f)
                }
            }
            MotionEvent.ACTION_UP -> end(2, event)
            MotionEvent.ACTION_CANCEL -> end(3, event)
        }
        return on
    }

    private fun carry(event: MotionEvent) = put(
        if (axes and DRAG_ACROSS != 0) limited(fromX + event.screenX(finger) - startX) else 0f,
        if (axes and DRAG_DOWN != 0) limited(fromY + event.screenY(finger) - startY) else 0f,
    )

    private fun start(event: MotionEvent) {
        startX = event.screenX(finger)
        startY = event.screenY(finger)
    }

    /** Whether anything else on this touch path handles the perpendicular direction. */
    private fun hasOtherAxis(horizontal: Boolean): Boolean {
        val otherScrollAxis = if (horizontal) View.SCROLL_AXIS_VERTICAL else View.SCROLL_AXIS_HORIZONTAL
        if (leavesAxes and otherScrollAxis != 0) return true
        val scroll = if (horizontal) uprightScroll else sidewaysScroll
        if (scroll?.canMove == true) return true
        val otherDragBit = if (horizontal) DRAG_DOWN else DRAG_ACROSS
        var at = box.parent
        while (at != null) {
            if (at is ScrollPart && at.sideways != horizontal && at.canMove) return true
            if (at is BoxPart && at.dragAxes and otherDragBit != 0) return true
            at = at.parent
        }
        return false
    }

    private fun canIntercept(event: MotionEvent): Boolean {
        if (!passed(event)) return false
        val wayX = event.screenX(finger) - startX
        val wayY = event.screenY(finger) - startY
        val horizontal = axes and DRAG_ACROSS != 0 &&
            (axes == DRAG_ACROSS || abs(wayX) >= abs(wayY))
        if (horizontal) {
            if (leavesAxes and View.SCROLL_AXIS_HORIZONTAL != 0) return false
            val scroll = sidewaysScroll
            if (scroll != null) return !scroll.canMove(wayX)
            return (box.nestedScrollAxes and View.SCROLL_AXIS_HORIZONTAL) == 0
        }
        if (leavesAxes and View.SCROLL_AXIS_VERTICAL != 0) return false
        if ((box.nestedScrollAxes and View.SCROLL_AXIS_VERTICAL) != 0) return false
        val scroll = uprightScroll
        if (scroll != null) return !scroll.canMove(wayY)
        return true
    }

    private fun passed(event: MotionEvent): Boolean {
        val x = abs(event.screenX(finger) - startX)
        val y = abs(event.screenY(finger) - startY)
        if (axes == (DRAG_ACROSS or DRAG_DOWN)) return x * x + y * y > slop * slop
        return (axes and DRAG_ACROSS != 0 && x > slop && (x >= y || !hasOtherAxis(true))) ||
            (axes and DRAG_DOWN != 0 && y > slop && (y >= x || !hasOtherAxis(false)))
    }

    private fun end(state: Int, event: MotionEvent) {
        val was = on
        on = false
        downTime = -1L
        sidewaysScroll = null
        uprightScroll = null
        if (was) {
            if (state == 2) carry(event)
            var speedX = 0f
            var speedY = 0f
            if (state == 2 && event.eventTime - lastMoveTime <= STILL_MILLIS) {
                speed?.computeCurrentVelocity(1000, screen.fastest)
                speedX = speedX()
                speedY = speedY()
            }
            tell(state, speedX, speedY)
            if (state == 3) settle(0f, 0f, released = false) else settle(speedX, speedY)
        } else {
            backX.resume()
            backY.resume()
        }
        speed?.recycle()
        speed = null
        box.stopNestedScroll()
    }

    /** Something inside has taken the finger. This box goes on to its place meanwhile. */
    fun taken() {
        if (on) return
        backX.resume()
        backY.resume()
    }

    /** The finger is gone. When something inside took it, this one hasn't seen that. */
    fun gone(event: MotionEvent) {
        if (speed != null) end(3, event)
    }

    private fun speedX() = (speed?.getXVelocity(finger) ?: 0f).let { if (it.isFinite()) it.coerceIn(-screen.fastest, screen.fastest) else 0f }
    private fun speedY() = (speed?.getYVelocity(finger) ?: 0f).let { if (it.isFinite()) it.coerceIn(-screen.fastest, screen.fastest) else 0f }

    private fun tell(state: Int, speedX: Float, speedY: Float) {
        val node = box.node ?: return
        screen.events.drag(node, state, x, y, speedX, speedY, downLocalX, downLocalY)
    }

    // A scroll inside

    private var nested = false
    private var flingX = 0f
    private var flingY = 0f

    fun shares(axes: Int) = afterScrolls && places.isNotEmpty() &&
        axes and (if (across) View.SCROLL_AXIS_HORIZONTAL else View.SCROLL_AXIS_VERTICAL) != 0

    /** Moves by as much as there is room for, and says how much that was. A scroll counts the other way than a finger. */
    private fun give(by: Int): Int {
        val old = if (across) x else y
        val new = limited(old - by)
        if (new == old) return 0
        if (!nested) {
            nested = true
            // The end of the scroll brings it to its place.
            backX.stop()
            backY.stop()
            box.node?.let { screen.events.drag(it, 0, x, y, 0f, 0f, downLocalX, downLocalY) }
        }
        if (across) put(new, 0f) else put(0f, new)
        box.node?.let { screen.events.drag(it, 1, x, y, 0f, 0f, downLocalX, downLocalY) }
        return Math.round(old - new)
    }

    /** A sheet that isn't all the way open goes there before the list in it moves. */
    fun before(x: Int, y: Int, used: IntArray) {
        if (across) return
        if (y > 0) used[1] = give(y)
    }

    fun after(x: Int, y: Int) {
        give(if (across) x else y)
    }

    /** The list doesn't fly while the sheet is on its way. */
    fun flung(x: Float, y: Float): Boolean {
        val place = if (across) this.x else this.y
        if (!nested || places.any { abs(it - place) < 0.5f }) return false
        flingX = (-x).coerceIn(-screen.fastest, screen.fastest)
        flingY = (-y).coerceIn(-screen.fastest, screen.fastest)
        return true
    }

    fun left() {
        if (!nested) return
        nested = false
        box.node?.let { screen.events.drag(it, 2, x, y, flingX, flingY, downLocalX, downLocalY) }
        settle(flingX, flingY)
        flingX = 0f
        flingY = 0f
    }

    private companion object {
        /** A finger held still for longer than this before release has zero speed. */
        const val STILL_MILLIS = 100L
    }
}

// The view under the finger may move while it is dragged, so places are those on the screen. `getRawX(index)` needs Android 10.

internal fun MotionEvent.screenX(finger: Int): Float = rawX + getX(maxOf(0, findPointerIndex(finger))) - x
internal fun MotionEvent.screenY(finger: Int): Float = rawY + getY(maxOf(0, findPointerIndex(finger))) - y

/** The last finger is gone, or Android took it away. */
internal val MotionEvent.ends get() = actionMasked == MotionEvent.ACTION_UP || actionMasked == MotionEvent.ACTION_CANCEL

internal fun VelocityTracker.addOnScreen(event: MotionEvent) {
    val x = event.rawX - event.x
    val y = event.rawY - event.y
    event.offsetLocation(x, y)
    addMovement(event)
    event.offsetLocation(-x, -y)
}
