package drip.renderer

import android.graphics.Bitmap
import android.graphics.BlurMaskFilter
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Shader
import android.os.Build
import android.view.View
import android.view.ViewGroup
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sin

/** Captured old visual state of a departing `shared` box, in window coordinates. */
internal class CapturedShared(
    val left: Float,
    val top: Float,
    val width: Float,
    val height: Float,
    val numbers: FloatArray,
    val colours: IntArray,
    val hasSecond: Boolean,
    val vel: FloatArray,
    val content: OldContent?,
)

/** A snapshot of the old box's children for crossfading without re-wrapping or allocation per frame. */
internal interface OldContent {
    val width: Int
    val height: Int
    fun draw(canvas: Canvas, alpha: Float)
    /** Freezes live properties such as `RenderNode.alpha` after this content is captured into another snapshot. */
    fun freeze() {}
    fun release()
}

private class BitmapContent(override val width: Int, override val height: Int, val bitmap: Bitmap) : OldContent {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)

    override fun draw(canvas: Canvas, alpha: Float) {
        if (bitmap.isRecycled) return
        paint.alpha = (alpha * 255f + 0.5f).toInt().coerceIn(0, 255)
        canvas.drawBitmap(bitmap, 0f, 0f, paint)
    }

    override fun release() {
        if (!bitmap.isRecycled) bitmap.recycle()
    }
}

private fun recordContent(root: View, width: Int, height: Int, held: OldContent? = null, draw: (Canvas) -> Unit): OldContent? {
    if (width <= 0 || height <= 0) {
        held?.release()
        return null
    }
    if (Build.VERSION.SDK_INT >= 29 && root.isHardwareAccelerated) {
        return From29.record(width, height, held, draw)
    }
    held?.release()
    val maxW = max(1, root.width)
    val maxH = max(1, root.height)
    val w = min(width, maxW)
    val h = min(height, maxH)
    val bitmap = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
    val canvas = Canvas(bitmap)
    draw(canvas)
    return BitmapContent(w, h, bitmap)
}

/** Computes [view]'s visual bounds in [root] coordinates, taking every scroll and translation into account. */
internal fun windowRect(root: WindowPart, view: View, out: FloatArray): Boolean {
    var x = 0f
    var y = 0f
    var width = view.width.toFloat()
    var height = view.height.toFloat()
    var cur: View = view
    while (cur !== root) {
        val parent = cur.parent as? ViewGroup ?: return false
        x = cur.left + cur.translationX - parent.scrollX + x * cur.scaleX + cur.pivotX * (1f - cur.scaleX)
        y = cur.top + cur.translationY - parent.scrollY + y * cur.scaleY + cur.pivotY * (1f - cur.scaleY)
        width *= cur.scaleX
        height *= cur.scaleY
        cur = parent
    }
    out[0] = x
    out[1] = y
    out[2] = width
    out[3] = height
    return true
}

/**
 * Draws [group]'s children directly into [canvas] without [ViewGroup.drawChild]'s child-RenderNode indirection,
 * so a recorded [android.graphics.RenderNode] stays self-contained after departing views are dropped and recycled.
 */
internal fun drawChildrenSnapshot(group: ViewGroup, canvas: Canvas) {
    for (i in 0 until group.childCount) {
        val child = group.getChildAt(i)
        if (child.visibility != View.VISIBLE) continue
        if (child is BoxPart && child.flight != null) continue
        val alpha = child.alpha
        if (alpha <= 0.002f) continue
        val saved = canvas.save()
        canvas.translate(child.left + child.translationX, child.top + child.translationY)
        val sx = child.scaleX
        val sy = child.scaleY
        if (sx != 1f || sy != 1f) canvas.scale(sx, sy, child.pivotX, child.pivotY)
        val rot = child.rotation
        if (rot != 0f) canvas.rotate(rot, child.pivotX, child.pivotY)
        child.clipBounds?.let(canvas::clipRect)
        if (alpha < 0.999f) {
            @Suppress("DEPRECATION")
            canvas.saveLayerAlpha(0f, 0f, child.width.toFloat(), child.height.toFloat(), (alpha * 255f + 0.5f).toInt().coerceIn(0, 255))
        }
        when (child) {
            is BoxPart -> {
                child.drawSelfForSnapshot(canvas)
                drawChildrenSnapshot(child, canvas)
            }
            is ScrollPart -> {
                if (child.clipsCross) {
                    canvas.clipRect(0, 0, child.width, child.height)
                } else if (child.sideways) {
                    canvas.clipRect(0, -CROSS_OVERHANG, child.width, child.height + CROSS_OVERHANG)
                } else {
                    canvas.clipRect(-CROSS_OVERHANG, 0, child.width + CROSS_OVERHANG, child.height)
                }
                canvas.translate(-child.scrollX.toFloat(), -child.scrollY.toFloat())
                drawChildrenSnapshot(child, canvas)
            }
            is Group -> drawChildrenSnapshot(child, canvas)
            is ViewGroup -> {
                child.background?.draw(canvas)
                drawChildrenSnapshot(child, canvas)
            }
            else -> child.draw(canvas)
        }
        canvas.restoreToCount(saved)
    }
}

/** Captures [from] before it is dropped: from its active flight if mid-motion, otherwise from the view tree. */
internal fun captureShared(screen: Screen, from: BoxPart, live: Boolean = false): CapturedShared? {
    val active = from.flight
    if (live) {
        // Another gesture's flight ends here. One that still lands goes on, and the gesture begins where it's seen.
        if (active?.source != null) active.cancel()
    } else if (active != null) {
        active.sample(System.nanoTime() / 1_000_000L)
        val w = active.curWidth.roundToInt()
        val h = active.curHeight.roundToInt()
        val old = active.peekContent()
        // On API 29+, recording `active.drawContents` references `old`'s RenderNode rather than copying its pixels,
        // so the new snapshot must take ownership of `old` and freeze its live `alpha` before `active.cancel()`.
        val keepOld = Build.VERSION.SDK_INT >= 29 && screen.root.isHardwareAccelerated && w > 0 && h > 0
        val held = if (keepOld) active.takeContent() else null
        val content = recordContent(screen.root, w, h, held) { canvas -> active.drawContents(canvas, old) }
        held?.freeze()
        val captured = CapturedShared(
            left = active.curLeft,
            top = active.curTop,
            width = active.curWidth,
            height = active.curHeight,
            numbers = active.curNumbers.copyOf(),
            colours = active.curColours.copyOf(),
            hasSecond = active.curHasSecond,
            vel = active.curVel.copyOf(),
            content = content,
        )
        active.cancel()
        return captured
    }
    val rect = FloatArray(4)
    if (!windowRect(screen.root, from, rect)) return null
    val numbers = FloatArray(Look.COUNT)
    val colours = IntArray(4)
    from.snapshotLook(numbers, colours)
    val vel = FloatArray(SharedFlight.MIX)
    val w = rect[2].roundToInt()
    val h = rect[3].roundToInt()
    val content = if (live) null else recordContent(screen.root, w, h) { canvas ->
        if (from.scaleX != 1f || from.scaleY != 1f) canvas.scale(from.scaleX, from.scaleY)
        drawChildrenSnapshot(from, canvas)
    }
    return CapturedShared(
        left = rect[0],
        top = rect[1],
        width = rect[2],
        height = rect[3],
        numbers = numbers,
        colours = colours,
        hasSecond = from.hasGradient,
        vel = vel,
        content = content,
    )
}

/** Queued during `Screen.show` and started right after `ScrollPart.settle()` so target scroll positions are final. */
internal class PendingFlight(
    private val target: BoxPart,
    private val captured: CapturedShared,
    private val motion: Motion,
    private val source: BoxPart?,
) {
    fun start(screen: Screen) {
        if (target.node == null || target.parent == null || source != null && source.node == null) {
            captured.content?.release()
            return
        }
        SharedFlight(screen, target, captured, motion, source).start()
    }

    fun release() {
        captured.content?.release()
    }
}

/**
 * Animates a newly arrived `shared` box from its departing partner's visual bounds, look and content using [MotionRun].
 * Drawn in [WindowPart.dispatchDraw] so it stays above neighbours and unclipped by `scroll` or `cutOff` while flying.
 */
internal class SharedFlight(
    private val screen: Screen,
    val target: BoxPart,
    private val from: CapturedShared,
    private val motion: Motion,
    val source: BoxPart?,
) {
    private var moving: MotionRun? = null
    private var finished = false
    private var content: OldContent? = from.content

    /** The flight that still brought [source] to its place when the gesture began. */
    private var landing: SharedFlight? = null

    internal fun peekContent(): OldContent? = landing?.peekContent() ?: content

    internal fun takeContent(): OldContent? {
        landing?.let { return it.takeContent() }
        val taken = content
        content = null
        return taken
    }

    var curLeft = from.left
        private set
    var curTop = from.top
        private set
    var curWidth = from.width
        private set
    var curHeight = from.height
        private set
    val curNumbers = from.numbers.copyOf()
    val curColours = from.colours.copyOf()
    var curHasSecond = from.hasSecond
        private set
    val curVel = from.vel.copyOf()
    private var mix = 0f

    private val goalRect = FloatArray(4)
    private val liveRect = FloatArray(4)
    private val toNumbers = FloatArray(Look.COUNT)
    private val toColours = IntArray(4)
    private val raw = FloatArray(MIX + 1)
    private val outline = Path()
    private val edge = Path()
    private val inside = Path()
    private val radii = FloatArray(8)
    private var blurFilter: BlurMaskFilter? = null
    private var blurred = 0f

    fun start() {
        target.flight?.cancel()
        if (!windowRect(screen.root, target, goalRect)) {
            content?.release()
            content = null
            return
        }
        target.snapshotLook(toNumbers, toColours)
        target.flight = this
        screen.flights += this
        if (screen.flights.size == 1 && screen.aboveFlights.isNotEmpty()) {
            for (i in screen.aboveFlights.indices) screen.aboveFlights[i].invalidate()
        }
        target.invalidate()
        screen.root.invalidate()
        if (source != null) {
            landing = source.flight?.also { screen.flights -= it }
            source.flight = this
            source.invalidate()
            target.access.weigh()
            screen.back.shared++
            syncLive()
            return
        }
        val start = FloatArray(MIX + 1)
        val goal = FloatArray(MIX + 1)
        val speed = FloatArray(MIX + 1)
        start[0] = from.left
        start[1] = from.top
        start[2] = from.width
        start[3] = from.height
        goal[0] = goalRect[0]
        goal[1] = goalRect[1]
        goal[2] = goalRect[2]
        goal[3] = goalRect[3]
        from.numbers.copyInto(start, 4)
        toNumbers.copyInto(goal, 4)
        from.vel.copyInto(speed, 0)
        start[MIX] = 0f
        goal[MIX] = 1f
        speed[MIX] = 0f
        start.copyInto(raw)
        val run = MotionRun(screen.movers, motion, start, goal, speed, FLIGHT_EPS, FLIGHT_VEL_SCALE, ::apply)
        moving = run
        run.start()
    }

    fun cancel() {
        if (finished) return
        finished = true
        moving?.stop()
        moving = null
        cleanup()
    }

    private fun finish() {
        if (finished) return
        finished = true
        moving?.stop()
        moving = null
        cleanup()
    }

    private fun cleanup() {
        screen.flights -= this
        if (screen.flights.isEmpty() && screen.aboveFlights.isNotEmpty()) {
            for (i in screen.aboveFlights.indices) screen.aboveFlights[i].invalidate()
        }
        if (target.flight === this) target.flight = null
        if (source != null) {
            screen.back.shared--
            val before = landing
            landing = null
            if (source.flight === this) source.flight = null
            if (before != null && !before.finished) {
                if (source.node != null && source.flight == null) {
                    source.flight = before
                    screen.flights += before
                } else {
                    before.cancel()
                }
            }
            source.invalidate()
            target.access.weigh()
        }
        if (target.node == null) screen.root.clearTouchFlight(this)
        content?.release()
        content = null
        target.invalidate()
        screen.root.invalidate()
    }

    private fun apply(cur: FloatArray, done: Boolean) {
        if (finished) return
        if (done) {
            finish()
            return
        }
        cur.copyInto(raw)
        syncLive()
        screen.root.invalidate()
    }

    /** Samples position and velocity at [at] ms before capturing an interrupted flight. */
    fun sample(at: Long) {
        val run = moving
        if (run != null && !run.done) {
            run.sample(at)
            run.now.copyInto(raw)
            for (i in 0 until MIX) {
                val clamped = when {
                    i == 2 || i == 3 -> raw[i] < 0f
                    i >= 4 -> when (i - 4) {
                        Look.OPACITY -> raw[i] < 0f || raw[i] > 1f
                        Look.SCALE -> raw[i] < 0f || raw[i] > 1000f
                        Look.ANGLE, Look.DOWN, Look.RIGHT, Look.BELOW, Look.TURN -> false
                        else -> raw[i] < 0f
                    }
                    else -> false
                }
                curVel[i] = if (clamped) 0f else run.vel[i]
            }
        } else {
            curVel.fill(0f)
        }
        syncLive()
    }

    /** Tracks any live scroll or layout shift on [target] and clamps overshoot. */
    fun syncLive() {
        if (!windowRect(screen.root, target, liveRect)) return
        target.snapshotLook(toNumbers, toColours)
        if (source != null) {
            // Both boxes are still mounted. Sample after layout, scroll and the page's own transforms.
            if (!windowRect(screen.root, source, goalRect)) return
            source.snapshotLook(from.numbers, from.colours)
            if (landing?.finished == true) landing = null
            landing?.let {
                it.syncLive()
                goalRect[0] = it.curLeft
                goalRect[1] = it.curTop
                goalRect[2] = it.curWidth
                goalRect[3] = it.curHeight
                it.curNumbers.copyInto(from.numbers)
                it.curColours.copyInto(from.colours)
            }
            val part = screen.back.way(Follow.BACK).coerceIn(0f, 1f)
            for (i in 0..3) raw[i] = goalRect[i] * (1f - part) + liveRect[i] * part
            for (i in curNumbers.indices) raw[4 + i] = from.numbers[i] * (1f - part) + toNumbers[i] * part
            raw[MIX] = part
        }
        curLeft = raw[0] + shift(0)
        curTop = raw[1] + shift(1)
        curWidth = max(0f, raw[2] + shift(2))
        curHeight = max(0f, raw[3] + shift(3))
        for (i in curNumbers.indices) {
            val value = raw[4 + i]
            curNumbers[i] = when (i) {
                Look.OPACITY -> value.coerceIn(0f, 1f)
                Look.SCALE -> value.coerceIn(0f, 1000f)
                Look.ANGLE, Look.DOWN, Look.RIGHT, Look.BELOW, Look.TURN -> value
                else -> max(0f, value)
            }
        }
        mix = raw[MIX].coerceIn(0f, 1f)
        for (i in curColours.indices) {
            curColours[i] = BoxPart.mix(from.colours[i], toColours[i], mix)
        }
        curHasSecond = (landing?.curHasSecond ?: source?.hasGradient ?: from.hasSecond) || target.hasGradient
    }

    private fun shift(i: Int) = if (source == null) liveRect[i] - goalRect[i] else 0f

    fun hit(x: Float, y: Float): Boolean =
        x >= curLeft && x <= curLeft + curWidth && y >= curTop && y <= curTop + curHeight

    fun draw(canvas: Canvas) {
        if (finished) return
        syncLive()
        val w = curWidth
        val h = curHeight
        if (w <= 0f || h <= 0f) return
        val opacity = curNumbers[Look.OPACITY].coerceIn(0f, 1f)
        if (opacity <= 0.002f) return

        val saved = canvas.save()
        canvas.translate(curLeft, curTop)
        val turn = curNumbers[Look.TURN]
        if (turn != 0f) canvas.rotate(turn, w / 2f, h / 2f)
        if (opacity < 0.999f) {
            val pad = curNumbers[Look.BLUR] + abs(curNumbers[Look.DOWN])
            @Suppress("DEPRECATION")
            canvas.saveLayerAlpha(-pad, -pad, w + pad, h + pad, (opacity * 255f + 0.5f).toInt().coerceIn(0, 255))
        }
        drawChrome(canvas, w, h)
        val border = curNumbers[Look.BORDER]
        if (w > 2f * border && h > 2f * border) {
            trace(inside, w, h, border)
            val clipped = canvas.save()
            canvas.clipPath(inside)
            drawContents(canvas)
            canvas.restoreToCount(clipped)
        }
        canvas.restoreToCount(saved)
    }

    /** Draws only the crossfading children (used both during flight and when interrupted into a new flight). */
    fun drawContents(canvas: Canvas, old: OldContent? = peekContent()) {
        val oldAlpha = 1f - mix
        val newAlpha = mix
        val rtl = screen.direction == View.LAYOUT_DIRECTION_RTL
        val before = landing
        if (before != null) {
            if (oldAlpha > 0.004f) {
                val s = canvas.save()
                if (rtl) canvas.translate(curWidth - before.curWidth, 0f)
                @Suppress("DEPRECATION")
                if (oldAlpha < 0.996f) canvas.saveLayerAlpha(0f, 0f, before.curWidth, before.curHeight, (oldAlpha * 255f + 0.5f).toInt())
                before.drawContents(canvas, old)
                canvas.restoreToCount(s)
            }
        } else if (source != null) {
            drawLive(canvas, source, oldAlpha, rtl, goalRect)
        } else if (old != null && oldAlpha > 0.004f) {
            val dx = if (rtl) curWidth - old.width else 0f
            val s = canvas.save()
            canvas.translate(dx, 0f)
            old.draw(canvas, oldAlpha)
            canvas.restoreToCount(s)
        }
        drawLive(canvas, target, newAlpha, rtl, liveRect)
    }

    private fun drawLive(canvas: Canvas, box: BoxPart, alpha: Float, rtl: Boolean, rect: FloatArray) {
        if (alpha <= 0.004f || box.width <= 0 || box.height <= 0) return
        val saved = canvas.save()
        if (rtl) canvas.translate(curWidth - rect[2], 0f)
        canvas.scale(rect[2] / box.width, rect[3] / box.height)
        if (alpha < 0.996f) {
            @Suppress("DEPRECATION")
            canvas.saveLayerAlpha(0f, 0f, box.width.toFloat(), box.height.toFloat(), (alpha * 255f + 0.5f).toInt())
        }
        drawChildrenSnapshot(box, canvas)
        canvas.restoreToCount(saved)
    }

    private fun drawChrome(canvas: Canvas, w: Float, h: Float) {
        val c = Look.CORNERS
        val even = curNumbers[c] == curNumbers[c + 1] &&
            curNumbers[c] == curNumbers[c + 2] &&
            curNumbers[c] == curNumbers[c + 3]
        if (!even) {
            trace(outline, w, h, 0f)
            trace(edge, w, h, curNumbers[Look.BORDER] / 2f)
        }
        if (blurred != curNumbers[Look.BLUR]) {
            blurred = curNumbers[Look.BLUR]
            val radius = (blurred / 2f - 0.5f) / 0.57735f
            blurFilter = if (radius > 0f) BlurMaskFilter(radius, BlurMaskFilter.Blur.NORMAL) else null
        }
        val shadow = curColours[Look.SHADOW]
        val able = blurFilter == null || Build.VERSION.SDK_INT >= 28
        if (able && shadow ushr 24 != 0 && (curNumbers[Look.BLUR] > 0f || curNumbers[Look.DOWN] != 0f)) {
            val paint = screen.shadow
            paint.color = shadow
            paint.maskFilter = blurFilter
            canvas.translate(0f, curNumbers[Look.DOWN])
            shape(canvas, outline, w, h, 0f, even, paint)
            canvas.translate(0f, -curNumbers[Look.DOWN])
        }
        val fill = curColours[Look.FILL]
        val second = curColours[Look.SECOND]
        if (fill ushr 24 != 0 || (curHasSecond && second ushr 24 != 0)) {
            val paint = screen.fill
            paint.color = fill
            if (curHasSecond && second ushr 24 != 0) {
                val angle = Math.toRadians(curNumbers[Look.ANGLE].toDouble())
                val x = sin(angle).toFloat()
                val y = -cos(angle).toFloat()
                val half = (abs(w * x) + abs(h * y)) / 2f
                val mx = w / 2f
                val my = h / 2f
                paint.alpha = 255
                paint.shader = LinearGradient(
                    mx - x * half,
                    my - y * half,
                    mx + x * half,
                    my + y * half,
                    BoxPart.mix(fill, second, 0f),
                    BoxPart.mix(fill, second, 1f),
                    Shader.TileMode.CLAMP,
                )
            }
            shape(canvas, outline, w, h, 0f, even, paint)
            paint.shader = null
        }
        val border = curNumbers[Look.BORDER]
        val line = curColours[Look.EDGE]
        val edgeFallback = !able && border == 0f && shadow ushr 24 != 0 &&
            (curNumbers[Look.BLUR] > 0f || curNumbers[Look.DOWN] != 0f)
        if (border > 0f && line ushr 24 != 0 || edgeFallback) {
            val stroke = if (edgeFallback) screen.unit else border
            val paint = screen.line
            paint.color = if (edgeFallback) {
                (minOf(shadow ushr 24, 0x29) shl 24) or (shadow and 0x00FFFFFF)
            } else {
                line
            }
            paint.strokeWidth = stroke
            paint.strokeCap = Paint.Cap.BUTT
            paint.strokeJoin = Paint.Join.MITER
            val dash = if (edgeFallback) 0f else curNumbers[Look.BORDER_DASH]
            if (dash >= 0.5f) paint.pathEffect = android.graphics.DashPathEffect(floatArrayOf(dash, dash), 0f)
            if (edgeFallback && !even) trace(edge, w, h, stroke / 2f)
            shape(canvas, edge, w, h, stroke / 2f, even, paint)
            if (dash >= 0.5f) paint.pathEffect = null
        }
    }

    private fun trace(path: Path, w: Float, h: Float, inset: Float) {
        val half = min(w, h) / 2f
        for (i in 0..3) {
            val r = max(0f, min(curNumbers[Look.CORNERS + i], half) - inset)
            radii[i * 2] = r
            radii[i * 2 + 1] = r
        }
        path.rewind()
        path.addRoundRect(inset, inset, max(inset, w - inset), max(inset, h - inset), radii, Path.Direction.CW)
    }

    private fun shape(canvas: Canvas, path: Path, w: Float, h: Float, inset: Float, even: Boolean, paint: Paint) {
        if (w <= 2f * inset || h <= 2f * inset) return
        if (even) {
            val r = max(0f, min(curNumbers[Look.CORNERS], min(w, h) / 2f) - inset)
            canvas.drawRoundRect(inset, inset, w - inset, h - inset, r, r, paint)
        } else {
            canvas.drawPath(path, paint)
        }
    }

    companion object {
        const val MIX = 4 + Look.COUNT
        private const val FLIGHT_VEL_SCALE = 1.5f

        /**
         * Flights draw in the window overlay until settled, so hand back to the normal parent as soon as bounds are
         * within 1 px, opacity/crossfade within ~1.5-2%, and velocity is near rest, avoiding a long sub-pixel tail.
         */
        private val FLIGHT_EPS = FloatArray(MIX + 1) {
            when (it) {
                0, 1, 2, 3 -> 1.0f
                4 + Look.ANGLE, 4 + Look.TURN -> 0.25f
                4 + Look.OPACITY -> 0.015f
                4 + Look.SCALE -> 0.005f
                MIX -> 0.02f
                else -> 1.0f
            }
        }
    }
}
