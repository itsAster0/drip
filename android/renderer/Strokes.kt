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
                    val elapsed = (event.getHistoricalEventTime(at) - downTime).toInt().coerceAtLeast(1)
                    add(event.getHistoricalX(at), event.getHistoricalY(at), event.getHistoricalPressure(at), elapsed)
                }
                val elapsed = (event.eventTime - downTime).toInt().coerceAtLeast(1)
                add(event.x, event.y, event.pressure, elapsed)
                schedule()
                return true
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                if (!active) return false
                active = false
                val elapsed = (event.eventTime - downTime).toInt().coerceAtLeast(1)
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
        if (count == MOST_POINTS) thin()
        xs[count] = x
        ys[count] = y
        forces[count] = force
        times[count] = elapsed
        count++
    }

    /**
     * Thins a full batch evenly in place before appending the next point.
     * Matches `merge_strokes` in Rust and `docs/screen.md`: keeps the first point, the last point, every stroke start
     * (`time == 0`) and every stroke end (the point right before a `time == 0`), and drops every second interior point
     * between them starting with the first.
     */
    private fun thin() {
        var written = 0
        var dropNext = false
        for (at in 0 until count) {
            val pinned = at == 0 || at == count - 1 || times[at] == 0 || times[at + 1] == 0
            if (pinned) {
                dropNext = true
            } else if (dropNext) {
                dropNext = false
                continue
            } else {
                dropNext = true
            }
            if (written != at) {
                xs[written] = xs[at]
                ys[written] = ys[at]
                forces[written] = forces[at]
                times[written] = times[at]
            }
            written++
        }
        if (written == count) {
            // Every point was a stroke boundary; keep index 0, the last point, and every even index between them.
            written = 0
            for (at in 0 until count) {
                if (at == 0 || at == count - 1 || at % 2 == 0) {
                    if (written != at) {
                        xs[written] = xs[at]
                        ys[written] = ys[at]
                        forces[written] = forces[at]
                        times[written] = times[at]
                    }
                    written++
                }
            }
        }
        count = written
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
