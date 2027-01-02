package plugin.os

import android.content.Context
import android.content.ContextWrapper
import android.view.ContextThemeWrapper
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.widget.FrameLayout
import drip.plugin.App
import kotlin.math.abs

/** Any view of Android, as a script describes it. */
class Place(private val app: App) : PlaceView {
    override val view: FrameLayout = Frame(here())
    private var touch: Touch = Touch.Shared
    private var turn = 0L
    private var room = open()
    private var root: Value? = null
    private var done: Set<Value> = emptySet()
    private var last: List<Value> = emptyList()

    private fun open() = Rooms.of(app).let { Room(it, view.context, view.context, it.nextOwner("view")) {} }

    override fun show(root: Value, steps: List<Value>, gone: List<Value>, touch: Touch, turn: Long, heard: (Heard) -> Unit) {
        this.touch = touch
        if (root != this.root || turn != this.turn) {
            gone()
            this.root = root
            this.turn = turn
            room = open()
            room.heard = heard
            try {
                val made = room.work(root) as? View ?: throw Wrong("this isn't a view")
                view.addView(made, ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
            } catch (error: Exception) {
                app.trouble(room.why(error))
            }
        }
        room.heard = heard
        last = gone
        for (step in steps) if (step !in done) room.step(step)
        done = steps.toHashSet()
    }

    /** The lists and dialogs of a view look for the activity. With another display size in the app, there is none in its context. */
    private fun here(): Context {
        val scaled = app.context
        val activity = app.activity ?: return scaled
        var step: Context? = scaled
        while (step is ContextWrapper) if (step === activity) return scaled else step = step.baseContext
        return object : ContextThemeWrapper(activity, activity.theme) {
            override fun getResources() = scaled.resources
        }
    }

    override fun gone() {
        if (root == null) return
        root = null
        done = emptySet()
        view.removeAllViews()
        for (step in last) room.step(step)
        room.empty()
    }

    /** Says whose the finger is. What is around it asks before it takes one. */
    private inner class Frame(context: Context) : FrameLayout(context) {
        private val slop = ViewConfiguration.get(context).scaledTouchSlop
        private var x = 0f
        private var y = 0f

        /** Nobody knows yet where the finger goes, and it began where the view is at its top. */
        private var open = false

        override fun dispatchTouchEvent(event: MotionEvent): Boolean {
            if (touch != Touch.Shared) when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    x = event.x
                    y = event.y
                    open = touch == Touch.Pulls && getChildAt(0)?.canScrollVertically(-1) != true
                    parent?.requestDisallowInterceptTouchEvent(true)
                }
                MotionEvent.ACTION_POINTER_DOWN -> open = false
                MotionEvent.ACTION_MOVE -> if (open) {
                    val across = abs(event.x - x)
                    val down = event.y - y
                    if (across > slop && across > down || down < -slop) {
                        open = false
                    } else if (down > slop) {
                        open = false
                        parent?.requestDisallowInterceptTouchEvent(false)
                    }
                }
            }
            return super.dispatchTouchEvent(event)
        }
    }
}
