package plugin.downloads_android

import android.content.ActivityNotFoundException
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import drip.plugin.App
import drip.plugin.Call
import drip.plugin.Error
import drip.plugin.Home
import drip.plugin.Tries
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import plugin.downloads.Download
import plugin.downloads.Downloads
import plugin.downloads.Files
import plugin.downloads.FilesEvents

class DownloadsAnswer(app: App) : Downloads {
    private val loads = Loads(app.context.applicationContext)

    override fun start(call: Tries<Unit>, url: String, name: String, title: String, on_mobile: Boolean, cookies: String) = call.work {
        loads.start(url, name, title, on_mobile, cookies)
        Loads.look()
        call.done(Unit)
    }
}

class FilesAnswer(private val app: App) : Files {
    private val loads = Loads(app.context.applicationContext)
    private val events = FilesEvents(app)
    private val looks = Executors.newSingleThreadScheduledExecutor { Thread(it, "downloads").apply { isDaemon = true } }
    private var next: ScheduledFuture<*>? = null
    private var last: List<Download>? = null

    init {
        Loads.look = ::look
    }

    override fun remove(call: Call<Unit>, name: String) = call.work {
        loads.remove(name)
        look()
        call.done(Unit)
    }

    override fun open(call: Tries<Unit>, name: String) = call.main {
        val activity = app.activity ?: return@main call.fail(Error.Denied)
        val (address, type) = loads.shared(name) ?: return@main call.fail(Error.Failed("This file isn't there any more"))
        try {
            activity.startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(address, type).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
            call.done(Unit)
        } catch (_: ActivityNotFoundException) {
            call.fail(Error.Failed("No app on this phone can open this file"))
        }
    }

    override fun all(call: Call<List<Download>>) = call.work {
        call.done(loads.all())
        look()
    }

    /** Tells what has changed, and looks again soon while something moves and somebody can see it. Android tells nobody how far it is. */
    @Synchronized
    private fun look() {
        next?.cancel(false)
        next = looks.schedule(::tell, 0, TimeUnit.MILLISECONDS)
    }

    private fun tell() {
        try {
            val all = loads.all()
            if (all != last) events.changed(all)
            last = all
            if (app.activity == null || all.none { it.state.isOpen }) return
            synchronized(this) { next = looks.schedule(::tell, 500, TimeUnit.MILLISECONDS) }
        } catch (error: Exception) {
            app.trouble("Android's downloads can't be read: ${error.javaClass.simpleName}")
        }
    }
}

/** Android says that one is over, also while the app is closed. */
internal class Ended : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val number = intent.getLongExtra(android.app.DownloadManager.EXTRA_DOWNLOAD_ID, -1)
        val home = context.applicationContext as? Home ?: return
        val pending = goAsync()
        // Android gives a receiver ten seconds, and what an app does about it can go on for as long as the process stays.
        val main = Handler(Looper.getMainLooper())
        var ended = false
        fun end() {
            if (!ended) pending.finish()
            ended = true
        }
        main.postDelayed(::end, 8000)
        Thread {
            val loads = Loads(context.applicationContext)
            val one = loads.nameOf(number)?.let { name -> loads.all().firstOrNull { it.name == name } }
            main.post { if (one == null || one.state.isOpen) end() else FilesEvents.ended(home.wakes, one) { main.post(::end) } }
        }.start()
    }
}
