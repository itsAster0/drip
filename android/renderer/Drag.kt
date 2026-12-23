package drip.renderer

import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import kotlin.math.abs
import kotlin.math.sign

/** A finger that moves over a box which hears drags on [axes]. */
internal class Drag(private val box: BoxPart, private val screen: Screen, val axes: Int) {
    private val slop = ViewConfiguration.get(box.context).scaledTouchSlop
    private var speed: VelocityTracker? = null
    private var finger = 0
    private var startX = 0f
    private var startY = 0f
    var on = false
        private set

    /** Sees each event before the parts inside do. True once the drag has begun. */
    fun follow(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                finger = event.getPointerId(0)
                start(event)
                speed?.recycle()
                speed = VelocityTracker.obtain()
                // A scroll around the box now leaves this direction to it.
                box.startNestedScroll(
                    (if (axes and DRAG_ACROSS != 0) View.SCROLL_AXIS_HORIZONTAL else 0) or
                        (if (axes and DRAG_DOWN != 0) View.SCROLL_AXIS_VERTICAL else 0),
                )
            }
            MotionEvent.ACTION_POINTER_UP -> if (event.getPointerId(event.actionIndex) == finger) {
                // Another finger goes on from where this one was.
                val beforeX = event.screenX(finger) - startX
                val beforeY = event.screenY(finger) - startY
                finger = event.getPointerId(if (event.actionIndex == 0) 1 else 0)
                startX = event.screenX(finger) - beforeX
                startY = event.screenY(finger) - beforeY
                speed?.clear()
            }
        }
        speed?.addOnScreen(event)
        when (event.actionMasked) {
            MotionEvent.ACTION_MOVE -> if (on) {
                tell(1, event)
            } else if (passed(event)) {
                on = true
                // It begins at the edge of the slop, so that only this much is lost however quick the finger is.
                val x = event.screenX(finger) - startX
                val y = event.screenY(finger) - startY
                start(event)
                if (abs(x) >= abs(y)) startX -= x - slop * sign(x) else startY -= y - slop * sign(y)
                box.parent?.requestDisallowInterceptTouchEvent(true)
                tell(0, event)
            }
            MotionEvent.ACTION_UP -> end(2, event)
            MotionEvent.ACTION_CANCEL -> end(3, event)
        }
        return on
    }

    private fun start(event: MotionEvent) {
        startX = event.screenX(finger)
        startY = event.screenY(finger)
    }

    private fun passed(event: MotionEvent): Boolean {
        val x = abs(event.screenX(finger) - startX)
        val y = abs(event.screenY(finger) - startY)
        return (axes and DRAG_ACROSS != 0 && x > slop && (x >= y || axes and DRAG_DOWN != 0)) ||
            (axes and DRAG_DOWN != 0 && y > slop && (y >= x || axes and DRAG_ACROSS != 0))
    }

    private fun end(state: Int, event: MotionEvent) {
        if (on) tell(state, event)
        on = false
        speed?.recycle()
        speed = null
        box.stopNestedScroll()
    }

    private fun tell(state: Int, event: MotionEvent) {
        val node = box.node ?: return
        speed?.computeCurrentVelocity(1000, screen.fastest)
        val across = speed?.getXVelocity(finger) ?: 0f
        val down = speed?.getYVelocity(finger) ?: 0f
        screen.events.drag(node, state, event.screenX(finger) - startX, event.screenY(finger) - startY, across, down)
    }
}

// The view under the finger may move while it is dragged, so places are those on the screen. `getRawX(index)` needs Android 10.

internal fun MotionEvent.screenX(finger: Int): Float = rawX + getX(maxOf(0, findPointerIndex(finger))) - x
internal fun MotionEvent.screenY(finger: Int): Float = rawY + getY(maxOf(0, findPointerIndex(finger))) - y

internal fun VelocityTracker.addOnScreen(event: MotionEvent) {
    val x = event.rawX - event.x
    val y = event.rawY - event.y
    event.offsetLocation(x, y)
    addMovement(event)
    event.offsetLocation(-x, -y)
}
