package drip.renderer

import android.animation.ValueAnimator
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Rect
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.min
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo

/** What all parts share. */
internal interface Part {
    /** Null once the node is dropped. A finger or a timer may still reach the view after that. */
    var node: Node?
    val access: Access

    /** It lies over the screen, as a dialog does. */
    val covers get() = access.over

    /** Draws again what uses the table of colours. */
    fun recolour()

    /** Forgets everything about the last node, so that a new one can have this view. */
    fun reset() {
        access.says(null)
    }
}

/**
 * A view with children that the engine has placed. Android would lay out the whole window again when one child asks for it,
 * so [requestLayout] ends here.
 */
internal abstract class Group(protected val screen: Screen, style: Int = 0) :
    ViewGroup(screen.context, null, style), Part {
    override var node: Node? = null

    init {
        // A child may draw outside its parent, such as its shadow.
        clipChildren = false
        clipToPadding = false
        // Android takes this over from the parent only when it measures, which it never does here. A screen reader goes by it.
        layoutDirection = screen.direction
    }

    override fun requestLayout() = Unit

    /**
     * Gives a mouse wheel to the part under it. Android 14 looks for that part with the x of the mouse in place of its y, so it would only be
     * found by luck.
     */
    override fun dispatchGenericPointerEvent(event: MotionEvent): Boolean {
        for (i in childCount - 1 downTo 0) {
            val child = getChildAt(i)
            if (child.visibility != VISIBLE) continue
            val inside = MotionEvent.obtain(event)
            inside.offsetLocation((scrollX - child.left).toFloat(), (scrollY - child.top).toFloat())
            if (!child.matrix.isIdentity) inside.transform(Matrix().also(child.matrix::invert))
            val hit = inside.x >= 0 && inside.y >= 0 && inside.x < child.width && inside.y < child.height
            val done = hit && child.dispatchGenericMotionEvent(inside)
            inside.recycle()
            if (done) return true
        }
        return false
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) = Unit

    override fun drawChild(canvas: Canvas, child: View, drawingTime: Long): Boolean {
        if (screen.capturing && (child as? Part)?.access?.exiting == true) return false
        return super.drawChild(canvas, child, drawingTime)
    }

    /** Puts [view] before the child at [index], counted without the view itself. */
    open fun put(view: View, index: Int) {
        val old = view.parent as Group?
        if (old === this) {
            // This keeps the focus and what the view has drawn.
            detachViewFromParent(view)
            attachViewToParent(view, index, view.layoutParams)
        } else {
            val focused = view.findFocus()
            screen.quietly {
                old?.take(view)
                addViewInLayout(view, index, view.layoutParams ?: SIZE, true)
                focused?.requestFocus()
            }
        }
        invalidate()
    }

    fun take(view: View) {
        removeViewInLayout(view)
        invalidate()
    }

    /** What is drawn before the child on the way to [box], for the blur behind it. */
    fun drawBehind(canvas: Canvas, box: View) {
        onDraw(canvas)
        canvas.translate(-scrollX.toFloat(), -scrollY.toFloat())
        for (i in 0 until childCount) {
            val child = getChildAt(i)
            if (child === box) return
            if (child is Group && box.isInside(child)) {
                canvas.translate(child.left + child.translationX, child.top + child.translationY)
                return child.drawBehind(canvas, box)
            }
            drawChild(canvas, child, drawingTime)
        }
    }

    private fun View.isInside(group: Group): Boolean {
        var step = parent
        while (step != null && step !== group) step = step.parent
        return step != null
    }

    override fun getAccessibilityClassName(): CharSequence = access.className ?: "android.view.ViewGroup"
    override fun isImportantForAccessibility() = access.important(super.isImportantForAccessibility())

    override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        access.fill(info)
    }

    override fun performAccessibilityAction(action: Int, arguments: Bundle?) =
        access.act(action) || super.performAccessibilityAction(action, arguments)

    private companion object {
        val SIZE = LayoutParams(0, 0)
    }
}

/** A part without children that draws itself. */
internal abstract class Leaf(protected val screen: Screen) : View(screen.context), Part {
    override var node: Node? = null
    final override val access = Access(this, screen)
    private var fade: Fade? = null

    val moves get() = fade?.moves == true

    fun showOpacity(target: Float, motion: Motion?) {
        if (fade == null && target == 1f && motion == null) return
        (fade ?: Fade(this, screen).also { fade = it }).show(target, motion)
    }

    fun followOpacity(new: List<Follow>) {
        if (fade == null && new.isEmpty()) return
        (fade ?: Fade(this, screen).also { fade = it }).follow(new)
    }

    internal fun finishMoving() {
        fade?.finishMoving()
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN && alpha == 0f && fade?.slipping == true) return false
        return super.dispatchTouchEvent(event)
    }

    override fun reset() {
        super.reset()
        fade?.reset()
        fade = null
    }

    override fun getAccessibilityClassName(): CharSequence = access.className ?: "android.view.View"
    override fun isImportantForAccessibility() = access.important(super.isImportantForAccessibility())

    override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        access.fill(info)
    }
}

/** Lazy opacity state for a leaf view that sets `opacity`, transitions it or follows a track. */
internal class Fade(private val view: View, private val screen: Screen) : Mover, Follower {
    private var now = 1f
    private var to = 1f
    private var moving: MotionRun? = null
    private var follow: Follow? = null
    private var began = NOT_YET
    private var followedTo = 1f
    private var handed = false
    private var handedFrom = 1f
    private var handedBlock = -1

    val moves get() = follow != null
    val slipping get() = follow?.along == Follow.SLIP

    private fun source(of: Follow): Source? = when (of.along) {
        Follow.BACK -> screen.back
        Follow.EVENT -> screen.told(of.run)
        else -> of.source?.view as Source?
    }

    fun show(target: Float, motion: Motion?) {
        val prev = moving
        if (prev != null) {
            prev.sample(System.nanoTime() / 1_000_000L)
            prev.stop()
            if (!prev.done) now = prev.now[0].coerceIn(0f, 1f)
        }
        moving = null
        to = target.coerceIn(0f, 1f)
        if (motion == null || !ValueAnimator.areAnimatorsEnabled()) {
            handed = false
            now = to
            apply()
            return
        }
        val start = if (handed && handedBlock == screen.blockId) handedFrom else now
        handed = false
        val speed = if (prev != null && !prev.done && prev.now[0] == start) prev.vel[0] else 0f
        moving = MotionRun(screen.movers, motion, floatArrayOf(start), floatArrayOf(to), floatArrayOf(speed), EPS) { cur, done ->
            now = (if (done) to else cur[0]).coerceIn(0f, 1f)
            apply()
        }.start()
    }

    fun follow(new: List<Follow>) {
        val next = new.firstOrNull { it.what == Follow.OPACITY }
        val old = follow
        if (old != null) source(old)?.followers?.remove(this)
        began = if (old != null && next != null && old.same(next)) began else NOT_YET
        follow = next
        if (next != null) source(next)?.followers?.let { all -> if (this !in all) all += this }
        if (old != null && next == null) {
            handed = true
            handedBlock = screen.blockId
            handedFrom = followedTo
        }
        if (next?.along == Follow.TIME && ValueAnimator.areAnimatorsEnabled()) {
            screen.movers.add(this)
        } else {
            screen.movers.remove(this)
        }
        moved()
    }

    override fun step(now: Long): Boolean {
        if (!ValueAnimator.areAnimatorsEnabled()) {
            moved()
            return false
        }
        val f = follow ?: return false
        if (f.along != Follow.TIME) return false
        if (began == NOT_YET) began = now
        val goesOn = now - began < f.end
        followedTo = f.at((now - began).toFloat())
        apply()
        return goesOn
    }

    override fun moved() {
        val f = follow
        if (f != null) {
            when {
                f.along != Follow.TIME -> source(f)?.way(f.along)?.let { followedTo = f.at(it) }
                !ValueAnimator.areAnimatorsEnabled() -> followedTo = f.still
                began == NOT_YET -> followedTo = f.at(0f)
                else -> return
            }
        }
        apply()
    }

    private fun apply() {
        view.alpha = (if (follow != null) followedTo else now).coerceIn(0f, 1f)
    }

    fun finishMoving() {
        moving?.finishNow()
    }

    fun reset() {
        moving?.stop()
        moving = null
        follow?.let { source(it)?.followers?.remove(this) }
        follow = null
        screen.movers.remove(this)
        now = 1f
        to = 1f
        handed = false
        handedBlock = -1
        view.alpha = 1f
    }

    private companion object {
        const val NOT_YET = -1L
        val EPS = floatArrayOf(0.001f)
    }
}

/** A text. It draws the layout that was measured. */
internal open class TextPart(screen: Screen) : Leaf(screen) {
    var lines: Lines? = null
        set(value) {
            val changed = screen.spoken && field?.words != value?.words
            field = value
            if (value?.links.isNullOrEmpty()) links = null else if (links == null) links = Links(this, screen)
            // The Tab key stops here, and then at each link.
            isFocusable = links != null
            loadInlinePictures(value)
            invalidate()
            access.weigh()
            if (changed) access.changed(AccessibilityEvent.CONTENT_CHANGE_TYPE_TEXT)
        }

    private var inlineBitmaps: HashMap<String, Bitmap>? = null

    private fun loadInlinePictures(value: Lines?) {
        if (value == null || !value.hasPictures) {
            inlineBitmaps = null
            return
        }
        val needed = HashMap<String, Int>()
        for (piece in value.paragraph.pieces) {
            val picture = piece.picture ?: continue
            val size = max(1, ceil(max(picture.width, picture.height)).toInt())
            val before = needed[picture.source] ?: 0
            if (size > before) needed[picture.source] = size
        }
        val map = inlineBitmaps ?: HashMap<String, Bitmap>(needed.size).also { inlineBitmaps = it }
        map.keys.retainAll(needed.keys)
        for ((source, size) in needed) {
            val existing = map[source]
            if (existing != null && max(existing.width, existing.height) >= size) continue
            screen.pictures.get(source, size) { found ->
                val current = lines ?: return@get
                if (node == null || !current.hasPictures) return@get
                if (current.paragraph.pieces.none { it.picture?.source == source }) return@get
                if (found != null) {
                    (inlineBitmaps ?: HashMap<String, Bitmap>().also { inlineBitmaps = it })[source] = found.bitmap
                    invalidate()
                }
            }
        }
    }

    /** Several pieces can use different colours, so those are drawn again with every new table. */
    override fun recolour() {
        val lines = lines ?: return
        if (lines.paragraph.pieces.size > 1 || lines.links.isNotEmpty() || Colours.inTable(lines.ink)) invalidate()
        else if (lines.paragraph.pieces.any { Colours.inTable(it.style.behind) }) invalidate()
        else if (lines.hasPictures && lines.paragraph.pieces.any { it.picture != null && Colours.inTable(it.picture.tint) }) invalidate()
    }

    override fun onDraw(canvas: Canvas) {
        val lines = lines ?: return
        if (width <= 0 || height <= 0) return
        lines.layout.paint.color = screen.colours.of(lines.ink)
        val shift = lines.shift(width)
        canvas.translate(shift, 0f)
        links?.draw(canvas, lines)
        if (lines.hasPictures) {
            InlinePictureSpan.activeBitmaps = inlineBitmaps
            try {
                lines.layout.draw(canvas)
            } finally {
                InlinePictureSpan.activeBitmaps = null
            }
        } else {
            lines.layout.draw(canvas)
        }
        canvas.translate(-shift, 0f)
    }

    /** Only for a text that has any. */
    private var links: Links? = null

    override fun onTouchEvent(event: MotionEvent) = links?.touched(event) == true || super.onTouchEvent(event)
    override fun onKeyDown(code: Int, event: KeyEvent) = links?.pressed(code, event) == true || super.onKeyDown(code, event)

    override fun onFocusChanged(on: Boolean, direction: Int, from: Rect?) {
        super.onFocusChanged(on, direction, from)
        links?.focused(on, direction)
    }

    override fun reset() {
        super.reset()
        inlineBitmaps = null
        lines = null
    }

    override fun getAccessibilityClassName(): CharSequence = access.className ?: "android.widget.TextView"

    override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        info.text = links?.spoken() ?: lines?.words
    }
}

/** Lines and shapes, such as an icon or a chart. */
internal class CanvasPart(screen: Screen) : Leaf(screen), Mover, Follower {
    private val dashLine = android.graphics.Path()
    private var shaderTracks: ShaderTracks? = null
    private val visibleRect = Rect()

    var shapes: List<Shape> = emptyList()
        set(value) {
            field = value
            syncShaderTracks()
            invalidate()
        }

    fun reshader() {
        val usesShader = shapes.any { Colours.isShader(it.fill) || Colours.isShader(it.line) }
        if (usesShader || shaderTracks != null) {
            syncShaderTracks()
            invalidate()
        }
    }

    private fun syncShaderTracks() {
        val shaders = screen.shaders
        var list: ArrayList<ShaderTrack>? = null
        if (Build.VERSION.SDK_INT >= 33 && shaders != null) {
            for (i in shapes.indices) {
                val shape = shapes[i]
                for (c in 0..1) {
                    val raw = if (c == 0) shape.fill else shape.line
                    if (!Colours.isShader(raw)) continue
                    val paint = shaders.paint(Colours.index(raw)) ?: continue
                    if (!paint.hasTracks) continue
                    for (u in paint.uniforms) {
                        if (u is ShaderUniform.TrackVal) {
                            (list ?: ArrayList<ShaderTrack>().also { list = it }) += u.track
                        }
                    }
                }
            }
        }
        val tracks = list
        if (tracks.isNullOrEmpty()) {
            shaderTracks?.clear(this)
            shaderTracks = null
            screen.unregisterShaderView(this)
            screen.movers.remove(this)
        } else {
            val st = shaderTracks ?: ShaderTracks().also { shaderTracks = it }
            st.update(this, screen.back, tracks)
            if (st.hasTime) screen.registerShaderView(this) else screen.unregisterShaderView(this)
            if (st.running && onScreen() && ValueAnimator.areAnimatorsEnabled()) {
                screen.movers.add(this)
            } else {
                screen.movers.remove(this)
            }
        }
    }

    private fun onScreen(): Boolean =
        isAttachedToWindow && windowVisibility == VISIBLE && width > 0 && height > 0 && getLocalVisibleRect(visibleRect)

    fun wakeShader() {
        val st = shaderTracks ?: return
        if (!st.hasTime || !st.running) return
        if (!onScreen()) return
        if (!ValueAnimator.areAnimatorsEnabled()) {
            st.step(System.nanoTime() / 1_000_000L, screen.back)
            invalidate()
            return
        }
        val goesOn = st.step(System.nanoTime() / 1_000_000L, screen.back)
        invalidate()
        if (goesOn) screen.movers.add(this)
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        if (shaderTracks?.hasTime == true) {
            screen.registerShaderView(this)
            wakeShader()
        }
    }

    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow()
        screen.unregisterShaderView(this)
        if (shaderTracks != null) screen.movers.remove(this)
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        if (shaderTracks?.hasTime == true) wakeShader()
    }

    override fun onVisibilityChanged(changedView: View, visibility: Int) {
        super.onVisibilityChanged(changedView, visibility)
        if (shaderTracks?.hasTime == true) {
            if (visibility == VISIBLE) wakeShader() else screen.movers.remove(this)
        }
    }

    override fun step(now: Long): Boolean {
        val st = shaderTracks ?: return false
        if (!ValueAnimator.areAnimatorsEnabled()) {
            st.step(now, screen.back)
            invalidate()
            return false
        }
        val visible = onScreen()
        val goesOn = st.step(now, screen.back)
        if (visible || !goesOn) invalidate()
        return goesOn && visible
    }

    override fun moved() {
        val st = shaderTracks ?: return
        if (st.hasSource) {
            st.moved(screen.back)
            invalidate()
        }
    }

    override fun recolour() {
        val shaders = screen.shaders
        val needs = shapes.any { s ->
            s.usesTable() ||
                (shaders != null && Colours.isShader(s.fill) && shaders.usesTableColor(Colours.index(s.fill))) ||
                (shaders != null && Colours.isShader(s.line) && shaders.usesTableColor(Colours.index(s.line)))
        }
        if (needs) invalidate()
    }

    private fun shapeBounds(shape: Shape, out: FloatArray) {
        val n = shape.numbers
        when (shape.kind) {
            1 -> {
                val pad = shape.width * 0.5f
                val minX = min(n[0], n[2]) - pad
                val minY = min(n[1], n[3]) - pad
                val maxX = max(n[0], n[2]) + pad
                val maxY = max(n[1], n[3]) + pad
                out[0] = minX
                out[1] = minY
                out[2] = max(1f, maxX - minX)
                out[3] = max(1f, maxY - minY)
            }
            2 -> {
                out[0] = n[0]
                out[1] = n[1]
                out[2] = n[2]
                out[3] = n[3]
            }
            3 -> {
                val r = n[2]
                out[0] = n[0] - r
                out[1] = n[1] - r
                out[2] = r * 2f
                out[3] = r * 2f
            }
            else -> {
                val b = shape.bounds
                if (b != null) {
                    out[0] = b.left
                    out[1] = b.top
                    out[2] = max(1f, b.width())
                    out[3] = max(1f, b.height())
                } else {
                    out[0] = 0f
                    out[1] = 0f
                    out[2] = width.toFloat()
                    out[3] = height.toFloat()
                }
            }
        }
    }

    private val tmpBounds = FloatArray(4)

    override fun onDraw(canvas: Canvas) {
        val rtl = layoutDirection == LAYOUT_DIRECTION_RTL
        val hw = canvas.isHardwareAccelerated
        val shaders = screen.shaders
        for (i in shapes.indices) {
            val shape = shapes[i]
            val fillShader = Colours.isShader(shape.fill)
            val lineShader = Colours.isShader(shape.line)
            if (fillShader || lineShader) shapeBounds(shape, tmpBounds)
            if (shape.kind != 1) {
                val fg = shape.fillGradient
                if (fg != null) {
                    val paint = screen.fill
                    val shader = fg.shader(screen.colours)
                    if (shader != null) {
                        paint.color = 0xFF000000.toInt()
                        paint.shader = shader
                        shape.draw(canvas, paint)
                        paint.shader = null
                    } else {
                        val fallback = fg.fallback(screen.colours)
                        if (fallback ushr 24 != 0) {
                            paint.color = fallback
                            shape.draw(canvas, paint)
                        }
                    }
                } else if (fillShader) {
                    val bound = shaders?.bind(
                        shape.fill,
                        tmpBounds[0],
                        tmpBounds[1],
                        tmpBounds[2],
                        tmpBounds[3],
                        screen.unit,
                        rtl,
                        screen.colours,
                        shaderTracks,
                        screen.back,
                        hw,
                    )
                    if (bound != null) {
                        screen.fill.color = 0xFF000000.toInt()
                        screen.fill.shader = bound
                        shape.draw(canvas, screen.fill)
                        screen.fill.shader = null
                    } else {
                        val fb = shaders?.fallback(shape.fill, screen.colours) ?: 0
                        if (fb ushr 24 != 0) {
                            screen.fill.color = fb
                            shape.draw(canvas, screen.fill)
                        }
                    }
                } else {
                    val fill = screen.colours.of(shape.fill)
                    if (fill ushr 24 != 0) {
                        screen.fill.color = fill
                        shape.draw(canvas, screen.fill)
                    }
                }
            }
            if (shape.width > 0) {
                val lg = shape.lineGradient
                val paint = screen.line
                var drawStroke = true
                if (lg != null) {
                    val shader = lg.shader(screen.colours)
                    if (shader != null) {
                        paint.color = 0xFF000000.toInt()
                        paint.shader = shader
                    } else {
                        val fallback = lg.fallback(screen.colours)
                        if (fallback ushr 24 != 0) paint.color = fallback else drawStroke = false
                    }
                } else if (lineShader) {
                    val bound = shaders?.bind(
                        shape.line,
                        tmpBounds[0],
                        tmpBounds[1],
                        tmpBounds[2],
                        tmpBounds[3],
                        screen.unit,
                        rtl,
                        screen.colours,
                        shaderTracks,
                        screen.back,
                        hw,
                    )
                    if (bound != null) {
                        paint.color = 0xFF000000.toInt()
                        paint.shader = bound
                    } else {
                        val fb = shaders?.fallback(shape.line, screen.colours) ?: 0
                        if (fb ushr 24 != 0) paint.color = fb else drawStroke = false
                    }
                } else {
                    val line = screen.colours.of(shape.line)
                    if (line ushr 24 != 0) paint.color = line else drawStroke = false
                }
                if (drawStroke) {
                    paint.strokeWidth = shape.width
                    paint.strokeCap = if (shape.round) Paint.Cap.ROUND else Paint.Cap.BUTT
                    paint.strokeJoin = if (shape.round) Paint.Join.ROUND else Paint.Join.MITER
                    paint.pathEffect = shape.dash
                    if (shape.kind == 1 && shape.dash != null) {
                        val n = shape.numbers
                        dashLine.rewind()
                        dashLine.moveTo(n[0], n[1])
                        dashLine.lineTo(n[2], n[3])
                        canvas.drawPath(dashLine, paint)
                    } else {
                        shape.draw(canvas, paint)
                    }
                    paint.pathEffect = null
                }
                paint.shader = null
            }
        }
    }

    private fun Shape.draw(canvas: Canvas, paint: Paint) {
        val n = numbers
        when (kind) {
            1 -> canvas.drawLine(n[0], n[1], n[2], n[3], paint)
            2 -> canvas.drawRoundRect(n[0], n[1], n[0] + n[2], n[1] + n[3], n[4], n[4], paint)
            3 -> canvas.drawCircle(n[0], n[1], n[2], paint)
            else -> canvas.drawPath(path!!, paint)
        }
    }

    override fun reset() {
        super.reset()
        shaderTracks?.clear(this)
        shaderTracks = null
        screen.unregisterShaderView(this)
        screen.movers.remove(this)
        shapes = emptyList()
    }
}
