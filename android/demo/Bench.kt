package drip.demo

import android.os.Handler
import android.os.Looper
import android.util.Log
import drip.renderer.Renderer
import java.util.concurrent.CountDownLatch

/** Times a block that makes 100 rows of the list. It runs on the engine's thread and writes the numbers to the log. */
class Bench(private val renderer: Renderer, private val page: Page) {
    private val main = Handler(Looper.getMainLooper())
    private var ran = false

    fun start() {
        if (ran) return
        ran = true
        renderer.present(page.out.take())
        page.out.u8(1)
        Thread.sleep(2000)
        for (round in 0 until 12) round(round)
        Log.i("drip", "bench done")
    }

    private fun round(round: Int) {
        val out = page.out
        out.make(TOP, Writer.BOX).put(0, TOP, 2).place(TOP, 0, 0, page.px(400), page.px(900))
        val begin = System.nanoTime()
        // Other rows each time, so that every text is laid out.
        for (i in 0 until 100) page.row(TOP, 2000 + round * 100 + i, i, i * page.rowHeight)
        val written = System.nanoTime()
        val size = out.size
        var before = 0L
        var after = 0L
        var drawn = 0L
        val done = CountDownLatch(1)
        main.post { before = System.nanoTime() }
        val block = out.take()
        val start = System.nanoTime()
        renderer.present(block)
        val read = System.nanoTime()
        main.post {
            after = System.nanoTime()
            renderer.view.viewTreeObserver.registerFrameCommitCallback {
                drawn = System.nanoTime()
                done.countDown()
            }
        }
        done.await()
        fun ms(from: Long, to: Long) = "%.2f".format((to - from) / 1e6)
        Log.i(
            "drip",
            "round $round, $size bytes: write and measure ${ms(begin, written)}, present ${ms(start, read)}, " +
                "views ${ms(before, after)}, drawn after ${ms(start, drawn)} ms",
        )
        out.u8(1).drop(TOP)
        renderer.present(out.take())
        out.u8(1)
        Thread.sleep(300)
    }

    private companion object {
        const val TOP = 90_000
    }
}
