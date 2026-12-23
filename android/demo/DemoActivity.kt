package drip.demo

import android.app.Activity
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.view.Window
import android.view.WindowInsetsController
import android.view.WindowManager
import drip.engine.Engine
import drip.renderer.Renderer

/** Shows what the engine in Rust says. The screen itself is in `crates/drip-android/src/demo.rs`. */
class DemoActivity : Activity() {
    lateinit var renderer: Renderer
    private var engine: Engine? = null

    override fun onCreate(state: Bundle?) {
        requestWindowFeature(Window.FEATURE_NO_TITLE)
        super.onCreate(state)
        // Some tests bring a renderer of their own, but later than an app does. Android 8 wants to know this before.
        @Suppress("DEPRECATION")
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        if (intent.hasExtra("empty")) return
        val engine = Engine().also { engine = it }
        val bench = if (intent.hasExtra("bench")) Bench() else null
        renderer = Renderer(this) { event ->
            bench?.heard(event)
            engine.deliver(event)
        }
        val present = if (bench == null) renderer::present else { block -> bench.present(renderer, block) }
        engine.start(present, renderer::measure, ended = { runOnUiThread(::finish) })
        renderer.open()
        bars(resources.configuration)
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
}
