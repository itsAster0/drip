package drip.renderer

import android.view.MotionEvent

/** Collects finger moves and their history in one reusable buffer, sending at most once a frame. */
internal class Strokes(private val box: BoxPart, private val screen: Screen) {
    private val xs = FloatArray(MOST_POINTS)
    private val ys = FloatArray(MOST_POINTS)
    private val forces = FloatArray(MOST_POINTS)
    private val times = IntArray(MOST_POINTS)
    private var count = 0
    private var downTime = 0L
    private var active = false
    private var queued = false

    fun onTouch(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                box.parent?.requestDisallowInterceptTouchEvent(true)
                active = true
                downTime = event.downTime
                add(event.x, event.y, event.pressure, 0)
                schedule()
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                if (!active) return false
                val history = event.historySize
                for (at in 0 until history) {
                    val elapsed = (event.getHistoricalEventTime(at) - downTime).toInt().coerceAtLeast(0)
                    add(event.getHistoricalX(at), event.getHistoricalY(at), event.getHistoricalPressure(at), elapsed)
                }
                val elapsed = (event.eventTime - downTime).toInt().coerceAtLeast(0)
                add(event.x, event.y, event.pressure, elapsed)
                schedule()
                return true
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                if (!active) return false
                active = false
                val elapsed = (event.eventTime - downTime).toInt().coerceAtLeast(0)
                add(event.x, event.y, event.pressure, elapsed)
                schedule()
                return true
            }
            else -> return active
        }
    }

    private fun add(x: Float, y: Float, pressure: Float, elapsed: Int) {
        if (!x.isFinite() || !y.isFinite()) return
        val force = if (pressure.isFinite()) pressure.coerceIn(0f, 1f) else 0f
        if (count < MOST_POINTS) {
            xs[count] = x
            ys[count] = y
            forces[count] = force
            times[count] = elapsed
            count++
        } else {
            // Keep the first point (index 0) and thin out the oldest interior point (index 1).
            System.arraycopy(xs, 2, xs, 1, MOST_POINTS - 2)
            System.arraycopy(ys, 2, ys, 1, MOST_POINTS - 2)
            System.arraycopy(forces, 2, forces, 1, MOST_POINTS - 2)
            System.arraycopy(times, 2, times, 1, MOST_POINTS - 2)
            xs[MOST_POINTS - 1] = x
            ys[MOST_POINTS - 1] = y
            forces[MOST_POINTS - 1] = force
            times[MOST_POINTS - 1] = elapsed
        }
    }

    private fun schedule() {
        if (queued || count == 0) return
        queued = true
        screen.scheduleStrokes(this)
    }

    fun flush() {
        queued = false
        val sending = count
        if (sending == 0) return
        count = 0
        box.node?.let { screen.events.strokes(it, xs, ys, forces, times, sending) }
    }

    fun clear() {
        active = false
        count = 0
        if (queued) {
            queued = false
            screen.cancelStrokes(this)
        }
    }

    companion object {
        const val MOST_POINTS = 256
    }
}
