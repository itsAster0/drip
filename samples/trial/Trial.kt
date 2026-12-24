package drip.trial

import android.app.Activity
import android.content.Intent
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.view.Window
import android.view.WindowInsetsController
import android.view.WindowManager
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import drip.engine.Engine
import drip.engine.Phone
import drip.engine.Record
import drip.renderer.FailedPage
import drip.renderer.Renderer
import java.io.File
import java.nio.ByteBuffer

private class Example(val app: String, val title: String, val about: String)

private val examples = listOf(
    Example("kit", "The kit", "Every part once: buttons, switches, sliders, menus, dialogs and sheets."),
    Example("demo", "10,000 rows", "Scroll fast, tap rows, and type a name."),
    Example("attendance", "Attendance", "Made-up courses. Tap one to open it, then go back."),
    Example("signin", "Sign in", "Not the real VTOP: type any name and any password. The code is 123456."),
)

/** Lists the examples, and what stopped the last one. Normal Android views, not Drip. */
class Start : Activity() {
    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val crash = File(filesDir, "crash.txt")
        val old = Thread.getDefaultUncaughtExceptionHandler()
        if (old !is Keeper) Thread.setDefaultUncaughtExceptionHandler(Keeper(crash, old))
        val space = (16 * resources.displayMetrics.density).toInt()
        val page = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(space, space, space, space)
        }
        fun words(text: String, size: Float) = page.addView(TextView(this).apply {
            this.text = text
            textSize = size
            setPadding(0, space / 2, 0, space / 2)
            setTextIsSelectable(true)
        })
        words("Drip examples. They use no internet, and all data is made up.", 16f)
        for (one in examples) {
            page.addView(Button(this).apply {
                text = one.title
                isAllCaps = false
                setOnClickListener { startActivity(Intent(this@Start, AppActivity::class.java).putExtra("app", one.app)) }
            })
            words(one.about, 14f)
        }
        if (crash.exists()) words("The last crash. A picture of this helps:\n" + crash.readText().take(3000), 12f)
        setContentView(ScrollView(this).apply {
            fitsSystemWindows = true
            addView(page)
        })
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

/** Runs one example. As `DemoActivity`, but each example has folders of its own, and answers are made up. */
class AppActivity : Activity(), Phone {
    private lateinit var renderer: Renderer
    private lateinit var engine: Engine

    /** The page for errors is shown, so nobody hears of Android's back. */
    private var stopped = false

    override fun onCreate(state: Bundle?) {
        requestWindowFeature(Window.FEATURE_NO_TITLE)
        super.onCreate(state)
        @Suppress("DEPRECATION")
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        val app = intent.getStringExtra("app") ?: "kit"
        val folders = listOf(filesDir, noBackupFilesDir, cacheDir).map { File(it, app).apply { mkdirs() } }
        engine = Engine(folders[0], folders[1], folders[2])
        renderer = Renderer(this) { event -> engine.deliver(event) }
        engine.start(assets.open(app).use { it.readBytes() }, this)
        renderer.open()
        bars(resources.configuration)
    }

    override fun present(changes: ByteBuffer) = renderer.present(changes)
    override fun measure(questions: ByteBuffer) = renderer.measure(questions)

    override fun asked(call: Long, effect: String, inputs: List<Any?>) {
        val path = (inputs.firstOrNull() as? String)?.removePrefix("https://vtop.vitap.ac.in") ?: ""
        // About as long as a real answer takes.
        Thread {
            Thread.sleep(400)
            engine.answer(call, answer(effect, path, inputs))
        }.start()
    }

    private fun good(value: Any?) = listOf(false, 0, null, "", value)
    private fun page(body: String, status: Int = 200) = good(Record(listOf(body, status)))

    /** The same made-up answers as in android/test/AppTests.kt. */
    private fun answer(effect: String, path: String, inputs: List<Any?>): List<Any?> = when {
        effect == "captcha.Captcha.read" -> good("ABCDEF")
        path == "/vtop/login" -> page("code")
        path == "/vtop/otp" -> if ((inputs[1] as Map<*, *>)["otpCode"] == "123456") page("in") else page("That code is wrong", 403)
        path == "/attendance" -> page(COURSES)
        else -> page("a picture", 401)
    }

    override fun cancelled(call: Long) {}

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

    override fun onConfigurationChanged(configuration: Configuration) {
        super.onConfigurationChanged(configuration)
        bars(configuration)
    }

    private fun bars(configuration: Configuration) {
        if (Build.VERSION.SDK_INT < 30) return
        val light = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        val dark = configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
        window.insetsController?.setSystemBarsAppearance(if (dark) 0 else light, light)
    }

    @Suppress("OVERRIDE_DEPRECATION", "DEPRECATION", "GestureBackNavigation")
    override fun onBackPressed() = if (stopped) super.onBackPressed() else renderer.back()

    override fun onDestroy() {
        engine.close()
        super.onDestroy()
    }

    private companion object {
        val COURSES = """
            Compilers|Dr. Rao|9|10|90|theory
            Operating Systems|Dr. Sen|5|10|50|theory
            Physics Lab|Dr. Iyer|11|14|79|lab
            Discrete Mathematics|Dr. Khan|30|40|75|theory
            Computer Networks|Dr. Bose|0|0||theory
        """.trimIndent()
    }
}
