package drip.plugin

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.view.View
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit

/**
 * Why something failed, as in the language. `Offline`, `Denied` and `Full` promise that nothing happened, so a script may do it again.
 * When that isn't sure, it's one of the others.
 */
sealed interface Error {
    data object Offline : Error
    data object TimedOut : Error
    data object Denied : Error
    data object Full : Error

    /** With a text for the user. */
    data class Failed(val text: String) : Error
}

/** The engine, as the plugins see it. All of it can be called on any thread. */
interface Outlet {
    /** Local audience test. A host without release facts can't match. */
    fun fits(key: ByteArray, share: Int, rule: ByteArray): Boolean = false

    fun answer(call: Long, results: List<Any?>)
    fun happened(event: String, inputs: List<Any?>)

    /** For the developer. No value of the user may be in it. */
    fun trouble(why: String)
}

/**
 * Something that the app made with a word of a plugin, such as `job Sync(every: 2h) { }`. [word] is `background.job`, [name] is `main.Sync`, and
 * [fields] has what is one plain value in its record. One that is `nil` isn't there. A release can bring other fields, so nothing is sure to be.
 */
data class Word(val word: String, val name: String, val fields: Map<String, Any?>)

/** The app as something that Android can wake without a screen. The `AppEngine` is one. */
interface Wakes {
    /**
     * Runs what the app made with a word, by the name of the [Word]. It may take [most] milliseconds. [done] hears of it once, on any thread, when
     * what it saved is on the disk: with null, or with the reason why it didn't work, which can be a text of the app and belongs in no log.
     */
    fun job(name: String, most: Long = LONGEST, done: (why: String?) -> Unit)

    /**
     * Something that each `on` of the app for this [event] hears, such as a button on a notification. The interfaces that `drip native` writes
     * call this with the right type. [done] hears of it once, as in [job], when all of them are over.
     */
    fun happened(event: String, inputs: List<Any?>, most: Long = LONGEST, done: (why: String?) -> Unit)

    companion object {
        /** Android gives a job ten minutes, and the engine needs some time to write everything. */
        const val LONGEST = 9 * 60_000L
    }
}

/** The `Application` of an app with a plugin that wakes it. Android makes that one first, also when it only starts a service. */
interface Home {
    val wakes: Wakes
}

/** With the types of an effect. */
fun <T> Wakes.happened(event: String, kind: Kind<T>, value: T, done: (why: String?) -> Unit) =
    happened(event, Slots().also { kind.write(value, it) }.toList(), done = done)

/** Read-only facts about the running app, for plugins that observe its life. */
class AppInfo(
    val id: String,
    val release: Long = 0,
    val build: String = "",
    val channel: String = "",
    val server: String? = null,
    val undone: List<Long> = emptyList(),
    val hasScreen: Boolean = true,
    /** This sync follows a release server notification. */
    val published: Boolean = false,
)

/**
 * Hears how an app starts, runs and ends, for any plugin. All callbacks run off the engine and main threads, in order, and are guarded
 * against exceptions. `onSync` runs on the background thread of an update look right after it ends.
 */
interface AppObserver {
    fun onStart(info: AppInfo) {}
    fun onShown(info: AppInfo) {}
    fun onWell(info: AppInfo) {}
    /** Peak heap band (0 below 32 MB, then 64, 96, 128 and 4 above), a warning and a lower phone cap. */
    fun onMemory(band: Int, warned: Boolean, lowered: Boolean) {}
    /** [bug] holds only the bug kind and source location numbers (e.g. `Range 3:7 0:2`), never any script or private value. */
    fun onBug(bug: String, release: String) {}
    /** [kind] is one of the stable names `Engine`, `OutOfMemory`, `StackOverflow`, `UnsatisfiedLink`, `Security`, `Error` or `Runtime` (never an obfuscated class name or message). */
    fun onFailed(kind: String) {}
    fun onSync(info: AppInfo) {}
}

/** Built lazily by the engine whenever [App.info] is read. */
internal interface InfoSource {
    fun appInfo(): AppInfo
}

/**
 * What scripts may name of Android: packages such as `android.webkit`, and classes. `drip native` writes it from the settings of the app, so it's a
 * part of the APK, and an update over the air can't change it. [never] counts before everything else, and `all` in [allowed] stands for the rest.
 */
class AndroidNames(private val allowed: List<String>, private val always: List<String>, private val never: List<String>) {
    private val known = java.util.concurrent.ConcurrentHashMap<String, Boolean>()

    /** Whether it may use this class. */
    fun may(type: String): Boolean = known.getOrPut(type) {
        never.none { type.isIn(it) } && ("all" in allowed || always.any { type.isIn(it) } || allowed.any { type.isIn(it) })
    }

    private fun String.isIn(entry: String) = startsWith(entry) && (length == entry.length || this[entry.length] == '.' || this[entry.length] == '$')
}

/** The app that a plugin is in. There is one for each engine. */
class App(base: Context) {
    private val baseContext: Context = base

    /** Scaled display context while creating or updating a native plugin view, or null outside view calls. */
    @Volatile
    var displayContext: Context? = null

    val context: Context
        get() = displayContext ?: baseContext
    /** The screen of the app while there is one. An engine that works for a job has none. */
    @Volatile
    var activity: Activity? = null

    /** What is known of the running app and release. Built on demand when read. */
    val info: AppInfo
        get() = (if (::outlet.isInitialized) outlet as? InfoSource else null)?.appInfo() ?: AppInfo(context.packageName)

    /** For a plugin that lets scripts use Android by its names. Null when the app has none. */
    @Volatile
    var names: AndroidNames? = null
        internal set

    /** The engine puts itself here before it starts. */
    lateinit var outlet: Outlet

    internal val handler = Handler(Looper.getMainLooper())
    private val calls = HashMap<Long, Waiting>()
    @Volatile
    private var observers: ArrayList<AppObserver>? = null
    private var events: ArrayDeque<() -> Unit>? = null
    private var draining = false

    private class Waiting {
        /** What it opened may still be open. */
        var answered = false
        val onCancel = ArrayList<() -> Unit>()
    }

    @Volatile
    private var servers: List<(Boolean) -> Unit>? = null

    /** On the main thread. No host, URL or other request data crosses between plugins. */
    fun hearServers(hear: (Boolean) -> Unit): () -> Unit {
        servers = servers.orEmpty() + hear
        return { servers = (servers.orEmpty() - hear).ifEmpty { null } }
    }

    /** Called from any thread. A connection failure is a hint, never a claim about all servers. */
    fun serverAnswered(yes: Boolean) {
        val listeners = servers ?: return
        main {
            for (hear in listeners) if (servers?.contains(hear) == true) guard("a server listener") { hear(yes) }
        }
    }

    private var visible = false
    private var cleanups: MutableList<() -> Unit>? = null

    /** On the main thread, start only in front. Return what to run once when hidden or when the engine ends. */
    fun whileVisible(start: () -> (() -> Unit)) {
        check(Looper.myLooper() == Looper.getMainLooper())
        if (!visible) return
        val stop = start()
        (cleanups ?: ArrayList<() -> Unit>().also { cleanups = it }).add(stop)
    }

    internal fun visibility(shown: Boolean) {
        visible = shown
        if (shown) return
        val stops = cleanups ?: return
        cleanups = null
        for (stop in stops) guard("a plugin that stops listening", stop)
    }

    @Volatile
    private var resting: List<(String?) -> Unit> = emptyList()

    /**
     * For what shows something of the app elsewhere, such as on the home screen. [hear] gets null when the user leaves the app, and the name of a
     * job or an event that Android woke the app for, such as `main.Sync`, when that is over and nobody sees the app. All is on the disk then. It
     * has to return at once.
     */
    fun whenAtRest(hear: (work: String?) -> Unit) = synchronized(this) { resting = resting + hear }

    internal fun rests(work: String?) {
        for (hear in resting) guard("a plugin that hears when the app rests") { hear(work) }
    }

    /** Registers an observer for the life of this engine. */
    fun observe(observer: AppObserver) {
        synchronized(this) {
            val list = observers ?: ArrayList<AppObserver>().also { observers = it }
            if (observer !in list) list += observer
        }
    }

    internal val hasObservers get() = observers != null

    /** Runs [work] for each observer off the engine and main threads, keeping order. Allocates nothing without observers. */
    internal fun dispatch(work: (AppObserver) -> Unit) {
        val list = synchronized(this) { observers?.toList() } ?: return
        val start = synchronized(this) {
            val q = events ?: ArrayDeque<() -> Unit>().also { events = it }
            q.addLast { for (o in list) guard("an observer") { work(o) } }
            if (draining) false else { draining = true; true }
        }
        if (start) threads.execute {
            while (true) {
                val next = synchronized(this) { events?.removeFirstOrNull() ?: run { draining = false; return@execute } }
                next()
            }
        }
    }

    /** Called on the update look's background thread after it finishes. */
    internal fun syncNow(info: AppInfo) {
        val list = synchronized(this) { observers?.toList() } ?: return
        for (o in list) guard("an observer") { o.onSync(info) }
    }

    /** Runs the block on the main thread, where Android's views belong. */
    fun main(run: () -> Unit) {
        handler.post(run)
    }

    /** For the developer. No value of the user may be in it. */
    fun trouble(why: String) = outlet.trouble(why)

    /** A stable share of phones matching a release rule. Call off the main thread. No facts leave the phone. */
    fun fits(key: ByteArray, share: Int, rule: ByteArray = byteArrayOf()) = outlet.fits(key, share, rule)

    /** The interfaces that `drip native` writes call this with the right type. */
    fun <T> happened(event: String, kind: Kind<T>, value: T) = outlet.happened(event, Slots().also { kind.write(value, it) }.toList())

    internal fun begins(call: Long) = synchronized(calls) { calls[call] = Waiting() }

    internal fun answer(call: Long, stays: Boolean, results: List<Any?>) {
        synchronized(calls) {
            val waiting = calls[call] ?: return
            if (waiting.answered) return
            waiting.answered = true
            // What is open can still be closed.
            if (!stays) calls.remove(call)
        }
        outlet.answer(call, results)
    }

    internal fun onCancel(call: Long, run: () -> Unit) {
        synchronized(calls) {
            calls[call]?.let {
                it.onCancel += run
                return
            }
        }
        guard("a plugin that closes something", run)
    }

    internal fun cancelled(call: Long) {
        val waiting = synchronized(calls) { calls.remove(call) } ?: return
        for (run in waiting.onCancel) guard("a plugin that closes something", run)
    }

    /** Cleans up an unanswered call after a crash, running registered cancel hooks before sending any failure answer. */
    internal fun crashed(call: Long, results: List<Any?>? = null) {
        val waiting = synchronized(calls) {
            val it = calls[call] ?: return
            if (it.answered) return
            it.answered = true
            calls.remove(call)
        } ?: return
        for (run in waiting.onCancel) guard("a plugin that closes something", run)
        if (results != null) outlet.answer(call, results)
    }

    /** The engine is over, so everything that is still open is closed. */
    internal fun ended() {
        main { visibility(false) }
        synchronized(calls) { calls.keys.toList() }.forEach(::cancelled)
    }

    /** Says whether it went well. The message of an exception may hold something private, so only its kind is told. */
    internal fun guard(what: String, run: () -> Unit): Boolean = try {
        run()
        true
    } catch (error: Exception) {
        trouble("$what threw ${error.javaClass.name}")
        false
    }

    internal companion object {
        /**
         * Threads for slow work. One that has nothing to do for a minute ends. A script can ask for any number of things at once, and each thread
         * takes memory, so what comes after these waits for its turn.
         */
        val threads = ThreadPoolExecutor(MOST, MOST, 1, TimeUnit.MINUTES, LinkedBlockingQueue()) { run ->
            Thread(run, "plugin").apply { isDaemon = true }
        }.apply { allowCoreThreadTimeOut(true) }

        private const val MOST = 64
    }
}

/** A script that waits for a `T`. All of it can be called on any thread. */
open class Call<T> internal constructor(
    /** Also the number of the handle, for a call that opens something. */
    val number: Long,
    protected val app: App,
    name: String,
    protected val opens: Boolean,
    protected val kind: Kind<T>,
) {
    protected val effect = name.substringBefore(' ')

    /**
     * What the file of the script `needs`, such as `a.com` and `*.b.com`, for an effect with a `host`. The engine has checked the address of the call.
     * A plugin that goes on to another one, because a server sends it there, asks [isOn] first.
     */
    val hosts: List<String> = name.split(' ').drop(1)

    /** The script goes on. Only the first answer counts, and after a cancel none does. */
    open fun done(value: T) = app.answer(number, opens, together(Slots().also { kind.write(value, it) }.toList()))

    /**
     * Runs once on the engine's thread when nobody waits any more, or when what the call opened is closed. When the call is over
     * already, it runs here and now.
     */
    fun onCancel(run: () -> Unit) = app.onCancel(number, run)

    /** For an active request. Cancellation gives no evidence about connectivity. */
    fun serverAnswered(yes: Boolean) = app.serverAnswered(yes)

    /** Runs the block on a thread for slow work. An exception in it is a failure of the effect and not of the app. */
    fun work(run: () -> Unit) = App.threads.execute { guard(run) }

    /** Runs the block on the main thread, where Android's views belong. An exception in it is a failure too. */
    fun main(run: () -> Unit) = app.main { guard(run) }

    internal open fun guard(run: () -> Unit) {
        if (!app.guard("the plugin for `$effect`", run)) app.crashed(number)
    }

    internal companion object {
        /** So many results of an effect come on their own. More go into one record. */
        const val MOST = 8

        fun together(slots: List<Any?>) = if (slots.size > MOST) listOf(Record(slots)) else slots
    }
}

/** A script that waits for a `T!`. */
class Tries<T> internal constructor(number: Long, app: App, name: String, opens: Boolean, kind: Kind<T>) :
    Call<T>(number, app, name, opens, kind) {
    /** Whether the value goes into a record, because there would be too many results. */
    private val packed get() = 1 + Kinds.error.size + kind.size > MOST && kind.size > 1

    override fun done(value: T) = results(false, null) {
        if (packed) it.record { inside -> kind.write(value, inside) } else kind.write(value, it)
    }

    fun fail(why: Error) = results(true, why) { if (packed) it.add(null) else kind.zeros(it) }

    /** Starts a phone activity and receives its reply on the main thread. Each waiting call owns its own destination. */
    @Suppress("DEPRECATION")
    fun launch(intent: Intent, receive: (Int, Intent?) -> Unit) = main {
        val screen = app.activity ?: return@main fail(Error.Denied)
        val manager = screen.fragmentManager
        if (screen.isFinishing || screen.isDestroyed || manager.isStateSaved) return@main fail(Error.Denied)
        val reply = ActivityReply()
        val cancelled = java.util.concurrent.atomic.AtomicBoolean()
        onCancel {
            cancelled.set(true)
            app.main { reply.forget() }
        }
        if (cancelled.get()) return@main
        reply.lost = { fail(Error.Failed("The screen closed before it could answer")) }
        reply.receive = { result, data -> if (!cancelled.get()) guard { receive(result, data) } }
        manager.beginTransaction().add(reply, null).commitNow()
        try {
            reply.startActivityForResult(intent, 1)
        } catch (_: Exception) {
            reply.forget()
            fail(Error.Failed("This phone can't open the requested screen"))
        }
    }

    private fun failure(why: Error): List<Any?> = Slots().apply {
        add(true)
        Kinds.error.write(why, this)
        if (packed) add(null) else kind.zeros(this)
    }.toList()

    private fun results(failed: Boolean, why: Error?, fill: (Slots) -> Unit) {
        val all = Slots().apply { add(failed) }
        if (why == null) Kinds.error.zeros(all) else Kinds.error.write(why, all)
        fill(all)
        app.answer(number, opens && !failed, all.toList())
    }

    override fun guard(run: () -> Unit) {
        if (!app.guard("the plugin for `$effect`", run)) app.crashed(number, failure(Error.Failed("Something went wrong")))
    }
}

/**
 * A view that a plugin brings. For `phone("Map", place: place, moved: moved)` in its script `drip native` writes a `MapView` on top of this,
 * with `fun show(place: String, moved: (Long) -> Unit)`. All of it is called on the main thread.
 *
 * A function that it gets can be called on any thread. It does nothing any more once the script has given another one in its place, or
 * the view is gone.
 */
interface PhoneView {
    val view: View

    /** It has left the screen for good. After another activity, or in another size of the phone, there is a new object. Once, on the main thread. */
    fun gone() {}
}

/**
 * One that a script gives other views, as in `phone("Sheet") { .. }`. Its `SheetView` stands on top of this.
 *
 * Drip owns the size and what is inside. The plugin owns where that is and what happens around it.
 */
interface PhoneBox : PhoneView {
    /**
     * Gets all of them as one view, once, before the first `show`. The plugin puts it somewhere into [view], and may move it, clip it and take it
     * out for a while. It's as large as the part, and nobody else changes its place, its scale or how clear it is. The engine takes it away
     * at the end.
     */
    fun content(view: View)
}

/** A native view that was made, what puts other views into it, and what gives it the values of a script. */
class Shown(val made: PhoneView, val content: ((View) -> Unit)? = null, val show: (Slots) -> Unit)

/** Calls a function of a script by its number. On any thread. */
typealias Caller = (function: Long, inputs: Slots) -> Unit

/** All plugins in Kotlin of an app. `drip native` writes the class. */
abstract class Plugins(val app: App, names: AndroidNames? = null) {
    init {
        if (names != null) app.names = names
    }

    /** A name for all native code of the app. The library has the same, or else the two were built from different code. */
    open val made = ""

    /** Gives `false` when none of them does this effect. [call] is 0 for one that is only told. It's called on the engine's thread. */
    abstract fun asked(call: Long, effect: String, inputs: Slots): Boolean

    /** What the app made with words, once its `main` is over, and again when there are others. */
    open fun words(words: List<Word>) {}

    /** Whether any visible script listens to [event]. Called on the engine's thread on 0->1 and 1->0. */
    open fun listening(event: String, yes: Boolean) {}

    /** The native views, by their plugin and class, such as `maps.Map`. */
    abstract val views: Map<String, (App, Caller) -> Shown>

    /** Nobody waits for this call any more. */
    fun cancelled(call: Long) = app.cancelled(call)

    /** Before the first event: makes what hears of bugs and of `log`, so that it can send what an earlier start left behind. */
    open fun begins() {}

    /** The engine is over. */
    fun ended() = app.ended()

    protected fun <T> waits(call: Long, effect: String, opens: Boolean, kind: Kind<T>, run: (Call<T>) -> Unit) {
        app.begins(call)
        Call(call, app, effect, opens, kind).let { it.guard { run(it) } }
    }

    protected fun <T> tries(call: Long, effect: String, opens: Boolean, kind: Kind<T>, run: (Tries<T>) -> Unit) {
        app.begins(call)
        Tries(call, app, effect, opens, kind).let { it.guard { run(it) } }
    }

    protected fun told(effect: String, run: () -> Unit) {
        app.guard("the plugin for `$effect`", run)
    }
}
