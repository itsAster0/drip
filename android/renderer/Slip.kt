package drip.renderer

import android.animation.ValueAnimator
import android.view.accessibility.AccessibilityManager.TouchExplorationStateChangeListener
import kotlin.math.sqrt

/**
 * How far a bar has gone away with the scrolls in a box, from 0 to its height. A finger and a fling take it along by the way that the page
 * really moved, and when nothing moves any more it goes to the end that is closer. The engine only hears at which end it is.
 */
internal class Slip(private val box: BoxPart, private val screen: Screen) {
    var value = 0f
        private set
    var first = false
        private set
    var stay = false
        private set
    private var height = 0f

    /** What the engine knows. */
    private var away = false

    /** The page that moved last. At its top the bar is there, so nobody can lose it. */
    private var last: ScrollPart? = null
    private var held = false
    private var goal = 0f
    private val spring = Spring(screen.movers) { put(it) }
    private val later = Runnable { rest() }
    private val explored = TouchExplorationStateChangeListener { if (it) show() }

    init {
        screen.slips += this
        screen.accessibility.addTouchExplorationStateChangeListener(explored)
    }

    fun close() {
        screen.slips -= this
        screen.accessibility.removeTouchExplorationStateChangeListener(explored)
        spring.stop()
        box.removeCallbacks(later)
        last = null
    }

    private fun put(new: Float) {
        // The spring goes a little too far, and a bar has nowhere to go there.
        val place = new.coerceIn(0f, height)
        if (place == value) return
        value = place
        for (i in box.followers.indices) box.followers[i].moved()
    }

    /** Another height. [to] is 0 to stay where it is, 1 to begin away and 2 to come back. */
    fun show(new: Float, to: Int, first: Boolean = false, stay: Boolean = false) {
        val old = height
        val wasAway = old > 0 && value >= old
        height = new
        this.first = first
        this.stay = stay
        if (to == 1) {
            away = true
            spring.stop()
            put(new)
        } else if (old != new) {
            // All the way away stays so. Otherwise it stays, as far as there is room.
            if (spring.on) go(if (goal > 0) new else 0f) else put(if (wasAway) new else value)
        }
        if (to == 2) show()
    }

    /** Brings it back, until a scroll takes it along again. */
    fun show() = go(0f)

    /** Takes the way of the finger or fling before the scroll moves, in both directions. Gives how many pixels it took. */
    fun take(page: ScrollPart, by: Int): Int {
        if (!first || by == 0) return 0
        last = page
        spring.stop()
        if (screen.explored) {
            put(0f)
            return 0
        }
        if (by > 0) {
            val room = height - value
            if (room <= 0f) return 0
            return if (by >= room) {
                put(height)
                kotlin.math.ceil(room.toDouble()).toInt().coerceAtMost(by)
            } else {
                put(value + by)
                by
            }
        }
        val room = value
        if (room <= 0f) return 0
        val want = -by
        val taken = if (want >= room) {
            put(0f)
            kotlin.math.ceil(room.toDouble()).toInt().coerceAtMost(want)
        } else {
            put(value - want)
            want
        }
        return -taken
    }

    /** Whether this bar can take more movement in the given direction before the scroll moves. */
    fun canTake(by: Int) = first && !screen.explored && (by > 0 && value < height || by < 0 && value > 0f)

    /** A page in the box has moved so far down. */
    fun moved(page: ScrollPart, by: Int) {
        last = page
        spring.stop()
        // Somebody who feels their way over the screen has to find it where it was.
        put(if (screen.explored) 0f else value + by)
    }

    /** A finger on the box. While it's down nothing goes by itself. */
    fun held(on: Boolean) {
        held = on
        if (!on) rest()
    }

    /** A wheel has no end. A moment without it is one. */
    fun soon() {
        box.removeCallbacks(later)
        box.postDelayed(later, 150)
    }

    /** Goes to an end when nothing takes it along any more. */
    fun rest() {
        // Also for an app that never moves it, so this has to cost nothing.
        if (value == 0f && !spring.on) return tell(false)
        if (held || spring.on) return
        for (i in screen.flying.indices) screen.flying[i].let { if (it.flies && !it.sideways && box.holds(it)) return }
        var first: ScrollPart? = null
        var found = false
        box.pages { page ->
            if (first == null) first = page
            if (page === last) found = true
        }
        if (!found) last = first
        val page = last
        if (screen.explored || page == null || page.atTop) return go(0f)
        if (stay) return tell(value > height / 2)
        go(if (value <= height / 2) 0f else height)
    }

    private fun go(to: Float) {
        tell(to > 0)
        if (spring.on && goal == to) return
        goal = to
        spring.stop()
        if (value == to) return
        if (ValueAnimator.areAnimatorsEnabled()) spring.go(value, to, 0f, HOME) else put(to)
    }

    private fun tell(now: Boolean) {
        if (now == away) return
        away = now
        box.node?.let { screen.events.slipped(it, now) }
    }

    private companion object {
        const val STIFFNESS = 1400f
        val HOME = Motion.Spring(STIFFNESS, 0.9f * 2 * sqrt(STIFFNESS))
    }
}

/** Whether a part is somewhere in here. */
internal fun BoxPart.holds(part: ScrollPart): Boolean {
    var at = part.parent
    while (at != null && at !== this) at = at.parent
    return at != null
}

/**
 * The upright scrolls that can be seen in here, without those inside another one. Of a pager only the page where it rests counts, and no
 * other sideways scroll.
 */
internal fun Group.pages(each: (ScrollPart) -> Unit) {
    for (i in 0 until childCount) {
        val child = getChildAt(i)
        // A page that fades out is still here.
        if ((child as? Part)?.access?.exiting == true || this is ScrollPart && !isAt(child)) continue
        when (child) {
            is ScrollPart -> if (child.sideways) child.pages(each) else each(child)
            is Group -> child.pages(each)
            is PhonePart -> child.content?.pages(each)
        }
    }
}
