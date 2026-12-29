package plugin.frames_android

import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.view.FrameMetrics
import android.view.Window
import drip.plugin.App
import drip.plugin.Call
import plugin.frames.Frames
import plugin.frames.Measured

/** Android tells a thread of ours about each frame, after it is done. So nothing of this runs while the screen is drawn. */
class FramesAnswer(private val app: App) : Frames {
    private class Frame(val at: Long, val took: Long, val late: Boolean)

    // Only on that thread.
    private val version by lazy {
        @Suppress("DEPRECATION")
        app.context.packageManager.getPackageInfo(app.context.packageName, 0).versionName.orEmpty()
    }
    private val frames = ArrayDeque<Frame>()
    private var asked = 0L
    private var measured: Window? = null
    private val thread by lazy { Handler(HandlerThread("frames").apply { start() }.looper) }
    private val listener = Window.OnFrameMetricsAvailableListener { _, one, _ ->
        // The first frame of a window also holds all that opened it.
        if (one.getMetric(FrameMetrics.FIRST_DRAW_FRAME) == 0L) {
            val took = one.getMetric(FrameMetrics.TOTAL_DURATION)
            val most = if (Build.VERSION.SDK_INT >= 31) one.getMetric(FrameMetrics.DEADLINE) else turn
            frames.addLast(Frame(SystemClock.uptimeMillis(), took, took > most))
            forget()
        }
        // fixed: `drip look` and `frames` ask each second, so nobody looks any more
        if (SystemClock.uptimeMillis() - asked > 3000) stop()
    }

    /** How long one frame may take, in nanoseconds. */
    @Volatile private var turn = 16_666_667L // fixed: until the first question says it

    override fun last_second(call: Call<Measured>) = call.main {
        val activity = app.activity
        @Suppress("DEPRECATION")
        // fixed: when there is no screen, and then nothing is measured
        val rate = activity?.windowManager?.defaultDisplay?.refreshRate ?: 60f
        turn = (1e9 / rate).toLong() // fixed: nanoseconds
        val window = activity?.window
        thread.post {
            asked = SystemClock.uptimeMillis()
            if (window != null && measured !== window) {
                stop()
                window.addOnFrameMetricsAvailableListener(listener, thread)
                measured = window
            }
            forget()
            val took = frames.map { it.took / 1e6 }.sorted()
            call.done(
                Measured(
                    shown = frames.size.toLong(),
                    most = Math.round(rate).toLong(),
                    usual = took.getOrElse(took.size / 2) { 0.0 },
                    slowest = took.lastOrNull() ?: 0.0,
                    late = frames.count { it.late }.toLong(),
                    version = version,
                    release = app.info.release,
                ),
            )
        }
    }

    private fun forget() {
        val since = SystemClock.uptimeMillis() - 1000
        while (frames.isNotEmpty() && frames.first().at <= since) frames.removeFirst()
    }

    private fun stop() {
        // A window that is gone has no listeners any more.
        runCatching { measured?.removeOnFrameMetricsAvailableListener(listener) }
        measured = null
        frames.clear()
    }
}
