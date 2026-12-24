package plugin.stand_in

import android.annotation.SuppressLint
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewOutlineProvider
import android.widget.FrameLayout
import drip.plugin.App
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
        private var startY = 0f

        /** How far the finger has pulled. */
        private var by = 0f

        init {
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

        // Something inside that can move up and down says so when the finger comes. Then it goes first.

        override fun onInterceptTouchEvent(event: MotionEvent): Boolean {
            if (event.actionMasked == MotionEvent.ACTION_DOWN) startY = event.rawY
            return event.actionMasked == MotionEvent.ACTION_MOVE && nestedScrollAxes and SCROLL_AXIS_VERTICAL == 0 && event.rawY - startY > slop
        }

        @SuppressLint("ClickableViewAccessibility")
        override fun onTouchEvent(event: MotionEvent): Boolean {
            when (event.actionMasked) {
                MotionEvent.ACTION_MOVE -> pull(event.rawY - startY)
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> letGo()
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

        /** What the list doesn't need, because it's at its start. */
        override fun onNestedScroll(target: View, usedX: Int, usedY: Int, restX: Int, restY: Int) {
            if (restY < 0) pull(by - restY)
        }

        override fun onStopNestedScroll(target: View) {
            super.onStopNestedScroll(target)
            letGo()
        }
    }
}
