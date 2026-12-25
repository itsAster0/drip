package drip.demo

import android.app.Activity
import android.content.Context
import android.content.res.Configuration
import android.os.Bundle
import android.util.Log
import android.view.ViewGroup
import android.view.Window
import android.view.WindowManager
import android.widget.FrameLayout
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
 * made is a folder there, and gets updates, from the address in the extra `server`.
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
    private var restartOnStart = false
    @Volatile
    private var swapOld: Renderer? = null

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
        // Some tests bring a renderer of their own, but later than an app does. Android 8 wants to know this before.
        @Suppress("DEPRECATION")
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        if (intent.hasExtra("empty")) return
        begin(lastNonConfigurationInstance as Engine?)
    }

    /** With a new engine, or with the one of the activity before. When [keep] is set, its view stays on top until the first frame of the new release. */
    private fun begin(old: Engine?, keep: Renderer? = null, fresh: Boolean = keep != null) {
        left = false
        over = CountDownLatch(1)
        intent.getStringExtra("server")?.let { if (server == null) server = it }
        // One that is edited gets its app from the computer, and has no jobs.
        val edited = intent.hasExtra("edits")
        val appName = intent.getStringExtra("app") ?: "demo"
        (application as? DemoApp)?.opens(appName)
        val engine = old ?: when {
            edited -> Engine(this, Plugins(App(this)))
            fresh -> engine(this, appName).restart(this, this)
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
        if (keep != null) {
            swapOld?.close()
            swapOld = keep
            (keep.view.parent as? ViewGroup)?.removeView(keep.view)
            (renderer.view.parent as? ViewGroup)?.removeView(renderer.view)
            val holder = FrameLayout(this)
            holder.addView(renderer.view, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
            holder.addView(keep.view, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
            setContentView(holder)
        }
        if (started) engine.active()
    }

    /** Some changes of the phone's settings make Android begin again with a new activity. The app goes on in it. */
    override fun onRetainNonConfigurationInstance(): Any? {
        if (left) return null
        swapOld?.close()
        swapOld = null
        renderer.close()
        left = true
        return engine
    }

    override fun present(changes: ByteBuffer) {
        watch?.invoke("block", changes)
        bench?.present(renderer, changes) ?: renderer.present(changes)
        if (swapOld != null) {
            val current = renderer
            runOnUiThread {
                val old = swapOld ?: return@runOnUiThread
                if (renderer === current) {
                    swapOld = null
                    (old.view.parent as? ViewGroup)?.removeView(old.view)
                    old.close()
                }
            }
        }
        edits?.given()
    }

    override fun measure(questions: ByteBuffer) = renderer.measure(questions)

    override fun mirrored(mirrored: Boolean?) = runOnUiThread { renderer.mirrored = mirrored }

    override fun trouble(what: String) {
        Log.w("drip", what)
        troubles += what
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
                if (started) {
                    begin(null, keep = renderer)
                } else {
                    swapOld?.close()
                    swapOld = null
                    renderer.close()
                    restartOnStart = true
                }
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
                val kept = swapOld
                swapOld = null
                renderer.close()
                if (engine.goesBack) {
                    begin(null, keep = kept, fresh = true)
                } else {
                    kept?.close()
                    setContentView(FailedPage(this, "$why") { begin(null, fresh = true) })
                }
            }
        }
    }

    private var started = false

    override fun onStart() {
        super.onStart()
        started = true
        if (restartOnStart) {
            restartOnStart = false
            begin(null, fresh = true)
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
    override fun onBackPressed() = if (!left) renderer.back() else super.onBackPressed()

    override fun onDestroy() {
        swapOld?.close()
        swapOld = null
        if (!left) {
            left = true
            engine(this, intent.getStringExtra("app") ?: "demo").leave(engine, this)
        }
        // The next activity may have the engine already.
        if (::engine.isInitialized) engine.plugins?.app?.run { if (activity === this@DemoActivity) activity = null }
        super.onDestroy()
    }

    companion object {
        private val engines = HashMap<String, AppEngine>()

        /** The engine of each app. Any other Android app has only one of these. */
        fun engine(context: Context, app: String) = synchronized(engines) {
            val all = context.applicationContext
            engines.getOrPut(app) {
                // What `drip native` wrote for this app.
                AppEngine({ Engine(all, Plugins(App(all))) }, { Log.w("drip", it); troubles += it }) { engine, phone ->
                    if (all.assets.list(app)!!.isNotEmpty()) {
                        engine.start(Updates(all, server, app) { Log.i("drip", it); looks += it }, phone)
                    } else {
                        engine.start(all.assets.open(app).use { it.readBytes() }, phone)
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

        /** What became of each look. */
        val looks = java.util.concurrent.CopyOnWriteArrayList<String>()

        /** What went wrong since the process began. */
        val troubles = java.util.concurrent.CopyOnWriteArrayList<String>()
    }
}
