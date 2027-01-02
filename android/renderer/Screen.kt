package drip.renderer

import android.animation.ValueAnimator
import android.content.Context
import android.content.res.Configuration
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.DisplayMetrics
import android.view.Choreographer
import android.view.ContextThemeWrapper
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.ViewTreeObserver
import android.view.WindowInsets
import android.view.WindowManager
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityManager
import android.view.autofill.AutofillManager
import android.view.inputmethod.InputMethodManager
import java.nio.ByteBuffer
import kotlin.math.abs
import kotlin.math.roundToInt

/** The main thread's half: the views, and everything they share. */
internal class Screen(
    val context: Context,
    window: Node,
    private val texts: Texts,
    val colours: Colours,
    val phones: Map<String, PhoneMaker>,
    deliver: (ByteBuffer) -> Unit,
    private val light: (Boolean, Boolean) -> Unit,
    private val takesBack: (Boolean) -> Unit,
) {
    val events = Events(deliver)

    /** Android holds back normal messages while a frame waits. A change should still be in that frame. */
    val main = if (Build.VERSION.SDK_INT >= 28) From28.handler() else Handler(Looper.getMainLooper())
    val pictures = Pictures(this)
    val fastest = ViewConfiguration.get(context).scaledMaximumFlingVelocity.toFloat()

    // Only one view draws at a time, so they share these.
    val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    val line = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    val shadow = Paint(Paint.ANTI_ALIAS_FLAG)

    val accessibility: AccessibilityManager = context.getSystemService(AccessibilityManager::class.java)
    private val keyboard = context.getSystemService(InputMethodManager::class.java)
    val spoken get() = accessibility.isEnabled

    /** Somebody feels their way over the screen. */
    val explored get() = accessibility.isTouchExplorationEnabled

    val glasses = ArrayList<BoxPart>()
    val scrolled = ArrayList<ScrollPart>()
    // Plain scrolls report only before a tap, which may open another screen.
    val moved = LinkedHashSet<ScrollPart>()
    val flying = ArrayList<ScrollPart>()
    val slips = ArrayList<Slip>(0)
    val touched = ArrayList<BoxPart>(0)
    private val pendingStrokes = ArrayList<Strokes>(0)
    private var strokePosted = false
    private val strokeCallback = Choreographer.FrameCallback {
        strokePosted = false
        for (at in pendingStrokes.indices) pendingStrokes[at].flush()
        pendingStrokes.clear()
    }

    fun scheduleStrokes(strokes: Strokes) {
        if (strokes !in pendingStrokes) pendingStrokes += strokes
        if (!strokePosted) {
            strokePosted = true
            Choreographer.getInstance().postFrameCallback(strokeCallback)
        }
    }

    fun cancelStrokes(strokes: Strokes) {
        pendingStrokes -= strokes
    }
    val flights = ArrayList<SharedFlight>()
    val aboveFlights = ArrayList<BoxPart>(0)
    private val pendingFlights = ArrayList<PendingFlight>()
    val movers = Movers()
    val keyboardMoves = KeyboardMoves(this)
    val back = BackGesture(movers, events, this)
    private val told = HashMap<Int, Told>(0)

    /** What follows an event of a plugin finds it here by its number, also before anything came. */
    fun told(event: Int) = told.getOrPut(event) { Told(movers) }
    /** Created lazily on the first `SHADERS` or `PAINTS` change. */
    var shaders: Shaders? = null
        private set
    private var captures: Captures? = null
    internal var capturing = false
    private val shaderViews = ArrayList<View>(0)

    fun registerShaderView(view: View) {
        if (view !in shaderViews) shaderViews += view
    }

    fun unregisterShaderView(view: View) {
        shaderViews -= view
    }

    fun wakeShaders() {
        if (shaderViews.isEmpty()) return
        for (i in shaderViews.indices) {
            when (val v = shaderViews[i]) {
                is BoxPart -> v.wakeShader()
                is CanvasPart -> v.wakeShader()
            }
        }
    }

    /** Monotonic counter for each [show] block, used to hand off cleared `follow` values into a `look` motion in the same block. */
    var blockId = 0
        private set

    /** True while a view moves to another parent, which looks to Android as if it lost the focus. */
    var quiet = false
        private set

    // Views of dropped nodes. Making a row from these is quicker than making new views.
    private val boxes = ArrayList<BoxPart>()
    private val words = ArrayList<TextPart>()

    private val unsettled = LinkedHashSet<View>()
    private var focus: Node? = null
    private var focusAsked = false
    private var signedIn = false

    /** To where reading goes. */
    var direction = context.resources.configuration.layoutDirection
        private set

    /** Effective display density and font scale from the engine, or the phone's own before any `scale` change. */
    var unit = context.resources.displayMetrics.density
        private set
    var fontScale = context.resources.configuration.fontScale
        private set
    private var hasEngineScale = false
    private var scaledContext: Context? = null
    private var scaledDpi = 0
    private var scaledFont = 0f
    private var scaledDark = -1
    private var scaledDir = -1

    val root = WindowPart(this)

    init {
        root.node = window
        window.view = root
    }

    fun quietly(work: () -> Unit) {
        quiet = true
        work()
        quiet = false
    }

    private var closed = false

    fun releaseTouched() {
        for (i in touched.indices.reversed()) touched[i].releaseTouch()
    }

    fun cancelTouchedInside(parent: View) {
        for (i in touched.indices.reversed()) {
            val box = touched[i]
            var step: Any? = box.parent
            while (step != null && step !== parent) step = (step as? View)?.parent
            if (step === parent) box.releaseTouch()
        }
    }

    /** Also a scroll that the engine never hears of has to be told now, or the next renderer would begin at its start. */
    fun close() {
        releaseTouched()
        if (strokePosted) {
            Choreographer.getInstance().removeFrameCallback(strokeCallback)
            strokePosted = false
        }
        for (at in pendingStrokes.indices) pendingStrokes[at].clear()
        pendingStrokes.clear()
        fun each(view: View) {
            if (view is ScrollPart) view.tell()
            if (view is PhonePart) view.gone()
            if (view is ViewGroup) for (i in 0 until view.childCount) each(view.getChildAt(i))
        }
        each(root)
        while (flights.isNotEmpty()) flights.last().cancel()
        while (slips.isNotEmpty()) slips.last().close()
        for (i in pendingFlights.indices) pendingFlights[i].release()
        pendingFlights.clear()
        keyboardMoves.close()
        events.close()
        captures?.close()
        captures = null
        movers.seen = false
        pictures.close()
        closed = true
    }

    fun show(changes: List<Change>) {
        if (closed) return
        blockId++
        // Capture departing shared boxes before PLACE/LOOK/SCROLL in this block moves their surviving ancestors.
        var preCaptured: Array<CapturedShared?>? = null
        val animate = ValueAnimator.areAnimatorsEnabled()
        for (i in changes.indices) {
            val change = changes[i]
            if (change.kind != SHARE || change.a == 1) continue
            val from = change.other?.view as? BoxPart ?: continue
            if (change.motion != null && animate) {
                val snap = captureShared(this, from) ?: continue
                val arr = preCaptured ?: arrayOfNulls<CapturedShared>(changes.size).also { preCaptured = it }
                arr[i] = snap
            } else {
                from.flight?.cancel()
            }
        }
        var captureRequests: ArrayList<Pair<Int, Node>>? = null
        for (i in changes.indices) {
            val change = changes[i]
            if (change.kind == CAPTURE) {
                val list = captureRequests ?: ArrayList<Pair<Int, Node>>(1).also { captureRequests = it }
                list += change.a to change.node!!
            } else {
                show(change, preCaptured?.get(i))
            }
        }
        for (view in unsettled) if (view is ScrollPart) view.settle() else (view as ImagePart).settle()
        unsettled.clear()
        (root.findFocus() as? InputPart)?.takeIf { it.grew }?.let {
            it.grew = false
            it.keepInSight(immediate = true)
        }
        // Record captures synchronously before any later block can change the views.
        captureRequests?.let { requests ->
            val engine = captures ?: Captures(this).also { captures = it }
            for (i in requests.indices) {
                val view = requests[i].second.view
                if (view != null) {
                    engine.record(requests[i].first, view)
                } else {
                    events.captured(requests[i].first, false, "the part left the screen before it could be captured")
                }
            }
        }
        // Another page can be here now, or this one has another size.
        for (i in slips.indices) slips[i].rest()
        wakeShaders()
        if (pendingFlights.isNotEmpty()) {
            for (i in pendingFlights.indices) pendingFlights[i].start(this)
            pendingFlights.clear()
        }
        if (signedIn) {
            // The page with the password is gone, so a password manager can ask whether to keep it.
            signedIn = false
            context.getSystemService(AutofillManager::class.java)?.commit()
        }
        if (focusAsked) {
            focusAsked = false
            giveFocus()
        }
        root.named()
    }

    private fun show(change: Change, preCaptured: CapturedShared?) {
        val node = change.node
        val view = node?.view
        when (change.kind) {
            MAKE -> node!!.view = make(node.part).also { (it as Part).node = node }
            PUT -> (change.other!!.view as Group).put(view!!, change.a)
            DROP -> {
                (view!!.parent as Group?)?.take(view)
                drop(view)
            }
            PLACE -> place(node!!, view!!, change)
            LOOK -> {
                val look = change.value as Look
                when (view) {
                    is BoxPart -> view.show(look, change.motion)
                    is SelectableTextPart -> view.showOpacity(look.numbers[Look.OPACITY], change.motion)
                    else -> (view as Leaf).showOpacity(look.numbers[Look.OPACITY], change.motion)
                }
            }
            SHOW_TEXT -> {
                val lines = change.value as Lines
                val target = swapTextView(node!!, view!!, lines.paragraph.selectable)
                if (target is SelectableTextPart) target.lines = lines else (target as TextPart).lines = lines
            }
            SHOW_COUNT -> (view as CountingPart).show(change.value as Count)
            SHOW_IMAGE -> {
                (view as ImagePart).show(change.value as Picture)
                unsettled += view
            }
            SHOW_CANVAS -> {
                @Suppress("UNCHECKED_CAST")
                (view as CanvasPart).shapes = change.value as List<Shape>
            }
            SHOW_INPUT -> (view as InputPart).show(change.value as Field)
            SELECT -> (view as InputPart).select(change.a, change.b, change.c)
            SHOW_SCROLL -> {
                (view as ScrollPart).show(
                    change.flag,
                    change.c and 2 != 0,
                    change.c and 4 != 0,
                    change.a,
                    change.b,
                )
                unsettled += view
            }
            SCROLL_TO -> {
                // The sizes that limit it may come later in the block.
                val part = view as ScrollPart
                part.goTo(change.a, change.b, change.c)
                unsettled += part
            }
            SCROLL_BY -> {
                (view as ScrollPart).goBy(change.a, change.b)
                unsettled += view
            }
            HEARS -> if (view is ScrollPart) view.heard = change.a != 0 else (view as BoxPart).hears(change.a)
            FOLLOW -> {
                @Suppress("UNCHECKED_CAST")
                val list = change.value as List<Follow>
                when (view) {
                    is BoxPart -> view.follow(list)
                    is SelectableTextPart -> view.followOpacity(list)
                    else -> (view as Leaf).followOpacity(list)
                }
            }
            REST -> if (view is ScrollPart) {
                view.rest(change.value as Rest)
                unsettled += view
            } else {
                (view as BoxPart).rest(change.value as Rest)
            }
            SAYS -> (view as Part).access.says(change.value as Says)
            COLOURS -> {
                colours.swap(change.value as IntArray)
                recolour(root)
            }
            SHADERS -> {
                @Suppress("UNCHECKED_CAST")
                val list = change.value as Array<android.graphics.Shader?>
                (shaders ?: Shaders().also { shaders = it }).swapPrograms(list)
                reshader(root)
            }
            PAINTS -> {
                @Suppress("UNCHECKED_CAST")
                val list = change.value as List<ShaderFill>
                (shaders ?: Shaders().also { shaders = it }).swapPaints(list)
                reshader(root)
            }
            SLIP -> (view as BoxPart).slip(
                change.value as Float,
                change.a,
                first = change.b and 1 != 0,
                stay = change.b and 2 != 0,
            )
            OUTLINE -> (view as BoxPart).outline(change.value as OutlineSteps?)
            EVENT -> told(change.a).go(change.value as Float)
            LIGHT -> light(change.a and 1 != 0, change.a and 2 != 0)
            TAKES_BACK -> takesBack(change.flag)
            SCALE -> (change.value as FloatArray).let { scale(it[0], it[1]) }
            ZOOM -> (change.value as FloatArray).let { (view as BoxPart).zooms(it[0], it[1]) }
            EFFECTS -> {
                @Suppress("UNCHECKED_CAST")
                (view as BoxPart).showEffects(change.value as List<BoxEffect>)
            }
            OFFERS -> {
                @Suppress("UNCHECKED_CAST")
                (view as BoxPart).offers = change.value as List<String>
            }
            TIP -> (view as BoxPart).tip = change.value as String
            CARRIES -> (view as BoxPart).carries = change.value as String
            ABOVE_FLIGHTS -> (view as BoxPart).aboveFlights = change.flag
            SHARE -> {
                val to = view as BoxPart
                val from = change.other!!.view as BoxPart
                if (change.motion != null && ValueAnimator.areAnimatorsEnabled()) {
                    val source = if (change.a == 1) from else null
                    val captured = preCaptured ?: captureShared(this, from, source != null)
                    if (captured != null) pendingFlights += PendingFlight(to, captured, change.motion, source)
                } else {
                    preCaptured?.content?.release()
                    from.flight?.cancel()
                }
            }
            MARKS -> {
                (view as ScrollPart).marks(change.value as Marks)
                unsettled += view
            }
            FOCUS -> {
                focus = node
                focusAsked = true
            }
            SHOW_PHONE -> if (view is HolderPart) view.show(change.value as PhoneData) else (view as PhonePart).show(change.value as PhoneData)
        }
    }

    /** Swaps a text node between [TextPart] and [SelectableTextPart] when `selectable` changes. */
    private fun swapTextView(node: Node, view: View, wantSelectable: Boolean): View {
        if ((view is SelectableTextPart) == wantSelectable) return view
        val replacement: View = if (wantSelectable) SelectableTextPart(this) else words.removeLastOrNull() ?: TextPart(this)
        val oldPart = view as Part
        val newPart = replacement as Part
        newPart.node = node
        oldPart.access.copyTo(newPart.access)
        replacement.alpha = view.alpha
        val parent = view.parent as Group?
        if (parent != null) {
            val index = parent.indexOfChild(view)
            parent.take(view)
            parent.put(replacement, index)
        }
        node.place?.let { replacement.fill(it.x, it.y, it.width, it.height) }
        oldPart.node = null
        oldPart.reset()
        if (view is TextPart && view !is CountingPart && words.size < SPARE) words += view
        node.view = replacement
        return replacement
    }

    private fun make(part: Int): View = when (part) {
        BOX -> boxes.removeLastOrNull() ?: BoxPart(this)
        TEXT -> words.removeLastOrNull() ?: TextPart(this)
        IMAGE -> ImagePart(this)
        CANVAS -> CanvasPart(this)
        INPUT -> InputPart(this)
        SCROLL -> ScrollPart(this)
        PHONE -> PhonePart(this)
        COUNTING -> CountingPart(this)
        else -> HolderPart(this)
    }

    fun drop(view: View) {
        val part = view as Part
        part.node?.let {
            it.place?.moving?.stop()
            it.view = null
            if (focus === it) focus = null
        }
        part.node = null
        keyboardMoves.cancel(view)
        unsettled -= view
        unregisterShaderView(view)
        if (view is Group) {
            for (i in 0 until view.childCount) drop(view.getChildAt(i))
            view.removeAllViewsInLayout()
        }
        part.reset()
        if (view is BoxPart) view.flight?.cancel()
        if (view is ScrollPart) {
            moved -= view
            scrolled -= view
            flying -= view
        }
        if (view is InputPart && view.signsIn) signedIn = true
        // Fields, pictures and scroll boxes keep too much of their own to be worth it, and there are few of them.
        if (view is BoxPart && view !is HolderPart && boxes.size < SPARE) boxes += view
        if (view is TextPart && view !is CountingPart && words.size < SPARE) words += view
    }

    private fun place(node: Node, view: View, change: Change) {
        val old = node.place
        val prev = old?.moving
        if (prev != null) {
            prev.sample(System.nanoTime() / 1_000_000L)
            prev.stop()
        }
        val place = Placing(change.a, change.b, change.c, change.d)
        node.place = place
        if (view is ScrollPart || view is ImagePart) unsettled += view
        if (change.flag) {
            if (old == null || !keyboardMoves.running || !ValueAnimator.areAnimatorsEnabled()) {
                keyboardMoves.cancel(view)
                view.shift(0f, 0f)
                view.fill(place.x, place.y, place.width, place.height)
                return
            }
            val handedShift = if (view is BoxPart) FloatArray(2).also(view::takeHandedShift) else null
            val handedX = handedShift?.get(0) ?: 0f
            val handedY = handedShift?.get(1) ?: 0f
            val running = old.moving?.takeUnless { it.done }
            val fromX = if (running != null) {
                running.now[0] + handedX
            } else {
                view.left + (if (view is BoxPart) view.shiftX else view.translationX) + handedX
            }
            val fromY = if (running != null) {
                running.now[1] + handedY
            } else {
                view.top + (if (view is BoxPart) view.shiftY else view.translationY) + handedY
            }
            val fromWidth = if (running != null) maxOf(0f, running.now[2]) else view.width.toFloat()
            val fromHeight = if (running != null) maxOf(0f, running.now[3]) else view.height.toFloat()
            keyboardMoves.add(view, place, fromX, fromY, fromWidth, fromHeight)
            return
        }
        keyboardMoves.cancel(view)
        if (old == null || change.motion == null || !ValueAnimator.areAnimatorsEnabled()) {
            view.shift(0f, 0f)
            view.fill(place.x, place.y, place.width, place.height)
            return
        }
        // The view gets its new place now and is moved back to where it was seen. Only its size needs a layout on the way.
        val handedShift = if (view is BoxPart) FloatArray(2).also(view::takeHandedShift) else null
        val hx = handedShift?.get(0) ?: 0f
        val hy = handedShift?.get(1) ?: 0f
        val from = if (prev != null && !prev.done) {
            floatArrayOf(prev.now[0] + hx, prev.now[1] + hy, maxOf(0f, prev.now[2]), maxOf(0f, prev.now[3]))
        } else {
            val fromX = view.left + (if (view is BoxPart) view.shiftX else view.translationX) + hx
            val fromY = view.top + (if (view is BoxPart) view.shiftY else view.translationY) + hy
            floatArrayOf(fromX, fromY, view.width.toFloat(), view.height.toFloat())
        }
        val speed = if (prev != null && !prev.done) {
            floatArrayOf(
                prev.vel[0],
                prev.vel[1],
                if (prev.now[2] < 0f) 0f else prev.vel[2],
                if (prev.now[3] < 0f) 0f else prev.vel[3],
            )
        } else {
            FloatArray(4)
        }
        val to = floatArrayOf(place.x.toFloat(), place.y.toFloat(), place.width.toFloat(), place.height.toFloat())
        place.moving = MotionRun(movers, change.motion, from, to, speed, PLACE_EPS) { cur, done ->
            if (done) {
                view.shift(0f, 0f)
                if (view.left != place.x || view.top != place.y || view.width != place.width || view.height != place.height) {
                    view.fill(place.x, place.y, place.width, place.height)
                    if (view is ScrollPart) view.settle()
                }
            } else {
                view.shift(cur[0] - place.x, cur[1] - place.y)
                val width = maxOf(0, Math.round(cur[2]))
                val height = maxOf(0, Math.round(cur[3]))
                if (view.left != place.x || view.top != place.y || view.width != width || view.height != height) {
                    view.fill(place.x, place.y, width, height)
                    if (view is ScrollPart) view.settle()
                }
            }
        }.start()
    }

    /** A box can be moved by its look too. */
    internal fun shiftView(view: View, x: Float, y: Float) = view.shift(x, y)

    private fun View.shift(x: Float, y: Float) {
        if (this is BoxPart) return shift(x, y)
        val moved = translationX != x || translationY != y
        translationX = x
        translationY = y
        if (moved) wakeShaders()
    }

    fun recolour(view: View) {
        (view as? Part)?.recolour()
        if (view is Group) for (i in 0 until view.childCount) recolour(view.getChildAt(i))
    }

    fun reshader(view: View) {
        when (view) {
            is BoxPart -> view.reshader()
            is CanvasPart -> view.reshader()
        }
        if (view is Group) for (i in 0 until view.childCount) reshader(view.getChildAt(i))
    }

    /** Context with effective display density and font scale for native plugin views. */
    fun phoneContext(): Context {
        val current = context.resources.configuration
        val targetDpi = (unit * 160f).roundToInt().coerceAtLeast(1)
        val dark = current.uiMode and Configuration.UI_MODE_NIGHT_MASK
        if (current.densityDpi == targetDpi && abs(current.fontScale - fontScale) < 0.001f) {
            return context
        }
        scaledContext?.let { cached ->
            if (scaledDpi == targetDpi && abs(scaledFont - fontScale) < 0.001f && scaledDark == dark && scaledDir == direction) {
                return cached
            }
        }
        val config = Configuration(current).apply {
            densityDpi = targetDpi
            fontScale = this@Screen.fontScale
        }
        val wrapped = ContextThemeWrapper(context.createConfigurationContext(config), context.theme)
        scaledContext = wrapped
        scaledDpi = targetDpi
        scaledFont = fontScale
        scaledDark = dark
        scaledDir = direction
        return wrapped
    }

    private fun scale(newUnit: Float, newFontScale: Float) {
        hasEngineScale = true
        if (unit == newUnit && fontScale == newFontScale) return
        unit = newUnit
        fontScale = newFontScale
        scaledContext = null
        fun rescale(view: View) {
            if (view is PhonePart) {
                view.rescale()
                view.content?.let(::rescale)
                return
            }
            if (view is Group) for (i in 0 until view.childCount) rescale(view.getChildAt(i))
        }
        rescale(root)
    }

    private fun giveFocus() {
        val view = focus?.view
        if (view == null) {
            root.requestFocus()
            keyboard.hideSoftInputFromWindow(root.windowToken, 0)
            return
        }
        view.requestFocus()
        if (!root.hasWindowFocus()) return
        focus = null
        // Before Android 11 or so, the keyboard doesn't know of the new focus until the next message.
        if (view is InputPart && !keyboard.showSoftInput(view, 0)) view.post { keyboard.showSoftInput(view, 0) }
    }

    /** Tells the keyboard that it begins anew with what the field holds now. */
    fun restartInput(field: View) = keyboard.restartInput(field)

    /** A plugin took out what it holds. With the field that was typed in, the keyboard goes too. */
    fun contentLeft() {
        if (root.findFocus()?.onCheckIsTextEditor() != true) keyboard.hideSoftInputFromWindow(root.windowToken, 0)
    }

    /** A keyboard can only open in a window that has the focus, which a new one gets after its first frame. */
    fun windowFocused() {
        if (focus != null) giveFocus()
    }

    private val waiting = java.util.ArrayDeque<List<Change>>()
    private val showAll = Runnable(::showWaiting)

    /** On the engine's thread. */
    @Suppress("PLATFORM_CLASS_MAPPED_TO_KOTLIN") // Only Java's own object can wait.
    fun come(changes: List<Change>) {
        synchronized(waiting) {
            waiting += changes
            (waiting as Object).notifyAll()
        }
        main.post(showAll)
    }

    private fun showWaiting() {
        while (true) show(synchronized(waiting) { waiting.poll() } ?: return)
    }

    /**
     * After the phone stood still for a moment, a fling can jump further than there are rows. The engine makes them within a few milliseconds.
     * A frame that is a little late is better than one with a hole, so this is the only place where the main thread waits for the engine.
     */
    @Suppress("PLATFORM_CLASS_MAPPED_TO_KOTLIN")
    private fun fillHole(list: ScrollPart) {
        val end = SystemClock.uptimeMillis() + PATIENCE
        while (list.hasHole()) {
            synchronized(waiting) {
                while (waiting.isEmpty()) {
                    val left = end - SystemClock.uptimeMillis()
                    if (left <= 0) return
                    (waiting as Object).wait(left)
                }
            }
            showWaiting()
        }
    }

    fun beforeFrame() {
        // On a busy phone a frame that is late goes before messages that came earlier. Without this it would show a list without the rows that
        // are there already.
        showWaiting()
        for (i in flying.indices.reversed()) if (!flying[i].fly()) flying.removeAt(i)
        for (i in scrolled.indices) scrolled[i].tell()
        for (i in scrolled.indices) fillHole(scrolled[i])
        scrolled.clear()
        for (i in glasses.indices) glasses[i].recordGlass()
    }

    var mirrored: Boolean? = null
        set(value) {
            if (field == value) return
            field = value
            windowChanged(context.resources.configuration)
            root.tell()
        }

    fun windowChanged(configuration: Configuration) {
        val now = when (mirrored) {
            null -> configuration.layoutDirection
            true -> View.LAYOUT_DIRECTION_RTL
            false -> View.LAYOUT_DIRECTION_LTR
        }
        texts.mirrored = now == View.LAYOUT_DIRECTION_RTL
        texts.larger = configuration.fontScale
        if (Build.VERSION.SDK_INT >= 31) texts.bolder = configuration.fontWeightAdjustment
        scaledContext = null
        if (!hasEngineScale) {
            unit = context.resources.displayMetrics.density
            fontScale = configuration.fontScale
        }
        if (direction == now) return
        direction = now
        // Screen readers go through the parts in this direction, and fields lean to its start.
        fun turn(view: View) {
            if (view is PhonePart) view.content?.let(::turn)
            if (view !is Group) return
            view.layoutDirection = direction
            for (i in 0 until view.childCount) turn(view.getChildAt(i))
        }
        turn(root)
        boxes.forEach(::turn)
    }

    private companion object {
        const val SPARE = 200

        /** Milliseconds. One frame of most phones. */
        const val PATIENCE = 16L

        val PLACE_EPS = floatArrayOf(0.5f, 0.5f, 0.5f, 0.5f)
    }
}

/** Where a node belongs, and what brings it there. */
internal class Placing(val x: Int, val y: Int, val width: Int, val height: Int) {
    var moving: MotionRun? = null
}

internal fun View.fill(x: Int, y: Int, width: Int, height: Int) {
    // Only Android's own views have to measure what is in them.
    if (this is InputPart || this is PhonePart || this is SelectableTextPart) {
        measure(
            View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY),
        )
    }
    layout(x, y, x + width, y + height)
}

/** Node 0. The only view that Android lays out itself. */
internal class WindowPart(screen: Screen) : BoxPart(screen), ViewTreeObserver.OnPreDrawListener {
    private var told: Window? = null
    private var insets: WindowInsets? = null

    init {
        layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        // Something has to have the focus when no field does. Otherwise Android gives it to the first one.
        isFocusable = true
        isFocusableInTouchMode = true
        defaultFocusHighlightEnabled = false
        // A screen reader must not land on this unlabeled window box instead of the first part inside it.
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
    }

    /** Android asks this when the first key comes after a finger. That key would be lost if it only led to here. */
    override fun requestFocus(direction: Int, from: Rect?): Boolean {
        if (!isInTouchMode && hasWindowFocus() && rootView.findFocus() == null) {
            val stops = ArrayList<View>()
            addFocusables(stops, FOCUS_FORWARD, FOCUSABLES_ALL)
            stops.firstOrNull()?.let { return it.requestFocus(direction, from) }
        }
        return super.requestFocus(direction, from)
    }

    override fun requestLayout() {
        parent?.requestLayout()
    }

    /** The dialog that lies over all the rest. */
    private var over: View? = null

    /** The active top page, so a screen reader moves its focus when a new screen replaces it. */
    private var page: View? = null

    /** Lets a screen reader announce a new dialog or move focus to a new page. */
    fun named() {
        val now = (childCount - 1 downTo 0).map(::getChildAt).firstOrNull { (it as Part).access.over }
        val overChanged = now !== over
        if (overChanged) {
            over = now
            (now as Part?)?.access?.announce()
        }
        val active = (childCount - 1 downTo 0).map(::getChildAt).firstOrNull {
            val access = (it as Part).access
            !access.over && !access.exiting && it.importantForAccessibility != IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        }
        val pageChanged = active !== page
        if (pageChanged) {
            val had = page != null
            page = active
            if (had && over == null && active != null && screen.spoken) {
                active.sendAccessibilityEvent(AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED)
            }
        }
        if ((overChanged || pageChanged) && screen.flights.isNotEmpty() && screen.aboveFlights.isNotEmpty()) {
            for (i in screen.aboveFlights.indices) screen.aboveFlights[i].invalidate()
            invalidate()
        }
    }

    /** What is behind a dialog can't be reached by a finger, so a screen reader doesn't find it either. */
    override fun addChildrenForAccessibility(children: ArrayList<View>) {
        super.addChildrenForAccessibility(children)
        val over = over ?: return
        val first = indexOfChild(over)
        children.removeAll { behind(it, first) }
    }

    /** Neither does the Tab key. */
    override fun addFocusables(views: ArrayList<View>, direction: Int, mode: Int) {
        super.addFocusables(views, direction, mode)
        // This one only has the focus when nothing else does. Others only keep a tap from what is behind them, or give it to a field.
        views.removeAll { it === this || Access.eats(it) || Access.holdsField(it) }
        val over = over ?: return
        val first = indexOfChild(over)
        views.removeAll { behind(it, first) }
    }

    private fun behind(part: View, first: Int): Boolean {
        var step = part
        while (step.parent !== this) step = step.parent as? View ?: return false
        return indexOfChild(step) < first
    }

    private var touchFlight: SharedFlight? = null
    private var touchDownX = 0f
    private var touchDownY = 0f
    private var touchLocalX = 0f
    private var touchLocalY = 0f

    internal fun clearTouchFlight(flight: SharedFlight) {
        if (touchFlight === flight) touchFlight = null
    }

    private val abovePath = HashSet<View>()
    private val aboveChain = ArrayList<View>()

    internal fun shouldPromoteAboveFlights(box: BoxPart): Boolean {
        if (!box.aboveFlights || box.flight != null || box.visibility != VISIBLE) return false
        var step: View = box
        while (step !== this) {
            if (step.visibility != VISIBLE) return false
            if ((step as? Part)?.access?.exiting == true) return false
            if (step !== box && step is BoxPart && step.flight != null) return false
            val next = step.parent as? View ?: return false
            step = next
        }
        val modal = over?.let(::indexOfChild) ?: -1
        if (modal >= 0 && behind(box, modal)) return false
        val top = page?.takeIf { screen.back.shared > 0 }?.let(::indexOfChild) ?: -1
        if (top >= 0 && behind(box, top)) return false
        return true
    }

    private fun drawAboveFlights(canvas: Canvas) {
        abovePath.clear()
        val list = screen.aboveFlights
        for (i in list.indices) {
            val box = list[i]
            if (!shouldPromoteAboveFlights(box)) continue
            var step: View = box
            while (step !== this) {
                if (!abovePath.add(step)) break
                step = step.parent as View
            }
        }
        if (abovePath.isEmpty()) return
        drawAboveSubtree(this, canvas)
    }

    private fun drawAboveSubtree(group: ViewGroup, canvas: Canvas) {
        for (i in 0 until group.childCount) {
            val child = group.getChildAt(i)
            if (child !in abovePath) continue
            if (child.visibility != VISIBLE) continue
            if ((child as? Part)?.access?.exiting == true) continue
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
            if (child is BoxPart && child.aboveFlights) {
                child.drawSelfForSnapshot(canvas)
                drawChildrenSnapshot(child, canvas)
            } else {
                when (child) {
                    is BoxPart -> child.clipChildrenForSnapshot(canvas)
                    is ScrollPart -> {
                        if (child.clipsCross) {
                            canvas.clipRect(0, 0, child.width, child.height)
                        } else if (child.sideways) {
                            canvas.clipRect(0, -CROSS_OVERHANG, child.width, child.height + CROSS_OVERHANG)
                        } else {
                            canvas.clipRect(-CROSS_OVERHANG, 0, child.width + CROSS_OVERHANG, child.height)
                        }
                        canvas.translate(-child.scrollX.toFloat(), -child.scrollY.toFloat())
                    }
                }
                if (child is ViewGroup) drawAboveSubtree(child, canvas)
            }
            canvas.restoreToCount(saved)
        }
    }

    private fun hitsAboveFlight(x: Float, y: Float): Boolean {
        val list = screen.aboveFlights
        for (i in list.indices) {
            val box = list[i]
            if (!shouldPromoteAboveFlights(box)) continue
            if (pointInBox(box, x, y)) return true
        }
        return false
    }

    private fun pointInBox(box: BoxPart, x: Float, y: Float): Boolean {
        aboveChain.clear()
        var step: View = box
        while (step !== this) {
            if (step.alpha <= 0.002f) return false
            aboveChain += step
            step = step.parent as? View ?: return false
        }
        var px = x
        var py = y
        for (i in aboveChain.lastIndex downTo 0) {
            val child = aboveChain[i]
            val parent = child.parent
            if (parent is ScrollPart) {
                if (px < 0f || px >= parent.width || py < 0f || py >= parent.height) return false
                px += parent.scrollX
                py += parent.scrollY
            } else if (parent is BoxPart && parent !== this) {
                val cb = parent.clipBounds
                if (cb != null && (px < cb.left || px >= cb.right || py < cb.top || py >= cb.bottom)) return false
                if (parent.cutsOff && (px < 0f || px >= parent.width || py < 0f || py >= parent.height)) return false
                if (parent.hasOutlineClip && !parent.outlineContains(px, py)) return false
            }
            px -= child.left + child.translationX
            py -= child.top + child.translationY
            val rot = child.rotation
            if (rot != 0f) {
                val rad = Math.toRadians((-rot).toDouble())
                val c = kotlin.math.cos(rad).toFloat()
                val s = kotlin.math.sin(rad).toFloat()
                val dx = px - child.pivotX
                val dy = py - child.pivotY
                px = child.pivotX + dx * c - dy * s
                py = child.pivotY + dx * s + dy * c
            }
            val sx = child.scaleX
            val sy = child.scaleY
            if (sx != 1f || sy != 1f) {
                if (abs(sx) < 1e-4f || abs(sy) < 1e-4f) return false
                px = child.pivotX + (px - child.pivotX) / sx
                py = child.pivotY + (py - child.pivotY) / sy
            }
        }
        if (px < 0f || px >= box.width || py < 0f || py >= box.height) return false
        val cb = box.clipBounds
        if (cb != null && (px < cb.left || px >= cb.right || py < cb.top || py >= cb.bottom)) return false
        if (box.hasOutlineClip && !box.outlineContains(px, py)) return false
        return true
    }

    // The overlay samples both trees, including changes that only invalidate a child's display list.
    override fun onDescendantInvalidated(child: View, target: View) {
        super.onDescendantInvalidated(child, target)
        if (screen.back.shared > 0 || (screen.flights.isNotEmpty() && screen.aboveFlights.isNotEmpty())) {
            invalidate()
        }
    }

    override fun dispatchDraw(canvas: Canvas) {
        super.dispatchDraw(canvas)
        val flights = screen.flights
        if (flights.isEmpty()) return
        for (i in flights.indices) flights[i].draw(canvas)
        if (screen.aboveFlights.isNotEmpty()) drawAboveFlights(canvas)
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        val action = event.actionMasked
        if (action == MotionEvent.ACTION_DOWN) {
            touchFlight = null
            if (screen.back.shared > 0) return true
            val flights = screen.flights
            val modal = over?.takeIf { it.isClickable }?.let(::indexOfChild) ?: -1
            if (flights.isNotEmpty() && (screen.aboveFlights.isEmpty() || !hitsAboveFlight(event.x, event.y))) {
                for (i in flights.indices.reversed()) {
                    val flight = flights[i]
                    if (modal >= 0 && behind(flight.target, modal)) continue
                    if (!flight.hit(event.x, event.y)) continue
                    val localX = if (flight.curWidth > 0f) (event.x - flight.curLeft) * flight.target.width / flight.curWidth else 0f
                    val localY = if (flight.curHeight > 0f) (event.y - flight.curTop) * flight.target.height / flight.curHeight else 0f
                    val mapped = MotionEvent.obtain(event)
                    mapped.offsetLocation(localX - event.x, localY - event.y)
                    val handled = flight.target.dispatchFlightTouch(mapped)
                    mapped.recycle()
                    if (handled) {
                        touchFlight = flight
                        touchDownX = event.x
                        touchDownY = event.y
                        touchLocalX = localX
                        touchLocalY = localY
                        return true
                    }
                }
            }
        } else {
            val active = touchFlight
            if (active != null) {
                if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) touchFlight = null
                if (active.target.node == null) return false
                val mapped = MotionEvent.obtain(event)
                mapped.offsetLocation(touchLocalX - touchDownX, touchLocalY - touchDownY)
                val handled = active.target.dispatchFlightTouch(mapped)
                mapped.recycle()
                return handled
            }
        }
        val handled = super.dispatchTouchEvent(event)
        if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) screen.releaseTouched()
        return handled || (action == MotionEvent.ACTION_DOWN && screen.touched.isNotEmpty())
    }

    override fun onMeasure(width: Int, height: Int) =
        setMeasuredDimension(MeasureSpec.getSize(width), MeasureSpec.getSize(height))

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        viewTreeObserver.addOnPreDrawListener(this)
        if (Build.VERSION.SDK_INT >= 30) From30.watchKeyboard(this, screen.keyboardMoves)
        screen.movers.seen = windowVisibility == VISIBLE
        screen.windowChanged(resources.configuration)
        requestApplyInsets()
    }

    /** Something that repeats would keep the phone awake for nobody. */
    override fun onWindowVisibilityChanged(visibility: Int) {
        super.onWindowVisibilityChanged(visibility)
        screen.movers.seen = visibility == VISIBLE
        if (visibility != VISIBLE) screen.releaseTouched()
    }

    override fun onDetachedFromWindow() {
        if (Build.VERSION.SDK_INT >= 30) From30.unwatchKeyboard(this)
        screen.keyboardMoves.finishAll()
        viewTreeObserver.removeOnPreDrawListener(this)
        super.onDetachedFromWindow()
    }

    override fun onPreDraw(): Boolean {
        if (told != null && told!!.lessMotion == ValueAnimator.areAnimatorsEnabled()) tell()
        screen.beforeFrame()
        return true
    }

    override fun onSizeChanged(width: Int, height: Int, oldWidth: Int, oldHeight: Int) {
        super.onSizeChanged(width, height, oldWidth, oldHeight)
        if (oldWidth != 0 && (width != oldWidth || height != oldHeight)) {
            screen.keyboardMoves.finishAll()
            for (i in screen.flights.indices.reversed()) screen.flights[i].cancel()
            for (i in 0 until childCount) {
                val child = getChildAt(i)
                (child as? Part)?.node?.place?.moving?.finishNow()
                (child as? BoxPart)?.finishMoving()
                (child as? Leaf)?.finishMoving()
                (child as? SelectableTextPart)?.finishMoving()
            }
        }
        tell()
    }

    override fun onApplyWindowInsets(insets: WindowInsets): WindowInsets {
        this.insets = insets
        if (Build.VERSION.SDK_INT >= 30) {
            screen.keyboardMoves.insets(From30.keyboard(insets), From30.edges(insets).bottom)
        }
        tell()
        return insets
    }

    override fun onConfigurationChanged(configuration: Configuration) {
        super.onConfigurationChanged(configuration)
        screen.windowChanged(configuration)
        tell()
    }

    override fun onWindowFocusChanged(focused: Boolean) {
        super.onWindowFocusChanged(focused)
        if (!focused) {
            screen.releaseTouched()
            return
        }
        // "Remove animations" may have changed in the settings, which nothing else tells.
        tell()
        screen.windowFocused()
    }

    fun tell() {
        val insets = insets
        if (width == 0 || height == 0 || insets == null) return
        val settings = resources.configuration
        val window = if (Build.VERSION.SDK_INT >= 30) {
            val bars = From30.edges(insets)
            window(settings, bars.left, bars.top, bars.right, bars.bottom, From30.keyboard(insets))
        } else {
            // Android's own frame around this view has taken a part out of the others.
            oldWindow(settings, rootWindowInsets ?: insets)
        }
        if (window == told) return
        told = window
        screen.events.window(window)
    }

    @Suppress("DEPRECATION")
    private fun oldWindow(settings: Configuration, insets: WindowInsets): Window {
        // Before Android 11 the keyboard is only a larger bar at the bottom.
        val bottom = insets.stableInsetBottom
        val keyboard = if (insets.systemWindowInsetBottom > bottom) insets.systemWindowInsetBottom else 0
        return window(
            settings, insets.systemWindowInsetLeft, insets.systemWindowInsetTop, insets.systemWindowInsetRight, bottom, keyboard,
        )
    }

    private fun displayShort(): Int {
        val wm = context.getSystemService(WindowManager::class.java) ?: return minOf(width, height)
        if (Build.VERSION.SDK_INT >= 30) return From30.displayShort(wm)
        val metrics = DisplayMetrics()
        @Suppress("DEPRECATION")
        wm.defaultDisplay.getRealMetrics(metrics)
        return minOf(metrics.widthPixels, metrics.heightPixels)
    }

    private fun window(settings: Configuration, left: Int, top: Int, right: Int, bottom: Int, keyboard: Int) = Window(
        width, height, resources.displayMetrics.density, settings.fontScale, left, top, right, bottom, keyboard,
        dark = settings.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES,
        lessMotion = !ValueAnimator.areAnimatorsEnabled(),
        mirrored = screen.direction == LAYOUT_DIRECTION_RTL,
        shortSide = displayShort(),
    )
}
