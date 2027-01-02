package drip.test

import android.graphics.Bitmap
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.view.InputDevice
import android.view.KeyCharacterMap
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import drip.renderer.BadBytes
import drip.renderer.Part
import drip.renderer.PhoneBox
import drip.renderer.PhoneView
import drip.renderer.Renderer
import plugin.counts_android.CountsCore
import java.nio.ByteBuffer
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.FutureTask

/** An event as text, such as `tap 7`. */
private fun read(event: ByteBuffer): String = when (val kind = event.get().toInt()) {
    1 -> "tap ${event.getInt()}".also {
        event.getFloat()
        event.getFloat()
    }
    2 -> "long ${event.getInt()}"
    3 -> "drag ${event.getInt()} ${event.get()} ${event.getFloat()} ${event.getFloat()} ${event.getFloat()} ${event.getFloat()} ${event.getFloat()} ${event.getFloat()}"
    4 -> "scrolled ${event.getInt()} ${event.getInt()} ${event.getInt()}"
    5 -> "typed ${event.getInt()} ${event.getInt()} " + ByteArray(event.getInt()).also { event.get(it) }.decodeToString()
    6 -> "submit ${event.getInt()}"
    7 -> "focus ${event.getInt()} ${event.get()}"
    8 -> "back"
    9 -> "window " + (listOf(event.getInt(), event.getInt(), event.getFloat(), event.getFloat()) + List(5) { event.getInt() } + List(3) { event.get() } + listOf(event.getInt())).joinToString(" ")
    10 -> "pictured ${event.getInt()} ${event.getInt()} ${event.getInt()}"
    11 -> "rests ${event.getInt()} ${event.getShort()}"
    12 -> "link ${event.getInt()} ${event.getShort()}"
    13 -> "offer ${event.getInt()} ${event.get()}"
    14 -> "backs ${event.get()} ${event.get()}"
    16 -> "zoomed ${event.getInt()} ${event.getFloat()}"
    15 -> "arrives ${event.getInt()}"
    17 -> "called ${event.getInt()} ${event.getLong()} ${event.getInt()}"
    18 -> "passed ${event.getInt()} ${event.getShort()} ${event.get()}"
    19 -> "slipped ${event.getInt()} ${event.get()}"
    20 -> "stands ${event.getInt()} ${event.getShort()}"
    21 -> "selected ${event.getInt()} ${event.getInt()} ${event.getInt()} ${event.getInt()}"
    22 -> "touched ${event.getInt()} ${event.get()} ${event.getFloat()} ${event.getFloat()}"
    23 -> "tapped_twice ${event.getInt()} ${event.getFloat()} ${event.getFloat()}"
    24 -> {
        val node = event.getInt()
        val size = event.getInt()
        val data = ByteArray(size).also { event.get(it) }
        "dropped $node ${data.decodeToString()}"
    }
    25 -> {
        val node = event.getInt()
        val count = event.getShort().toInt() and 0xFFFF
        val points = List(count) { "${event.getFloat()},${event.getFloat()},${event.getFloat()},${event.getInt()}" }
        "strokes $node $count ${points.joinToString(" ")}"
    }
    26 -> "captured ${event.getInt()} ${event.get()} " + ByteArray(event.getInt()).also { event.get(it) }.decodeToString()
    else -> "unknown $kind"
}.also { check(!event.hasRemaining()) { "$it has ${event.remaining()} bytes too many" } }

/** Holds other parts. Its bytes are words: `at 100 50` moves them, `pad 30` leaves room around them, and `out` and `in` take them out and back. */
class Frame(context: android.content.Context) : PhoneBox {
    override val view = android.widget.FrameLayout(context)
    lateinit var held: View

    override fun content(view: View) {
        held = view
        this.view.addView(view)
    }

    override fun data(bytes: ByteBuffer) {
        val words = ByteArray(bytes.remaining()).also { bytes.get(it) }.decodeToString().split(" ")
        when (words.getOrNull(0)) {
            "at" -> {
                val x = words.getOrNull(1)?.toFloatOrNull() ?: return
                val y = words.getOrNull(2)?.toFloatOrNull() ?: return
                held.translationX = x
                held.translationY = y
            }
            "pad" -> words.getOrNull(1)?.toIntOrNull()?.let { view.setPadding(it, it, it, it) }
            "out" -> view.removeView(held)
            "in" -> view.addView(held)
        }
    }
}

/** A renderer in an activity, with a thread in place of the engine's. With [app] it is that app in Drip, with the engine in Rust. */
class World(val runner: Runner, private val app: String?) {
    var activity = runner.open(app) as drip.demo.DemoActivity
        private set
    private val thread = HandlerThread("engine").apply { start() }
    private val engine = Handler(thread.looper)
    val events = CopyOnWriteArrayList<String>()
    val plugin = CopyOnWriteArrayList<String>()

    /** Called on the main thread for each event, as an engine might answer. */
    @Volatile
    var answer: (String) -> Unit = {}

    var renderer: Renderer = if (app != null) activity.renderer else main {
        Renderer(activity, mapOf("frame" to { context, _ -> Frame(context) }, "words" to { context, call ->
            object : PhoneView {
                override val view = android.widget.TextView(context)
                override fun data(bytes: ByteBuffer) {
                    val text = ByteArray(bytes.remaining()).also { bytes.get(it) }.decodeToString()
                    plugin += text
                    view.text = text
                    view.setOnClickListener { call(7, ByteBuffer.wrap(byteArrayOf(0, 0, 0, 0))) }
                }
            }
        })) {
            val event = read(it)
            events += event
            answer(event)
        }.also {
            activity.renderer = it
            it.open()
        }
    }

    init {
        until("the window") {
            activity.window.decorView.hasWindowFocus() &&
                if (app != null) (renderer.view as ViewGroup).childCount > 0 || !renderer.view.isAttachedToWindow else events.any { it.startsWith("window") }
        }
        if (main { renderer.view.width > renderer.view.height }) turn(false)
        // Until it has come in, a finger would miss it.
        SystemClock.sleep(400)
    }

    /** Android begins again with a new activity, as after a change of the phone's settings. */
    fun recreate(between: () -> Unit = {}) {
        val monitor = runner.addMonitor(drip.demo.DemoActivity::class.java.name, null, false)
        main { activity.recreate() }
        between()
        activity = monitor.waitForActivityWithTimeout(20_000) as? drip.demo.DemoActivity ?: throw Wrong("no new activity")
        runner.removeMonitor(monitor)
        renderer = main { activity.renderer }
        until("the new window") { renderer.view.hasWindowFocus() && (renderer.view as ViewGroup).childCount > 0 }
        settle()
    }

    /** Closes the app and opens it again, in the same process. */
    fun restart(nextApp: String? = app, between: () -> Unit = {}) {
        val old = activity
        main { old.finish() }
        check(old.over.await(20, java.util.concurrent.TimeUnit.SECONDS)) { "the engine didn't end" }
        until("the end of the activity") { old.isDestroyed }
        between()
        activity = runner.open(nextApp) as drip.demo.DemoActivity
        renderer = main { activity.renderer }
        until("the window") { activity.window.decorView.hasWindowFocus() }
        SystemClock.sleep(400)
    }

    /** Closes the app, then opens the next activity from outside, as a share does when the app was closed. */
    fun restartBy(open: () -> Unit) {
        val old = activity
        main { old.finish() }
        check(old.over.await(20, java.util.concurrent.TimeUnit.SECONDS)) { "the engine didn't end" }
        until("the end of the activity") { old.isDestroyed }
        open()
        until("the new window", 30) {
            val now = drip.demo.DemoActivity.opened
            now != null && now !== old && !now.isDestroyed &&
                runCatching { now.renderer.view.hasWindowFocus() && (now.renderer.view as ViewGroup).childCount > 0 }.getOrDefault(false)
        }
        activity = drip.demo.DemoActivity.opened!!
        renderer = main { activity.renderer }
        until("the window") { activity.window.decorView.hasWindowFocus() }
        SystemClock.sleep(400)
    }

    fun <T> main(work: () -> T): T {
        val task = FutureTask(work)
        runner.runOnMainSync(task)
        return result(task)
    }

    fun <T> onEngine(work: () -> T): T {
        val task = FutureTask(work)
        engine.post(task)
        return result(task)
    }

    /** What went wrong on the other thread, with its own message. */
    private fun <T> result(task: FutureTask<T>): T = try {
        task.get()
    } catch (error: java.util.concurrent.ExecutionException) {
        throw error.cause!!
    }

    /** Shows a block and waits until it is drawn. */
    fun show(write: Writer.() -> Unit) {
        val block = Writer.block().apply(write).take()
        onEngine { renderer.present(block) }
        settle()
    }

    fun settle() {
        val end = SystemClock.uptimeMillis() + 2000
        while (main { renderer.screen.keyboardMoves.running } && SystemClock.uptimeMillis() < end) {
            SystemClock.sleep(16)
        }
        main {}
        runner.waitForIdleSync()
        SystemClock.sleep(50)
    }

    /** The mistake in a block, or null when there is none. */
    fun mistake(block: ByteBuffer): BadBytes? = onEngine {
        try {
            renderer.present(block)
            null
        } catch (bad: BadBytes) {
            bad
        }
    }

    /** Width, height, baseline and lines (or `[word, 0, 0, 0]` for width -2). */
    fun measure(vararg questions: Pair<Int, Words>): List<List<Int>> = onEngine {
        val block = Writer.questions(questions.size)
        for ((width, words) in questions) block.question(width, words)
        val answer = renderer.measure(block.take())
        same(questions.size * 16, answer.remaining(), "bytes of the answer")
        questions.map { List(4) { answer.getInt() } }
    }

    /** Waits until it is so. It says nothing about how fast the app is: on a busy emulator Android itself can need 9 seconds. */
    fun until(what: String, seconds: Int = 20, good: () -> Boolean) {
        val end = SystemClock.uptimeMillis() + seconds * 1000
        while (!main(good)) {
            check(SystemClock.uptimeMillis() < end) { "waited too long for $what. Events: $events" }
            SystemClock.sleep(16)
        }
    }

    fun heard(event: String) = until(event) { event in events }

    fun find(node: Int): View? = find(renderer.view, node)
    private fun find(view: View, node: Int): View? {
        if ((view as? Part)?.node?.id == node) return view
        if (view is ViewGroup) for (i in 0 until view.childCount) find(view.getChildAt(i), node)?.let { return it }
        return null
    }

    fun view(node: Int): View = main { find(node) } ?: throw Wrong("node $node isn't on the screen")

    /** Left, top, width and height, where it is seen. */
    fun seen(node: Int): List<Int> = main {
        val view = find(node)!!
        val at = IntArray(2).also { view.getLocationInWindow(it) }
        listOf(at[0], at[1], view.width, view.height)
    }

    fun childrenOf(node: Int): List<Int> = main {
        val group = find(node) as ViewGroup
        List(group.childCount) { (group.getChildAt(it) as Part).node!!.id }
    }

    // Fingers. The places are pixels of the window, which fills the phone.

    private var pressed = 0L
    private var now = 0L

    /** Waits for the app only at the start and the end. A finger doesn't wait for it on the way either. */
    private fun touch(action: Int, x: Float, y: Float) {
        // The events say that they come evenly. The emulator is often too slow for that, and a finger that waits 40 ms
        // has no speed for Android.
        if (action == MotionEvent.ACTION_DOWN) {
            now = SystemClock.uptimeMillis()
            pressed = now
        } else {
            now += 10
        }
        val event = MotionEvent.obtain(pressed, now, action, x, y, 0)
        event.source = InputDevice.SOURCE_TOUCHSCREEN
        runner.uiAutomation.injectInputEvent(event, action != MotionEvent.ACTION_MOVE)
        event.recycle()
    }

    fun down(x: Int, y: Int) = touch(MotionEvent.ACTION_DOWN, x.toFloat(), y.toFloat())
    fun up(x: Int, y: Int) = touch(MotionEvent.ACTION_UP, x.toFloat(), y.toFloat())
    /** It rests at the end, unless something should fly on. Android guesses a little ahead of a finger that moves. */
    fun move(fromX: Int, fromY: Int, toX: Int, toY: Int, steps: Int = 10, rest: Boolean = true) {
        val count = if (rest) maxOf(steps, 20) else steps
        for (i in 1..count) {
            SystemClock.sleep(10)
            val t = i / count.toFloat()
            // Ease out when coming to rest so Android's 5 ms input resampler doesn't overshoot past the end and snap back.
            val p = if (rest) 1f - (1f - t) * (1f - t) else t
            touch(MotionEvent.ACTION_MOVE, fromX + (toX - fromX) * p, fromY + (toY - fromY) * p)
        }
        // Android keeps its guess for a finger that doesn't move at all, and no real one is that still.
        if (rest) for (i in 1..20) {
            SystemClock.sleep(10)
            val wiggle = (i % 2) * 0.2f
            touch(MotionEvent.ACTION_MOVE, toX + wiggle, toY + wiggle)
        }
    }

    fun drag(fromX: Int, fromY: Int, toX: Int, toY: Int) {
        down(fromX, fromY)
        move(fromX, fromY, toX, toY)
        up(toX, toY)
        settle()
    }

    fun tap(x: Int, y: Int) {
        down(x, y)
        SystemClock.sleep(30)
        up(x, y)
        settle()
    }

    /** Two fingers that begin so far from each other, and end at another distance, with [x] and [y] between them. */
    fun pinch(x: Int, y: Int, from: Int, to: Int) {
        val began = SystemClock.uptimeMillis()
        fun event(action: Int, apart: Float, count: Int, at: Long) {
            val fingers = Array(count) { i ->
                MotionEvent.PointerProperties().also {
                    it.id = i
                    it.toolType = MotionEvent.TOOL_TYPE_FINGER
                }
            }
            val places = Array(count) { i ->
                MotionEvent.PointerCoords().also {
                    it.x = x + if (i == 0) -apart / 2 else apart / 2
                    it.y = y.toFloat()
                    it.pressure = 1f
                    it.size = 1f
                }
            }
            val event = MotionEvent.obtain(began, at, action, count, fingers, places, 0, 0, 1f, 1f, 0, 0, InputDevice.SOURCE_TOUCHSCREEN, 0)
            check(runner.uiAutomation.injectInputEvent(event, action != MotionEvent.ACTION_MOVE)) { "Android refuses two fingers" }
            event.recycle()
        }
        val second = 1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT
        event(MotionEvent.ACTION_DOWN, from.toFloat(), 1, began)
        event(MotionEvent.ACTION_POINTER_DOWN or second, from.toFloat(), 2, began + 10)
        for (i in 1..20) {
            SystemClock.sleep(10)
            event(MotionEvent.ACTION_MOVE, from + (to - from) * i / 20f, 2, began + 10 + i * 10)
        }
        event(MotionEvent.ACTION_POINTER_UP or second, to.toFloat(), 2, began + 220)
        event(MotionEvent.ACTION_UP, to.toFloat(), 1, began + 230)
        settle()
    }

    /** Turns the wheel of a mouse. */
    fun wheel(x: Int, y: Int, down: Float = 0f, sideways: Float = 0f) {
        val time = SystemClock.uptimeMillis()
        val mouse = MotionEvent.PointerProperties().also {
            it.id = 0
            it.toolType = MotionEvent.TOOL_TYPE_MOUSE
        }
        val at = MotionEvent.PointerCoords().also {
            it.x = x.toFloat()
            it.y = y.toFloat()
            it.setAxisValue(MotionEvent.AXIS_VSCROLL, -down)
            it.setAxisValue(MotionEvent.AXIS_HSCROLL, sideways)
        }
        val event = MotionEvent.obtain(
            time, time, MotionEvent.ACTION_SCROLL, 1, arrayOf(mouse), arrayOf(at), 0, 0, 1f, 1f, 0, 0, InputDevice.SOURCE_MOUSE, 0,
        )
        check(runner.uiAutomation.injectInputEvent(event, true)) { "Android refuses the wheel" }
        event.recycle()
        settle()
    }

    val finishing get() = activity.isFinishing

    /** Whether the phone's keyboard is open. Call on the main thread. */
    fun keyboardOpen(): Boolean {
        val insets = renderer.view.rootWindowInsets ?: return false
        return if (android.os.Build.VERSION.SDK_INT >= 30) insets.isVisible(android.view.WindowInsets.Type.ime())
        else @Suppress("DEPRECATION") (insets.systemWindowInsetBottom > insets.stableInsetBottom)
    }

    /** Turns the phone on its side, or back, and waits until the window has that shape. */
    fun turn(side: Boolean) {
        val wanted = if (side) android.app.UiAutomation.ROTATION_FREEZE_90 else android.app.UiAutomation.ROTATION_FREEZE_0
        var asked = SystemClock.uptimeMillis()
        runner.uiAutomation.setRotation(wanted)
        until(if (side) "the wide window" else "the upright window") {
            val matches = side == (renderer.view.width > renderer.view.height)
            if (!matches && SystemClock.uptimeMillis() - asked >= 1000) {
                asked = SystemClock.uptimeMillis()
                runner.uiAutomation.setRotation(wanted)
            }
            matches
        }
        // WindowManager keeps the display frozen briefly during rotation and drops touches until unfrozen.
        runner.uiAutomation.waitForIdle(500, 5000)
        SystemClock.sleep(400)
    }

    /**
     * Types as fast as nobody does. The keys go to the window behind the keyboard, as the letters of a finger come out of
     * it. Android's own way asks the keyboard about each key, and one that has only just come up can take the first and
     * hand it back after the second: then "the" is "hte", in any `EditText`.
     */
    fun type(text: String) {
        for (event in KeyCharacterMap.load(KeyCharacterMap.VIRTUAL_KEYBOARD).getEvents(text.toCharArray())) {
            main { activity.window.decorView.dispatchKeyEvent(KeyEvent.changeTimeRepeat(event, SystemClock.uptimeMillis(), 0)) }
            if (event.action == KeyEvent.ACTION_UP) SystemClock.sleep(16)
        }
    }

    /** Types on a real keyboard. The phone then knows that nobody uses a finger. */
    fun keys(text: String) = runner.sendStringSync(text)

    /** A key of the phone or of a real keyboard. */
    fun key(code: Int) = runner.sendKeyDownUpSync(code)

    /** What a command of `adb shell` says. */
    fun shell(command: String): String =
        android.os.ParcelFileDescriptor.AutoCloseInputStream(runner.uiAutomation.executeShellCommand(command)).use { it.readBytes().decodeToString().trim() }

    /** Types with the [Keyboard] that composes, and gives the phone its own back at the end. */
    fun composing(work: () -> Unit) {
        val own = shell("settings get secure default_input_method")
        shell("ime enable drip.test/.Keyboard")
        shell("ime set drip.test/.Keyboard")
        try {
            // Android needs a moment to start it, and drops what is said to it before.
            val first = main { android.widget.EditText(activity).also { activity.addContentView(it, ViewGroup.LayoutParams(100, 100)) } }
            main { first.requestFocus() }
            for (i in 1..200) if (main { first.length() } == 0) {
                press(first, "word", "a")
                SystemClock.sleep(50)
            }
            check(main { first.length() } > 0) { "the keyboard that composes doesn't come" }
            main { (first.parent as ViewGroup).removeView(first) }
            work()
        } finally {
            shell("ime set $own")
            shell("ime disable drip.test/.Keyboard")
        }
    }

    /** Tells the [Keyboard] to do something in [field]: `letter`, `word`, `type`, `finish`, `delete`, `Listen`, `Deaf` or `Slow`. */
    fun press(field: View, what: String, text: String = "") = main {
        activity.getSystemService(android.view.inputmethod.InputMethodManager::class.java)
            .sendAppPrivateCommand(field, what, android.os.Bundle().apply { putString("text", text) })
    }

    // What is seen and spoken

    /** What the app has drawn, without the bars and the keyboard above it. */
    fun pixels(): Bitmap {
        settle()
        val bitmap = main { Bitmap.createBitmap(renderer.view.width, renderer.view.height, Bitmap.Config.ARGB_8888) }
        val result = java.util.concurrent.SynchronousQueue<Int>()
        android.view.PixelCopy.request(activity.window, bitmap, { result.put(it) }, engine)
        same(android.view.PixelCopy.SUCCESS, result.take(), "the copy of the window")
        return bitmap
    }
    fun pixel(x: Int, y: Int): Int = pixels().getPixel(x, y)

    /** Everything a screen reader finds in the window, from top to bottom. */
    fun spoken(): List<AccessibilityNodeInfo> {
        // A test sees every view unless it asks for what a screen reader gets.
        runner.uiAutomation.serviceInfo = runner.uiAutomation.serviceInfo.apply {
            flags = flags and android.accessibilityservice.AccessibilityServiceInfo.FLAG_INCLUDE_NOT_IMPORTANT_VIEWS.inv()
        }
        runner.uiAutomation.waitForIdle(200, 5000)
        // Android has none for a moment after the flags were set.
        val end = SystemClock.uptimeMillis() + 5000
        var root = runner.uiAutomation.rootInActiveWindow
        while (root == null) {
            check(SystemClock.uptimeMillis() < end) { "no window for screen readers" }
            SystemClock.sleep(50)
            root = runner.uiAutomation.rootInActiveWindow
        }
        val found = ArrayList<AccessibilityNodeInfo>()
        fun add(node: AccessibilityNodeInfo) {
            found += node
            for (i in 0 until node.childCount) node.getChild(i)?.let(::add)
        }
        add(root)
        return found
    }

    fun close() {
        main { activity.finish() }
        runner.waitForIdleSync()
        thread.quitSafely()
        // The next test removes its files.
        // On a busy machine Android takes its time with that. An engine that hangs is still one after half a minute.
        if (app != null) {
            check(activity.over.await(30, java.util.concurrent.TimeUnit.SECONDS)) { "the engine didn't end" }
            // The last onWell can still write a previous test's crashes back after the next test deletes them.
            val done = java.util.concurrent.CountDownLatch(1)
            activity.engine.plugins!!.app.dispatch {
                if (it is CountsCore) {
                    it.drain()
                    done.countDown()
                }
            }
            check(done.await(10, java.util.concurrent.TimeUnit.SECONDS)) { "counts didn't finish" }
        }
    }
}
