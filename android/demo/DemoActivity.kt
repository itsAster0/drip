package drip.demo

import android.app.Activity
import android.content.Context
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.view.Window
import android.view.WindowInsetsController
import android.view.WindowManager
import drip.engine.Engine
import drip.engine.Phone
import drip.renderer.Renderer
import java.nio.ByteBuffer
import java.util.concurrent.CountDownLatch

/** Answers the effects that have no plugin yet, for tests. It's called on the engine's thread. */
typealias Answers = (engine: Engine, call: Long, effect: String, inputs: List<Any?>) -> Unit

/** Runs an app that `drip build` made. The extra `app` picks one from the assets, and without it that's `demo.drip`. */
class DemoActivity : Activity(), Phone {
    lateinit var renderer: Renderer
    private var engine: Engine? = null
    private var bench: Bench? = null

    /** Reaches 0 when the engine has written everything and is over. */
    val over = CountDownLatch(1)

    override fun attachBaseContext(base: Context) {
        super.attachBaseContext(base)
        settings?.let { applyOverrideConfiguration(Configuration().apply(it)) }
    }

    override fun onCreate(state: Bundle?) {
        requestWindowFeature(Window.FEATURE_NO_TITLE)
        super.onCreate(state)
        // Some tests bring a renderer of their own, but later than an app does. Android 8 wants to know this before.
        @Suppress("DEPRECATION")
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        if (intent.hasExtra("empty")) return
        val engine = Engine(filesDir).also { engine = it }
        val bench = if (intent.hasExtra("bench")) Bench() else null
        this.bench = bench
        renderer = Renderer(this) { event ->
            bench?.heard(event)
            engine.deliver(event)
        }
        val app = intent.getStringExtra("app") ?: "demo"
        engine.start(assets.open(app).use { it.readBytes() }, this)
        renderer.open()
        bars(resources.configuration)
    }

    override fun present(changes: ByteBuffer) = bench?.present(renderer, changes) ?: renderer.present(changes)
    override fun measure(questions: ByteBuffer) = renderer.measure(questions)

    override fun asked(call: Long, effect: String, inputs: List<Any?>) {
        val engine = engine ?: return
        answers?.invoke(engine, call, effect, inputs) ?: trouble("nobody does `$effect`")
    }

    override fun cancelled(call: Long) {}

    override fun trouble(what: String) {
        Log.w("drip", what)
        troubles += what
    }

    override fun ended() {
        over.countDown()
        runOnUiThread(::finish)
    }

    override fun onStart() {
        super.onStart()
        engine?.active()
    }

    override fun onStop() {
        engine?.background()
        super.onStop()
    }

    override fun onConfigurationChanged(configuration: Configuration) {
        super.onConfigurationChanged(configuration)
        if (engine != null) bars(configuration)
    }

    /** Dark letters in Android's bars on a light page. */
    private fun bars(configuration: Configuration) {
        if (Build.VERSION.SDK_INT < 30) return
        val light = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        val dark = configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
        window.insetsController?.setSystemBarsAppearance(if (dark) 0 else light, light)
    }

    @Suppress("OVERRIDE_DEPRECATION", "DEPRECATION", "GestureBackNavigation")
    override fun onBackPressed() = renderer.back()

    override fun onDestroy() {
        engine?.close()
        super.onDestroy()
    }

    companion object {
        @Volatile
        var answers: Answers? = null

        /** What a test sets for the app alone, so that the phone's own settings stay as they are. */
        var settings: (Configuration.() -> Unit)? = null

        /** What went wrong since the process began. */
        val troubles = java.util.concurrent.CopyOnWriteArrayList<String>()
    }
}
