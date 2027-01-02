package plugin.background_android

import android.app.job.JobParameters
import android.app.job.JobService
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import drip.plugin.Home
import java.util.concurrent.Executors

/** Android starts it for a job, also when the app is closed. */
internal class JobsService : JobService() {
    override fun onStartJob(params: JobParameters): Boolean {
        if (!Plans.isUnlocked(this)) return false
        val name = params.extras.getString("job") ?: return false
        val wakes = (application as? Home)?.wakes ?: return false
        // Android may ask twice: for its time and for a moment, or again after it lost patience. One run is the answer to all.
        waiting[name]?.let {
            it += this to params
            return true
        }
        waiting[name] = arrayListOf(this to params)
        wakes.job(name) { why -> main.post { ended(name, why == null) } }
        return true
    }

    /** The time is over, or the network is gone. The app can't stop in the middle, so the run goes on for as long as the phone lets it. */
    override fun onStopJob(params: JobParameters): Boolean {
        val name = params.extras.getString("job") ?: return false
        waiting[name]?.removeAll { it.second.jobId == params.jobId }
        return Plans.isUnlocked(this) && Plans.of(this).has(name)
    }

    private fun ended(name: String, well: Boolean) {
        // One that is gone from the app would fail for ever.
        val again = !well && Plans.isUnlocked(this) && Plans.of(this).has(name)
        for ((service, params) in waiting.remove(name).orEmpty()) service.jobFinished(params, again)
    }

    private companion object {
        /** Who waits for each job that runs. Only on the main thread. */
        val waiting = HashMap<String, ArrayList<Pair<JobsService, JobParameters>>>()
        val main = Handler(Looper.getMainLooper())
    }
}

/** One after the other, for everything that reads or writes the plans. */
internal val later = Executors.newSingleThreadExecutor { run -> Thread(run, "jobs").apply { isDaemon = true } }

/** An alarm, a restart (including before first unlock), a new version of the app, or another clock. */
internal class Moments : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        // It reads and writes a file, so not on the main thread.
        val pending = goAsync()
        later.execute {
            try {
                Plans.of(context).look()
            } finally {
                pending.finish()
            }
        }
    }
}
