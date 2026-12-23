package drip.demo

import android.app.Activity
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.view.WindowInsetsController
import drip.renderer.PhoneView
import drip.renderer.Renderer
import java.nio.ByteBuffer

class DemoActivity : Activity() {
    private lateinit var renderer: Renderer
    private val thread = HandlerThread("engine")

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        actionBar?.hide()
        thread.start()
        // The tests bring a renderer of their own.
        if (intent.hasExtra("empty")) return
        val engine = Handler(thread.looper)
        lateinit var page: Page
        renderer = Renderer(this, mapOf("clock" to ::Clock)) { event ->
            // The bytes are good only until this returns.
            val copy = ByteBuffer.allocate(event.remaining()).order(event.order()).put(event)
            copy.flip()
            engine.post { page.hear(copy) }
        }
        page = Page(renderer, leave = { runOnUiThread(::finish) }, dark = { runOnUiThread { bars(it) } })
        page.flat = intent.hasExtra("flat")
        if (intent.hasExtra("bench")) page.bench = Bench(renderer, page)
        renderer.open()
    }

    /** Dark letters in Android's bars on a light page. */
    private fun bars(dark: Boolean) {
        if (android.os.Build.VERSION.SDK_INT < 30) return
        val light = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        window.insetsController?.setSystemBarsAppearance(if (dark) 0 else light, light)
    }

    @Suppress("OVERRIDE_DEPRECATION", "DEPRECATION", "GestureBackNavigation")
    override fun onBackPressed() = renderer.back()

    override fun onDestroy() {
        thread.quitSafely()
        super.onDestroy()
    }
}

/** What a plugin would bring: a view of Android's own. Its data is the format of the time. */
class Clock(context: android.content.Context) : PhoneView {
    override val view = android.widget.TextClock(context).apply {
        setTextColor(-1)
        textSize = 20f
    }

    override fun data(bytes: ByteBuffer) {
        val format = ByteArray(bytes.remaining()).also(bytes::get).decodeToString()
        view.format12Hour = format
        view.format24Hour = format
    }
}
