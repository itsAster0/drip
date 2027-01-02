package drip.renderer

import android.animation.ValueAnimator
import android.content.ClipData
import android.content.ClipDescription
import android.graphics.BlurMaskFilter
import android.graphics.Canvas
import android.graphics.DashPathEffect
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PathEffect
import android.graphics.Rect
import android.graphics.Shader
import android.os.Build
import android.os.SystemClock
import android.view.DragEvent
import android.view.HapticFeedbackConstants
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.SoundEffectConstants
import android.view.View
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.PopupMenu
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin

/** A box: fill, border, corners, shadow, taps and drags. */
internal open class BoxPart(screen: Screen) : Group(screen), Source, Mover, Follower {
    @Suppress("LeakingThis")
    override val access = Access(this, screen)

    private var look = Look.PLAIN
    private var motion: Motion? = null

    /** What is drawn now, and where it goes: the look, or how that is while pressed. */
    private val now = Look.PLAIN.numbers.copyOf()
    private val to = Look.PLAIN.numbers.copyOf()
    private val fromColours = IntArray(4)
    private val toColours = LongArray(4)
    private var colourPart = 1f
    private var animDone = true
    private var cutBefore = false
    private var moving: MotionRun? = null

    // Made from the look and the size when they change, so that drawing makes nothing.
    private var stale = true
    private var even = true
    private val outline = Path()
    private val edge = Path()
    private val inside = Path()
    private val radii = FloatArray(8)
    private var blur: BlurMaskFilter? = null
    private var blurred = 0f
    private var borderDash: PathEffect? = null
    private var borderDashed = 0f
    private var gradient: Shader? = null
    private var gradientColours = -1
    private var glass: Glass? = null
    private var shaderTracks: ShaderTracks? = null
    internal val shaderTracksForEffects get() = shaderTracks
    private var effects: BoxEffects? = null
    private var outlineClip: OutlineClip? = null
    private var drawingClipped = false
    internal val hasOutlineClip get() = outlineClip != null
    private val visibleRect = Rect()

    private var drag: Drag? = null
    private var strokes: Strokes? = null

    /** A bar that goes along with the scrolls in here. */
    var slip: Slip? = null
        private set

    fun slip(height: Float, to: Int, first: Boolean = false, stay: Boolean = false) {
        if (height == 0f) {
            slip?.close()
            slip = null
            for (i in followers.indices) followers[i].moved()
        } else {
            (slip ?: Slip(this, screen).also { slip = it }).show(height, to, first, stay)
        }
    }

    /** Keyboard focus in a bar that is away brings it back. */
    private fun comeBack() {
        if (isInTouchMode) return
        for (it in follows) if (it.along == Follow.SLIP) (it.source?.view as? BoxPart)?.slip?.show()
    }

    override fun requestChildFocus(child: View, focused: View) {
        super.requestChildFocus(child, focused)
        comeBack()
    }

    /** Active shared-element flight drawing this box in the window overlay instead of in its parent. */
    internal var flight: SharedFlight? = null

    /** Kept drawn above flying `shared` parts while they move. */
    internal var aboveFlights = false
        set(value) {
            if (field == value) return
            field = value
            if (value) {
                if (this !in screen.aboveFlights) screen.aboveFlights += this
            } else {
                screen.aboveFlights -= this
            }
            invalidate()
            if (screen.flights.isNotEmpty()) screen.root.invalidate()
        }

    internal val cutsOff get() = look.cutOff

    internal fun outlineContains(x: Float, y: Float): Boolean =
        outlineClip?.contains(x, y, width, height) != false

    init {
        setWillNotDraw(true)
    }

    internal val hasGradient get() = toColours[Look.SECOND] != 0L

    internal fun snapshotLook(numbersOut: FloatArray, coloursOut: IntArray) {
        now.copyInto(numbersOut)
        for (i in coloursOut.indices) coloursOut[i] = colour(i)
    }

    internal fun suspendEffectLayer(): Boolean = effects?.suspendLayer() == true

    internal fun restoreEffectLayer() {
        effects?.restoreLayer()
    }

    override fun draw(canvas: Canvas) {
        if (flight != null) return
        if (aboveFlights && screen.flights.isNotEmpty() && !screen.capturing && screen.root.shouldPromoteAboveFlights(this)) {
            return
        }
        val clip = outlineClip
        if (clip != null) {
            val boxEffects = effects
            drawingClipped = true
            try {
                if (boxEffects != null && boxEffects.clipsEffects) {
                    boxEffects.drawClipped(canvas, clip.path) { super.draw(it) }
                } else {
                    val saved = canvas.save()
                    canvas.clipPath(clip.path)
                    super.draw(canvas)
                    canvas.restoreToCount(saved)
                }
            } finally {
                drawingClipped = false
            }
            return
        }
        val paint = if (screen.capturing) effects?.softwareColorPaint() else null
        if (paint != null) {
            val saved = canvas.saveLayer(0f, 0f, width.toFloat(), height.toFloat(), paint)
            super.draw(canvas)
            canvas.restoreToCount(saved)
        } else {
            super.draw(canvas)
        }
    }

    internal fun drawSelfForSnapshot(canvas: Canvas) {
        outlineClip?.let { canvas.clipPath(it.path) }
        if (!willNotDraw()) onDraw(canvas)
        if (look.cutOff) {
            if (stale) refresh()
            canvas.clipPath(inside)
        }
    }

    internal fun clipChildrenForSnapshot(canvas: Canvas) {
        outlineClip?.let { canvas.clipPath(it.path) }
        if (look.cutOff) {
            if (stale) refresh()
            canvas.clipPath(inside)
        }
    }

    fun outline(steps: OutlineSteps?) {
        val hadClip = outlineClip != null
        val clip = steps?.let(::OutlineClip)
        outlineClip = clip
        if (clip != null && followed and (1 shl Follow.OUTLINE) != 0) {
            clip.setAt(followedTo[Follow.OUTLINE])
        }
        if ((clip != null) != hadClip) {
            effects?.apply()
            updateWillNotDraw()
        }
        invalidate()
    }

    fun show(new: Look, motion: Motion?) {
        look = new
        this.motion = motion
        val seesThrough = new.numbers[Look.BEHIND] > 0 && Build.VERSION.SDK_INT >= 31
        if (seesThrough != (glass != null)) {
            glass = if (seesThrough) Glass(this) else null
            if (seesThrough) screen.glasses += this else screen.glasses -= this
        }
        go(motion)
    }

    /** Goes to the look from whatever is shown now, also from the middle of another motion. */
    private fun go(motion: Motion?) {
        val prev = moving
        if (prev != null) {
            prev.sample(System.nanoTime() / 1_000_000L)
            prev.stop()
            if (!prev.done) applyLook(prev.now, false)
        }
        moving = null
        for (i in fromColours.indices) fromColours[i] = colour(i)
        look.numbers.copyInto(to)
        look.colours.copyInto(toColours)
        look.pressed?.takeIf { isPressed }?.let {
            to[Look.OPACITY] = it.opacity
            to[Look.SCALE] = it.scale
            toColours[Look.FILL] = it.fill
            it.corners.copyInto(to, Look.CORNERS)
            it.moves.copyInto(to, Look.RIGHT)
        }
        syncShaderTracks()
        if (motion == null || !ValueAnimator.areAnimatorsEnabled()) {
            handed = 0
            applyLook(to, true)
            return
        }
        val coloursChanged = (0..3).any { fromColours[it] != screen.colours.of(toColours[it]) }
        val start = FloatArray(now.size + 1) { if (it < now.size) now[it] else if (coloursChanged) 0f else 1f }
        if (handedBlock == screen.blockId && handed != 0) {
            if (handed and (1 shl Follow.OPACITY) != 0) start[Look.OPACITY] = handedFrom[Follow.OPACITY]
            if (handed and (1 shl Follow.SCALE) != 0) start[Look.SCALE] = handedFrom[Follow.SCALE]
            if (handed and (1 shl Follow.ACROSS) != 0) start[Look.RIGHT] = handedFrom[Follow.ACROSS]
            if (handed and (1 shl Follow.DOWN) != 0) start[Look.BELOW] = handedFrom[Follow.DOWN]
            if (handed and (1 shl Follow.TURN) != 0) start[Look.TURN] = handedFrom[Follow.TURN]
            if (handed and (1 shl Follow.CUT_TOP) != 0) start[Look.CUT_TOP] = handedFrom[Follow.CUT_TOP]
            if (handed and (1 shl Follow.CUT_BOTTOM) != 0) start[Look.CUT_BOTTOM] = handedFrom[Follow.CUT_BOTTOM]
        }
        handed = 0
        val goal = FloatArray(now.size + 1) { if (it < now.size) to[it] else 1f }
        val speed = FloatArray(now.size + 1) {
            if (prev != null && !prev.done && it < now.size && prev.now[it] == start[it]) prev.vel[it] else 0f
        }
        moving = MotionRun(screen.movers, motion, start, goal, speed, LOOK_EPS, ::applyLook).start()
    }

    internal fun finishMoving() {
        moving?.finishNow()
    }

    /** Hands a just-cleared position follow (`move_x`/`move_y`) into a `PLACE` motion in the same block. */
    internal fun takeHandedShift(out: FloatArray) {
        out[0] = 0f
        out[1] = 0f
        if (handedBlock != screen.blockId || handed == 0) return
        if (handed and (1 shl Follow.ACROSS) != 0) {
            out[0] = handedFrom[Follow.ACROSS]
            handed = handed and (1 shl Follow.ACROSS).inv()
        }
        if (handed and (1 shl Follow.DOWN) != 0) {
            out[1] = handedFrom[Follow.DOWN]
            handed = handed and (1 shl Follow.DOWN).inv()
        }
    }

    private fun applyLook(cur: FloatArray, done: Boolean) {
        animDone = done
        colourPart = if (done) 1f else cur[now.size]
        for (i in now.indices) {
            // A spring goes too far before it comes back; each value stays in its own range.
            val value = if (done) to[i] else cur[i]
            now[i] = when (i) {
                Look.OPACITY -> value.coerceIn(0f, 1f)
                Look.SCALE -> value.coerceIn(0f, 1000f)
                Look.ANGLE, Look.DOWN, Look.RIGHT, Look.BELOW, Look.TURN -> value
                else -> max(0f, value)
            }
        }
        arrange()
        val wasBlank = willNotDraw()
        val blank = updateWillNotDraw(done)
        // One without paint of its own still cuts its content.
        if (!blank || !wasBlank || look.cutOff || cutBefore) {
            stale = true
            gradient = null
            invalidate()
        }
        cutBefore = look.cutOff
    }

    private fun updateWillNotDraw(done: Boolean = moving == null): Boolean {
        val blank = done && glass == null && outlineClip == null && effects == null && toColours.all { it == 0L }
        setWillNotDraw(blank)
        return blank
    }

    // Where it is besides its place: from a motion of the place, and from the look or what it follows.

    var shiftX = 0f
        private set
    var shiftY = 0f
        private set

    fun shift(x: Float, y: Float) {
        shiftX = x
        shiftY = y
        arrange()
    }

    /** What follows something counts in place of the look. */
    private fun arrange() {
        fun value(what: Int, of: Int) = if (followed and (1 shl what) != 0) followedTo[what] else now[of]
        alpha = value(Follow.OPACITY, Look.OPACITY).coerceIn(0f, 1f)
        val scale = value(Follow.SCALE, Look.SCALE).coerceIn(0f, 1000f)
        val oldScale = scaleX
        scaleX = scale
        scaleY = scale
        val oldTx = translationX
        val oldTy = translationY
        translationX = shiftX + value(Follow.ACROSS, Look.RIGHT)
        translationY = shiftY + value(Follow.DOWN, Look.BELOW)
        if (inZoom != 1f || zoomX != 0f || zoomY != 0f) {
            // Android scales around the middle, and this counts from the corner.
            scaleX = scale * inZoom
            scaleY = scale * inZoom
            translationX += zoomX + width * (inZoom - 1) / 2
            translationY += zoomY + height * (inZoom - 1) / 2
        }
        rotation = value(Follow.TURN, Look.TURN)
        cutTop = max(0f, value(Follow.CUT_TOP, Look.CUT_TOP))
        cutBottom = max(0f, value(Follow.CUT_BOTTOM, Look.CUT_BOTTOM))
        applyCut()
        outlineClip?.let { clip ->
            val targetAt = if (followed and (1 shl Follow.OUTLINE) != 0) followedTo[Follow.OUTLINE] else clip.stillAt
            if (clip.setAt(targetAt)) invalidate()
        }
        if (translationX != oldTx || translationY != oldTy || scaleX != oldScale) screen.wakeShaders()
    }

    private var cutTop = 0f
    private var cutBottom = 0f
    private val clipRect = Rect()

    internal fun applyCut() {
        if (cutTop > 0f || cutBottom > 0f) {
            val top = Math.round(cutTop).coerceIn(0, height)
            val bottom = (height - Math.round(cutBottom)).coerceIn(top, height)
            clipRect.set(0, top, width, bottom)
            clipBounds = clipRect
        } else if (effects?.needsClip == true) {
            clipRect.set(0, 0, width, height)
            clipBounds = clipRect
        } else if (clipBounds != null) {
            clipBounds = null
        }
    }

    // Two fingers

    private var zoom: Zoom? = null

    /** How much larger the box around it shows it, and where its corner is there. */
    private var inZoom = 1f
    private var zoomX = 0f
    private var zoomY = 0f

    fun zooms(most: Float, now: Float) {
        if (most <= 1f) {
            zoom?.show(1f, 1f)
            zoom = null
        } else {
            (zoom ?: Zoom(this, screen).also { zoom = it }).show(most, now)
        }
    }

    fun zoomed(scale: Float, x: Float, y: Float) {
        inZoom = scale
        zoomX = x
        zoomY = y
        arrange()
    }

    /** The pictures in it are shown so much larger. */
    fun sharpen(scale: Float) {
        fun each(group: Group) {
            for (i in 0 until group.childCount) {
                val child = group.getChildAt(i)
                when (child) {
                    is ImagePart -> child.sharpen(scale)
                    is Group -> each(child)
                    is PhonePart -> child.content?.let { each(it) }
                }
            }
        }
        each(this)
    }

    private var inFlightTouch = false

    internal fun dispatchFlightTouch(event: MotionEvent): Boolean {
        inFlightTouch = true
        return try {
            dispatchTouchEvent(event)
        } finally {
            inFlightTouch = false
        }
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (flight != null && !inFlightTouch || access.exiting) return false
        val action = event.actionMasked
        val begins = action == MotionEvent.ACTION_DOWN
        if (begins && outlineClip?.contains(event.x, event.y, width, height) == false) return false
        // One that is moved away is somewhere else for a finger too. One that only faded has to be told.
        if (begins && alpha == 0f && follows.any { it.what == Follow.OPACITY && it.along == Follow.SLIP }) return false
        if (begins && (cutTop > 0f || cutBottom > 0f) && (event.y < cutTop || event.y >= height - cutBottom)) return false
        if (hearsTouch) {
            when (action) {
                MotionEvent.ACTION_DOWN -> if (!touchDown) {
                    touchDown = true
                    touchLastX = event.x
                    touchLastY = event.y
                    screen.touched += this
                    node?.let { screen.events.touched(it, true, event.x, event.y) }
                }
                MotionEvent.ACTION_MOVE -> if (touchDown) {
                    touchLastX = event.x
                    touchLastY = event.y
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> if (touchDown) {
                    releaseTouch(event.x, event.y)
                }
            }
        }
        val taken = passOn(event)
        if (event.ends) drag?.gone(event)
        if (begins && taken) slip?.held(true) else if (event.ends) slip?.held(false)
        return taken
    }

    internal fun releaseTouch(x: Float = touchLastX, y: Float = touchLastY) {
        if (!touchDown) return
        touchDown = false
        screen.touched.remove(this)
        node?.let { screen.events.touched(it, false, x, y) }
    }

    private var hearsTouch = false
    private var touchDown = false
    private var touchLastX = 0f
    private var touchLastY = 0f

    override fun addFocusables(views: ArrayList<View>, direction: Int, mode: Int) {
        if (access.exiting) return
        super.addFocusables(views, direction, mode)
    }

    override fun requestDisallowInterceptTouchEvent(disallow: Boolean) {
        if (disallow) drag?.taken()
        super.requestDisallowInterceptTouchEvent(disallow)
    }

    private fun passOn(event: MotionEvent): Boolean {
        val zoom = zoom ?: return super.dispatchTouchEvent(event)
        if (!zoom.watch(event)) {
            super.dispatchTouchEvent(event)
            return true
        }
        // What is inside may have seen how it began.
        val end = MotionEvent.obtain(event)
        end.action = MotionEvent.ACTION_CANCEL
        super.dispatchTouchEvent(end)
        end.recycle()
        return true
    }

    override fun onGenericMotionEvent(event: MotionEvent) =
        event.actionMasked == MotionEvent.ACTION_SCROLL && zoom?.wheel(event) == true || super.onGenericMotionEvent(event)

    private var follows = emptyList<Follow>()
    val moves get() = follows.isNotEmpty()
    private var began = LongArray(0)

    /** A bit for each value that follows something, and those values. */
    private var followed = 0
    private val followedTo = FloatArray(8)
    private var effectFollowed = 0
    private var effectFollowedTo: FloatArray? = null
    private var handed = 0
    private val handedFrom = FloatArray(7)
    private var handedBlock = -1
    override val followers = ArrayList<Follower>(0)

    internal fun showEffects(new: List<BoxEffect>) {
        if (new.isEmpty()) {
            effects?.clear()
            effects = null
        } else {
            (effects ?: BoxEffects(this, screen).also { effects = it }).show(new)
        }
        updateWillNotDraw()
        syncShaderTracks()
    }

    internal fun effectValue(index: Int, fallback: Float): Float =
        if (effectFollowed and (1 shl index) != 0) effectFollowedTo?.get(index) ?: fallback else fallback

    override fun way(along: Int) = when (along) {
        Follow.SLIP -> slip?.value
        Follow.FINGER_ACROSS -> drag?.x
        else -> drag?.y
    } ?: 0f

    private fun source(of: Follow): Source? = when (of.along) {
        Follow.BACK -> screen.back
        Follow.EVENT -> screen.told(of.run)
        else -> of.source?.view as Source?
    }

    fun follow(new: List<Follow>) {
        val oldFollowed = followed
        val oldEffectFollowed = effectFollowed
        for (it in follows) source(it)?.followers?.remove(this)
        // What is the same goes on from where it is.
        began = LongArray(new.size) { i -> follows.indexOfFirst(new[i]::same).let { if (it < 0) NOT_YET else began[it] } }
        follows = new
        followed = 0
        effectFollowed = 0
        for (it in new) {
            if (it.what == Follow.EFFECT) {
                effectFollowed = effectFollowed or (1 shl it.index)
                if (effectFollowedTo == null) effectFollowedTo = FloatArray(8)
            } else {
                followed = followed or (1 shl it.what)
            }
            source(it)?.followers?.let { all -> if (this !in all) all += this }
        }
        val dropped = oldFollowed and followed.inv()
        if (dropped != 0) {
            if (handedBlock != screen.blockId) {
                handed = 0
                handedBlock = screen.blockId
            }
            for (what in 0..6) {
                if (dropped and (1 shl what) != 0) {
                    handed = handed or (1 shl what)
                    handedFrom[what] = followedTo[what]
                }
            }
        }
        // A header that stays in a list has to be over the rows that pass. Android draws and touches by this, and there is no shadow.
        translationZ = if (new.any { it.source?.part == SCROLL && it.source.view === parent }) 1f else 0f
        syncShaderTracks()
        moved()
        if (oldFollowed and (1 shl Follow.OUTLINE) != 0 && followed and (1 shl Follow.OUTLINE) == 0) arrange()
        if (oldEffectFollowed != 0 && effectFollowed != oldEffectFollowed) effects?.apply()
    }

    fun reshader() {
        val fillShader = Colours.isShader(toColours[Look.FILL])
        val effectShader = effects?.hasShader == true
        if (fillShader || effectShader || shaderTracks != null) {
            syncShaderTracks()
            if (fillShader) invalidate()
            if (effectShader) effects?.apply()
        }
    }

    private fun syncShaderTracks() {
        val fillRaw = toColours[Look.FILL]
        val list = ArrayList<ShaderTrack>(0)
        if (Build.VERSION.SDK_INT >= 33) {
            if (Colours.isShader(fillRaw)) {
                screen.shaders?.paint(Colours.index(fillRaw))?.uniforms?.forEach {
                    if (it is ShaderUniform.TrackVal) list += it.track
                }
            }
            effects?.collectShaderTracks(list)
        }
        if (list.isEmpty()) {
            if (shaderTracks != null) {
                shaderTracks?.clear(this)
                shaderTracks = null
            }
            screen.unregisterShaderView(this)
        } else {
            val st = shaderTracks ?: ShaderTracks().also { shaderTracks = it }
            st.update(this, screen.back, list)
            if (st.hasTime) screen.registerShaderView(this) else screen.unregisterShaderView(this)
        }
        for (it in follows) source(it)?.followers?.let { all -> if (this !in all) all += this }
        updateMover()
    }

    private fun onScreen(): Boolean =
        isAttachedToWindow && windowVisibility == VISIBLE && width > 0 && height > 0 && getLocalVisibleRect(visibleRect)

    fun wakeShader() {
        val st = shaderTracks ?: return
        if (!st.hasTime || !st.running) return
        if (!onScreen()) return
        if (!ValueAnimator.areAnimatorsEnabled()) {
            st.step(System.nanoTime() / 1_000_000L, screen.back)
            if (Colours.isShader(toColours[Look.FILL])) invalidate()
            if (effects?.hasShader == true) effects?.apply()
            return
        }
        val goesOn = st.step(System.nanoTime() / 1_000_000L, screen.back)
        if (Colours.isShader(toColours[Look.FILL])) invalidate()
        if (effects?.hasShader == true) effects?.apply()
        if (goesOn) screen.movers.add(this)
    }

    private fun updateMover() {
        val needsFollow = follows.any { it.along == Follow.TIME }
        val needsShader = shaderTracks?.running == true && onScreen()
        if ((needsFollow || needsShader) && ValueAnimator.areAnimatorsEnabled()) {
            screen.movers.add(this)
        } else {
            screen.movers.remove(this)
        }
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        effects?.apply()
        if (shaderTracks?.hasTime == true) {
            screen.registerShaderView(this)
            wakeShader()
        }
    }

    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow()
        releaseTouch()
        cancelPendingTap()
        strokes?.clear()
        screen.unregisterShaderView(this)
        if (shaderTracks != null && !follows.any { it.along == Follow.TIME }) {
            screen.movers.remove(this)
        }
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        if (shaderTracks?.hasTime == true) wakeShader()
    }

    override fun onVisibilityChanged(changedView: View, visibility: Int) {
        super.onVisibilityChanged(changedView, visibility)
        if (shaderTracks?.hasTime == true) {
            if (visibility == VISIBLE) wakeShader() else updateMover()
        }
    }

    override fun step(now: Long): Boolean {
        if (!ValueAnimator.areAnimatorsEnabled()) {
            moved()
            shaderTracks?.let {
                it.step(now, screen.back)
                if (Colours.isShader(toColours[Look.FILL])) invalidate()
                if (effects?.hasShader == true) effects?.apply()
            }
            return false
        }
        var goesOn = false
        var movedLook = false
        var movedEffect = false
        for (i in follows.indices) {
            if (follows[i].along != Follow.TIME) continue
            if (began[i] == NOT_YET) began[i] = now
            if (now - began[i] < follows[i].end) goesOn = true
            val value = follows[i].at((now - began[i]).toFloat())
            if (follows[i].what == Follow.EFFECT) {
                effectFollowedTo?.set(follows[i].index, value)
                movedEffect = true
            } else {
                followedTo[follows[i].what] = value
                movedLook = true
            }
        }
        if (movedLook) arrange()
        if (movedEffect) effects?.apply()
        val st = shaderTracks
        if (st != null && st.hasTime) {
            val visible = onScreen()
            val shaderOn = st.step(now, screen.back)
            if (visible || !shaderOn) {
                if (Colours.isShader(toColours[Look.FILL])) invalidate()
                if (effects?.hasShader == true) effects?.apply()
            }
            if (shaderOn && visible) goesOn = true
        }
        return goesOn
    }

    /** Something that it follows is in another place now. */
    override fun moved() {
        if (follows.isNotEmpty()) {
            var movedLook = false
            var movedEffect = false
            for (i in follows.indices) {
                val it = follows[i]
                val value = when {
                    // Whatever is gone can't be followed, and the engine says so in the same block.
                    it.along != Follow.TIME -> it.at(source(it)?.way(it.along) ?: continue)
                    !ValueAnimator.areAnimatorsEnabled() -> it.still
                    began[i] == NOT_YET -> it.at(0f)
                    else -> continue
                }
                if (it.what == Follow.EFFECT) {
                    effectFollowedTo?.set(it.index, value)
                    movedEffect = true
                } else {
                    followedTo[it.what] = value
                    movedLook = true
                }
            }
            if (movedLook) arrange()
            if (movedEffect) effects?.apply()
        }
        val st = shaderTracks
        if (st != null && st.hasSource) {
            st.moved(screen.back)
            if (Colours.isShader(toColours[Look.FILL])) invalidate()
            if (effects?.hasShader == true) effects?.apply()
        }
    }

    private fun colour(which: Int): Int {
        val raw = toColours[which]
        val goal = if (Colours.isShader(raw)) {
            screen.shaders?.fallback(raw, screen.colours) ?: 0
        } else {
            screen.colours.of(raw)
        }
        return if (animDone) goal else mix(fromColours[which], goal, colourPart.coerceIn(0f, 1f))
    }

    fun recordGlass() {
        if (Build.VERSION.SDK_INT >= 31) glass?.record(screen.root, now[Look.BEHIND])
    }

    override fun recolour() {
        val fillRaw = toColours[Look.FILL]
        val shaderUsesTable = Colours.isShader(fillRaw) &&
            screen.shaders?.usesTableColor(Colours.index(fillRaw)) == true
        if (toColours.any(Colours::inTable) || shaderUsesTable) invalidate()
        if (effects?.usesTableColor() == true) effects?.apply()
    }

    override fun onSizeChanged(width: Int, height: Int, oldWidth: Int, oldHeight: Int) {
        stale = true
        gradient = null
        applyCut()
        zoom?.settle()
        ((parent as? BoxPart)?.zoom)?.settle()
        effects?.apply()
    }

    private fun refresh() {
        stale = false
        val c = Look.CORNERS
        even = now[c] == now[c + 1] && now[c] == now[c + 2] && now[c] == now[c + 3]
        if (!even) {
            trace(outline, 0f)
            trace(edge, now[Look.BORDER] / 2)
        }
        if (look.cutOff) trace(inside, now[Look.BORDER])
        if (blurred != now[Look.BLUR]) {
            blurred = now[Look.BLUR]
            // As in CSS, the deviation is half of the blur. Android makes its own number into 0.57735 of it, and a half.
            val radius = (blurred / 2 - 0.5f) / 0.57735f
            blur = if (radius > 0) BlurMaskFilter(radius, BlurMaskFilter.Blur.NORMAL) else null
        }
    }

    private fun trace(path: Path, inset: Float) {
        for (i in 0..3) {
            val radius = max(0f, min(now[Look.CORNERS + i], min(width, height) / 2f) - inset)
            radii[i * 2] = radius
            radii[i * 2 + 1] = radius
        }
        path.rewind()
        path.addRoundRect(inset, inset, max(inset, width - inset), max(inset, height - inset), radii, Path.Direction.CW)
    }

    private fun shape(canvas: Canvas, path: Path, inset: Float, paint: Paint) {
        if (even) {
            if (width <= 2f * inset || height <= 2f * inset) return
            val radius = max(0f, min(now[Look.CORNERS], min(width, height) / 2f) - inset)
            canvas.drawRoundRect(inset, inset, width - inset, height - inset, radius, radius, paint)
        } else {
            canvas.drawPath(path, paint)
        }
    }

    override fun onDraw(canvas: Canvas) {
        if (stale) refresh()
        val shadow = colour(Look.SHADOW)
        // Android 8 can't blur while the graphics chip draws, and a hard edge looks worse than no shadow.
        val able = blur == null || Build.VERSION.SDK_INT >= 28
        if (able && shadow ushr 24 != 0 && (now[Look.BLUR] > 0 || now[Look.DOWN] != 0f)) {
            val paint = screen.shadow
            paint.color = shadow
            paint.maskFilter = blur
            canvas.translate(0f, now[Look.DOWN])
            shape(canvas, outline, 0f, paint)
            canvas.translate(0f, -now[Look.DOWN])
        }
        if (Build.VERSION.SDK_INT >= 31 && !screen.capturing) glass?.let { glass ->
            trace(glass.shape, 0f)
            glass.draw(canvas)
        }
        val fillRaw = toColours[Look.FILL]
        val second = toColours[Look.SECOND] != 0L
        if (Colours.isShader(fillRaw)) {
            val paint = screen.fill
            val bound = screen.shaders?.bind(
                fillRaw,
                0f,
                0f,
                width.toFloat(),
                height.toFloat(),
                screen.unit,
                layoutDirection == LAYOUT_DIRECTION_RTL,
                screen.colours,
                shaderTracks,
                screen.back,
                canvas.isHardwareAccelerated,
            )
            if (bound != null) {
                paint.color = 0xFF000000.toInt()
                paint.shader = bound
                shape(canvas, outline, 0f, paint)
                paint.shader = null
            } else {
                val fb = screen.shaders?.fallback(fillRaw, screen.colours) ?: 0
                if (fb ushr 24 != 0) {
                    paint.color = fb
                    shape(canvas, outline, 0f, paint)
                }
            }
        } else {
            val fill = colour(Look.FILL)
            if (fill ushr 24 != 0 || second) {
                val paint = screen.fill
                paint.color = fill
                if (second) {
                    if (gradient == null || gradientColours != screen.colours.version) gradient = gradient(fill)
                    paint.alpha = 255
                    paint.shader = gradient
                }
                shape(canvas, outline, 0f, paint)
                paint.shader = null
            }
        }
        val border = now[Look.BORDER]
        val line = colour(Look.EDGE)
        // Android 8 omits blurred shadows, so an elevated box without a border gets a thin edge to stay distinct over other cards.
        val edgeFallback = !able && border == 0f && shadow ushr 24 != 0 && (now[Look.BLUR] > 0 || now[Look.DOWN] != 0f)
        if (border > 0 && line ushr 24 != 0 || edgeFallback) {
            val width = if (edgeFallback) screen.unit else border
            val paint = screen.line
            paint.color = if (edgeFallback) (minOf(shadow ushr 24, 0x29) shl 24) or (shadow and 0x00FFFFFF) else line
            paint.strokeWidth = width
            paint.strokeCap = Paint.Cap.BUTT
            paint.strokeJoin = Paint.Join.MITER
            val dash = if (edgeFallback) 0f else now[Look.BORDER_DASH]
            if (dash >= 0.5f) {
                if (borderDashed != dash) {
                    borderDashed = dash
                    borderDash = DashPathEffect(floatArrayOf(dash, dash), 0f)
                }
                paint.pathEffect = borderDash
            }
            if (edgeFallback && !even) trace(edge, width / 2)
            shape(canvas, edge, width / 2, paint)
            if (dash >= 0.5f) paint.pathEffect = null
        }
    }

    /** The angle is as in CSS: 0 goes up, 90 to the right, and the ends of the line reach the corners. */
    private fun gradient(fill: Int): Shader {
        gradientColours = screen.colours.version
        val angle = Math.toRadians(now[Look.ANGLE].toDouble())
        val x = sin(angle).toFloat()
        val y = -cos(angle).toFloat()
        val second = colour(Look.SECOND)
        val half = (abs(width * x) + abs(height * y)) / 2
        val middleX = width / 2f
        val middleY = height / 2f
        return LinearGradient(
            middleX - x * half, middleY - y * half, middleX + x * half, middleY + y * half,
            mix(fill, second, 0f), mix(fill, second, 1f), Shader.TileMode.CLAMP,
        )
    }

    override fun dispatchDraw(canvas: Canvas) {
        // Boxes with WILL_NOT_DRAW skip draw() and enter dispatchDraw() directly, so hide flying boxes here too.
        if (flight != null) return
        val clip = if (willNotDraw() && !drawingClipped) outlineClip else null
        val boxEffects = if (clip != null) effects else null
        if (clip != null && boxEffects != null && boxEffects.clipsEffects) {
            boxEffects.drawClipped(canvas, clip.path) { target ->
                if (look.cutOff) {
                    if (stale) refresh()
                    val inner = target.save()
                    target.clipPath(inside)
                    super.dispatchDraw(target)
                    target.restoreToCount(inner)
                } else {
                    super.dispatchDraw(target)
                }
            }
            return
        }
        if (!look.cutOff && clip == null) return super.dispatchDraw(canvas)
        if (look.cutOff && stale) refresh()
        val saved = canvas.save()
        if (clip != null) canvas.clipPath(clip.path)
        if (look.cutOff) canvas.clipPath(inside)
        super.dispatchDraw(canvas)
        canvas.restoreToCount(saved)
    }

    // Taps. Android's own code decides what is one, waits with the press inside a scroll, and answers a keyboard and a screen
    // reader as well.

    private fun isExiting(): Boolean {
        var step: Any? = this
        while (step is View) {
            if ((step as? Part)?.access?.exiting == true) return true
            step = step.parent
        }
        return false
    }

    fun hears(bits: Int) {
        hearsTap = bits and TAP != 0
        hearsTapTwice = bits and TAP_TWICE != 0
        isClickable = hearsTap || hearsTapTwice
        if (!hearsTapTwice) cancelPendingTap()
        hearsLong = bits and LONG != 0
        hearsTouch = bits and TOUCH != 0
        if (!hearsTouch) releaseTouch()
        hearsTakes = bits and TAKES != 0
        if (hearsTakes) {
            val listener = dropListener ?: OnDragListener { _, event -> handleDrop(event) }.also { dropListener = it }
            setOnDragListener(listener)
        } else if (dropListener != null) {
            setOnDragListener(null)
        }
        if (bits and STROKES != 0) {
            if (strokes == null) strokes = Strokes(this, screen)
        } else {
            strokes?.clear()
            strokes = null
        }
        isLongClickable = hearsLong || offers.isNotEmpty() || carries.isNotEmpty()
        // The other button of a mouse.
        isContextClickable = isLongClickable
        // Without this, a box that stops hearing under a finger would never let go.
        if (!isClickable && !isLongClickable) isPressed = false
        val axes = bits and (DRAG_ACROSS or DRAG_DOWN)
        isNestedScrollingEnabled = axes != 0
        if (axes != drag?.axes) {
            if (axes == 0 && isExiting()) drag?.freeze() else drag?.stop()
            drag = if (axes == 0) null else Drag(this, screen, axes)
            resting?.let { drag?.rest(it) }
        }
        drag?.afterScrolls = bits and AFTER_SCROLLS != 0
        stopTab()
    }

    /** What else can be done with it, by name. A long press shows them, and a screen reader has a menu of its own for them. */
    var offers = emptyList<String>()
        set(value) {
            field = value
            isLongClickable = hearsLong || value.isNotEmpty() || carries.isNotEmpty()
            isContextClickable = isLongClickable
            stopTab()
        }
    var carries = ""
        set(value) {
            field = value
            isLongClickable = hearsLong || offers.isNotEmpty() || value.isNotEmpty()
            isContextClickable = isLongClickable
            stopTab()
        }
    var hearsTap = false
        private set
    var hearsTapTwice = false
        private set
    var hearsLong = false
        private set
    private var hearsTakes = false
    private var dropListener: OnDragListener? = null

    private fun handleDrop(event: DragEvent): Boolean {
        if (!hearsTakes) return false
        return when (event.action) {
            DragEvent.ACTION_DRAG_STARTED -> event.clipDescription?.hasMimeType(ClipDescription.MIMETYPE_TEXT_PLAIN) == true
            DragEvent.ACTION_DROP -> {
                val words = dropText(event.clipData) ?: return false
                node?.let { screen.events.dropped(it, words) }
                true
            }
            else -> true
        }
    }

    /** What it is, in Android's own tooltip: after a long press, under a mouse, and for a screen reader. */
    var tip = ""
        set(value) {
            field = value
            tooltipText = value.ifEmpty { null }
            access.weigh()
        }

    private var tipShown = false

    /** The Tab key stops at what the keyboard can use, and not at a card that only a finger moves. */
    fun stopTab() {
        isFocusable = isClickable || access.slides || isLongClickable
    }

    private fun showOffers(): Boolean {
        val node = node
        if (offers.isEmpty() || node == null) return false
        val menu = PopupMenu(context, this)
        for ((which, name) in offers.withIndex()) menu.menu.add(0, which, which, name)
        menu.setOnMenuItemClickListener {
            // The part can be another one by now.
            if (this.node === node) screen.events.offer(node, it.itemId)
            true
        }
        menu.show()
        return true
    }

    /** Only a keyboard brings it here. A look can depend on it. */
    override fun onFocusChanged(on: Boolean, direction: Int, from: Rect?) {
        super.onFocusChanged(on, direction, from)
        if (!screen.quiet) node?.let { screen.events.focus(it, on) }
        if (on) comeBack()
    }

    override fun performContextClick() = performLongClick()
    override fun performContextClick(x: Float, y: Float) = performLongClick()

    /** A slider under the keyboard. Enter and the space bar are Android's own, as is going from part to part. */
    override fun onKeyDown(code: Int, event: KeyEvent): Boolean {
        val menu = code == KeyEvent.KEYCODE_MENU || code == KeyEvent.KEYCODE_F10 && event.isShiftPressed ||
            !hearsTap && (code == KeyEvent.KEYCODE_ENTER || code == KeyEvent.KEYCODE_SPACE)
        if (menu && (hearsLong && performLongClick() || carries.isNotEmpty() && access.act(Access.COPY_CARRY) || showOffers())) return true
        val way = when (code) {
            KeyEvent.KEYCODE_DPAD_RIGHT -> 1
            KeyEvent.KEYCODE_DPAD_LEFT -> -1
            else -> 0
        } * if (layoutDirection == LAYOUT_DIRECTION_RTL) -1 else 1
        val action = if (way > 0) AccessibilityNodeInfo.ACTION_SCROLL_FORWARD else AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD
        return way != 0 && access.act(action) || super.onKeyDown(code, event)
    }

    private var resting: Rest? = null

    fun rest(new: Rest) {
        resting = new
        drag?.rest(new)
    }

    // A list in a sheet goes first. The sheet only takes what the list doesn't need.

    override fun onStartNestedScroll(child: View, target: View, axes: Int): Boolean {
        val drag = drag ?: return false
        if (target is BoxPart) drag.asked(axes)
        else if (target is ScrollPart) drag.askedScroll(target, axes)
        return drag.shares(axes)
    }

    override fun onNestedPreScroll(target: View, x: Int, y: Int, used: IntArray) {
        drag?.before(x, y, used)
    }

    override fun onNestedScroll(target: View, usedX: Int, usedY: Int, restX: Int, restY: Int) {
        drag?.after(restX, restY)
    }

    override fun onNestedPreFling(target: View, x: Float, y: Float) = drag?.flung(x, y) ?: false

    override fun onStopNestedScroll(target: View) {
        super.onStopNestedScroll(target)
        drag?.left()
    }

    /** Whether a finger can move something across it, as in a slider. */
    val slides get() = (drag?.axes ?: 0) and DRAG_ACROSS != 0

    internal val dragAxes get() = drag?.axes ?: 0

    override fun shouldDelayChildPressedState() = false

    private fun sendTap(x: Float, y: Float) {
        // A tap outside a scroll can cover its screen too.
        for (scroll in screen.moved) scroll.tell()
        screen.moved.clear()
        for (scroll in screen.scrolled) scroll.tell()
        node?.let { screen.events.tap(it, x, y) }
    }

    private fun cancelPendingTap() {
        firstTapAt = 0L
        pendingTap?.let(::removeCallbacks)
    }

    override fun performClick(): Boolean {
        // Android also calls this for a part with only a `hold`. The tap belongs to the one around it, if that takes any.
        if (!isClickable) return hearsLong && tapAround()
        super.performClick()
        // Android does this only for a listener.
        playSoundEffect(SoundEffectConstants.CLICK)
        // A keyboard and a screen reader tap in the middle.
        val fromFinger = tapped
        val x = if (fromFinger) tapX else width / 2f
        val y = if (fromFinger) tapY else height / 2f
        tapped = false
        if (!hearsTapTwice || !fromFinger) {
            if (hearsTap) sendTap(x, y)
            return true
        }
        val now = SystemClock.uptimeMillis()
        val timeout = ViewConfiguration.getDoubleTapTimeout().toLong()
        val slop = ViewConfiguration.get(context).scaledDoubleTapSlop.toFloat()
        if (firstTapAt != 0L && now - firstTapAt <= timeout && hypot(x - firstTapX, y - firstTapY) <= slop) {
            cancelPendingTap()
            for (scroll in screen.moved) scroll.tell()
            screen.moved.clear()
            for (scroll in screen.scrolled) scroll.tell()
            node?.let { screen.events.tappedTwice(it, x, y) }
        } else {
            cancelPendingTap()
            firstTapAt = now
            firstTapX = x
            firstTapY = y
            if (hearsTap) {
                val task = pendingTap ?: Runnable {
                    firstTapAt = 0L
                    if (hearsTap) sendTap(firstTapX, firstTapY)
                }.also { pendingTap = it }
                postDelayed(task, timeout)
            }
        }
        return true
    }

    /** Where the finger was that taps now. */
    private var tapped = false
    private var tapX = 0f
    private var tapY = 0f
    private var pendingTap: Runnable? = null
    private var firstTapAt = 0L
    private var firstTapX = 0f
    private var firstTapY = 0f

    override fun performLongClick(): Boolean {
        if (!hearsLong && offers.isEmpty() && carries.isEmpty()) return super.performLongClick().also { tipShown = it }
        sendAccessibilityEvent(AccessibilityEvent.TYPE_VIEW_LONG_CLICKED)
        performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        when {
            hearsLong -> node?.let(screen.events::long)
            carries.isNotEmpty() -> {
                val clip = ClipData.newPlainText("", carries)
                startDragAndDrop(clip, DragShadowBuilder(this), null, DRAG_FLAG_GLOBAL)
            }
            else -> showOffers()
        }
        return true
    }

    override fun setPressed(pressed: Boolean) {
        val before = isPressed
        super.setPressed(pressed)
        // It shows at once, and goes back the way the look goes.
        if (before != isPressed && look.pressed != null) go(if (isPressed) null else motion)
    }

    /** The parts inside have no press of their own. */
    override fun dispatchSetPressed(pressed: Boolean) = Unit

    /** Android gives every touch to a view with a tooltip. A tap belongs to the card around it when it takes none itself. */
    private fun passTap(event: MotionEvent) {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) tipShown = false
        if (!tapped || tip.isEmpty() || tipShown || isClickable || isLongClickable) return
        if (event.x < 0 || event.y < 0 || event.x >= width || event.y >= height) return
        tapAround()
    }

    private fun tapAround(): Boolean {
        var around = parent
        while (around is View && !around.isClickable) around = around.parent
        return (around as? BoxPart)?.performClick() ?: false
    }

    override fun onInterceptTouchEvent(event: MotionEvent) = drag?.follow(event) ?: false

    override fun onTouchEvent(event: MotionEvent): Boolean {
        tapped = event.actionMasked == MotionEvent.ACTION_UP
        tapX = event.x
        tapY = event.y
        if (strokes?.onTouch(event) == true) return true
        val drag = drag ?: return super.onTouchEvent(event).also { passTap(event) }
        val before = drag.on
        if (drag.follow(event) || before) {
            if (!before) {
                val end = MotionEvent.obtain(event)
                end.action = MotionEvent.ACTION_CANCEL
                super.onTouchEvent(end)
                end.recycle()
            }
            return true
        }
        super.onTouchEvent(event)
        return true
    }

    override fun reset() {
        releaseTouch()
        cancelPendingTap()
        strokes?.clear()
        strokes = null
        flight?.cancel()
        flight = null
        aboveFlights = false
        effects?.clear()
        effects = null
        effectFollowed = 0
        effectFollowedTo = null
        outlineClip = null
        shaderTracks?.clear(this)
        shaderTracks = null
        screen.unregisterShaderView(this)
        super.reset()
        follow(emptyList())
        handed = 0
        handedBlock = -1
        followers.clear()
        slip?.close()
        slip = null
        resting = null
        zooms(1f, 1f)
        zoomed(1f, 0f, 0f)
        offers = emptyList()
        if (carries.isNotEmpty()) carries = ""
        if (tip.isNotEmpty()) tip = ""
        hears(0)
        shift(0f, 0f)
        cutTop = 0f
        cutBottom = 0f
        if (clipBounds != null) clipBounds = null
        show(Look.PLAIN, null)
    }

    companion object {
        private const val NOT_YET = -1L
        private const val MOST_DROPPED = 100_000

        /**
         * Reads plain text from a drop without calling `coerceToText`, which would open `content://` or `file://` URIs
         * with our app's rights on the main thread. Returns null for empty clips, non-text items, empty text or text over the limit.
         */
        internal fun dropText(clip: ClipData?): String? {
            if (clip == null || clip.itemCount == 0) return null
            if (!clip.description.hasMimeType(ClipDescription.MIMETYPE_TEXT_PLAIN)) return null
            val words = clip.getItemAt(0).text?.toString() ?: return null
            return words.takeIf { it.isNotEmpty() && it.length <= MOST_DROPPED }
        }

        val LOOK_EPS = floatArrayOf(
            0.05f, // angle
            0.5f, 0.5f, 0.5f, 0.5f, // corners
            0.5f, // border
            0.5f, // border dash
            0.5f, // blur
            0.5f, // down
            0.001f, // opacity
            0.001f, // scale
            0.5f, // behind
            0.5f, // right
            0.5f, // below
            0.05f, // turn
            0.5f, 0.5f, // cut_top, cut_bottom
            0.001f, // colour mix
        )

        internal fun mix(from: Int, to: Int, part: Float): Int {
            // What can't be seen has no colour, so only the other one counts.
            val a = if (from ushr 24 == 0) to and 0xFFFFFF else from
            val b = if (to ushr 24 == 0) from and 0xFFFFFF else to
            var mixed = 0
            for (shift in 0..24 step 8) {
                val start = a ushr shift and 0xFF
                val end = b ushr shift and 0xFF
                mixed = mixed or ((start + (end - start) * part + 0.5f).toInt() shl shift)
            }
            return mixed
        }
    }
}
