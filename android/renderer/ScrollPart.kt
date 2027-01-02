package drip.renderer

import android.animation.ValueAnimator
import android.graphics.Canvas
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction
import android.view.animation.AnimationUtils
import android.widget.EdgeEffect
import android.widget.OverScroller
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.sign

/** A jump glides past so many pages at most. The engine makes as many, by the same number. */
private const val MOST_PASSED = 7

/** Cross-axis room when `clip_cross` is false: lets shadows and badges overhang without clipping. */
internal const val CROSS_OVERHANG = 1 shl 20

/**
 * Scrolls one way, with the physics and the edges of Android's own `ScrollView`. Scroll boxes inside each other, and views
 * from plugins, agree through Android's nested scrolling: the inner one goes first and passes on what it can't use. It takes
 * Android's `ScrollView` style for its scroll bar, which stays hidden unless `bars` is true.
 */
internal class ScrollPart(screen: Screen) : Group(screen, android.R.attr.scrollViewStyle), Source {
    override val access = Access(this, screen)

    internal var across = false
        private set
    val sideways get() = across
    private var clipCross = true
    val clipsCross get() = clipCross
    private var bars = false
    private var insideWidth = 0
    private var insideHeight = 0

    /** Whether the engine hears of it. */
    var heard = false

    /** The place that was sent last, so that a frame without a change sends nothing. */
    private var told = 0L

    private val scroller = OverScroller(context)
    private var before = EdgeEffect(context)
    private var after = EdgeEffect(context)
    private val slop = ViewConfiguration.get(context).scaledTouchSlop
    private val slowest = ViewConfiguration.get(context).scaledMinimumFlingVelocity

    private var dragging = false

    /** The engine has moved the page away from the finger, which has to come back for another drag. */
    private var letGo = false
    private var finger = 0
    private var downTime = -1L
    private var last = 0f
    private var startX = 0f
    private var startY = 0f
    private var speed: VelocityTracker? = null

    override val followers = ArrayList<Follower>(0)
    override fun way(along: Int) = if (along == Follow.PAGES) pageWay() else offset.toFloat()

    /** Which page this scroll is on (1.0 is one page), from 0 in reading order even when mirrored. */
    private fun pageWay(): Float {
        val count = places.size
        if (count <= 1) return 0f
        val now = offset.toFloat()
        val raw = when {
            now <= places[0] -> 0f
            now >= places[count - 1] -> (count - 1).toFloat()
            else -> {
                var low = 0
                var high = count - 1
                while (high - low > 1) {
                    val middle = (low + high) / 2
                    if (places[middle] <= now) low = middle else high = middle
                }
                val span = places[high] - places[low]
                low + if (span > 0f) (now - places[low]) / span else 0f
            }
        }
        return if (across && layoutDirection == LAYOUT_DIRECTION_RTL) (count - 1) - raw else raw
    }

    /** The places where it stops, as the pages of a pager. */
    private var places = FloatArray(0)
    private var at = 0
    private var tick = false
    private var settling: Motion? = null
    private var wishes = false
    private val snap = Spring(screen.movers, ::stands, epsilon = 1.5f) { move(Math.round(it)) }

    /** It has another page than the engine heard of last. The engine keeps those on the way until it stands still. */
    private var turning = false

    // Scroll thresholds that fire `passed` once in each direction.
    private var markPlaces = IntArray(0)
    private var markPast = BooleanArray(0)

    /** A place below 0 watches the way of the scroll. This is how far the user has gone against the way that was said last. */
    private var markRuns = IntArray(0)

    fun marks(new: Marks) {
        markPlaces = new.places
        markPast = new.past.copyOf()
        if (markRuns.size != new.places.size) markRuns = IntArray(new.places.size)
    }

    private fun checkMarks() {
        val pos = offset
        for (i in markPlaces.indices) {
            val place = markPlaces[i]
            // At the very top the way is always up, whatever brought the page there.
            mark(i, if (place < 0) markPast[i] && pos > 0 else if (place == 0) pos > 0 else pos >= place)
        }
    }

    private fun mark(i: Int, now: Boolean) {
        if (now == markPast[i]) return
        markPast[i] = now
        markRuns[i] = 0
        node?.let { screen.events.passed(it, i, now) }
    }

    /** Moves as a finger, a fling, a wheel or a screen reader wants it, and gives by how much. What a script or the engine moves turns nothing. */
    private fun moveForUser(to: Int): Int {
        val was = offset
        move(to)
        val by = offset - was
        for (i in markPlaces.indices) {
            if (markPlaces[i] >= 0) continue
            val run = max(0, markRuns[i] + if (markPast[i]) -by else by)
            markRuns[i] = run
            if (run >= -markPlaces[i]) mark(i, !markPast[i])
        }
        if (by != 0 && !across) slips { slip, page -> if (!slip.first) slip.moved(page, by) }
        return by
    }

    /** Lets enclosing `first` slips consume vertical movement before the scroll moves. */
    private fun takeFirstSlips(by: Int): Int {
        if (by == 0 || across || range == 0) return 0
        var left = by
        slips { slip, page -> if (slip.first && left != 0) left -= slip.take(page, left) }
        return by - left
    }

    private fun hasFirstSlipRoom(velocity: Int): Boolean {
        if (across || range == 0 || velocity == 0) return false
        var room = false
        slips { slip, _ -> if (slip.canTake(velocity)) room = true }
        return room
    }

    /** Each bar that goes along with this scroll, and the outermost upright scroll around this one that is in the same box. */
    private inline fun slips(work: (Slip, ScrollPart) -> Unit) {
        if (screen.slips.isEmpty()) return
        var page = this
        var at = parent
        while (at != null) {
            if (at is ScrollPart && !at.across) page = at
            (at as? BoxPart)?.slip?.let { work(it, page) }
            at = at.parent
        }
    }

    val flies get() = !scroller.isFinished
    val atTop get() = offset == 0

    /** Whether a part is on the page where this pager rests. */
    fun isAt(child: View) = places.isNotEmpty() && pageOf(child) == at

    fun rest(new: Rest) {
        // Another width moves all places. The page stays, and at once.
        settling = new.settle
        tick = new.tick
        val same = places.contentEquals(new.places)
        if (same && at == new.at) return
        wishes = same && settled != 0
        if (at != new.at) turning = true
        places = new.places
        at = new.at
        if (!dragging && !wishes) snap.stop()
        if (!same) for (i in followers.indices) followers[i].moved()
    }

    /** Goes to one of its places. Says whether it has any. */
    private fun rests(speed: Float, released: Boolean = false): Boolean {
        if (places.isEmpty()) return false
        // A slow finger chooses the nearest page. Wheel and screen reader turns always have a direction.
        val direction = if (released && abs(speed) < 400f * screen.unit) 0f else speed
        turnTo(places.next(offset.toFloat(), direction, 0f), speed, released)
        return true
    }

    private fun turnTo(page: Int, speed: Float, released: Boolean) {
        if (tick && released && page != at) selectionTick()
        at = page
        turning = true
        node?.let { screen.events.rests(it, at) }
        glide(speed)
        slips { slip, _ -> slip.rest() }
    }

    private fun glide(speed: Float) {
        val to = places[at]
        if (ValueAnimator.areAnimatorsEnabled()) snap.go(offset.toFloat(), to, speed, settling) else {
            snap.stop()
            move(Math.round(to))
        }
        if (!snap.on) stands()
    }

    private fun stands() {
        if (!turning) return
        turning = false
        node?.let { screen.events.stands(it, at) }
    }

    /** A longer jump over pages begins close to its goal. The engine makes only so many of them. */
    private fun comeCloser() {
        val here = places.next(offset.toFloat(), 0f, 0f)
        if (abs(at - here) > MOST_PASSED) move(Math.round(places[if (at > here) at - MOST_PASSED else at + MOST_PASSED]))
    }

    private val offset get() = if (across) scrollX else scrollY
    private val length get() = if (across) width else height
    private val range get() = max(0, if (across) insideWidth - width else insideHeight - height)
    private val axis get() = if (across) SCROLL_AXIS_HORIZONTAL else SCROLL_AXIS_VERTICAL

    init {
        setWillNotDraw(false)
        isFocusable = false
        isNestedScrollingEnabled = true
        isVerticalFadingEdgeEnabled = false
        isHorizontalFadingEdgeEnabled = false
        isVerticalScrollBarEnabled = false
        isHorizontalScrollBarEnabled = false
        isScrollbarFadingEnabled = false
        access.weigh()
        overScrollMode = OVER_SCROLL_IF_CONTENT_SCROLLS
    }

    fun show(across: Boolean, clipCross: Boolean, bars: Boolean, width: Int, height: Int) {
        val wasBars = this.bars
        val changed = this.across != across || this.clipCross != clipCross || wasBars != bars
        this.across = across
        this.clipCross = clipCross
        this.bars = bars
        insideWidth = width
        insideHeight = height
        isVerticalScrollBarEnabled = bars && !across
        isHorizontalScrollBarEnabled = bars && across
        isScrollbarFadingEnabled = bars
        if (bars && !wasBars) awakenScrollBars()
        if (changed) invalidate()
    }

    // What the engine wants waits for the end of the block, because the sizes that limit it may come later.

    private class Wish(val x: Int, val y: Int, val way: Int)

    private var wish: Wish? = null
    private var byX = 0
    private var byY = 0
    /** True once a finger, wheel or screen reader took over after the last smooth `scroll_to`, so late height refinements yield. */
    private var userTook = false

    fun goTo(x: Int, y: Int, way: Int) {
        wish = Wish(x, y, way)
        if (!heard && way == 0) {
            // The engine knows the request. Report a clamp or a return to zero before the next tap.
            told = x.toLong() shl 32 or y.toLong()
            screen.moved.add(this)
        }
        byX = 0
        byY = 0
    }

    /** What is above the visible part got longer or shorter. This follows, so that nothing seems to move. */
    fun goBy(x: Int, y: Int) {
        byX += x
        byY += y
    }

    /** After a block: the size of this box or of what's inside may have changed. */
    fun settle(fromKeyboard: Boolean = false) {
        val askedWish = wish
        val hadWish = askedWish != null
        askedWish?.let { scroll(if (across) it.x else it.y, it.way) }
        wish = null
        // A finger needs nothing for this: it only moves the page by what the finger moves. A fling counts from its start.
        val by = if (across) byX else byY
        byX = 0
        byY = 0
        carried += by
        if (by != 0 || offset > range) move(offset + by)
        if (places.isNotEmpty() && !dragging) {
            if (wishes) {
                comeCloser()
                glide(0f)
            } else if (!snap.on) {
                move(Math.round(places[at]))
                stands()
            }
            wishes = false
            for (i in followers.indices) followers[i].moved()
        }
        if (!screen.keyboardMoves.running && !fromKeyboard) {
            wishUnderKeyboard = false
            keyboardWish = null
        }
        if (askedWish != null && screen.keyboardMoves.running) {
            wishUnderKeyboard = true
            val wanted = if (across) askedWish.x else askedWish.y
            // While the keyboard is still shrinking this scroll, a wish past the current range waits for room to open.
            keyboardWish = if (wanted > range) askedWish else null
        } else if (fromKeyboard && keyboardWish != null) {
            if (dragging || userTook) {
                keyboardWish = null
            } else {
                val wanted = if (across) keyboardWish!!.x else keyboardWish!!.y
                val target = wanted.coerceIn(0, range)
                if (target != offset) {
                    scroller.abortAnimation()
                    glides = false
                    move(target)
                }
                if (wanted <= range || !screen.keyboardMoves.running) keyboardWish = null
            }
        }
        val moveNow = fromKeyboard || screen.keyboardMoves.running
        // The keyboard takes space from the field that opened it, or a growing multiline field needs more room above the keyboard.
        val focused = findFocus()
        if (hadWish) {
            if (focused is InputPart && ((focused.parent as? BoxPart) ?: focused).height <= height) {
                focused.grew = false
            }
        } else if (focused != null && ((!wishUnderKeyboard && length < settled) || (focused is InputPart && focused.grew))) {
            if (focused is InputPart) {
                val grew = focused.grew
                focused.grew = false
                focused.keepInSight(immediate = grew || moveNow)
            } else {
                focused.requestRectangleOnScreen(Rect(0, 0, focused.width, focused.height), moveNow)
            }
        }
        settled = length
        checkMarks()
    }

    private var settled = 0
    private var wishUnderKeyboard = false
    private var keyboardWish: Wish? = null

    private fun move(to: Int) {
        val place = to.coerceIn(0, range)
        if (across) scrollTo(place, 0) else scrollTo(0, place)
    }

    /** Goes to a place. Way 0 jumps and ends a drag; way 1 glides (or jumps without animations) and yields to an active drag; way 2 refines a running glide and yields to any user touch. */
    private fun scroll(place: Int, way: Int) {
        if (way != 0 && dragging) return
        if (way == 2 && userTook) return
        scroller.abortAnimation()
        if (way == 0) letGo = true
        if (way != 2) userTook = false
        val to = place.coerceIn(0, range)
        if (way == 0 || !ValueAnimator.areAnimatorsEnabled()) {
            glides = false
            return move(to)
        }
        if (to == offset) {
            glides = false
            return
        }
        carried = 0
        glides = true
        val ms = if (way == 2) 180 else (abs(to - offset) / max(1f, screen.unit) * 0.4f).toInt().coerceIn(220, 420)
        if (across) scroller.startScroll(offset, 0, to - offset, 0, ms) else scroller.startScroll(0, offset, 0, to - offset, ms)
        goOn()
    }

    override fun onScrollChanged(x: Int, y: Int, oldX: Int, oldY: Int) {
        super.onScrollChanged(x, y, oldX, oldY)
        if (bars) awakenScrollBars()
        hurry(abs(x - oldX + y - oldY))
        if (!heard) screen.moved.add(this)
        else if (this !in screen.scrolled) screen.scrolled += this
        checkMarks()
        for (i in followers.indices) followers[i].moved()
        screen.wakeShaders()
        if (screen.flights.isNotEmpty()) screen.root.invalidate()
    }

    private var scrolledAt = 0L

    /**
     * Tells Android how fast the page goes, as its own `ScrollView` does. Then a phone with more than 60 Hz uses them for a
     * fast page, and fewer when it gets slow. It counts for one frame, so a page at rest asks for nothing. What moves in
     * another way needs nothing: Android sees it, and gives a finger the most by itself.
     */
    private fun hurry(way: Int) {
        if (Build.VERSION.SDK_INT < 35) return
        val now = AnimationUtils.currentAnimationTimeMillis()
        val time = now - scrolledAt
        scrolledAt = now
        // It began just now, or this is the second change for the same frame.
        if (time in 1..100) From35.hurry(this, way * 1000f / time)
    }

    /** Called before a frame is drawn, so at most once for each, and before a tap in it. */
    fun tell() {
        val place = scrollX.toLong() shl 32 or scrollY.toLong()
        if (place == told) return
        told = place
        node?.let { screen.events.scrolled(it, scrollX, scrollY) }
    }

    /** Whether a part of what should be seen has nothing in it, because the engine hasn't made those rows yet. */
    fun hasHole(): Boolean {
        if (childCount == 0) return false
        var first = Int.MAX_VALUE
        var last = 0
        for (i in 0 until childCount) {
            val child = getChildAt(i)
            first = minOf(first, if (across) child.left else child.top)
            last = maxOf(last, if (across) child.right else child.bottom)
        }
        // Space around the content isn't a hole. Rows that are missing leave out far more than that.
        val some = length / 4
        return first > offset && first > some || last < offset + length && (if (across) insideWidth else insideHeight) - last > some
    }

    /** How far [goBy] has moved the page since [scroller] began. */
    private var carried = 0

    /** It has no end of its own, because the page can get longer or shorter on the way. */
    private fun fling(velocity: Int) {
        carried = 0
        glides = false
        val first = Int.MIN_VALUE
        val last = Int.MAX_VALUE
        if (across) scroller.fling(offset, 0, velocity, 0, first, last, 0, 0) else scroller.fling(0, offset, 0, velocity, 0, 0, first, last)
        goOn()
    }

    private fun goOn() {
        if (this !in screen.flying) screen.flying += this
        postInvalidateOnAnimation()
    }

    /**
     * The next step of a fling, before each frame. Android has `computeScroll` for this, but that comes while the frame is
     * drawn, so the engine would hear of it a frame later. False at the end.
     */
    fun fly(): Boolean {
        if (!scroller.computeScrollOffset()) {
            slips { slip, _ -> slip.rest() }
            return false
        }
        val to = carried + if (across) scroller.currX else scroller.currY
        var takenBySlip = 0
        if (glides && !userTook) {
            move(to)
        } else {
            val step = to - offset
            takenBySlip = takeFirstSlips(step)
            carried -= takenBySlip
            moveForUser(offset + step - takenBySlip)
        }
        val next = to - takenBySlip
        if (next < 0 || next > range) {
            if (range > 0) (if (next < 0) before else after).onAbsorb(scroller.currVelocity.toInt())
            scroller.abortAnimation()
        }
        postInvalidateOnAnimation()
        return true
    }

    // Fingers

    override fun shouldDelayChildPressedState() = range > 0

    private fun position(event: MotionEvent) = if (across) event.screenX(finger) else event.screenY(finger)

    /** Something inside wants this direction. With nothing to scroll, this box takes no part in that, but leaves the finger to it. */
    private var asked = false
    private var askedScroll: ScrollPart? = null

    /** Something inside wants the perpendicular direction. */
    private var otherScroll: ScrollPart? = null
    private var otherDragInside = false

    internal val canMove get() = range > 0 || hasNestedScrollingParent()

    /** Whether this scroll (or one inside it) can still move in the direction of a finger move [by]. */
    internal fun canMove(by: Float): Boolean {
        val leastOffset = if (places.isNotEmpty()) Math.round(places.first()).coerceIn(0, range) else 0
        val mostOffset = if (places.isNotEmpty()) Math.round(places.last()).coerceIn(0, range) else range
        val selfCan = mostOffset > leastOffset && (if (by < 0f) offset < mostOffset else offset > leastOffset)
        if (selfCan) return true
        val inner = askedScroll
        return asked && (inner == null || inner.canMove(by))
    }

    /** Whether anything else on this touch path handles the perpendicular direction. */
    private fun hasOtherAxis(): Boolean {
        if (otherDragInside || otherScroll?.canMove == true) return true
        val dragBit = if (across) DRAG_DOWN else DRAG_ACROSS
        var at = parent
        while (at != null) {
            if (at is ScrollPart && at.across != across && at.canMove) return true
            if (at is BoxPart && at.dragAxes and dragBit != 0) return true
            at = at.parent
        }
        return false
    }

    // Plain boxes can disappear from the view tree. Match each visible part to the nearest page centre.
    private fun pageOf(child: View) = places.next((child.left + child.right - width) / 2f, 0f, 0f)

    private val peeks get() = across && places.size > 1 && places[1] < width

    override fun addChildrenForAccessibility(children: ArrayList<View>) {
        val first = children.size
        super.addChildrenForAccessibility(children)
        if (!peeks) return
        for (i in children.lastIndex downTo first) {
            var part = children[i]
            while (part.parent !== this) part = part.parent as? View ?: break
            if (pageOf(part) != at) children.removeAt(i)
        }
    }

    private var neighbour = -1
    private var leaving = false

    private fun edge(event: MotionEvent): Int {
        if (!peeks) return -1
        val x = event.x + scrollX
        for (i in childCount - 1 downTo 0) {
            val child = getChildAt(i)
            if (x >= child.left && x < child.right) return pageOf(child).takeUnless { it == at } ?: -1
        }
        return -1
    }

    private fun down(event: MotionEvent) {
        if (event.downTime == downTime && speed != null) {
            // View.dispatchTouchEvent calls stopNestedScroll on ACTION_DOWN before onTouchEvent.
            startNestedScroll(axis)
            return
        }
        downTime = event.downTime
        letGo = false
        userTook = true
        asked = false
        askedScroll = null
        otherScroll = null
        otherDragInside = false
        finger = event.getPointerId(0)
        last = position(event)
        startX = event.screenX(finger)
        startY = event.screenY(finger)
        speed?.recycle()
        speed = VelocityTracker.obtain()
        speed?.addOnScreen(event)
        // Stop a fling. On the way to a place, let Android press the child under the finger.
        dragging = moves() || held(before) || held(after)
        neighbour = if (dragging) -1 else edge(event)
        val point = offset + if (across) event.x else event.y
        leaving = snap.on && (neighbour >= 0 || point < places[at] || point >= places[at] + length)
        if (leaving) neighbour = -1
        if (dragging) snap.stop() else snap.hold()
        if (dragging) parent?.requestDisallowInterceptTouchEvent(true)
        glides = false
        scroller.abortAnimation()
        startNestedScroll(axis)
    }

    /** The end of a fling is so slow that nobody sees it. A tap there is meant for what is under it. */
    private fun moves() = scroller.computeScrollOffset() && !scroller.isFinished && (glides || scroller.currVelocity > slowest)

    /** It goes to a place that the engine has said, and not as far as a finger threw it. */
    private var glides = false

    private fun held(edge: EdgeEffect) = Build.VERSION.SDK_INT >= 31 && From31.distance(edge) > 0

    /** The finger has moved far enough, and more this way than the other unless nobody else wants that way. */
    private fun passed(event: MotionEvent): Boolean {
        if (!canMove) return false
        val x = abs(event.screenX(finger) - startX)
        val y = abs(event.screenY(finger) - startY)
        return if (across) {
            x > slop && (x >= y || !hasOtherAxis())
        } else {
            y > slop && (y >= x || !hasOtherAxis())
        }
    }

    private fun begin(event: MotionEvent) {
        val caught = snap.on
        snap.stop()
        dragging = true
        screen.cancelTouchedInside(this)
        if (caught) {
            // Android sends this move to the child as a cancel. Use it here before the next one.
            drag(Math.round(last - position(event)), event)
            last = position(event)
            parent?.requestDisallowInterceptTouchEvent(true)
            return
        }
        // Starts at the edge of the slop, so that nothing jumps.
        val way = position(event) - last
        last += if (way > 0) slop else -slop
        parent?.requestDisallowInterceptTouchEvent(true)
    }

    /**
     * Once something inside has taken the finger, Android asks this box no more, so it doesn't see the end. Without that, the
     * box around it would think at the next finger that nothing scrolls inside, and take it.
     */
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        val taken = super.dispatchTouchEvent(event)
        if (event.ends && speed != null) end()
        return taken
    }

    /** Something inside has taken the finger, such as a list on the arriving page. The page goes on to its place meanwhile. */
    override fun requestDisallowInterceptTouchEvent(disallow: Boolean) {
        if (disallow && !dragging) snap.resume()
        super.requestDisallowInterceptTouchEvent(disallow)
    }

    override fun onInterceptTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> down(event)
            MotionEvent.ACTION_MOVE -> {
                speed?.addOnScreen(event)
                // Something inside that wants the same direction has said so.
                if (!dragging && !letGo && !asked && passed(event)) begin(event)
            }
            MotionEvent.ACTION_POINTER_UP -> otherFinger(event)
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> end()
        }
        return dragging || neighbour >= 0 || leaving
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> if (!dragging && neighbour < 0 && !leaving) down(event) else startNestedScroll(axis)
            MotionEvent.ACTION_MOVE -> {
                speed?.addOnScreen(event)
                if (!dragging && !letGo && passed(event)) begin(event)
                if (dragging && !letGo) {
                    val now = position(event)
                    drag(Math.round(last - now), event)
                    last -= Math.round(last - now)
                }
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                neighbour = -1
                finger = event.getPointerId(event.actionIndex)
                last = position(event)
            }
            MotionEvent.ACTION_POINTER_UP -> otherFinger(event)
            MotionEvent.ACTION_UP -> {
                if (!dragging && !letGo && neighbour >= 0 && abs(event.screenX(finger) - startX) <= slop &&
                    abs(event.screenY(finger) - startY) <= slop && edge(event) == neighbour) {
                    turnTo(neighbour, 0f, released = true)
                } else if (dragging && !letGo) {
                    speed?.addOnScreen(event)
                    speed?.computeCurrentVelocity(1000, screen.fastest)
                    val velocity = -((if (across) speed?.getXVelocity(finger) else speed?.getYVelocity(finger)) ?: 0f)
                    if (places.isEmpty()) {
                        val fling = velocity.toInt()
                        if (abs(fling) > slowest) release(fling)
                    } else if (!dispatchNestedPreFling(if (across) velocity else 0f, if (across) 0f else velocity)) {
                        rests(velocity, released = true)
                    }
                }
                end()
            }
            MotionEvent.ACTION_CANCEL -> {
                if (dragging) rests(0f)
                end()
            }
        }
        return true
    }

    /** A mouse wheel, or two fingers on a touchpad. What this box can't use goes to the one around it. */
    override fun onGenericMotionEvent(event: MotionEvent): Boolean {
        if (event.actionMasked != MotionEvent.ACTION_SCROLL) return super.onGenericMotionEvent(event)
        // With the shift key a wheel goes sideways, as everywhere.
        val shift = event.metaState and KeyEvent.META_SHIFT_ON != 0
        val sideways = event.getAxisValue(MotionEvent.AXIS_HSCROLL)
        val turned = event.getAxisValue(MotionEvent.AXIS_VSCROLL)
        val by = if (!across) (if (shift) 0f else -turned) else if (sideways != 0f) sideways else if (shift) -turned else 0f
        if (by == 0f) return super.onGenericMotionEvent(event)
        if (places.isNotEmpty()) {
            val before = at
            // One page for each turn, and none while it's on its way.
            return snap.on || rests(by.sign * (slowest + 1f)) && at != before
        }
        userTook = true
        glides = false
        snap.stop()
        scroller.abortAnimation()
        val step = Math.round(by * wheel)
        val takenBySlip = takeFirstSlips(step)
        val moved = takenBySlip != 0 || moveForUser(offset + step - takenBySlip) != 0
        if (moved) slips { slip, _ -> slip.soon() }
        return moved
    }

    private val wheel = ViewConfiguration.get(context).run { if (across) scaledHorizontalScrollFactor else scaledVerticalScrollFactor }

    private fun otherFinger(event: MotionEvent) {
        if (event.getPointerId(event.actionIndex) != finger) return
        finger = event.getPointerId(if (event.actionIndex == 0) 1 else 0)
        last = position(event)
        startX = event.screenX(finger)
        startY = event.screenY(finger)
        speed?.clear()
    }

    private fun end() {
        if (!dragging) snap.resume()
        leaving = false
        dragging = false
        downTime = -1L
        otherScroll = null
        otherDragInside = false
        speed?.recycle()
        speed = null
        before.onRelease()
        after.onRelease()
        stopNestedScroll()
        postInvalidateOnAnimation()
    }

    /** Moves by a finger. First an edge that is pulled goes back, then this box moves, and the rest is for the one around it. */
    private fun drag(way: Int, event: MotionEvent) {
        val side = if (across) event.y / max(1, height) else event.x / max(1, width)
        var left = way - giveBack(way, side)
        // A sheet around it goes up before the list in it moves.
        taken.fill(0)
        if (across) dispatchNestedPreScroll(left, 0, taken, null) else dispatchNestedPreScroll(0, left, taken, null)
        left -= taken[if (across) 0 else 1]
        left -= takeFirstSlips(left)
        val used = moveForUser(offset + left)
        val rest = left - used
        val passed = if (across) dispatchNestedScroll(used, 0, rest, 0, null) else dispatchNestedScroll(0, used, 0, rest, null)
        if (rest == 0 || range == 0 || passed) return
        val part = abs(rest).toFloat() / max(1, length)
        if (rest < 0) pull(before, part, if (across) 1 - side else side) else pull(after, part, if (across) side else 1 - side)
        postInvalidateOnAnimation()
    }

    private val taken = IntArray(2)

    private fun pull(edge: EdgeEffect, part: Float, side: Float) {
        if (Build.VERSION.SDK_INT >= 31) From31.pull(edge, part, side) else edge.onPull(part, side)
    }

    private fun giveBack(way: Int, side: Float): Int {
        if (Build.VERSION.SDK_INT < 31 || way == 0) return 0
        val edge = if (way > 0) before else after
        if (From31.distance(edge) == 0f) return 0
        val used = From31.pull(edge, -abs(way).toFloat() / max(1, length), if (way > 0) side else 1 - side)
        postInvalidateOnAnimation()
        return Math.round(-used * length) * if (way > 0) 1 else -1
    }

    private fun release(velocity: Int) {
        val x = if (across) velocity.toFloat() else 0f
        val y = if (across) 0f else velocity.toFloat()
        if (dispatchNestedPreFling(x, y)) return
        val can = (if (velocity > 0) offset < range else offset > 0) || hasFirstSlipRoom(velocity)
        dispatchNestedFling(x, y, can)
        if (can) fling(velocity)
    }

    // What a scroll box inside this one passes on

    override fun onStartNestedScroll(child: View, target: View, axes: Int): Boolean {
        if (axes and axis == 0) {
            val other = if (across) SCROLL_AXIS_VERTICAL else SCROLL_AXIS_HORIZONTAL
            if (axes and other != 0) {
                if (target is ScrollPart) otherScroll = target else otherDragInside = true
            }
            return false
        }
        userTook = true
        glides = false
        scroller.abortAnimation()
        asked = true
        askedScroll = target as? ScrollPart
        return range > 0
    }

    override fun onNestedScrollAccepted(child: View, target: View, axes: Int) {
        super.onNestedScrollAccepted(child, target, axes)
        startNestedScroll(axis)
    }

    override fun onStopNestedScroll(target: View) {
        super.onStopNestedScroll(target)
        askedScroll = null
        stopNestedScroll()
    }

    override fun onNestedScroll(target: View, usedX: Int, usedY: Int, restX: Int, restY: Int) {
        val rest = if (across) restX else restY
        val used = moveForUser(offset + rest)
        if (across) dispatchNestedScroll(used, 0, rest - used, 0, null) else dispatchNestedScroll(0, used, 0, rest - used, null)
    }

    override fun onNestedPreScroll(target: View, x: Int, y: Int, used: IntArray) {
        dispatchNestedPreScroll(x, y, used, null)
    }

    override fun onNestedPreFling(target: View, x: Float, y: Float) = dispatchNestedPreFling(x, y)

    override fun onNestedFling(target: View, x: Float, y: Float, consumed: Boolean): Boolean {
        if (consumed) return false
        release((if (across) x else y).toInt())
        return true
    }

    // Drawing

    override fun recolour() = Unit

    override fun dispatchDraw(canvas: Canvas) {
        val saved = canvas.save()
        if (clipCross) {
            canvas.clipRect(scrollX, scrollY, scrollX + width, scrollY + height)
        } else if (across) {
            canvas.clipRect(scrollX, scrollY - CROSS_OVERHANG, scrollX + width, scrollY + height + CROSS_OVERHANG)
        } else {
            canvas.clipRect(scrollX - CROSS_OVERHANG, scrollY, scrollX + width + CROSS_OVERHANG, scrollY + height)
        }
        super.dispatchDraw(canvas)
        canvas.restoreToCount(saved)
    }

    override fun draw(canvas: Canvas) {
        super.draw(canvas)
        if (!before.isFinished) edge(canvas, before, if (across) 270f else 0f)
        if (!after.isFinished) edge(canvas, after, if (across) 90f else 180f)
    }

    /** An edge draws itself at the top of a view, so the canvas is turned to where it belongs. */
    private fun edge(canvas: Canvas, edge: EdgeEffect, turn: Float) {
        val saved = canvas.save()
        canvas.translate(scrollX.toFloat(), scrollY.toFloat())
        when (turn) {
            90f -> canvas.translate(width.toFloat(), 0f)
            180f -> canvas.translate(width.toFloat(), height.toFloat())
            270f -> canvas.translate(0f, height.toFloat())
        }
        canvas.rotate(turn)
        if (across) edge.setSize(height, width) else edge.setSize(width, height)
        if (edge.draw(canvas)) postInvalidateOnAnimation()
        canvas.restoreToCount(saved)
    }

    override fun computeVerticalScrollRange() = insideHeight
    override fun computeHorizontalScrollRange() = insideWidth

    // Focus and screen readers

    override fun requestChildFocus(child: View, focused: View) {
        super.requestChildFocus(child, focused)
        if (!isInTouchMode) focused.requestRectangleOnScreen(Rect(0, 0, focused.width, focused.height))
    }

    override fun requestChildRectangleOnScreen(child: View, area: Rect, immediate: Boolean): Boolean {
        area.offset(child.left - child.scrollX, child.top - child.scrollY)
        val start = if (across) area.left else area.top
        val end = if (across) area.right else area.bottom
        val way = when {
            // The start matters more when it doesn't fit.
            start < offset || end - start > length -> start - offset
            end > offset + length -> end - offset - length
            else -> 0
        }
        val to = (offset + way).coerceIn(0, range)
        if (to == offset) return false
        if (immediate) move(to) else scroll(to, 1)
        return true
    }

    override fun getAccessibilityClassName(): CharSequence =
        access.className ?: if (across) "android.widget.HorizontalScrollView" else "android.widget.ScrollView"

    override fun onInitializeAccessibilityEvent(event: AccessibilityEvent) {
        super.onInitializeAccessibilityEvent(event)
        event.isScrollable = range > 0
        event.scrollX = scrollX
        event.scrollY = scrollY
        event.maxScrollX = if (across) range else 0
        event.maxScrollY = if (across) 0 else range
    }

    private val reversedPages get() = peeks && layoutDirection == LAYOUT_DIRECTION_RTL

    override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        info.isScrollable = range > 0
        if (offset > 0) {
            info.addAction(if (reversedPages) AccessibilityAction.ACTION_SCROLL_FORWARD else AccessibilityAction.ACTION_SCROLL_BACKWARD)
            info.addAction(if (across) AccessibilityAction.ACTION_SCROLL_LEFT else AccessibilityAction.ACTION_SCROLL_UP)
        }
        if (offset < range) {
            info.addAction(if (reversedPages) AccessibilityAction.ACTION_SCROLL_BACKWARD else AccessibilityAction.ACTION_SCROLL_FORWARD)
            info.addAction(if (across) AccessibilityAction.ACTION_SCROLL_RIGHT else AccessibilityAction.ACTION_SCROLL_DOWN)
        }
    }

    override fun performAccessibilityAction(action: Int, arguments: Bundle?): Boolean {
        val way = when (action) {
            AccessibilityNodeInfo.ACTION_SCROLL_FORWARD -> if (reversedPages) -1 else 1
            AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD -> if (reversedPages) 1 else -1
            AccessibilityAction.ACTION_SCROLL_DOWN.id, AccessibilityAction.ACTION_SCROLL_RIGHT.id -> 1
            AccessibilityAction.ACTION_SCROLL_UP.id, AccessibilityAction.ACTION_SCROLL_LEFT.id -> -1
            else -> return super.performAccessibilityAction(action, arguments)
        }
        if (places.isNotEmpty()) {
            userTook = true
            return rests(way * (slowest + 1f))
        }
        val to = (offset + way * length).coerceIn(0, range)
        if (to == offset) return false
        scroll(to, 1)
        userTook = true
        return true
    }

    override fun reset() {
        super.reset()
        scroller.abortAnimation()
        snap.stop()
        places = FloatArray(0)
        at = 0
        tick = false
        wishes = false
        turning = false
        markPlaces = IntArray(0)
        markPast = BooleanArray(0)
        markRuns = IntArray(0)
        followers.clear()
        heard = false
        wish = null
        userTook = false
        glides = false
        byX = 0
        byY = 0
        asked = false
        askedScroll = null
        otherScroll = null
        otherDragInside = false
        downTime = -1L
        scrollTo(0, 0)
        told = 0
        settled = 0
        wishUnderKeyboard = false
        keyboardWish = null
        show(false, true, false, 0, 0)
    }
}
