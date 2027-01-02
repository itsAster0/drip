package drip.demo

import android.app.Activity
import android.content.Context
import android.content.res.Configuration
import android.os.Bundle
import android.util.Log
import android.view.View
import android.view.ViewGroup
import android.view.Window
import android.view.WindowManager
import drip.app.Plugins
import drip.engine.AppEngine
import drip.engine.Engine
import drip.engine.Phone
import drip.engine.Updates
import drip.engine.phones
import drip.plugin.App
import drip.renderer.FailedPage
import drip.renderer.Renderer
import java.nio.ByteBuffer
import java.util.concurrent.CountDownLatch

/**
 * Runs an app that `drip build` made. The extra `app` picks one from the assets, and without it that's `demo.drip`. One that `drip release`
 * made is a folder there, and gets updates from the address in the extra `server`. When that is `drip-server`, `channel` says which it asks for.
 * With the extra `edits`, the app comes from `tools/android-edit` instead, and again after each edit.
 */
class DemoActivity : Activity(), Phone {
    lateinit var renderer: Renderer
    internal lateinit var engine: Engine
        private set

    /** The engine goes on with another activity, or not at all. */
    @Volatile
    private var left = true
    private var bench: Bench? = null
    @Volatile
    private var edits: Edits? = null

    /** An update has to wait until the user is back. */
    private var restartOnStart = false

    /** What the release before showed last, while the new one hasn't drawn anything. */
    @Volatile
    private var last: View? = null

    /** Reaches 0 when the engine has written everything and is over, or goes on without this activity. */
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
        opened = this
        // Some tests bring a renderer of their own, but later than an app does. Android 8 wants to know this before.
        @Suppress("DEPRECATION")
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        if (intent.hasExtra("empty")) return
        begin(lastNonConfigurationInstance as Engine?)
    }

    /**
     * With a new engine, or with the one of the activity before. For an update always with another one ([updates]), and [keep] stays on top until
     * that has drawn something.
     */
    private fun begin(old: Engine?, keep: View? = null, updates: Boolean = keep != null) {
        left = false
        over = CountDownLatch(1)
        intent.getStringExtra("server")?.let { if (server == null) server = it }
        intent.getStringExtra("channel")?.let { if (channel == null) channel = it }
        // One that is edited gets its app from the computer, and has no jobs.
        val edited = intent.hasExtra("edits")
        val appName = intent.getStringExtra("app") ?: (application as? DemoApp)?.current() ?: "demo"
        (application as? DemoApp)?.opens(appName)
        val engine = old ?: when {
            edited -> Engine(this, Plugins(App(this)))
            updates -> engine(this, appName).restart(this, this)
            else -> engine(this, appName).open(this, this)
        }
        this.engine = engine
        val plugins = engine.plugins!!
        plugins.app.activity = this
        val bench = if (intent.hasExtra("bench")) Bench() else null
        this.bench = bench
        renderer = Renderer(this, plugins.phones()) { event ->
            bench?.heard(event)
            watch?.invoke("event", event)
            engine.deliver(event)
        }
        renderer.mirrored = engine.mirrored
        if (old != null) engine.attach(this) else if (edited) Edits(engine, this, intent.getIntExtra("edits", 0)).also { edits = it }.start()
        renderer.open()
        // `open` has taken it out of the window.
        if (keep != null) addContentView(keep, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        last = keep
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
        if (last != null) runOnUiThread {
            (last?.parent as? ViewGroup)?.removeView(last)
            last = null
        }
        edits?.given()
    }

    override fun measure(questions: ByteBuffer) = renderer.measure(questions)

    override fun mirrored(mirrored: Boolean?) = runOnUiThread { renderer.mirrored = mirrored }

    override fun trouble(what: String) {
        Log.w("drip", what)
        if (" held up the screen for " in what) slows += what else troubles += what
        edits?.said(what)
    }

    override fun ended() {
        over.countDown()
        runOnUiThread(::finish)
    }

    override fun restart() {
        over.countDown()
        runOnUiThread {
            if (!left) {
                left = true
                renderer.close()
                // Nobody would see its first screen now, so it would count as one that doesn't work.
                if (started) begin(null, keep = renderer.view) else restartOnStart = true
            }
        }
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
                if (engine.goesBack) begin(null, last) else setContentView(FailedPage(this, "$why") { begin(null) })
            }
        }
    }

    private var started = false

    override fun onStart() {
        super.onStart()
        started = true
        if (restartOnStart) {
            restartOnStart = false
            begin(null, updates = true)
        } else if (!left) {
            engine.active()
        }
    }

    override fun onStop() {
        started = false
        if (!left && !isChangingConfigurations) engine.background()
        super.onStop()
    }

    @Suppress("OVERRIDE_DEPRECATION", "DEPRECATION", "GestureBackNavigation")
    override fun onBackPressed() =
        if (!left || intent.hasExtra("empty") && ::renderer.isInitialized) renderer.back() else super.onBackPressed()

    override fun onDestroy() {
        if (!left) {
            left = true
            // The views of plugins end with it, such as a website that plays something.
            if (::renderer.isInitialized) renderer.close()
            engine(this, intent.getStringExtra("app") ?: "demo").leave(engine, this)
        }
        // The next activity may have the engine already.
        if (::engine.isInitialized) engine.plugins?.app?.run { if (activity === this@DemoActivity) activity = null }
        super.onDestroy()
    }

    companion object {
        /** The newest activity, for a test whose app was opened from outside, such as by a share. */
        @Volatile
        var opened: DemoActivity? = null

        private val engines = HashMap<String, AppEngine>()

        /** The engine of each app. Any other Android app has only one of these. */
        fun engine(context: Context, app: String) = synchronized(engines) {
            val all = context.applicationContext
            engines.getOrPut(app) {
                // What `drip native` wrote for this app.
                AppEngine({ Engine(all, Plugins(App(all))) }, { Log.w("drip", it); troubles += it }) { engine, phone ->
                    if (all.assets.list(app)!!.isNotEmpty()) {
                        // A look that ends late belongs to the test that began it.
                        val own = looks
                        val updates = Updates(all, server, channel, app) { Log.i("drip", it); own += it }
                        onUpdates?.invoke(updates)
                        engine.start(updates, phone)
                    } else {
                        val lines = runCatching { all.assets.open("$app.lines").use { it.readBytes() } }.getOrNull()
                        engine.start(all.assets.open(app).use { it.readBytes() }, phone, lines)
                    }
                }
            }
        }

        /** Sees every event and every block, each on its own thread. The position of the bytes stays. */
        @Volatile
        var watch: ((what: String, bytes: ByteBuffer) -> Unit)? = null

        /** What a test sets for the app alone, so that the phone's own settings stay as they are. */
        var settings: (Configuration.() -> Unit)? = null

        /** Where the app looks for updates. */
        var server: String? = null

        /** The one of the app build, for a server that has channels. */
        var channel: String? = null

        /** Optional test hook called on each new [Updates] before [Engine.start]. */
        @Volatile
        internal var onUpdates: ((Updates) -> Unit)? = null

        /** What became of each look. Each test has a new one. */
        @Volatile
        var looks = java.util.concurrent.CopyOnWriteArrayList<String>()

        /** What went wrong since the process began. */
        val troubles = java.util.concurrent.CopyOnWriteArrayList<String>()

        /** Slow-run warnings while developing, kept apart from errors in [troubles]. */
        val slows = java.util.concurrent.CopyOnWriteArrayList<String>()
    }
}
