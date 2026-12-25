package drip.trial

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.pm.ActivityInfo
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.view.Choreographer
import android.view.FrameMetrics
import android.view.Gravity
import android.view.MotionEvent
import android.view.Window
import android.view.WindowManager
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import drip.app.Plugins
import drip.engine.Engine
import drip.engine.Phone
import drip.engine.phones
import drip.plugin.App
import drip.plugin.Kinds
import drip.plugin.Slots
import drip.renderer.Renderer
import java.io.File
import java.nio.ByteBuffer
import java.text.DateFormat
import java.util.Collections
import java.util.Date
import java.util.Locale
import java.util.concurrent.CountDownLatch
import java.util.concurrent.FutureTask
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong
import kotlin.concurrent.thread

/** How often each example opens after the first time, and how often a finger throws the list. */
private const val OPENS = 5
private const val FLINGS = 8

/** Rounds of `speed.drip` that only warm up. */
private const val WARM = 2

private class Part(val title: String, val about: String?, val rows: List<List<String>>)

private fun middle(all: List<Double>) = all.sorted()[all.size / 2]
private fun ms(time: Double) = when {
    time < 1 -> "%.0f µs".format(Locale.ROOT, time * 1000)
    time < 100 -> "%.1f ms".format(Locale.ROOT, time)
    else -> "%.0f ms".format(Locale.ROOT, time)
}
private fun handler(looper: Looper) = if (Build.VERSION.SDK_INT >= 28) Handler.createAsync(looper) else Handler(looper)

/**
 * Measures scripts, opening and scrolling on this phone, and shows all of it on one page. Nothing is sent or kept. The examples run in this
 * activity, one after the other and in folders of their own, so nobody's data is touched. Whoever leaves stops it.
 */
class SpeedTest : Activity() {
    // The same sort as the renderer's own, so that messages of the two stay in order.
    private val main = handler(Looper.getMainLooper())
    private val folder by lazy { File(cacheDir, "speed") }
    private lateinit var worker: Thread

    /** Only on the main thread. */
    private var gone = false
    private var result: List<Part>? = null
    private var line: TextView? = null
    private var doing = ""

    override fun onCreate(state: Bundle?) {
        requestWindowFeature(Window.FEATURE_NO_TITLE)
        super.onCreate(state)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        // Turning the phone would count as slow frames.
        requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_LOCKED
        // Goes before the back of the example that is open.
        if (Build.VERSION.SDK_INT >= 33) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_OVERLAY, OnBackInvokedCallback(::finish))
        }
        cover()
        worker = thread(name = "speed test") {
            try {
                val all = test()
                onMain { result = all; show(all) }
            } catch (stopped: InterruptedException) {
                // The user has left.
            } finally {
                folder.deleteRecursively()
            }
        }
    }

    override fun onPause() {
        super.onPause()
        // Something else is in front, so what comes now would be wrong. Android can tell of `onStop` seconds later.
        if (result == null) finish()
    }

    override fun onDestroy() {
        gone = true
        worker.interrupt()
        super.onDestroy()
    }

    override fun onConfigurationChanged(new: Configuration) {
        super.onConfigurationChanged(new)
        result?.let(::show)
    }

    /** What is still to come on the main thread when the user leaves doesn't happen. */
    private fun <T> onMain(run: () -> T): T {
        val task = FutureTask { if (gone) throw InterruptedException() else run() }
        main.post(task)
        try {
            return task.get()
        } catch (failed: java.util.concurrent.ExecutionException) {
            throw failed.cause ?: failed
        }
    }

    private fun says(what: String) = onMain { doing = what; line?.text = what }

    /** Lies over the example with the line that says how far it is, and takes the touches of a real finger. */
    private fun cover() {
        val look = Look(this)
        line = TextView(this).apply {
            text = doing
            textSize = 14f
            gravity = Gravity.CENTER
            setTextColor(look.page)
            setBackgroundColor(look.ink)
            setPadding(look.dp(12), look.dp(10), look.dp(12), look.dp(10))
        }
        val all = FrameLayout(this).apply {
            fitsSystemWindows = true
            isClickable = true
            addView(line, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM))
        }
        addContentView(all, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT))
    }

    /** One start of an app, until it's closed. */
    private inner class Run(app: String, plugins: (App) -> drip.plugin.Plugins = ::Plugins) : Phone {
        private val began = System.nanoTime()
        private val opened = CountDownLatch(1)
        private val over = CountDownLatch(1)
        private var came = false

        /** In milliseconds, from before the engine is made until the first frame went to the screen. */
        @Volatile private var time = 0.0
        @Volatile var wrong: String? = null
        private val engine: Engine
        val renderer: Renderer

        init {
            val own = plugins(App(applicationContext).also { it.activity = this@SpeedTest })
            val folders = listOf("files", "device", "cache").map { File(folder, "$app/$it").apply { mkdirs() } }
            engine = Engine(folders[0], folders[1], folders[2], own)
            renderer = Renderer(this@SpeedTest, own.phones()) { event -> engine.deliver(event) }
            engine.start(assets.open(app).use { it.readBytes() }, this)
            renderer.open()
            cover()
            engine.active()
        }

        /** Null when nothing came. */
        fun opens(): Double? {
            if (!opened.await(10, TimeUnit.SECONDS)) wrong = wrong ?: "no frame after 10 s"
            return time.takeIf { it > 0 }
        }

        /** On the main thread, unless the user has left. Then nobody else uses the renderer. */
        fun close() {
            main.post { renderer.close() }
            engine.close()
            over.await(5, TimeUnit.SECONDS)
        }

        private fun drawn() {
            time = (System.nanoTime() - began) / 1e6
            opened.countDown()
        }

        override fun present(changes: ByteBuffer) {
            renderer.present(changes)
            if (came) return
            came = true
            // The views are there now, and are drawn in the next frame.
            main.post {
                renderer.view.invalidate()
                if (Build.VERSION.SDK_INT >= 29) renderer.view.viewTreeObserver.registerFrameCommitCallback(::drawn)
                else Choreographer.getInstance().postFrameCallback { main.post(::drawn) }
            }
        }

        override fun measure(questions: ByteBuffer) = renderer.measure(questions)
        override fun trouble(what: String) { wrong = wrong ?: what }
        override fun ended() = over.countDown()
        override fun failed(why: Throwable) {
            wrong = "$why"
            opened.countDown()
            over.countDown()
        }
    }

    private fun <T> with(app: String, plugins: (App) -> drip.plugin.Plugins = ::Plugins, use: (Run) -> T): T {
        val run = onMain { Run(app, plugins) }
        try {
            return use(run)
        } finally {
            // An interrupt has been heard by now, so this can wait for the end of the engine.
            run.close()
        }
    }

    private val troubles = ArrayList<List<String>>()

    private fun test(): List<Part> {
        folder.deleteRecursively()
        val before = state()
        val scripts = Part("Scripts · median of 7 runs", "Timed on the engine's thread, after $WARM runs to warm up.", scripts())
        val opening = Part("Opening · first time, then the median of $OPENS", "From making the engine to the first frame. Android's own start isn't in it.", examples.mapIndexed { at, it -> opening(at, it) })
        val scrolling = Part("Scrolling 10,000 rows · $FLINGS flings", "A frame is late when it took longer than Android gave it.", scrolling())
        val after = state()
        return listOfNotNull(
            Part("Drip speed test", null, phone() + listOf(listOf(if (before == after) before else "Before: $before. After: $after"))),
            scripts,
            opening,
            scrolling,
            Part("Didn't work", null, troubles).takeIf { troubles.isNotEmpty() },
        )
    }

    /** Hears how long each `span` of `speed.drip` took, on the engine's thread. */
    private class Spans(app: App, private val base: Plugins, val took: MutableList<Pair<String, Long>>, val heard: (String) -> Unit, val done: () -> Unit) :
        drip.plugin.Plugins(app) {
        override val made = base.made
        override val views = base.views
        override fun asked(call: Long, effect: String, inputs: Slots): Boolean {
            when (effect) {
                "Log.took" -> {
                    val name = inputs.get(Kinds.text)
                    took += name to inputs.get(Kinds.int)
                    heard(name.substringAfter(' '))
                }
                "Log.said" -> done()
                else -> return base.asked(call, effect, inputs)
            }
            return true
        }
    }

    private fun scripts(): List<List<String>> {
        val took = Collections.synchronizedList(ArrayList<Pair<String, Long>>())
        val done = CountDownLatch(1)
        val heard = { name: String -> main.post { line?.text = "1 of 3 · $name" }; Unit }
        says("1 of 3 · Scripts")
        with("speed", { app -> Spans(app, Plugins(app), took, heard, done::countDown) }) { run ->
            if (!done.await(60, TimeUnit.SECONDS)) troubles += listOf("Scripts", run.wrong ?: "not done after 60 s")
        }
        return took.groupBy({ it.first }, { it.second }).map { (name, times) ->
            val count = name.substringBefore(' ').toInt()
            // It comes in whole milliseconds, cut off.
            listOf(name.substringAfter(' '), ms(middle(times.drop(minOf(WARM, times.size - 1)).map { (it + 0.5) / count })))
        }
    }

    private fun opening(at: Int, one: Example): List<String> {
        says("2 of 3 · Opening ${one.title} (${at + 1} of ${examples.size})")
        val times = List(1 + OPENS) {
            with(one.app) { run ->
                val time = run.opens()
                run.wrong?.let { why -> troubles += listOf(one.title, why) }
                time
            }
        }
        val later = times.drop(1).filterNotNull()
        return listOf(one.title, times[0]?.let(::ms) ?: "–", if (later.isEmpty()) "–" else ms(middle(later)))
    }

    private fun scrolling(): List<List<String>> {
        says("3 of 3 · Scrolling")
        val hears = HandlerThread("frames").apply { start() }
        // How long each frame took, and how long it could take, in nanoseconds.
        val frames = Collections.synchronizedList(ArrayList<Pair<Long, Long>>())
        var rate = 0f
        val last = AtomicLong()
        var lost = 0
        val listener = Window.OnFrameMetricsAvailableListener { _, all, dropped ->
            last.set(SystemClock.uptimeMillis())
            lost += dropped
            @Suppress("DEPRECATION")
            val now = windowManager.defaultDisplay.refreshRate
            rate = maxOf(rate, now)
            val most = if (Build.VERSION.SDK_INT >= 31) all.getMetric(FrameMetrics.DEADLINE) else (1e9 / now).toLong()
            frames += all.getMetric(FrameMetrics.TOTAL_DURATION) to most
        }
        try {
            with("demo") { run ->
                run.opens()
                Thread.sleep(500)
                onMain { window.addOnFrameMetricsAvailableListener(listener, handler(hears.looper)) }
                for (at in 1..FLINGS) {
                    fling(run)
                    val began = SystemClock.uptimeMillis()
                    // Until it rests. The next finger stops one that still goes.
                    do Thread.sleep(50) while (SystemClock.uptimeMillis().let { it - began < 1500 && it - maxOf(last.get(), began) < 300 })
                }
                onMain { window.removeOnFrameMetricsAvailableListener(listener) }
            }
        } finally {
            hears.quitSafely()
        }
        if (frames.isEmpty()) return listOf(listOf("Android told of no frame", "–"))
        val late = frames.count { it.first > it.second }
        return listOf(
            listOf("Frames, at ${"%.0f".format(Locale.ROOT, rate)} Hz", "${frames.size}"),
            listOf("Late ones", "$late, ${"%.1f".format(Locale.ROOT, late * 100.0 / frames.size)}%"),
            listOf("Median · the longest", "${ms(middle(frames.map { it.first / 1e6 }))} · ${ms(frames.maxOf { it.first } / 1e6)}"),
        ) + if (lost > 0) listOf(listOf("Frames that nobody measured", "$lost")) else emptyList()
    }

    /** A finger that goes up almost half of the page in less than a tenth of a second. */
    private fun fling(run: Run) {
        val began = SystemClock.uptimeMillis()
        fun touch(action: Int, part: Float) = onMain {
            val view = run.renderer.view
            val touch = MotionEvent.obtain(began, SystemClock.uptimeMillis(), action, view.width / 2f, view.height * part, 0)
            view.dispatchTouchEvent(touch)
            touch.recycle()
        }
        touch(MotionEvent.ACTION_DOWN, 0.8f)
        for (step in 1..10) {
            Thread.sleep(8)
            touch(MotionEvent.ACTION_MOVE, 0.8f - step * 0.045f)
        }
        touch(MotionEvent.ACTION_UP, 0.35f)
    }

    private fun phone(): List<List<String>> {
        val chip = if (Build.VERSION.SDK_INT >= 31) "${Build.SOC_MANUFACTURER} ${Build.SOC_MODEL}" else Build.HARDWARE
        @Suppress("DEPRECATION")
        val fastest = windowManager.defaultDisplay.supportedModes.maxOf { it.refreshRate }
        val version = packageManager.getPackageInfo(packageName, 0).versionName
        val now = DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT, Locale.UK).format(Date())
        return listOf(
            listOf("${Build.MANUFACTURER} ${Build.MODEL} · Android ${Build.VERSION.RELEASE}"),
            listOf("$chip · ${Runtime.getRuntime().availableProcessors()} cores · up to ${"%.0f".format(Locale.ROOT, fastest)} Hz"),
            listOf("App version $version · $now"),
        )
    }

    /** What makes a phone slower than it is. */
    private fun state(): String {
        val power = getSystemService(Context.POWER_SERVICE) as PowerManager
        val saver = "Battery saver ${if (power.isPowerSaveMode) "ON" else "off"}"
        if (Build.VERSION.SDK_INT < 29) return saver
        val names = listOf("not hot", "a little hot", "hot, slowed down", "very hot, slowed down", "too hot", "too hot", "too hot")
        return "$saver · ${names.getOrElse(power.currentThermalStatus) { "heat unknown" }}"
    }

    private fun show(all: List<Part>) {
        val look = Look(this)
        line = null
        window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        val page = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(look.dp(16), look.dp(8), look.dp(16), look.dp(8))
        }
        fun words(what: String, size: Float, colour: Int, bold: Boolean = false) = TextView(this).apply {
            text = what
            textSize = size
            setTextColor(colour)
            if (bold) setTypeface(null, Typeface.BOLD)
        }
        for ((at, part) in all.withIndex()) {
            page.addView(words(part.title, if (at == 0) 18f else 13f, look.ink, true).apply { setPadding(0, if (at == 0) 0 else look.dp(8), 0, look.dp(2)) })
            part.about?.let { page.addView(words(it, 11f, look.muted)) }
            for (row in part.rows) {
                val cells = LinearLayout(this)
                cells.addView(words(row[0], 13f, look.muted), LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
                for (value in row.drop(1)) {
                    cells.addView(words(value, 13f, look.ink).apply { gravity = Gravity.END; minWidth = look.dp(76) })
                }
                page.addView(cells)
            }
        }
        page.addView(Button(this).apply {
            text = "Copy"
            isAllCaps = false
            setTextColor(look.ink)
            stateListAnimator = null
            background = RippleDrawable(ColorStateList.valueOf(look.muted), GradientDrawable().apply { setColor(look.card); cornerRadius = look.dp(12).toFloat() }, null)
            setOnClickListener {
                val lines = all.joinToString("\n\n") { part -> (listOfNotNull(part.title, part.about) + part.rows.map { it.joinToString("  ") }).joinToString("\n") }
                (getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText("Drip speed test", lines))
                text = "Copied"
            }
        }, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, look.dp(48)).apply { topMargin = look.dp(12) })
        setContentView(ScrollView(this).apply {
            setBackgroundColor(look.page)
            fitsSystemWindows = true
            addView(page)
        })
        bars(look)
    }
}
