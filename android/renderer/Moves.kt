package drip.renderer

import android.view.Choreographer
import kotlin.math.abs
import kotlin.math.exp

// What moves without the engine. All of it came as data before, so a frame only finds two points and mixes them.

/** One value of a box that goes along a track. */
internal class Follow(
    val what: Int,
    val along: Int,
    /** Another number begins a time again. */
    val run: Int,
    val source: Node?,
    private val again: Boolean,
    private val ways: FloatArray,
    private val values: FloatArray,
) {
    val end get() = if (again) Float.POSITIVE_INFINITY else ways.last()

    /** The last one, or the first one of what never ends. For somebody who wants nothing to move. */
    val still get() = if (again) values.first() else values.last()

    fun at(place: Float): Float {
        if (ways.isEmpty()) return place
        val first = ways.first()
        val last = ways.last()
        val way = if (again && last > first) first + (place - first).mod(last - first) else place
        if (way <= first) return values.first()
        if (way >= last) return values.last()
        // `low` is before the way and `high` after it.
        var low = 0
        var high = ways.size - 1
        while (high - low > 1) {
            val middle = (low + high) / 2
            if (ways[middle] <= way) low = middle else high = middle
        }
        val part = (way - ways[low]) / (ways[high] - ways[low])
        return values[low] + (values[high] - values[low]) * part
    }

    fun same(other: Follow) = what == other.what && along == other.along && run == other.run && source === other.source &&
        again == other.again && ways.contentEquals(other.ways) && values.contentEquals(other.values)

    companion object {
        const val OPACITY = 0
        const val SCALE = 1
        const val ACROSS = 2
        const val DOWN = 3
        const val TURN = 4

        const val TIME = 0
        const val FINGER_ACROSS = 1
        const val FINGER_DOWN = 2
        const val SCROLLED = 3
        const val BACK = 4

        /** 2^29, as far as a place can be. A header in a long list has a track there. */
        const val MOST = 536870912f
    }
}

internal fun Reader.follow(find: (Int) -> Node): Follow {
    val what = u8(4, "a value that follows")
    val along = u8(4, "the way of a track")
    val number = i32()
    val again = bool()
    val count = u16()
    val ways = FloatArray(count)
    val values = FloatArray(count)
    for (i in 0 until count) {
        ways[i] = f32(-Follow.MOST, Follow.MOST, "a place on a track")
        values[i] = f32(-Follow.MOST, Follow.MOST, "a value of a track")
        if (i > 0 && ways[i] < ways[i - 1]) fail("the points of a track aren't in order", at - 8)
    }
    if (along == Follow.TIME) {
        if (count == 0) fail("a time needs points")
        return Follow(what, along, number, null, again, ways, values)
    }
    if (along == Follow.BACK) return Follow(what, along, 0, null, again, ways, values)
    val source = find(number)
    if (if (along == Follow.SCROLLED) source.part != SCROLL else !source.isBox) fail("a part ${source.part} can't be followed this way")
    return Follow(what, along, 0, source, again, ways, values)
}

/** Where a part comes to rest, from the smallest place, and which one it's at. */
internal class Rest(val places: FloatArray, val at: Int)

internal fun Reader.rest(): Rest {
    val places = FloatArray(u16()) { f32() }
    for (i in 1 until places.size) if (places[i] < places[i - 1]) fail("the places aren't in order")
    val at = u16()
    if (at >= maxOf(1, places.size)) fail("there is no place $at")
    return Rest(places, at)
}

/** The place for a part that a finger lets go of: the next one in its way, or the closest one when it's slow. */
internal fun FloatArray.next(from: Float, speed: Float, slowest: Float): Int {
    if (speed > slowest) indexOfFirst { it > from + 0.5f }.let { if (it >= 0) return it }
    if (speed < -slowest) indexOfLast { it < from - 0.5f }.let { if (it >= 0) return it }
    return indices.minByOrNull { abs(this[it] - from) } ?: 0
}

/** Something that others follow, on the main thread. */
internal interface Source {
    val followers: ArrayList<BoxPart>

    /** How far it is, in the way of a track. */
    fun way(along: Int): Float
}

/** The phone's back gesture, from 0 to 1. Android moves nothing by itself for it. */
internal class BackGesture(movers: Movers, private val events: Events) : Source {
    override val followers = ArrayList<BoxPart>(0)
    private var part = 0f
    private var fromRight = false

    // A spring counts in pixels, and stops half of one before its end.
    private val home = Spring(movers, { events.backs(false, fromRight) }) { put(it / STEPS) }

    override fun way(along: Int) = part

    private fun put(new: Float) {
        part = new
        for (i in followers.indices) followers[i].moved()
    }

    fun begin(fromRight: Boolean) {
        home.stop()
        put(0f)
        this.fromRight = fromRight
        events.backs(true, fromRight)
    }

    fun go(new: Float) = put(new.coerceIn(0f, 1f))

    /** The page goes back to its place, and only then nobody needs the one below any more. */
    fun giveUp() = home.go(part * STEPS, 0f, 0f)

    /** The engine closes the page, which goes from where it is now. The next one begins at 0. */
    fun goThrough() {
        home.stop()
        events.back()
    }

    private companion object {
        const val STEPS = 1000f
    }
}

/** Something that moves by itself. */
internal fun interface Mover {
    /** The time is in milliseconds. False when it has ended. */
    fun step(now: Long): Boolean
}

/** Calls each mover once before a frame, and nothing at all when nobody moves or the window can't be seen. */
internal class Movers : Choreographer.FrameCallback {
    private val all = ArrayList<Mover>()
    private var asked = false

    var seen = false
        set(value) {
            field = value
            ask()
        }

    fun add(mover: Mover) {
        if (mover !in all) all += mover
        ask()
    }

    fun remove(mover: Mover) {
        all -= mover
    }

    private fun ask() {
        if (asked || !seen || all.isEmpty()) return
        asked = true
        Choreographer.getInstance().postFrameCallback(this)
    }

    override fun doFrame(time: Long) {
        asked = false
        if (!seen) return
        // One can remove itself or others.
        for (i in all.indices.reversed()) {
            val mover = all.getOrNull(i) ?: continue
            if (!mover.step(time / 1_000_000)) all -= mover
        }
        ask()
    }
}

/**
 * Brings a number to its place, with the speed that a finger gave it. It is damped just enough to never go too far, so nothing behind a sheet is
 * seen.
 */
internal class Spring(private val movers: Movers, private val ended: () -> Unit = {}, private val put: (Float) -> Unit) : Mover {
    private var goal = 0f
    private var away = 0f
    private var speed = 0f
    private var began = -1L
    var on = false
        private set

    fun go(from: Float, to: Float, speed: Float) {
        goal = to
        away = from - to
        // Faster than this it would come out on the other side.
        val most = PULL * abs(away)
        this.speed = if (speed * away < 0) speed.coerceIn(-most, most) else speed
        began = -1
        on = true
        movers.add(this)
    }

    fun stop() {
        on = false
        movers.remove(this)
    }

    override fun step(now: Long): Boolean {
        if (began < 0) began = now
        val time = (now - began) / 1000f
        val left = (away + (speed + PULL * away) * time) * exp(-PULL * time)
        on = time < LONGEST && (abs(left) >= 0.5f || time < 0.05f)
        put(if (on) goal + left else goal)
        if (!on) ended()
        return on
    }

    private companion object {
        /** It has gone nine tenths of the way after a fifth of a second. */
        const val PULL = 20f
        const val LONGEST = 1f
    }
}
