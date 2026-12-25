package drip.weather

import android.app.Activity
import android.graphics.drawable.ColorDrawable
import android.os.Bundle
import android.util.Log
import android.view.Window
import drip.app.Plugins
import drip.engine.Engine
import drip.engine.Phone
import drip.engine.phones
import drip.plugin.App
import drip.renderer.FailedPage
import drip.renderer.Renderer
import java.nio.ByteBuffer

/** All there is in Kotlin of this app: it gives the engine a window. */
class Weather : Activity(), Phone {
    private lateinit var renderer: Renderer
    private lateinit var engine: Engine

    /** The page for errors is shown, so nobody hears of Android's back. */
    private var stopped = false

    override fun onCreate(state: Bundle?) {
        requestWindowFeature(Window.FEATURE_NO_TITLE)
        super.onCreate(state)
        // Until the first frame, the sky by day.
        window.setBackgroundDrawable(ColorDrawable(0xFF7DB2EC.toInt()))
        val plugins = Plugins(App(applicationContext).also { it.activity = this })
        engine = Engine(filesDir, noBackupFilesDir, cacheDir, plugins)
        renderer = Renderer(this, plugins.phones()) { event -> engine.deliver(event) }
        engine.start(assets.open("app").use { it.readBytes() }, this)
        renderer.open()
    }

    override fun present(changes: ByteBuffer) = renderer.present(changes)

    override fun measure(questions: ByteBuffer) = renderer.measure(questions)

    override fun trouble(what: String) {
        Log.w("drip", what)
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
        engine.close()
        super.onDestroy()
    }
}
