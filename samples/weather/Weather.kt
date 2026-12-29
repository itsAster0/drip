package drip.weather

import android.app.Activity
import android.app.Application
import android.graphics.drawable.ColorDrawable
import android.os.Bundle
import android.util.Log
import android.view.Window
import drip.app.Plugins
import drip.engine.AppEngine
import drip.engine.Engine
import drip.engine.Phone
import drip.engine.Updates
import drip.engine.phones
import drip.plugin.App
import drip.plugin.Home
import drip.renderer.FailedPage
import drip.renderer.Renderer
import java.nio.ByteBuffer

/** The screen and any job that wakes the app share one engine. */
class WeatherApp : Application(), Home {
    override val wakes by lazy {
        AppEngine({ Engine(this, Plugins(App(this))) }, { Log.w("drip", it) }) { engine, phone ->
            val server = if (TRIAL) null else "https://drip-server-production-1882b082.up.railway.app"
            val updates = Updates(this, server, channel = "main") {
                Log.i("drip", it)
            }
            engine.start(updates, phone)
        }
    }
}

class Weather : Activity(), Phone {
    private val app get() = (application as WeatherApp).wakes
    private lateinit var renderer: Renderer
    private lateinit var engine: Engine
    private var left = true
    private var started = false

    override fun onCreate(state: Bundle?) {
        requestWindowFeature(Window.FEATURE_NO_TITLE)
        super.onCreate(state)
        window.setBackgroundDrawable(ColorDrawable(0xFF7DB2EC.toInt()))
        begin(lastNonConfigurationInstance as Engine?)
    }

    private fun begin(old: Engine? = null) {
        left = false
        val running = old ?: app.open(this, this)
        engine = running
        val plugins = running.plugins!!
        plugins.app.activity = this
        renderer = Renderer(this, plugins.phones()) { event -> running.deliver(event) }
        renderer.mirrored = running.mirrored
        if (old != null) running.attach(this)
        renderer.open()
        if (started) running.active()
    }

    override fun onRetainNonConfigurationInstance(): Any? {
        if (left) return null
        renderer.close()
        left = true
        return engine
    }

    override fun present(changes: ByteBuffer) = renderer.present(changes)

    override fun measure(questions: ByteBuffer) = renderer.measure(questions)

    override fun mirrored(mirrored: Boolean?) = runOnUiThread { renderer.mirrored = mirrored }

    override fun trouble(what: String) {
        val release = engine.release
        if (release != null && what.startsWith("bug ")) {
            Log.w("drip", "drip bug release/sent/${release.number}-${release.madeFor}.lines \"${what.removePrefix("bug ")}\"")
        } else {
            Log.w("drip", what)
        }
    }

    override fun ended() = runOnUiThread(::finish)

    override fun failed(why: Throwable) {
        Log.e("drip", "the engine can't go on", why)
        runOnUiThread {
            if (left) return@runOnUiThread
            left = true
            renderer.close()
            if (engine.goesBack) begin() else setContentView(FailedPage(this, "$why") { begin() })
        }
    }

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

    @Suppress("OVERRIDE_DEPRECATION", "DEPRECATION", "GestureBackNavigation")
    override fun onBackPressed() = if (left) super.onBackPressed() else renderer.back()

    override fun onDestroy() {
        if (!left) {
            left = true
            // The views of plugins end with it.
            renderer.close()
            app.leave(engine, this)
        }
        engine.plugins?.app?.run { if (activity === this@Weather) activity = null }
        super.onDestroy()
    }
}
