package plugin.downloads_android

import android.app.job.JobParameters
import android.app.job.JobService
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Handler
import android.os.Looper
import drip.plugin.Home
import kotlin.concurrent.thread
import plugin.downloads.FilesEvents
import plugin.downloads.State

/** Android starts it for each download, also when the app is closed. */
internal class LoadsService : JobService() {
    private val main = Handler(Looper.getMainLooper())

    override fun onStartJob(params: JobParameters): Boolean {
        val number = params.extras.getInt("load")
        thread(name = "download") {
            try {
                val loads = Loads.of(this)
                val load = loads.find(number)
                val again = load != null && load.isOpen && loads(params, loads, load)
                Loads.look()
                if (load == null || again) main.post { jobFinished(params, again) } else tell(params, loads, load)
            } catch (_: Exception) {
                // Nothing can be written now, such as on a phone that is full.
                main.post { jobFinished(params, true) }
            }
        }
        return true
    }

    /** Gives `true` when it has to come again. */
    private fun loads(params: JobParameters, loads: Loads, load: Load): Boolean {
        val news = News(this, load)
        if (Build.VERSION.SDK_INT >= 34 && params.isUserInitiatedJob) {
            runCatching { setNotification(params, news.id, news.loading(), JOB_END_NOTIFICATION_POLICY_REMOVE) }
        } else {
            runCatching { news.show() }
        }
        val again = Run(this, loads, load) { runCatching { news.show() } }.load()
        runCatching { news.gone() }
        if (load.state == State.Done && load.noticeDone) runCatching { news.done(loads.places.address(load)) }
        return again
    }

    /** The app hears that it's over. When the phone goes off in between, it hears of it again. */
    private fun tell(params: JobParameters, loads: Loads, load: Load) {
        fun told() {
            thread {
                runCatching { loads.change(load) { told = true } }
                main.post {
                    telling -= load.number
                    jobFinished(params, false)
                }
                loads.plan()
            }
        }
        val home = application as? Home
        // Somebody removed it meanwhile.
        if (home == null || load.isOpen || load.told || loads.find(load.number) == null) return told()
        main.post {
            telling += load.number
            FilesEvents.ended(home.wakes, loads.shown(load)) { told() }
        }
    }

    /** The network is gone, or the time is over. */
    override fun onStopJob(params: JobParameters): Boolean {
        val number = params.extras.getInt("load")
        // The app has heard of it, and goes on with that for as long as the phone lets it. A second run would tell it again.
        if (number in telling) return false
        val byUser = Build.VERSION.SDK_INT >= 31 && params.stopReason == JobParameters.STOP_REASON_USER
        thread {
            val loads = Loads.of(this)
            if (byUser) loads.find(number)?.let { loads.remove(it.name) } else loads.stop(number)
            Loads.look()
        }
        return !byUser
    }

    private companion object {
        /** Those whose end the app hears of now. Only on the main thread. */
        val telling = HashSet<Int>()
    }
}

/** The button on the notification. */
internal class Cancel : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val pending = goAsync()
        val number = intent.getIntExtra("load", 0)
        thread {
            try {
                val loads = Loads.of(context)
                loads.find(number)?.takeIf { it.isOpen }?.let { loads.remove(it.name) }
                Loads.look()
            } catch (_: Exception) {
            } finally {
                pending?.finish()
            }
        }
    }
}
