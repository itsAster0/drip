package plugin.os

import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import drip.plugin.App

/** Any view of Android, as a script describes it. */
class Place(private val app: App) : PlaceView {
    override val view = FrameLayout(app.context)
    private var room = open()
    private var root: Value? = null
    private var done: Set<Value> = emptySet()
    private var last: List<Value> = emptyList()

    private fun open() = Room(Rooms.of(app), view.context, view.context) {}

    override fun show(root: Value, steps: List<Value>, gone: List<Value>, heard: (Heard) -> Unit) {
        if (root != this.root) {
            gone()
            this.root = root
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

    override fun gone() {
        if (root == null) return
        root = null
        done = emptySet()
        view.removeAllViews()
        for (step in last) room.step(step)
        room.empty()
    }
}
