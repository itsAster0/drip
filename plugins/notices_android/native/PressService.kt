package plugin.notices_android

import android.app.NotificationManager
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.app.job.JobWorkItem
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import drip.plugin.Home
import plugin.notices.NoticesEvents
import plugin.notices.Press

/** A button. The notice goes at once, so that the user sees that it worked. */
internal class Pressed : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        context.getSystemService(NotificationManager::class.java).cancel(intent.data!!.pathSegments[0], 1)
        // The app may need longer than Android gives a receiver, such as to send something.
        val job = JobInfo.Builder(0x44724e6f, ComponentName(context, PressService::class.java)).setOverrideDeadline(0).build()
        context.getSystemService(JobScheduler::class.java).enqueue(job, JobWorkItem(intent))
    }
}

/** Gives the presses to the app, one after the other. One that the app didn't get to the end of comes again. */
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
        val item = (if (stopped) null else params.dequeueWork()) ?: return
        val (notice, button) = item.intent.data!!.pathSegments
        val wakes = (application as? Home)?.wakes ?: return params.completeWork(item)
        NoticesEvents.pressed(wakes, Press(notice, button)) {
            main.post {
                if (!stopped) params.completeWork(item)
                next(params)
            }
        }
    }
}
