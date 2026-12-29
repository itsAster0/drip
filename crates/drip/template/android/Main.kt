package com.example.app

import android.app.Activity
import android.os.Bundle
import android.util.Log
import android.view.Window
import android.view.WindowManager
import drip.app.Plugins
import drip.engine.Engine
import drip.engine.Phone
import drip.engine.phones
import drip.plugin.App
import drip.renderer.FailedPage
import drip.renderer.Renderer
import java.nio.ByteBuffer

/** Gives Drip a window. Everything that the user sees is in main.drip. */
class Main : Activity(), Phone {
    private lateinit var renderer: Renderer
    private lateinit var engine: Engine

    /** The page for errors is shown, so nobody hears of Android's back. */
    private var stopped = false

    override fun onCreate(state: Bundle?) {
        requestWindowFeature(Window.FEATURE_NO_TITLE)
        super.onCreate(state)
        @Suppress("DEPRECATION")
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        val plugins = Plugins(App(applicationContext).also { it.activity = this })
        engine = Engine(this, plugins)
        renderer = Renderer(this, plugins.phones()) { event -> engine.deliver(event) }
        renderer.mirrored = engine.mirrored
        engine.start(assets.open("app").use { it.readBytes() }, this)
        renderer.open()
    }

    override fun present(changes: ByteBuffer) = renderer.present(changes)

    override fun measure(questions: ByteBuffer) = renderer.measure(questions)

    override fun mirrored(mirrored: Boolean?) = runOnUiThread { renderer.mirrored = mirrored }

    /** For the developer: `adb logcat -s drip` shows it. */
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
        // The views of plugins end with it.
        renderer.close()
        engine.close()
        super.onDestroy()
    }
}
