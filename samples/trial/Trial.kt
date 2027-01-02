package drip.trial

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.util.Log
import android.view.Gravity
import android.view.View
import android.view.Window
import android.view.WindowInsetsController
import android.view.WindowManager
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import drip.app.Plugins
import drip.engine.Engine
import drip.engine.Phone
import drip.engine.phones
import drip.plugin.App
import drip.plugin.Kinds
import drip.plugin.Slots
import drip.renderer.FailedPage
import drip.renderer.Renderer
import java.io.File
import java.nio.ByteBuffer
import plugin.http.PageKind
import plugin.http.PrivatePageKind
import plugin.http.Send
import plugin.http_android.HttpAnswer
import plugin.stand_in.Vtop

internal class Example(val app: String, val title: String, val about: String, val color: Int)

internal val examples = listOf(
    Example("expenses", "Expenses", "Monthly spending, categories, bar chart, and saved dates.", 0xFF2563EB.toInt()),
    Example("news", "News", "Hacker News front page over HTTPS with offline copy and search.", 0xFF1D4ED8.toInt()),
    Example("habits", "Habits", "Daily check-ins, local reminders, streaks, and dark theme.", 0xFF16A34A.toInt()),
    Example("timer", "Timer", "Round interval timer that stays on schedule while away.", 0xFFEA580C.toInt()),
    Example("shop", "Shop", "Roastery catalog, product detail, basket, and checkout form.", 0xFF9A3412.toInt()),
    Example("kit", "The kit", "Every part once: buttons, switches, sliders, menus, dialogs and sheets.", 0xFF6366F1.toInt()),
    Example("demo", "10,000 rows", "Scroll fast, tap rows, and type a name.", 0xFF0891B2.toInt()),
    Example("attendance", "Attendance", "Made-up courses. Tap one to open it, then go back.", 0xFF7C3AED.toInt()),
    Example("signin", "Sign in", "Not the real VTOP: type any name and password. Code: 123456.", 0xFF475569.toInt()),
)

/** Opens the examples, runs scripts and scrolls, and says how long this phone takes for it. */
private val speed = Example("speed", "Speed test", "How fast Drip is on this phone. Takes about half a minute, and sends nothing.", 0xFFBE185D.toInt())

/** Lists the examples, and what stopped the last one. Normal Android views, not Drip. */
class Start : Activity() {
    override fun onCreate(state: Bundle?) {
        requestWindowFeature(Window.FEATURE_NO_TITLE)
        super.onCreate(state)
        val crash = File(filesDir, "crash.txt")
        val old = Thread.getDefaultUncaughtExceptionHandler()
        if (old !is Keeper) Thread.setDefaultUncaughtExceptionHandler(Keeper(crash, old))
        val look = Look(this)

        val page = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(look.dp(16), look.dp(16), look.dp(16), look.dp(24))
            setBackgroundColor(look.page)
        }
        page.addView(TextView(this).apply {
            text = "Drip trial"
            textSize = 24f
            setTypeface(null, Typeface.BOLD)
            setTextColor(look.ink)
            setPadding(0, 0, 0, look.dp(4))
        })
        page.addView(TextView(this).apply {
            text = "News fetches Hacker News over HTTPS; the rest work offline."
            textSize = 14f
            setTextColor(look.muted)
            setPadding(0, 0, 0, look.dp(12))
        })

        for (one in examples + speed) {
            val row = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setPadding(look.dp(12), look.dp(12), look.dp(12), look.dp(12))
                background = GradientDrawable().apply {
                    setColor(look.card)
                    cornerRadius = look.dp(12).toFloat()
                }
                isClickable = true
                isFocusable = true
                contentDescription = "${one.title}. ${one.about}"
                setOnClickListener {
                    val shows = if (one === speed) SpeedTest::class.java else AppActivity::class.java
                    startActivity(Intent(this@Start, shows).putExtra("app", one.app))
                }
            }
            val lp = LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                bottomMargin = look.dp(10)
            }
            row.addView(
                IconBadge(this, one.app, one.color),
                LinearLayout.LayoutParams(look.dp(44), look.dp(44)).apply { marginEnd = look.dp(12) },
            )
            val texts = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
            texts.addView(TextView(this).apply {
                text = one.title
                textSize = 16f
                setTypeface(null, Typeface.BOLD)
                setTextColor(look.ink)
            })
            texts.addView(TextView(this).apply {
                text = one.about
                textSize = 13f
                setTextColor(look.muted)
                setPadding(0, look.dp(2), 0, 0)
            })
            row.addView(texts, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            page.addView(row, lp)
        }

        if (crash.exists()) {
            page.addView(TextView(this).apply {
                text = "The last crash. A picture of this helps:\n" + crash.readText().take(3000)
                textSize = 12f
                setTextColor(look.muted)
                setTextIsSelectable(true)
                setPadding(0, look.dp(12), 0, 0)
            })
        }
        setContentView(ScrollView(this).apply {
            setBackgroundColor(look.page)
            fitsSystemWindows = true
            addView(page)
        })
        bars(look)
    }
}

/** The colours of the pages that aren't Drip, light or dark as the phone is. */
internal class Look(context: Context) {
    private val density = context.resources.displayMetrics.density
    val dark = (context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES
    val page = if (dark) 0xFF0F1115.toInt() else 0xFFF5F6F8.toInt()
    val card = if (dark) 0xFF1A1D24.toInt() else 0xFFFFFFFF.toInt()
    val ink = if (dark) 0xFFF2F3F5.toInt() else 0xFF16181D.toInt()
    val muted = if (dark) 0xFF9AA0AE.toInt() else 0xFF5F6673.toInt()

    fun dp(size: Int) = (size * density).toInt()
}

/** Android's bars in the colour of the page. */
internal fun Activity.bars(look: Look) {
    window.addFlags(WindowManager.LayoutParams.FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS)
    window.decorView.setBackgroundColor(look.page)
    @Suppress("DEPRECATION")
    window.statusBarColor = look.page
    @Suppress("DEPRECATION")
    window.navigationBarColor = look.page
    if (Build.VERSION.SDK_INT >= 29) {
        window.isNavigationBarContrastEnforced = false
    }
    // SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR was added in API 26 (Android 8.0), matching minSdk 26.
    if (Build.VERSION.SDK_INT >= 30) {
        val both = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
            WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        window.insetsController?.setSystemBarsAppearance(if (look.dark) 0 else both, both)
    } else {
        @Suppress("DEPRECATION")
        val flags = window.decorView.systemUiVisibility
        @Suppress("DEPRECATION")
        val both = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR or View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
        @Suppress("DEPRECATION")
        window.decorView.systemUiVisibility = if (look.dark) flags and both.inv() else flags or both
    }
}

/** A crisp vector icon inside a coloured rounded square for each example on the start page. */
private class IconBadge(context: Context, private val app: String, private val bg: Int) : View(context) {
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = bg }
    private val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = 0xFFFFFFFF.toInt()
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
    }
    private val white = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = 0xFFFFFFFF.toInt() }
    private val box = RectF()
    private val path = Path()

    override fun onDraw(canvas: Canvas) {
        val w = width.toFloat()
        val h = height.toFloat()
        val r = w * 0.24f
        box.set(0f, 0f, w, h)
        canvas.drawRoundRect(box, r, r, fill)
        stroke.strokeWidth = w * 0.08f
        when (app) {
            "expenses" -> {
                canvas.drawRoundRect(w * 0.24f, h * 0.52f, w * 0.36f, h * 0.76f, 3f, 3f, white)
                canvas.drawRoundRect(w * 0.44f, h * 0.28f, w * 0.56f, h * 0.76f, 3f, 3f, white)
                canvas.drawRoundRect(w * 0.64f, h * 0.40f, w * 0.76f, h * 0.76f, 3f, 3f, white)
            }
            "news" -> {
                canvas.drawLine(w * 0.26f, h * 0.34f, w * 0.74f, h * 0.34f, stroke)
                canvas.drawLine(w * 0.26f, h * 0.50f, w * 0.74f, h * 0.50f, stroke)
                canvas.drawLine(w * 0.26f, h * 0.66f, w * 0.58f, h * 0.66f, stroke)
            }
            "habits" -> {
                path.reset()
                path.moveTo(w * 0.26f, h * 0.52f)
                path.lineTo(w * 0.44f, h * 0.68f)
                path.lineTo(w * 0.74f, h * 0.34f)
                canvas.drawPath(path, stroke)
            }
            "timer" -> {
                canvas.drawCircle(w * 0.50f, h * 0.52f, w * 0.26f, stroke)
                canvas.drawLine(w * 0.50f, h * 0.52f, w * 0.50f, h * 0.36f, stroke)
                canvas.drawLine(w * 0.50f, h * 0.52f, w * 0.62f, h * 0.58f, stroke)
            }
            "shop" -> {
                box.set(w * 0.26f, h * 0.40f, w * 0.74f, h * 0.76f)
                canvas.drawRoundRect(box, w * 0.06f, w * 0.06f, stroke)
                box.set(w * 0.38f, h * 0.24f, w * 0.62f, h * 0.48f)
                canvas.drawArc(box, 180f, 180f, false, stroke)
            }
            "kit" -> {
                for (dx in listOf(0.26f, 0.54f)) {
                    for (dy in listOf(0.26f, 0.54f)) {
                        canvas.drawRoundRect(w * dx, h * dy, w * (dx + 0.20f), h * (dy + 0.20f), 4f, 4f, white)
                    }
                }
            }
            "demo" -> {
                for (dy in listOf(0.32f, 0.50f, 0.68f)) {
                    canvas.drawCircle(w * 0.28f, h * dy, w * 0.05f, white)
                    canvas.drawLine(w * 0.40f, h * dy, w * 0.74f, h * dy, stroke)
                }
            }
            "speed" -> {
                box.set(w * 0.24f, h * 0.30f, w * 0.76f, h * 0.82f)
                canvas.drawArc(box, 180f, 180f, false, stroke)
                canvas.drawLine(w * 0.50f, h * 0.58f, w * 0.64f, h * 0.42f, stroke)
            }
            "attendance" -> {
                canvas.drawCircle(w * 0.50f, h * 0.38f, w * 0.13f, stroke)
                box.set(w * 0.26f, h * 0.54f, w * 0.74f, h * 0.88f)
                canvas.drawArc(box, 180f, 180f, false, stroke)
            }
            else -> {
                box.set(w * 0.28f, h * 0.46f, w * 0.72f, h * 0.76f)
                canvas.drawRoundRect(box, w * 0.06f, w * 0.06f, stroke)
                box.set(w * 0.38f, h * 0.26f, w * 0.62f, h * 0.54f)
                canvas.drawArc(box, 180f, 180f, false, stroke)
            }
        }
    }
}

private class Keeper(private val file: File, private val next: Thread.UncaughtExceptionHandler?) : Thread.UncaughtExceptionHandler {
    override fun uncaughtException(thread: Thread, error: Throwable) {
        try {
            file.writeText(Log.getStackTraceString(error))
        } catch (full: java.io.IOException) {
            Log.w("drip", full)
        }
        next?.uncaughtException(thread, error)
    }
}

/** Routes `http.Http` to the real HTTPS plugin (`http_android`) while keeping the shared native library mark. */
private class NewsPlugins(app: App, private val base: Plugins) : drip.plugin.Plugins(app) {
    override val made = base.made
    private val http by lazy { HttpAnswer(app) }

    override fun asked(call: Long, effect: String, inputs: Slots): Boolean = when (effect.substringBefore(' ')) {
        "http.Http.get" -> {
            tries(call, effect, false, PageKind) { http.get(it, inputs.get(Kinds.text), inputs.get(Kinds.text), 15_000, 30_000, 5, 8L shl 20, emptyMap(), emptyMap(), false) }
            true
        }
        "http.Http.post" -> {
            tries(call, effect, false, PageKind) {
                http.post(it, inputs.get(Kinds.text), inputs.get(Kinds.map(Kinds.text, Kinds.text)), inputs.get(Kinds.text), 15_000, 30_000, 5, 8L shl 20, emptyMap(), Send.Plain, emptyMap(), false)
            }
            true
        }
        "http.Http.post_json" -> {
            tries(call, effect, false, PageKind) {
                http.post_json(it, inputs.get(Kinds.text), inputs.get(Kinds.text), inputs.get(Kinds.text), 15_000, 30_000, 5, 8L shl 20, emptyMap(), emptyMap(), false)
            }
            true
        }
        "http.Http.request" -> {
            tries(call, effect, false, PrivatePageKind) {
                http.request(
                    it,
                    inputs.get(Kinds.text),
                    inputs.get(Kinds.text),
                    inputs.get(Kinds.text),
                    inputs.get(Kinds.text),
                    inputs.get(Kinds.text),
                    inputs.get(Kinds.int),
                    inputs.get(Kinds.int),
                    inputs.get(Kinds.int),
                    inputs.get(Kinds.int),
                    inputs.get(Kinds.map(Kinds.text, Kinds.text)),
                    inputs.get(Kinds.map(Kinds.text, Kinds.text)),
                    inputs.get(Kinds.bool),
                    inputs.get(Kinds.list(Kinds.text)),
                    inputs.get(Kinds.bool),
                )
            }
            true
        }
        else -> base.asked(call, effect, inputs)
    }

    override val views = base.views
}

/** Runs one example. Each example has isolated saved folders, its own engine, and its own module. */
class AppActivity : Activity(), Phone {
    private lateinit var renderer: Renderer
    private lateinit var engine: Engine
    private var openedAt = 0L
    private var appName = "kit"
    private var firstDrawn = false

    /** The page for errors is shown, so nobody hears of Android's back. */
    private var stopped = false

    override fun onCreate(state: Bundle?) {
        requestWindowFeature(Window.FEATURE_NO_TITLE)
        super.onCreate(state)
        @Suppress("DEPRECATION")
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        openedAt = SystemClock.elapsedRealtime()
        val app = intent.getStringExtra("app") ?: "kit"
        appName = app
        val folders = listOf(filesDir, noBackupFilesDir, cacheDir).map { File(it, app).apply { mkdirs() } }
        // About as long as a real answer takes for the stand-in examples.
        Vtop.delay = 400
        val pluginApp = App(applicationContext).also { it.activity = this }
        val base = Plugins(pluginApp)
        val plugins: drip.plugin.Plugins = if (app == "news") NewsPlugins(pluginApp, base) else base
        engine = Engine(folders[0], folders[1], folders[2], plugins)
        renderer = Renderer(this, plugins.phones()) { event -> engine.deliver(event) }
        engine.start(assets.open(app).use { it.readBytes() }, this)
        renderer.open()
    }

    override fun present(changes: ByteBuffer) {
        renderer.present(changes)
        if (!firstDrawn) {
            firstDrawn = true
            Log.i("drip-trial", "first_screen $appName ${SystemClock.elapsedRealtime() - openedAt}ms")
        }
    }

    override fun measure(questions: ByteBuffer) = renderer.measure(questions)

    override fun trouble(what: String) {
        Log.w("drip", what)
        runOnUiThread { Toast.makeText(this, what, Toast.LENGTH_LONG).show() }
    }

    override fun ended() = runOnUiThread(::finish)

    override fun failed(why: Throwable) {
        Log.e("drip", "the engine can't go on", why)
        runOnUiThread {
            if (isDestroyed) return@runOnUiThread
            stopped = true
            renderer.close()
            setContentView(FailedPage(this, "$why") { recreate() })
        }
    }

    override fun onStart() {
        super.onStart()
        engine.active()
    }

    override fun onStop() {
        engine.background()
        super.onStop()
    }

    @Suppress("OVERRIDE_DEPRECATION", "DEPRECATION", "GestureBackNavigation")
    override fun onBackPressed() = if (stopped) super.onBackPressed() else renderer.back()

    override fun onDestroy() {
        // The views of plugins end with it.
        renderer.close()
        engine.close()
        super.onDestroy()
    }
}
