package plugin.widgets_android

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.app.job.JobWorkItem
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import drip.plugin.Home
import plugin.widgets.Press
import plugin.widgets.WidgetsEvents

/** What Android tells about one widget. `drip native` writes a class with this for each. */
abstract class OnHomeScreen(private val name: String) : AppWidgetProvider() {
    /** It's new there, the phone was started again, or the app is another one. */
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) = goes(context) {
        // The user can put it there before the app was ever open.
        it.learns(setOf(name))
        it.showAll()
        it.drawSoon()
    }

    override fun onAppWidgetOptionsChanged(context: Context, manager: AppWidgetManager, id: Int, options: Bundle) = onUpdate(context, manager, intArrayOf(id))

    /** The last one is gone. */
    override fun onDisabled(context: Context) = goes(context) { it.forgets(name) }
}

/** The time for the next scene, or another clock. */
internal class Turns : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) = goes(context) {
        it.turns()
        // Another language or zone shows other texts.
        if (intent.action != null) it.drawSoon()
    }
}

/** Android waits for it, but not on the main thread. */
private fun BroadcastReceiver.goes(context: Context, work: (Shelf) -> Unit) {
    val pending = goAsync()
    Shelf.later.execute {
        try {
            work(Shelf.of(context))
        } finally {
            // There is none when somebody else calls the receiver.
            pending?.finish()
        }
    }
}

/** Draws all widgets that are on the home screen, one after the other. Also when the app is closed. */
internal class DrawService : JobService() {
    override fun onStartJob(params: JobParameters): Boolean {
        val wakes = (application as? Home)?.wakes ?: return false
        Shelf.later.execute {
            try {
                val shelf = Shelf.of(this)
                busy = true
                fun next(names: List<String>) {
                    val name = names.firstOrNull()
                    if (name == null) {
                        busy = false
                        // Something came while it was at it.
                        if (again.also { again = false }) shelf.drawSoon()
                        return jobFinished(params, false)
                    }
                    // With a bug or without the network, the last picture stays until the next reason to draw.
                    wakes.job(name) { next(names.drop(1)) }
                }
                next(shelf.placed())
            } catch (_: Exception) {
                busy = false
                runCatching { jobFinished(params, false) }.let {}
            }
        }
        return true
    }

    /** The app can't stop in the middle, so it goes on for as long as the phone lets it. */
    override fun onStopJob(params: JobParameters) = false

    companion object {
        @Volatile private var busy = false
        @Volatile private var again = false

        /** Then it begins once more when it's done. */
        fun isBusy() = busy.also { if (it) again = true }
    }
}

/** A tap on a part that runs something. */
internal class Pressed : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val segments = intent.data?.pathSegments
        if (segments == null || segments.size < 2) return
        // The app may need longer than Android gives a receiver, such as to send something.
        val jobs = context.getSystemService(JobScheduler::class.java)
        val service = ComponentName(context, PressService::class.java)
        val item = JobWorkItem(intent)
        if (Build.VERSION.SDK_INT >= 31) {
            val hurried = runCatching {
                val job = JobInfo.Builder(Shelf.JOB + 1, service).setExpedited(true).build()
                jobs.enqueue(job, item) == JobScheduler.RESULT_SUCCESS
            }
            if (hurried.getOrDefault(false)) return
        }
        runCatching {
            val job = JobInfo.Builder(Shelf.JOB + 1, service).setOverrideDeadline(0).build()
            jobs.enqueue(job, item)
        }.let {}
    }
}

/** Gives the taps to the app, one after the other. One that the app didn't get to the end of comes again. The widgets are drawn after each. */
internal class PressService : JobService() {
    private val main = Handler(Looper.getMainLooper())
    private var stopped = false

    override fun onStartJob(params: JobParameters): Boolean {
        stopped = false
        next(params)
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean {
        stopped = true
        return true
    }

    private fun next(params: JobParameters) {
        // Without one, Android ends the job.
        val item = (if (stopped) null else runCatching { params.dequeueWork() }.getOrNull()) ?: return
        val segments = item.intent.data?.pathSegments
        val wakes = (application as? Home)?.wakes
        if (segments == null || segments.size < 2 || wakes == null) {
            runCatching { params.completeWork(item) }.let {}
            return next(params)
        }
        val (widget, button) = segments
        WidgetsEvents.pressed(wakes, Press(widget, button)) {
            main.post {
                if (!stopped) runCatching { params.completeWork(item) }.let {}
                next(params)
            }
        }
    }
}
