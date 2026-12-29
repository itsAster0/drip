package plugin.os

import android.app.Notification
import android.app.NotificationManager
import android.app.Service
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.app.job.JobWorkItem
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import drip.plugin.Home

// What Android starts by its name, also when the app is closed. None of these knows what for: a script has asked Android for it, and hears of it
// with `on Os.woken`.

/** For a `PendingIntent` or an alarm, and for what the manifest of the app or of a plugin lets the system tell it. */
open class Waking : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        // The user sees that the button of a notice worked, before the script runs.
        intent.getStringExtra("takes")?.let { context.getSystemService(NotificationManager::class.java).cancel(it, 1) }
        // The script may need longer than Android gives a receiver.
        val jobs = context.getSystemService(JobScheduler::class.java)
        val item = JobWorkItem(intent)
        val job = JobInfo.Builder(PASSED_ON, ComponentName(context, Works::class.java))
        // Right after an alarm, one that hurries also runs while the phone sleeps. Android allows only so much of it for each app.
        if (Build.VERSION.SDK_INT >= 31 && jobs.enqueue(job.setExpedited(true).build(), item) == JobScheduler.RESULT_SUCCESS) return
        val later = JobInfo.Builder(PASSED_ON, ComponentName(context, Works::class.java)).setOverrideDeadline(0)
        @Suppress("DEPRECATION")
        if (Build.VERSION.SDK_INT in 28..30) later.setImportantWhileForeground(true)
        jobs.enqueue(later.build(), item)
    }
}

/** What the number of the job for a [Waking] is. A script picks others for its own. */
private const val PASSED_ON = 0x44724f73

/** Gives the app what a [Waking] got, one after the other, and each job that a script has planned with a `JobInfo`. */
internal class Works : JobService() {
    private val main = Handler(Looper.getMainLooper())
    private val running = HashSet<Int>()

    override fun onStartJob(params: JobParameters): Boolean {
        val wakes = (application as? Home)?.wakes ?: return false
        running += params.jobId
        if (params.jobId == PASSED_ON) next(params) else {
            val extras = params.extras
            OsEvents.woken(wakes, Woken(Waker.Job, extras.getString("name").orEmpty(), "", pairs(extras))) {
                // A script that wants another try plans another job. One that ended with a bug would only do it again.
                main.post { if (running.remove(params.jobId)) jobFinished(params, false) }
            }
        }
        return true
    }

    /** The time is over, or what it waited for is gone. The script can't stop in the middle, so it goes on for as long as the phone lets it. */
    override fun onStopJob(params: JobParameters): Boolean {
        running -= params.jobId
        return true
    }

    private fun next(params: JobParameters) {
        // Without one, Android ends the job.
        val item = (if (params.jobId in running) unlessOver { params.dequeueWork() } else null) ?: return
        val wakes = (application as Home).wakes
        OsEvents.woken(wakes, woken(Waker.Broadcast, item.intent)) {
            main.post {
                if (params.jobId in running) unlessOver { params.completeWork(item) }
                next(params)
            }
        }
    }

    /** Android has ended the job already, and tells it only after this. What is left comes again with the next one. */
    private fun <T> unlessOver(run: () -> T): T? = try {
        run()
    } catch (_: SecurityException) {
        null
    }
}

/**
 * Keeps the app running while the user sees a notice about it, such as for a route. The manifest of the app names it, with what it's for. The
 * `Intent` that starts it has the `Notification` as `notice`, and the kind of the service as `kind`.
 */
class Staying : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, number: Int): Int {
        @Suppress("DEPRECATION")
        val notice = intent?.getParcelableExtra<Notification>("notice")
        val kind = intent?.getIntExtra("kind", 0) ?: 0
        if (notice == null) stopSelf() else if (Build.VERSION.SDK_INT >= 29 && kind != 0) startForeground(PASSED_ON, notice, kind) else startForeground(PASSED_ON, notice)
        // After the app was stopped, a script has to ask for it again.
        return START_NOT_STICKY
    }

    override fun onTimeout(number: Int) = over()
    override fun onTimeout(number: Int, kind: Int) = over()

    /** Android gives some kinds only so much time, and ends an app that goes on. */
    private fun over() {
        stopSelf()
        val wakes = (application as? Home)?.wakes ?: return
        OsEvents.woken(wakes, Woken(Waker.Service, "timeout", "", emptyMap())) {}
    }
}

private fun woken(by: Waker, intent: Intent) = Woken(by, intent.action.orEmpty(), intent.dataString.orEmpty(), pairs(intent.extras ?: Bundle.EMPTY))

/** Another app may have put something in it that nobody can read here. */
private fun pairs(extras: android.os.BaseBundle) = try {
    (told(extras) as Value.Pairs).value
} catch (_: RuntimeException) {
    emptyMap()
}
