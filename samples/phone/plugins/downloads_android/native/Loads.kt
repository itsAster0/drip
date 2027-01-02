package plugin.downloads_android

import android.app.job.JobInfo
import android.app.job.JobScheduler
import android.content.ComponentName
import android.content.Context
import android.os.Build
import android.os.PersistableBundle
import android.util.AtomicFile
import drip.plugin.Sealed
import java.io.File
import java.io.IOException
import org.json.JSONObject
import plugin.downloads.Download
import plugin.downloads.Limits
import plugin.downloads.State
import plugin.downloads.Why

/** Those of a download that began before each had its own. */
// fixed: the app that began it had these
private val first = Limits(connect = 15_000, wait = 30_000, redirects = 5, tries = 10, quick = 1, retry = 1000, save = 5000, progress = 1000, notice = 120_000, http_engine = false, foreground = false)

/** One download, as it's on the disk. What it needs from a script is in there only until it's over. */
internal class Load(
    val number: Int,
    val name: String,
    val title: String,
    /** `App`, `Private` or `Public`. */
    val to: String,
    /** What the script wants, and later what it is. */
    var fileName: String,
    val url: String,
    /** Which servers it may be sent on to. */
    val hosts: List<String>,
    val headers: Map<String, String>,
    val isPost: Boolean,
    val onMobile: Boolean,
    val roaming: Boolean,
    val charging: Boolean,
    val noticeDone: Boolean,
    val limits: Limits,
    val types: List<String> = emptyList(),
) {
    var why: Why? = null
    var state: State = State.Waiting

    /** So much of it is surely on the disk while it loads, and all of it at the end. */
    var loaded = 0L
    var size: Long? = null

    /** The version of the file at the server, when parts of it can be put together. */
    var tag: String? = null
    /** Fallback `If-Range` validator when the server sends `Last-Modified` without a strong `ETag`. */
    var lastModified: String? = null
    var type: String? = null

    /** Earliest epoch millisecond for the next try when a server sent `Retry-After`. */
    var retryAt = 0L

    /** The address of one in the phone's Downloads, or its path up to Android 9. */
    var public: String? = null

    /** A form was sent, so the server may have done something about it. */
    var sent = false

    /** How often it broke off since something came. */
    var tries = 0

    /** Whether the app has heard of its end. */
    var told = false

    /** How far it is now, without a word on the disk. */
    @Volatile var shown = 0L

    val isOpen get() = state == State.Waiting || state == State.Loading
}

/** What goes to the first server alone. In a file of its own, which is gone as soon as the download is over. */
internal class Secrets(val headers: Map<String, String>, val cookies: String, val form: Map<String, String>?, val query: Map<String, String> = emptyMap())

/** All downloads of this app, on the disk after each change. Android's `JobScheduler` runs them, one job for each. */
internal class Loads private constructor(private val context: Context) {
    private val home = File(context.noBackupFilesDir, "downloads").apply { mkdirs() }
    private val file = AtomicFile(File(home, "list"))
    private val sealed = Sealed(File(home, "key"))
    private val jobs = context.getSystemService(JobScheduler::class.java)
    private val all = ArrayList<Load>()

    /** Never the same again, or a new one could meet what is left of an old one. */
    private var next = 1

    /** Those that load now. */
    private val runs = HashMap<Int, Run>()

    val places = Places(context, home)

    init {
        read()
        // The phone can go off between two steps.
        val there = all.mapTo(HashSet()) { it.number }
        home.listFiles().orEmpty().filter { it.name.startsWith(SECRET) && it.name.removePrefix(SECRET).toIntOrNull() !in there }.forEach { it.delete() }
        for (load in all) if (!load.isOpen) secret(load.number).delete()
        places.sweep(there)
        for (load in all) if (load.state == State.Loading) load.state = State.Waiting
        plan()
    }

    /** Throws an [IOException] when it can't be written down. */
    @Synchronized
    fun start(name: String, secrets: Secrets, new: (number: Int) -> Load) {
        if (all.any { it.name == name && it.isOpen }) return
        remove(name)
        val load = new(next++)
        if (secrets.headers.isNotEmpty() || secrets.cookies != "" || secrets.form != null || secrets.query.isNotEmpty()) keep(load.number, secrets)
        all += load
        try {
            write()
        } catch (error: IOException) {
            all -= load
            secret(load.number).delete()
            throw error
        }
        plan()
    }

    /** Stops it, and deletes the file, also a half one. */
    @Synchronized
    fun remove(name: String) {
        val load = all.firstOrNull { it.name == name } ?: return
        all -= load
        jobs.cancel(FIRST + load.number)
        runs.remove(load.number)?.stop()
        News.gone(context, load)
        // Before the list: a phone that is full can't write that until something is gone.
        secret(load.number).delete()
        places.delete(load)
        write()
        plan()
    }

    @Synchronized
    fun all(): List<Download> = all.map(::shown)

    /** Forgets those whose file the user has taken away. Slower than [all], so only when the app looks anew. */
    @Synchronized
    fun look(): List<Download> {
        val gone = all.filter { it.state == State.Done && places.isGone(it) }
        if (gone.isNotEmpty()) {
            all.removeAll(gone.toSet())
            gone.forEach { News.gone(context, it) }
            write()
        }
        plan()
        return all()
    }

    fun shown(load: Load) = Download(load.name, load.title, load.state, if (load.isOpen) maxOf(load.shown, load.loaded) else load.loaded, load.size, load.why)

    @Synchronized
    fun find(number: Int) = all.firstOrNull { it.number == number }

    @Synchronized
    fun find(name: String) = all.firstOrNull { it.name == name }

    // For the one that loads it.

    /** Gives `false` when somebody removed it before. */
    fun begins(run: Run): Boolean {
        // Android can begin a job again before the last one is at its end.
        synchronized(this) { runs.put(run.load.number, run) }?.run {
            stop()
            await()
        }
        return change(run.load) { state = State.Loading }
    }

    @Synchronized
    fun stop(number: Int) {
        runs[number]?.stop()
    }

    @Synchronized
    fun ends(run: Run) {
        if (runs[run.load.number] === run) runs -= run.load.number
    }

    /** On the disk when it comes back. Gives `false` when somebody removed it meanwhile. */
    @Synchronized
    fun change(load: Load, how: Load.() -> Unit): Boolean {
        if (load !in all) return false
        load.how()
        write()
        if (!load.isOpen) secret(load.number).delete()
        return true
    }

    @Synchronized
    fun secrets(load: Load): Secrets {
        val file = secret(load.number)
        if (!file.exists()) return Secrets(emptyMap(), "", null)
        val it = JSONObject(sealed.open(AtomicFile(file).readFully()).decodeToString())
        check(it.getInt("number") == load.number)
        return Secrets(it.getJSONObject("headers").texts(), it.getString("cookies"), it.optJSONObject("form")?.texts(), it.getJSONObject("query").texts())
    }

    private fun secret(number: Int) = File(home, "$SECRET$number")

    private fun keep(number: Int, secrets: Secrets) {
        val it = JSONObject().put("headers", JSONObject(secrets.headers)).put("cookies", secrets.cookies)
        it.put("form", secrets.form?.let { form -> JSONObject(form) }).put("query", JSONObject(secrets.query)).put("number", number)
        AtomicFile(secret(number)).put(sealed.seal(it.toString().encodeToByteArray()))
    }

    /** Gives each that waits a job, also when Android has thrown it away, as it does when the user ends the app in the settings. */
    @Synchronized
    fun plan() {
        val waiting = all.filter { (it.isOpen || !it.told) && it.number !in runs }
        if (waiting.isEmpty()) return
        val there = runCatching { jobs.allPendingJobs.mapTo(HashSet()) { it.id } }.getOrElse { return }
        for (load in waiting) if (FIRST + load.number !in there) schedule(load)
    }

    /** Schedules (or replaces) the job for one waiting download, e.g. with a `Retry-After` minimum latency. */
    @Synchronized
    fun reschedule(load: Load) {
        if (load in all && (load.isOpen || !load.told) && load.number !in runs) schedule(load)
    }

    private fun schedule(load: Load) {
        fun job() = JobInfo.Builder(FIRST + load.number, ComponentName(context, LoadsService::class.java)).setPersisted(true)
            .setExtras(PersistableBundle().apply { putInt("load", load.number) })
            .setRequiredNetworkType(
                when {
                    !load.isOpen -> JobInfo.NETWORK_TYPE_NONE
                    !load.onMobile -> JobInfo.NETWORK_TYPE_UNMETERED
                    load.roaming -> JobInfo.NETWORK_TYPE_ANY
                    else -> JobInfo.NETWORK_TYPE_NOT_ROAMING
                },
            )
        val wait = if (load.isOpen && load.retryAt > 0L) (load.retryAt - System.currentTimeMillis()).coerceIn(0L, MAX_RETRY_AFTER_MS) else 0L
        // Android takes one that the user began only while the app is open, and it may not wait for the charger or a minimum latency.
        // It also has only so many places for each app. What finds none waits for the next `plan`.
        if (Build.VERSION.SDK_INT >= 34 && load.isOpen && !load.charging && wait == 0L) {
            val began = runCatching { jobs.schedule(job().setUserInitiated(true).build()) == JobScheduler.RESULT_SUCCESS }
            if (began.getOrDefault(false)) return
        }
        val planned = job().setRequiresCharging(load.charging && load.isOpen)
        if (wait > 0L) planned.setMinimumLatency(wait)
        runCatching { jobs.schedule(planned.build()) }.let {}
    }

    // The list on the disk.

    private fun read() {
        // One that is damaged is as none: its files go too, and what the app still wants it begins again.
        val saved = runCatching { JSONObject(file.readFully().decodeToString()) }.getOrNull() ?: return
        next = saved.optInt("next", 1).coerceAtLeast(1)
        val list = saved.optJSONArray("all") ?: return
        for (at in 0 until list.length()) runCatching {
            all += list.getJSONObject(at).run {
                fun number(key: String) = if (has(key) && !isNull(key)) getLong(key) else null
                fun text(key: String) = if (has(key) && !isNull(key)) getString(key) else null
                Load(
                    getInt("number"), getString("name"), getString("title"), getString("to"), getString("file"), optString("url"),
                    optString("hosts").split(' '), optJSONObject("headers")?.texts() ?: emptyMap(), getBoolean("post"), getBoolean("mobile"),
                    getBoolean("roaming"), getBoolean("charging"), getBoolean("notice"),
                    optJSONObject("limits")?.run {
                        Limits(
                            getLong("connect"), getLong("wait"), getLong("redirects"), getLong("tries"), getLong("quick"), getLong("retry"),
                            getLong("save"), getLong("progress"), getLong("notice"), optBoolean("http_engine", false), optBoolean("foreground", false),
                        )
                    } ?: first,
                    optJSONArray("types")?.let { types -> List(types.length()) { types.getString(it) } }.orEmpty(),
                ).also {
                    it.state = when (getString("state")) {
                        "Done" -> State.Done
                        "Failed" -> State.Failed
                        else -> State.Waiting
                    }
                    if (it.state == State.Failed) it.why = when (text("why")) {
                        "status" -> Why.Status(getLong("status"))
                        "type" -> Why.WrongType
                        "space" -> Why.NoSpace
                        else -> Why.Other
                    }
                    it.loaded = getLong("loaded")
                    it.size = number("size")
                    it.tag = text("tag")
                    it.lastModified = optString("last_modified", "").ifEmpty { null }
                    it.type = text("type")
                    it.public = text("public")
                    it.sent = getBoolean("sent")
                    it.tries = getInt("tries")
                    it.told = getBoolean("told")
                    it.retryAt = optLong("retry_at", 0L)
                }
            }
        }.let {}
        next = maxOf(next, all.maxOfOrNull { it.number + 1 } ?: 1)
    }

    private fun write() {
        val list = org.json.JSONArray()
        for (it in all) {
            val one = JSONObject().put("number", it.number).put("name", it.name).put("title", it.title).put("to", it.to).put("file", it.fileName)
            one.put("limits", with(it.limits) {
                JSONObject().put("connect", connect).put("wait", wait).put("redirects", redirects).put("tries", tries)
                    .put("quick", quick).put("retry", retry).put("save", save)
                    .put("progress", progress).put("notice", notice).put("http_engine", http_engine).put("foreground", foreground)
            })
            one.put("post", it.isPost).put("mobile", it.onMobile).put("roaming", it.roaming).put("charging", it.charging).put("notice", it.noticeDone)
            one.put("state", if (it.isOpen) "Waiting" else it.state.toString()).put("loaded", it.loaded).put("size", it.size)
                .put("tag", it.tag).put("last_modified", it.lastModified)
            when (val why = it.why) {
                is Why.Status -> one.put("why", "status").put("status", why.value)
                Why.WrongType -> one.put("why", "type")
                Why.NoSpace -> one.put("why", "space")
                Why.Other, null -> Unit
            }
            one.put("type", it.type).put("public", it.public).put("sent", it.sent).put("tries", it.tries).put("told", it.told)
            if (it.isOpen && it.retryAt > 0L) one.put("retry_at", it.retryAt)
            // An address can be a secret too, such as one that is good for an hour.
            if (it.isOpen && it.types.isNotEmpty()) one.put("types", org.json.JSONArray(it.types))
            if (it.isOpen) one.put("url", it.url).put("hosts", it.hosts.joinToString(" ")).put("headers", JSONObject(it.headers))
            list.put(one)
        }
        file.put(JSONObject().put("next", next).put("all", list).toString().encodeToByteArray())
    }

    companion object {
        /** The first of our numbers for Android's jobs, far from those that people pick and from those of `background_android`. */
        const val FIRST = 0x446F776E
        private const val SECRET = "secret-"

        private var one: Loads? = null

        /** The app and Android's service have the same one. */
        @Synchronized
        fun of(context: Context) = one ?: Loads(context.applicationContext).also { one = it }

        /** Looks what is new, when something has happened. */
        @Volatile var look: () -> Unit = {}
    }
}

private fun JSONObject.texts() = keys().asSequence().associateWith(::getString)

/** All of it or nothing. */
private fun AtomicFile.put(what: ByteArray) {
    val out = startWrite()
    try {
        out.write(what)
        finishWrite(out)
    } catch (error: IOException) {
        failWrite(out)
        throw error
    }
}
