package drip.renderer

import android.animation.ValueAnimator
import android.view.Choreographer
import android.view.HapticFeedbackConstants
import android.view.View
import kotlin.math.abs
import kotlin.math.exp

// What moves without the engine. All of it came as data before, so a frame only finds two points and mixes them.

/** One value of a box that goes along a track. */
internal class Follow(
    val what: Int,
    val along: Int,
    /** Another number begins a time again. For an event of a plugin it says which one. */
    val run: Int,
    val source: Node?,
    private val again: Boolean,
    private val ways: FloatArray,
    private val values: FloatArray,
    /** For [EFFECT], the 0-based index of the effect in the box's `effects` list (`0..7`). */
    val index: Int = 0,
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

    fun same(other: Follow) = what == other.what && index == other.index && along == other.along && run == other.run && source === other.source &&
        again == other.again && ways.contentEquals(other.ways) && values.contentEquals(other.values)

    companion object {
        const val OPACITY = 0
        const val SCALE = 1
        const val ACROSS = 2
        const val DOWN = 3
        const val TURN = 4
        const val CUT_TOP = 5
        const val CUT_BOTTOM = 6
        const val OUTLINE = 7
        const val EFFECT = 8

        const val TIME = 0
        const val FINGER_ACROSS = 1
        const val FINGER_DOWN = 2
        const val SCROLLED = 3
        const val BACK = 4
        const val SLIP = 5
        const val EVENT = 6
        const val PAGES = 7

        /** 2^29, as far as a place can be. A header in a long list has a track there. */
        const val MOST = 536870912f
    }
}

internal fun Reader.follow(find: (Int) -> Node): Follow {
    val whatAt = at
    val what = u8()
    val index = when {
        what in Follow.OPACITY..Follow.OUTLINE -> 0
        what == Follow.EFFECT -> u8(7, "an effect index")
        else -> fail("a value that follows can't be $what", whatAt)
    }
    val along = u8(Follow.PAGES, "the way of a track")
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
        return Follow(what, along, number, null, again, ways, values, index)
    }
    if (along == Follow.BACK || along == Follow.EVENT) return Follow(what, along, number, null, again, ways, values, index)
    val source = find(number)
    if (if (along == Follow.SCROLLED || along == Follow.PAGES) source.part != SCROLL else !source.isBox) fail("a part ${source.part} can't be followed this way")
    return Follow(what, along, 0, source, again, ways, values, index)
}

/** Where a part comes to rest, from the smallest place, and which one it's at. */
internal class Rest(val places: FloatArray, val at: Int, val tick: Boolean, val settle: Motion?)

internal fun View.selectionTick() {
    (rootView.findFocus() ?: this).performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
}

internal fun Reader.rest(tick: Boolean, motion: () -> Motion?): Rest {
    val places = FloatArray(u16()) { f32() }
    for (i in 1 until places.size) if (places[i] < places[i - 1]) fail("the places aren't in order")
    val at = u16()
    if (at >= maxOf(1, places.size)) fail("there is no place $at")
    return Rest(places, at, tick, motion())
}

/** The place for a part that a finger lets go of: the next one in its way, or the closest one when it's slow. */
internal fun FloatArray.next(from: Float, speed: Float, slowest: Float): Int {
    if (speed > slowest) indexOfFirst { it > from + 0.5f }.let { if (it >= 0) return it }
    if (speed < -slowest) indexOfLast { it < from - 0.5f }.let { if (it >= 0) return it }
    return indices.minByOrNull { abs(this[it] - from) } ?: 0
}

/** Something that follows a [Source]. */
internal interface Follower {
    fun moved()
}

/** Something that others follow, on the main thread. */
internal interface Source {
    val followers: ArrayList<Follower>

    /** How far it is, in the way of a track. */
    fun way(along: Int): Float
}

/**
 * The number that a plugin sends with an event, such as how far the phone leans. It comes some times in a second, and this goes there in each frame
 * between. It begins at 0 and stays there when nothing is to move.
 */
internal class Told(private val movers: Movers) : Source, Mover {
    override val followers = ArrayList<Follower>(0)
    private var place = 0f
    private var goal = 0f
    private var last = -1L
    private var left = 0

    override fun way(along: Int) = if (ValueAnimator.areAnimatorsEnabled()) place else 0f

    fun go(to: Float) {
        goal = to
        if (!ValueAnimator.areAnimatorsEnabled() || goal == place) return
        // One that begins again counts from its first frame.
        if (left == 0) last = -1
        left = REST
        movers.add(this)
    }

    override fun step(now: Long): Boolean {
        if (!ValueAnimator.areAnimatorsEnabled()) {
            left = 0
            return false
        }
        val passed = if (last < 0) FRAME else (now - last).toInt().coerceIn(1, REST)
        last = now
        left -= passed
        if (left <= 0) left = 0
        // In any unit: after this long nobody sees what is left of the way.
        place = if (left == 0) goal else goal + (place - goal) * exp(-passed / SOFT)
        for (i in followers.indices) followers[i].moved()
        return left > 0
    }

    private companion object {
        /** So many milliseconds bring it two thirds of the way. That is a bit more than there is between two numbers of a sensor. */
        const val SOFT = 60f
        const val REST = 420
        const val FRAME = 16
    }
}

/** The phone's back gesture, from 0 to 1. Android moves nothing by itself for it. */
internal class BackGesture(movers: Movers, private val events: Events, val screen: Screen) : Source {
    var shared = 0
    override val followers = ArrayList<Follower>(0)
    private var part = 0f
    private var fromRight = false

    // A spring counts in pixels, and stops half of one before its end.
    private val home = Spring(movers, {
        if (shared > 0) {
            for (i in screen.flights.indices.reversed()) {
                val flight = screen.flights[i]
                if (flight.source != null) flight.cancel()
            }
        }
        events.backs(false, fromRight)
    }) { put(it / STEPS) }

    override fun way(along: Int) = part

    private fun put(new: Float) {
        part = new
        if (shared > 0) screen.root.invalidate()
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

    val active get() = all.isNotEmpty()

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
 * Brings a number to its place. Without a motion the usual spring never goes past its goal.
 */
internal class Spring(private val movers: Movers, private val ended: () -> Unit = {}, private val epsilon: Float = 0.5f, private val put: (Float) -> Unit) : Mover {
    private var motion: Motion? = null
    private val basis by lazy { FloatArray(4) }
    private var goal = 0f
    private var away = 0f
    private var speed = 0f
    private var began = -1L
    var on = false
        private set

    private var elapsed = 0L

    // Keep the picture still under a finger. A tap resumes the same curve where it stopped.
    fun hold() {
        if (on) movers.remove(this)
    }

    fun resume() {
        if (!on) return
        began = -1
        movers.add(this)
    }

    fun go(from: Float, to: Float, speed: Float, motion: Motion? = null) {
        if (motion is Motion.Timed && (motion.time == 0L || from == to)) {
            stop()
            put(to)
            return
        }
        this.motion = motion
        elapsed = 0
        goal = to
        away = from - to
        // Faster than this it would come out on the other side.
        val most = PULL * abs(away)
        this.speed = if (motion == null && speed * away < 0) speed.coerceIn(-most, most) else speed
        began = -1
        on = true
        movers.add(this)
    }

    fun stop() {
        on = false
        movers.remove(this)
    }

    override fun step(now: Long): Boolean {
        if (began < 0) began = now - elapsed
        elapsed = now - began
        val time = elapsed / 1000f
        val left = when (val move = motion) {
            null -> {
                val dx = (away + (speed + PULL * away) * time) * exp(-PULL * time)
                on = time < LONGEST && (abs(dx) >= epsilon || time < 0.05f)
                dx
            }
            is Motion.Spring -> {
                move.basis(time, basis)
                val dx = basis[0] * away + basis[1] * speed
                val dv = basis[2] * away + basis[3] * speed
                on = time < MAX_SECONDS && (abs(dx) >= epsilon || abs(dv) >= epsilon * move.pull)
                dx
            }
            is Motion.Timed -> {
                on = elapsed < move.time
                // A fling starts at its own speed. The fraction left falls to zero with zero slope,
                // even when the finger would cover the distance many times in the allotted time.
                val v = -speed * (move.time / 1000f) / away
                if (v <= 0f) away * (1f - move.at(elapsed)) else {
                    val u = (elapsed.toFloat() / move.time).coerceAtMost(1f)
                    val rest = 1f - u
                    away * rest * rest / (rest * rest + v * u + u * u)
                }
            }
        }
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

/**
 * Moves a set of float channels along a [Motion] on [Movers], keeping each channel's place and speed so a change in the
 * middle carries its speed into a spring.
 */
internal class MotionRun(
    private val movers: Movers,
    private val motion: Motion,
    private val from: FloatArray,
    private val to: FloatArray,
    private val speed: FloatArray,
    private val eps: FloatArray,
    private val velScale: Float = 1f,
    private val apply: (now: FloatArray, done: Boolean) -> Unit,
) : Mover {
    constructor(
        movers: Movers,
        motion: Motion,
        from: FloatArray,
        to: FloatArray,
        speed: FloatArray,
        eps: FloatArray,
        apply: (now: FloatArray, done: Boolean) -> Unit,
    ) : this(movers, motion, from, to, speed, eps, 1f, apply)
    val now = from.copyOf()
    val vel = speed.copyOf()
    private val x0 = FloatArray(from.size) { from[it] - to[it] }
    private val basis = FloatArray(4)
    private var began = -1L
    var done = false
        private set

    fun start(): MotionRun {
        if (!ValueAnimator.areAnimatorsEnabled() || atRest()) {
            finish()
            return this
        }
        apply(now, false)
        movers.add(this)
        return this
    }

    fun stop() {
        movers.remove(this)
    }

    fun finishNow() {
        if (!done) finish()
    }

    /** Brings [now] and [vel] up to date at [at] ms (same clock as Choreographer) before reading them on interruption. */
    fun sample(at: Long) {
        if (done || began < 0L) return
        evaluate((at - began).coerceAtLeast(0L))
    }

    private fun atRest(): Boolean = when (motion) {
        is Motion.Timed -> motion.time <= 0L || from.indices.all { from[it] == to[it] }
        is Motion.Spring -> from.indices.all { abs(x0[it]) < eps[it] && abs(speed[it]) < eps[it] * motion.pull * velScale }
    }

    private fun evaluate(elapsedMs: Long): Boolean = when (motion) {
        is Motion.Timed -> {
            val p = motion.at(elapsedMs)
            val slope = motion.slope(elapsedMs)
            val ended = elapsedMs >= motion.time
            for (i in now.indices) {
                val diff = to[i] - from[i]
                now[i] = if (ended) to[i] else from[i] + diff * p
                vel[i] = if (ended) 0f else diff * slope
            }
            ended
        }
        is Motion.Spring -> {
            val t = elapsedMs / 1000f
            motion.basis(t, basis)
            val a = basis[0]
            val b = basis[1]
            val ap = basis[2]
            val bp = basis[3]
            var settled = true
            for (i in now.indices) {
                val dx = a * x0[i] + b * speed[i]
                val dv = ap * x0[i] + bp * speed[i]
                now[i] = to[i] + dx
                vel[i] = dv
                if (abs(dx) >= eps[i] || abs(dv) >= eps[i] * motion.pull * velScale) settled = false
            }
            t >= MAX_SECONDS || settled
        }
    }

    private fun finish() {
        done = true
        to.copyInto(now)
        vel.fill(0f)
        movers.remove(this)
        apply(now, true)
    }

    override fun step(now: Long): Boolean {
        if (!ValueAnimator.areAnimatorsEnabled()) {
            finish()
            return false
        }
        if (began < 0L) began = now
        val ended = evaluate((now - began).coerceAtLeast(0L))
        if (ended) {
            finish()
            return false
        }
        apply(this.now, false)
        return true
    }
}

private const val MAX_SECONDS = 10f
