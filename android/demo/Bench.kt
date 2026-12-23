package drip.demo

import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.view.MotionEvent
import drip.renderer.Renderer
import java.nio.ByteBuffer

/**
 * Taps a row again and again, and writes to the log how long it takes until the change is on the main thread again. The tap
 * goes through the views, as one of a finger does.
 */
class Bench {
    // The same sort as the renderer's own, so that messages of the two stay in order.
    private val main = if (Build.VERSION.SDK_INT >= 28) Handler.createAsync(Looper.getMainLooper()) else Handler(Looper.getMainLooper())

    /** When the event left the main thread. */
    @Volatile
    private var left = 0L
    private var round = -1

    fun heard(event: ByteBuffer) {
        // The window, for the first screen, or a tap.
        if (event.get(0).toInt() == if (round < 0) 9 else 1) left = System.nanoTime()
    }

    /** On the engine's thread. */
    fun present(renderer: Renderer, block: ByteBuffer) {
        val size = block.remaining()
        val came = System.nanoTime()
        renderer.present(block)
        val read = System.nanoTime()
        main.post {
            val shown = System.nanoTime()
            if (left == 0L) return@post
            fun ms(from: Long, to: Long) = "%.3f".format((to - from) / 1e6)
            Log.i("drip", "round ${ms(left, came)} ${ms(came, read)} ${ms(read, shown)} ${ms(left, shown)} $size")
            left = 0
            if (++round < ROUNDS) main.postDelayed({ tap(renderer) }, if (round == 0) 3000 else 100) else Log.i("drip", "bench done")
        }
    }

    private fun tap(renderer: Renderer) {
        val view = renderer.view
        val now = SystemClock.uptimeMillis()
        for (action in intArrayOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
            val touch = MotionEvent.obtain(now, now + 10, action, view.width / 2f, view.height * 0.6f, 0)
            view.dispatchTouchEvent(touch)
            touch.recycle()
        }
    }

    private companion object {
        const val ROUNDS = 200
    }
}
