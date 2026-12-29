package plugin.downloads_android

import android.content.ActivityNotFoundException
import android.content.Intent
import drip.plugin.App
import drip.plugin.Call
import drip.plugin.Error
import drip.plugin.Tries
import drip.plugin.withQuery
import java.net.URL
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import plugin.downloads.Download
import plugin.downloads.Downloads
import plugin.downloads.Files
import plugin.downloads.FilesEvents
import plugin.downloads.Limits
import plugin.downloads.Place
import plugin.downloads.State

class DownloadsAnswer(private val app: App) : Downloads {
    override fun start(
        call: Tries<Unit>, url: String, name: String, title: String, to: Place, file_name: String?, headers: Map<String, String>,
        secret_headers: Map<String, String>, cookies: String, form: Map<String, String>?, on_mobile: Boolean, roaming: Boolean, charging: Boolean,
        notice_done: Boolean, query: Map<String, String>, types: List<String>, limits: Limits,
    ) = begin(call, Secrets(secret_headers, cookies, form, query), url, name, headers) {
        val place = if (to == Place.Private) "Private" else "App"
        Load(it, name, title, place, file_name ?: title, url, call.hosts, headers, form != null, on_mobile, roaming, charging, notice_done, limits, types)
    }

    override fun start_public(
        call: Tries<Unit>, url: String, name: String, title: String, file_name: String?, headers: Map<String, String>,
        secret_headers: Map<String, String>, cookies: String, form: Map<String, String>?, on_mobile: Boolean, roaming: Boolean, charging: Boolean,
        notice_done: Boolean, query: Map<String, String>, types: List<String>, limits: Limits,
    ) = begin(call, Secrets(secret_headers, cookies, form, query), url, name, headers) {
        Load(it, name, title, "Public", file_name ?: title, url, call.hosts, headers, form != null, on_mobile, roaming, charging, notice_done, limits, types)
    }

    private fun begin(call: Tries<Unit>, secrets: Secrets, url: String, name: String, headers: Map<String, String>, new: (number: Int) -> Load) = call.work {
        try {
            check(headers, secrets.headers, secrets.cookies)
            URL(url).withQuery(secrets.query)
        } catch (wrong: IllegalArgumentException) {
            return@work call.fail(Error.Failed(wrong.message!!))
        } catch (wrong: Wrong) {
            return@work call.fail(Error.Failed(wrong.message!!))
        }
        Loads.of(app.context).start(name, secrets, new)
        Loads.look()
        call.done(Unit)
    }
}

class FilesAnswer(private val app: App) : Files {
    /** Reads the disk, so not on the engine's thread. */
    private val loads by lazy { Loads.of(app.context) }
    private val events = FilesEvents(app)
    private var next: ScheduledFuture<*>? = null
    private var last: List<Download>? = null
    private val listener: () -> Unit = ::look

    init {
        Loads.look = listener
    }

    @Volatile private var interval: Long? = null

    override fun setup(poll: Long) { interval = poll }

    override fun listening(event: String, yes: Boolean) {
        if (event != "Files.changed") return
        if (yes) {
            Loads.look = listener
            look()
        } else {
            synchronized(this) {
                next?.cancel(false)
                next = null
            }
            if (Loads.look === listener) Loads.look = {}
        }
    }

    override fun remove(call: Call<Unit>, name: String) = call.work {
        loads.remove(name)
        look()
        call.done(Unit)
    }

    override fun open(call: Tries<Unit>, name: String) = call.work {
        val load = loads.find(name)?.takeIf { it.state == State.Done && !loads.places.isGone(it) }
            ?: return@work call.fail(Error.Failed("This file isn't there any more"))
        val intent = Intent(Intent.ACTION_VIEW).setDataAndType(loads.places.address(load), load.type).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        call.main {
            val activity = app.activity ?: return@main call.fail(Error.Denied)
            try {
                activity.startActivity(intent)
                call.done(Unit)
            } catch (_: ActivityNotFoundException) {
                call.fail(Error.Failed("No app on this phone can open this file"))
            } catch (_: SecurityException) {
                call.fail(Error.Failed("This file can't be opened"))
            }
        }
    }

    override fun all(call: Call<List<Download>>) = call.work {
        call.done(loads.look())
        look()
    }

    /** Tells what has changed, and looks again soon while something moves and somebody can see it. */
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
            if (app.activity == null || all.none { it.state == State.Waiting || it.state == State.Loading }) return
            synchronized(this) { next = looks.schedule(::tell, interval ?: return, TimeUnit.MILLISECONDS) }
        } catch (error: Exception) {
            app.trouble("the downloads can't be read: ${error.javaClass.simpleName}")
        }
    }

    private companion object {
        val looks = Executors.newSingleThreadScheduledExecutor { Thread(it, "downloads").apply { isDaemon = true } }
    }
}
