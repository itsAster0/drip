package plugin.downloads_android

import android.app.Notification
import android.app.Service
import android.app.job.JobParameters
import android.app.job.JobService
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.Handler
import android.os.IBinder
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
                val outcome = if (load != null && load.isOpen) loads(params, loads, load) else Outcome.Done
                Loads.look()
                when {
                    load == null -> main.post { jobFinished(params, false) }
                    outcome == Outcome.Reschedule -> main.post { jobFinished(params, true) }
                    outcome == Outcome.Delay -> main.post {
                        jobFinished(params, false)
                        thread { loads.reschedule(load) }
                    }
                    else -> tell(params, loads, load)
                }
            } catch (_: Exception) {
                // Nothing can be written now, such as on a phone that is full.
                main.post { jobFinished(params, true) }
            }
        }
        return true
    }

    /** Runs one download and reports its outcome. */
    private fun loads(params: JobParameters, loads: Loads, load: Load): Outcome {
        val news = News(this, load)
        if (Build.VERSION.SDK_INT >= 34 && params.isUserInitiatedJob) {
            runCatching { setNotification(params, news.id, news.loading(), JOB_END_NOTIFICATION_POLICY_REMOVE) }.let {}
        } else {
            runCatching { news.show() }.let {}
        }
        val useForeground = load.limits.foreground
        if (useForeground) LoadsForegroundService.begin(this, load)
        val outcome = try {
            Run(this, loads, load) { runCatching { news.show() }.let {} }.load()
        } finally {
            if (useForeground) LoadsForegroundService.end(load.number)
        }
        runCatching { news.gone() }.let {}
        if (load.state == State.Done && load.noticeDone) runCatching { news.done(loads.places.address(load)) }.let {}
        return outcome
    }

    /** The app hears that it's over. When the phone goes off in between, it hears of it again. */
    private fun tell(params: JobParameters, loads: Loads, load: Load) {
        fun told() {
            thread {
                runCatching { loads.change(load) { told = true } }.let {}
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

/**
 * Optional foreground-service promotion for active downloads (`settings downloads { foreground: true }`) on phones that
 * aggressively kill background jobs. Registered in the manifest only when opted in; silently skipped if unavailable.
 */
internal class LoadsForegroundService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val current = synchronized(lock) {
            instance = this
            active.values.firstOrNull()
        }
        val (id, notice) = if (current != null) {
            val news = News(this, current)
            news.id to news.loading()
        } else {
            FALLBACK_ID to News.fallback(this)
        }
        if (!promote(id, notice)) {
            stopSelf()
            return START_NOT_STICKY
        }
        val empty = synchronized(lock) {
            if (active.isEmpty()) {
                if (instance === this) instance = null
                promoted = false
                foregroundId = 0
                true
            } else {
                promoted = true
                foregroundId = id
                false
            }
        }
        if (empty) {
            runCatching { stopForeground(STOP_FOREGROUND_REMOVE) }.let {}
            stopSelf()
        }
        return START_NOT_STICKY
    }

    private fun promote(id: Int, notice: Notification): Boolean = try {
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(id, notice, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(id, notice)
        }
        true
    } catch (_: IllegalStateException) {
        false
    } catch (_: SecurityException) {
        false
    }

    private fun refresh() {
        val next = synchronized(lock) { active.values.firstOrNull() }
        if (next == null) {
            finish()
            return
        }
        val news = News(this, next)
        if (promote(news.id, news.loading())) {
            synchronized(lock) { foregroundId = news.id }
        }
    }

    private fun finish() {
        synchronized(lock) {
            if (instance === this) {
                instance = null
                promoted = false
                foregroundId = 0
            }
        }
        runCatching { stopForeground(STOP_FOREGROUND_REMOVE) }.let {}
        stopSelf()
    }

    override fun onTimeout(startId: Int) = finish()
    override fun onTimeout(startId: Int, fgsType: Int) = finish()

    override fun onDestroy() {
        synchronized(lock) {
            if (instance === this) {
                instance = null
                promoted = false
                foregroundId = 0
            }
        }
        super.onDestroy()
    }

    companion object {
        private const val FALLBACK_ID = Loads.FIRST - 1
        private val lock = Any()
        private val active = LinkedHashMap<Int, Load>()
        private var instance: LoadsForegroundService? = null
        private var promoted = false
        private var foregroundId = 0

        /** Visible to tests to verify foreground-service promotion actually took place. */
        internal val isPromoted: Boolean get() = synchronized(lock) { promoted }

        fun begin(context: Context, load: Load) {
            val needStart = synchronized(lock) {
                active[load.number] = load
                instance == null
            }
            if (!needStart) return
            val app = context.applicationContext
            // Falls back silently when `settings downloads { foreground: true }` is off (service not in manifest)
            // or Android 12+ refuses background foreground-service starts.
            val started = runCatching {
                app.startForegroundService(Intent(app, LoadsForegroundService::class.java).putExtra("load", load.number)) != null
            }.getOrDefault(false)
            if (!started) synchronized(lock) { active.remove(load.number) }
        }

        fun end(number: Int) {
            val (svc, needRefresh, empty) = synchronized(lock) {
                active.remove(number)
                val cur = instance
                val id = Loads.FIRST + number
                Triple(cur, cur != null && foregroundId == id && active.isNotEmpty(), active.isEmpty())
            }
            if (svc == null) return
            if (empty) {
                Handler(Looper.getMainLooper()).post {
                    val shouldStop = synchronized(lock) {
                        if (active.isEmpty() && instance === svc) {
                            instance = null
                            promoted = false
                            foregroundId = 0
                            true
                        } else {
                            false
                        }
                    }
                    if (shouldStop) {
                        runCatching { svc.stopForeground(STOP_FOREGROUND_REMOVE) }.let {}
                        svc.stopSelf()
                    }
                }
            } else if (needRefresh) {
                Handler(Looper.getMainLooper()).post { svc.refresh() }
            }
        }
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
