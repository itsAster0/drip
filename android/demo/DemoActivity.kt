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
import drip.renderer.FailedPage
import drip.renderer.Renderer
import java.nio.ByteBuffer
import java.util.concurrent.CountDownLatch

/** Answers the effects that have no plugin yet, for tests. It's called on the engine's thread. */
typealias Answers = (engine: Engine, call: Long, effect: String, inputs: List<Any?>) -> Unit

/** Runs an app that `drip build` made. The extra `app` picks one from the assets, and without it that's `demo.drip`. */
class DemoActivity : Activity(), Phone {
    lateinit var renderer: Renderer
    private lateinit var engine: Engine

    /** The engine goes on with another activity, or not at all. */
    @Volatile
    private var left = true
    private var bench: Bench? = null

    /** Reaches 0 when the engine has written everything and is over. */
    @Volatile
    var over = CountDownLatch(1)
        private set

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
        begin(lastNonConfigurationInstance as Engine?)
    }

    /** With a new engine, or with the one of the activity before. */
    private fun begin(old: Engine?) {
        val engine = old ?: Engine(this)
        this.engine = engine
        left = false
        over = CountDownLatch(1)
        val bench = if (intent.hasExtra("bench")) Bench() else null
        this.bench = bench
        renderer = Renderer(this) { event ->
            bench?.heard(event)
            watch?.invoke("event", event)
            engine.deliver(event)
        }
        val app = intent.getStringExtra("app") ?: "demo"
        if (old == null) engine.start(assets.open(app).use { it.readBytes() }, this) else engine.attach(this)
        renderer.open()
        bars(resources.configuration)
        if (started) engine.active()
    }

    /** Some changes of the phone's settings make Android begin again with a new activity. The app goes on in it. */
    override fun onRetainNonConfigurationInstance(): Any? {
        if (left) return null
        renderer.close()
        left = true
        return engine
    }

    override fun present(changes: ByteBuffer) {
        watch?.invoke("block", changes)
        bench?.present(renderer, changes) ?: renderer.present(changes)
    }

    override fun measure(questions: ByteBuffer) = renderer.measure(questions)

    override fun asked(call: Long, effect: String, inputs: List<Any?>) {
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

    override fun failed(why: Throwable) {
        Log.e("drip", "the engine can't go on", why)
        troubles += "$why"
        over.countDown()
        runOnUiThread {
            // The activity that came after this one hears of it too.
            if (!left) {
                left = true
                renderer.close()
                setContentView(FailedPage(this, "$why") { begin(null) })
            }
        }
    }

    private var started = false

    override fun onStart() {
        super.onStart()
        started = true
        if (!left) engine.active()
    }

    override fun onStop() {
        started = false
        if (!left && !isChangingConfigurations) engine.background()
        super.onStop()
    }

    override fun onConfigurationChanged(configuration: Configuration) {
        super.onConfigurationChanged(configuration)
        if (!left) bars(configuration)
    }

    /** Dark letters in Android's bars on a light page. */
    private fun bars(configuration: Configuration) {
        if (Build.VERSION.SDK_INT < 30) return
        val light = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        val dark = configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
        window.insetsController?.setSystemBarsAppearance(if (dark) 0 else light, light)
    }

    @Suppress("OVERRIDE_DEPRECATION", "DEPRECATION", "GestureBackNavigation")
    override fun onBackPressed() = if (!left) renderer.back() else super.onBackPressed()

    override fun onDestroy() {
        if (!left) engine.close()
        super.onDestroy()
    }

    companion object {
        @Volatile
        var answers: Answers? = null

        /** Sees every event and every block, each on its own thread. The position of the bytes stays. */
        @Volatile
        var watch: ((what: String, bytes: ByteBuffer) -> Unit)? = null

        /** What a test sets for the app alone, so that the phone's own settings stay as they are. */
        var settings: (Configuration.() -> Unit)? = null

        /** What went wrong since the process began. */
        val troubles = java.util.concurrent.CopyOnWriteArrayList<String>()
    }
}
