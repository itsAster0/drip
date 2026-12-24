package plugin.stand_in

import android.annotation.SuppressLint
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewOutlineProvider
import android.widget.FrameLayout
import drip.plugin.App
import kotlin.math.abs
import kotlin.math.min

/** Holds what a script gives it. A finger pulls that down when nothing inside needs the finger. */
class Pull(private val app: App) : PullView {
    private lateinit var content: View
    private val slop = ViewConfiguration.get(app.context).scaledTouchSlop
    private var low = 0f
    private var pulled: () -> Unit = {}

    override val view = Around()

    override fun content(view: View) {
        content = view
        this.view.addView(view)
    }

    override fun show(low: Long, clip: Boolean, there: Boolean, pulled: () -> Unit) {
        this.low = low.toFloat()
        this.pulled = pulled
        content.translationY = this.low
        view.clipToOutline = clip
        if (there && content.parent == null) view.addView(content)
        if (!there) view.removeView(content)
    }

    inner class Around : FrameLayout(app.context) {
        private var lastY = 0f

        /** How far the finger has pulled. */
        private var by = 0f

        init {
            // Without this, `startNestedScroll` does nothing.
            isNestedScrollingEnabled = true
            outlineProvider = ViewOutlineProvider.BOUNDS
        }

        private fun pull(to: Float) {
            by = maxOf(0f, to)
            content.translationY = low + by
        }

        private fun letGo() {
            if (by > 0) pulled()
            pull(0f)
        }

        // Something inside that can move up and down says so when the finger comes. Then it goes first. This says the same to what is around it.

        override fun onInterceptTouchEvent(event: MotionEvent): Boolean {
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    lastY = event.rawY
                    startNestedScroll(SCROLL_AXIS_VERTICAL)
                }
                MotionEvent.ACTION_MOVE -> if (nestedScrollAxes and SCROLL_AXIS_VERTICAL == 0 && abs(event.rawY - lastY) > slop) {
                    parent.requestDisallowInterceptTouchEvent(true)
                    return true
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> stopNestedScroll()
            }
            return false
        }

        @SuppressLint("ClickableViewAccessibility")
        override fun onTouchEvent(event: MotionEvent): Boolean {
            when (event.actionMasked) {
                MotionEvent.ACTION_MOVE -> {
                    val way = (lastY - event.rawY).toInt()
                    lastY -= way
                    val before = by
                    pull(by - way)
                    val used = (before - by).toInt()
                    // On its way up, the list around it gets the rest.
                    dispatchNestedScroll(0, used, 0, way - used, null)
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    letGo()
                    stopNestedScroll()
                }
            }
            return true
        }

        override fun onStartNestedScroll(child: View, target: View, axes: Int) = axes and SCROLL_AXIS_VERTICAL != 0

        /** On its way back up, it goes before the list inside. */
        override fun onNestedPreScroll(target: View, x: Int, y: Int, used: IntArray) {
            if (y <= 0 || by == 0f) return
            used[1] = min(y, by.toInt())
            pull(by - y)
        }

        /** What the list doesn't need, because it's at its start or its end. */
        override fun onNestedScroll(target: View, usedX: Int, usedY: Int, restX: Int, restY: Int) {
            if (restY < 0) pull(by - restY) else dispatchNestedScroll(0, usedY, 0, restY, null)
        }

        override fun onStopNestedScroll(target: View) {
            super.onStopNestedScroll(target)
            letGo()
        }
    }
}
