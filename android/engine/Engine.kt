package drip.engine

import android.app.ActivityManager
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.util.Log
import android.view.Choreographer
import drip.plugin.AppInfo
import drip.plugin.InfoSource
import drip.plugin.Outlet
import drip.plugin.Plugins
import drip.plugin.Record
import drip.plugin.Slots
import drip.plugin.Wakes
import drip.plugin.Word
import drip.renderer.Pictures
import drip.renderer.Stills
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** The app around the engine. Everything here is called on the engine's thread. */
interface Phone {
    /** The two of `Renderer`. */
    fun present(changes: ByteBuffer)
    fun measure(questions: ByteBuffer): ByteBuffer

    /** Something for the developer, such as `bug Range 12:34 7:5`, which `drip bug` explains. It holds no value of the app. */
    fun trouble(what: String)

    /** The engine is over, because the user left the last screen or after [Engine.close]. On any thread, as [failed]. */
    fun ended()

    /**
     * The engine can't go on: a mistake in it or in [Phone], a module it refuses, saved values of a newer version, or an app that a
     * bug has left without a screen. It is closed, and what was saved is safe. The user needs another screen now, as
     * `FailedPage`, and the developer needs [why]. But after a new release, see [Engine.goesBack], another engine begins at once.
     */
    fun failed(why: Throwable)

    /** For `Renderer.mirrored`, whenever the app has asked for its language. */
    fun mirrored(mirrored: Boolean?) {}

    /**
     * As [ended], but an update is ready, and the script or the user's return asked for it. So [AppEngine.restart] comes next, and the last picture
     * stays until the new engine has one. The app may also just end: then the next start shows the update.
     */
    fun restart() = ended()
}

/**
 * The engine in Rust, on a thread of its own. The other side of this border is `crates/drip-android/src/lib.rs`.
 *
 * What the app keeps is in three folders: [files] is in backups, [device] isn't, and the phone may clear [cache], also while
 * the app runs. Only one engine at a time has them open. The next one waits for that. [plugins] is what `drip native` wrote for the
 * app, and does its effects. Of those that the language has, `Permission` is done here.
 */
class Engine(files: File, device: File, cache: File, val plugins: Plugins? = null) : Outlet, InfoSource {
    /** The folders that Android has for this. */
    constructor(context: Context, plugins: Plugins? = null) : this(context.filesDir, context.noBackupFilesDir, context.cacheDir, plugins) {
        val manager = context.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        val info = ActivityManager.MemoryInfo()
        manager.getMemoryInfo(info)
        val most = if (manager.isLowRamDevice) 64 else 512
        memoryCap = (info.totalMem / 16).coerceIn(32L shl 20, most.toLong() shl 20).toInt()
    }

    private var memoryCap = 512 shl 20

    /** One folder for all, for tests. */
    constructor(folder: File) : this(folder, folder, folder)

    private val number = open()
    private val deviceFolder = device
    private val folders = listOf(files, device, cache).map { File(it, "saved").path.encodeToByteArray() }
    private val permissions = plugins?.let { Permissions(it.app, ::answer) }
    private var audience: Channels? = null
    private val vault = Vault(File(device, "vault"), File(files, "vault"))
    private val languages = plugins?.app?.context?.let(::Languages)

    /** What a new renderer begins with, as `Renderer.mirrored`. */
    val mirrored: Boolean? get() = languages?.mirrored

    /** The one that the engine's thread calls. */
    private lateinit var phone: Phone

    /** The newest one, and how the engine ended. Both only inside `synchronized`. */
    private var newest: Phone? = null
    private var end: ((Phone) -> Unit)? = null

    /** What is only for the developer, while no app is open. As [Phone.trouble]. */
    var trouble: (String) -> Unit = {}

    /** While the engine works for a job without a screen. Nothing is drawn there. An engine that starts with it ends after its last job. */
    val nobody = object : Phone {
        override fun present(changes: ByteBuffer) = throw IllegalStateException("nobody sees this")
        override fun measure(questions: ByteBuffer) = throw IllegalStateException("nobody sees this")
        override fun trouble(what: String) = this@Engine.trouble.invoke(what)
        override fun ended() = Unit
        override fun failed(why: Throwable) = trouble("an engine for a job can't go on: $why")
    }

    /**
     * Those that [leave] was called for, until they hear that the engine is done with them, and a null wherever another one came in between.
     * The engine hears of all that in the same order. Only inside `synchronized`.
     */
    private val leaving = ArrayDeque<Phone?>()

    /** A job, or an event that wakes the app, and who waits for its end. */
    private class Work(val name: String, val news: (number: Long) -> Bytes, val done: (String?) -> Unit) {
        /** The app has begun with it, so it may not come a second time. */
        @Volatile var begun = false
        /** It came from another engine. One goes no further than that, or an app that can't start would do nothing else. */
        var moved = false
    }

    private val jobs = HashMap<Long, Work>()

    /** Gives another engine what this one took and never began. It says whether there is one. For the [AppEngine]. */
    internal var elsewhere: ((Engine) -> Boolean) -> Boolean = { false }
    private var lastJob = 0L

    /** What runs, once it's known. Always null without [Updates]. */
    @Volatile
    var release: Release? = null
        private set

    /**
     * For [Phone.failed]: a new release has failed before anyone saw it. The next engine tries it once more, and the one after that runs
     * what was there before. So there is no need to show the user anything about it.
     */
    val goesBack get() = release?.isNew == true

    /** Looks for updates. Null without them, and before the start. */
    @Volatile
    private var server: Server? = null
    @Volatile
    private var updates: Updates? = null
    @Volatile
    private var airAssets: AirAssets? = null
    private var watchFirst = false
    private var started = false
    private var shown = false
    private var well = false
    private var wellTask: Runnable? = null
    private var seenBugs: HashSet<String>? = null
    private var listening: HashSet<String>? = null

    /** The engine ends for an update. Only its thread uses this. */
    private var restarts = false

    /**
     * Starts the thread, which runs a [module] that `drip build` made. [phone] hears how it ended. With [nobody] the engine is here for the
     * jobs that it got before. While developing, [lines] holds the `.lines` table written next to the module.
     */
    fun start(module: ByteArray, phone: Phone, lines: ByteArray? = null) = start(module, null, phone, lines)

    /** Runs the newest release that is good, or the one inside the app. */
    fun start(updates: Updates, phone: Phone) = start(updates.module, updates, phone, null)

    private fun start(module: ByteArray, updates: Updates?, phone: Phone, lines: ByteArray?) {
        this.updates = updates
        server = updates?.server?.also {
            it.hears = ::tellUpdate
            it.onLooked = { published ->
                plugins?.app?.let { a -> if (a.hasObservers) a.syncNow(currentInfo(published)) }
            }
        }
        synchronized(this) { newest = phone }
        // Laying out calls itself for each node inside another, up to 200 times.
        Thread(null, {
            // A frame waits for it, so it goes before what a busy phone does besides.
            Process.setThreadPriority(Process.THREAD_PRIORITY_DISPLAY)
            run(module, updates, phone, lines)
        }, "engine", 1 shl 21).start()
    }

    private fun run(module: ByteArray, updates: Updates?, phone: Phone, lines: ByteArray?) {
        val why = try {
            work(module, phone, updates, lines)
            if (plugins?.app?.hasObservers == true) markWell()
            null
        } catch (error: Throwable) {
            val app = plugins?.app
            if (app != null && app.hasObservers) {
                synchronized(this) {
                    wellTask?.let(app.handler::removeCallbacks)
                    wellTask = null
                }
                val kind = failureKind(error)
                app.dispatch { it.onFailed(kind) }
            }
            server?.failed()
            error
        }
        airAssets?.close()
        airAssets = null
        server?.ends()
        close()
        // Nobody can add one any more.
        for (work in synchronized(jobs) { jobs.entries.sortedBy { it.key }.map { it.value }.also { jobs.clear() } }) {
            val again = !work.begun && !work.moved
            work.moved = true
            if (!again || !elsewhere { it.takes(work) }) work.done("the app was closed")
        }
        val end: (Phone) -> Unit = {
            when {
                why != null -> it.failed(why)
                restarts -> it.restart()
                else -> it.ended()
            }
        }
        synchronized(this) {
            this.end = end
            leaving.filterNotNull() + listOfNotNull(newest)
        }.forEach(end)
    }

    /**
     * Goes on with another [phone], as when Android makes the activity anew. Its renderer gets the whole screen after it has told
     * the size of its window, so this comes before `Renderer.open`, and after `Renderer.close` of the one before. Calls that wait for an
     * answer still do.
     */
    fun attach(phone: Phone) {
        val end = synchronized(this) {
            newest = phone
            if (end == null && tell(Bytes().byte(7))) leaving += null
            end
        }
        end?.invoke(phone)
    }

    /**
     * The user opens the app while this engine works for a job: it goes on with [phone], as after [attach]. `false` when it's over or
     * has a screen, and then the app needs another engine.
     */
    fun show(phone: Phone): Boolean = synchronized(this) {
        if (newest !== nobody || end != null) return false
        newest = phone
        tell(Bytes().byte(7)).also { if (it) leaving += null else newest = nobody }
    }

    /**
     * The user has left the app for good, so [phone] goes. The engine ends, or goes on without a screen until its last job is over. [phone]
     * hears [Phone.ended] in both cases, when all is on the disk.
     */
    fun leave(phone: Phone): Unit = synchronized(this) {
        // It went back from the last screen, or another one is here already.
        if (newest !== phone || end != null) return
        newest = nobody
        leaving += phone
        tell(Bytes().byte(11))
    }

    /** Whoever left before the next one came. */
    private fun left(): List<Phone> = synchronized(this) {
        generateSequence { leaving.firstOrNull()?.also { leaving.removeFirst() } }.toList()
    }

    /**
     * Runs something that the app made with a word, such as `job Sync(every: 2h) { }` in `main.drip`, whose [name] is `main.Sync`. One at a
     * time, and each may take [most] milliseconds. [done] hears of it once, on any thread, when what the job saved is on the disk: with
     * null, or with the reason why it didn't work. That can be a text of the app, so it's for no log. `false` when the engine is over.
     */
    fun job(name: String, most: Long = Wakes.LONGEST, done: (why: String?) -> Unit) =
        takes(Work(name, { Bytes().byte(10).long(it).long(most).text(name) }, done))

    /**
     * As [happened], for something that Android woke the app for. So it waits some seconds for a `main` that isn't over, and an engine without
     * a screen stays until each `on` for it is over. Then [done] hears of it, as in [job], but it waits for no job.
     */
    fun wakes(event: String, inputs: List<Any?>, most: Long = Wakes.LONGEST, done: (why: String?) -> Unit) =
        takes(Work(event, { Bytes().byte(12).long(it).long(most).text(event).values(inputs) }, done))

    private fun takes(work: Work): Boolean {
        val number = synchronized(jobs) { (++lastJob).also { jobs[it] = work } }
        // When it's gone from the list, it has heard of the end.
        return tell(work.news(number)) || synchronized(jobs) { jobs.remove(number) } == null
    }

    /** What the thread does, until the engine ends. */
    internal fun work(module: ByteArray, phone: Phone, updates: Updates? = null, lines: ByteArray? = null) {
        this.phone = phone
        val parts = Bytes()
        val made = plugins?.made ?: ""
        val extra = updates?.parts() ?: listOfNotNull(lines)
        for (part in folders + made.encodeToByteArray() + ByteArray(if (phone === nobody) 0 else 1) + extra) parts.part(part)
        plugins?.app?.outlet = this
        try {
            plugins?.begins()
            if (plugins?.app?.hasObservers == true && updates == null && phone !== nobody) {
                watchFirst = true
                notifyStart()
            }
            run(number, direct(module), parts.take().slice(), updates, memoryCap, if (plugins?.app?.hasObservers == true) 1 else 0)
        } finally {
            listening?.let { active ->
                val left = active.toList()
                active.clear()
                for (event in left) plugins?.listening(event, false)
            }
            plugins?.ended()
            permissions?.ended()
        }
    }

    private fun direct(bytes: ByteArray) = ByteBuffer.allocateDirect(bytes.size).put(bytes)

    /** The bytes of an event of the renderer, from the start of a direct buffer. They may be used again when it returns. */
    fun deliver(event: ByteBuffer) = send(number, event, event.remaining())

    /** The results of an effect, which have to be of its types. A second answer does nothing, and a wrong one is a bug there. */
    override fun answer(call: Long, results: List<Any?>) {
        tell(Bytes().byte(1).long(call).values(results))
    }

    @Volatile private var seen = false
    private var wasAway = false

    /** The app can be seen, for `on App.active`. Again without [background] in between does nothing. On the main thread, as [background]. */
    fun active() {
        if (seen) return
        seen = true
        plugins?.app?.visibility(true)
        server?.active()
        tell(Bytes().byte(if (wasAway && server?.onLeave == true) 13 else 2))
        wasAway = false
    }

    /**
     * It can't be seen any more. Everything `saved` is written now, because Android may end the app without a word. Not for an activity
     * that only is made anew.
     */
    fun background() {
        seen = false
        plugins?.app?.visibility(false)
        wasAway = true
        if (plugins?.app?.hasObservers == true) markWell()
        tell(Bytes().byte(3))
        plugins?.app?.rests(null)
        server?.background()
    }

    /** The network is back, so what failed is fetched again. */
    fun online() {
        airAssets?.online()
        tell(Bytes().byte(4))
    }

    /**
     * While developing: goes on with this [module] of the same app after an edit. State, saved values and open pages stay. Tasks that
     * are in its way end. One that is refused changes nothing and comes to [Phone.trouble]. An app with [Updates] takes none, because nobody
     * signed it, and neither does one whose library was built without `EDITS=1`.
     */
    fun edit(module: ByteArray, lines: ByteArray? = null) {
        if (lines != null) tell(Bytes().byte(14).bytes(lines))
        tell(Bytes().byte(9).bytes(module))
    }

    override fun fits(key: ByteArray, share: Int, rule: ByteArray): Boolean {
        val context = plugins?.app?.context ?: return false
        val channel = updates?.channels ?: synchronized(this) {
            audience ?: Channels("main", updates?.folder ?: File(context.noBackupFilesDir, "releases")).also { audience = it }
        }
        val language = updates?.language ?: Languages.current(context)
        val facts = channel.lines(language).encodeToByteArray()
        return matches(direct(facts), direct(key), share, direct(rule))
    }

    /** Something that an `on` may wait for, such as `camera.Camera.code`. */
    override fun happened(event: String, inputs: List<Any?>) {
        tell(Bytes().byte(5).text(event).values(inputs))
    }

    /** Goes through the engine, so that it comes to [Phone.trouble] on that thread. */
    override fun trouble(why: String) {
        tell(Bytes().byte(6).text(why))
    }

    /** Whether an engine takes it. */
    private fun tell(news: Bytes): Boolean = news.take().let { tell(number, it, it.remaining()) }

    /** Ends the engine. What came before is still done, but not shown. */
    fun close() = close(number)

    // Rust calls these. The bytes belong to Rust, so nobody may write to them.

    @Suppress("unused")
    private fun present(block: ByteBuffer) {
        phone.present(block.asReadOnlyBuffer())
        if (watchFirst) {
            watchFirst = false
            drawn(::markShown)
        }
    }

    @Suppress("unused")
    private fun measure(questions: ByteBuffer): ByteBuffer = phone.measure(questions.asReadOnlyBuffer())

    private val stills by lazy { plugins?.app?.context?.let(::Stills) }

    /** What a `still` in a script needs. An answer without bytes says that nobody can draw. */
    @Suppress("unused")
    private fun still(question: ByteBuffer): ByteBuffer =
        stills?.answer(question.asReadOnlyBuffer(), languages?.mirrored) ?: ByteBuffer.allocateDirect(0)

    @Suppress("unused")
    private fun said(block: ByteBuffer) {
        val bytes = block.asReadOnlyBuffer().order(ByteOrder.LITTLE_ENDIAN)
        when (val kind = bytes.get().toInt()) {
            1 -> asked(bytes.getLong(), bytes.text(), bytes.values())
            2 -> plugins?.cancelled(bytes.getLong())
            3 -> {
                val text = bytes.text()
                phone.trouble(text)
                if (text.startsWith("bug ")) {
                    val app = plugins?.app
                    if (app != null && app.hasObservers) {
                        val bug = text.removePrefix("bug ")
                        val bugs = seenBugs ?: HashSet<String>().also { seenBugs = it }
                        if (bugs.add(bug)) {
                            val rel = release?.let { "${it.number}-${it.madeFor}" } ?: ""
                            app.dispatch { it.onBug(bug, rel) }
                        }
                    }
                }
            }
            4 -> asked(0, bytes.text(), bytes.values())
            5 -> {
                left().forEach(Phone::ended)
                synchronized(this) { leaving.removeFirst() }
                val before = phone
                phone = synchronized(this) { newest!! }
                if (before === nobody && release != null) server?.begins()
                if (before === nobody && plugins?.app?.hasObservers == true) {
                    if (updates == null && !shown) watchFirst = true
                    notifyStart()
                }
            }
            // Before this, nobody has a folder for what comes.
            6 -> {
                // A look for updates belongs to the user's time in the app. A job has little of its own.
                if (release == null) {
                    airAssets?.close()
                    airAssets = null
                    if (phone !== nobody) server?.begins()
                }
                val number = bytes.getLong()
                val madeFor = bytes.text()
                val data = bytes.text()
                val isNew = bytes.get().toInt() == 1
                val undone = List(bytes.getInt()) { bytes.getLong() }
                releaseData = data
                release = Release(number, madeFor, isNew, undone).also { if (!it.isNew) server?.settles() }
                tellCurrent()
                if (phone !== nobody && plugins?.app?.hasObservers == true) notifyStart()
            }
            7 -> drawn {
                tell(Bytes().byte(8))
                server?.drawn()
                if (plugins?.app?.hasObservers == true) markShown()
            }
            8 -> {
                val work = synchronized(jobs) { jobs.remove(bytes.getLong()) }
                val well = bytes.get().toInt() == 1
                val why = bytes.text()
                work?.done?.invoke(if (well) null else why)
                if (work != null && !seen) plugins?.app?.rests(work.name)
            }
            9 -> {
                // Without a `leave` the user went back from the last screen. One that was made anew meanwhile stays.
                val gone = left().ifEmpty {
                    synchronized(this) { listOfNotNull(phone.takeIf { it === newest }).onEach { newest = nobody } }
                }
                phone = nobody
                gone.forEach(Phone::ended)
            }
            13 -> {
                val flags = bytes.get().toInt()
                plugins?.app?.dispatch { it.onMemory(flags and 7, flags and 8 != 0, flags and 16 != 0) }
            }
            11 -> synchronized(jobs) { jobs[bytes.getLong()] }?.begun = true
            12 -> {
                restarts = true
                if (plugins?.app?.hasObservers == true) markWell()
                // This start was no crash, so the next one has no reason to look at once.
                server?.background()
            }
            10 -> plugins?.words(List(bytes.getInt()) { Word(bytes.text(), bytes.text(), bytes.fields()) })
            14 -> {
                val event = bytes.text()
                val yes = bytes.get().toInt() == 1
                if (yes) (listening ?: HashSet<String>().also { listening = it }).add(event)
                else listening?.remove(event)
                plugins?.listening(event, yes)
            }
            15 -> {
                val count = bytes.getInt()
                val entries = LinkedHashMap<String, AirAssets.Entry>(count)
                repeat(count) {
                    val path = bytes.text()
                    val hash = bytes.text()
                    val size = bytes.getInt()
                    val width = bytes.getInt()
                    val height = bytes.getInt()
                    entries[path] = AirAssets.Entry(hash, size, width, height)
                }
                airAssets?.close()
                val loader = AirAssets(
                    folder = File(deviceFolder, "air_assets"),
                    entries = entries,
                    server = server,
                    serverKey = updates?.serverUrl ?: "",
                    isUnmetered = { AirAssets.isUnmetered(plugins?.app?.context) },
                )
                airAssets = loader
                Pictures.air = loader
            }
            17 -> server?.setup(bytes.getInt().toLong(), bytes.getInt().toLong(), bytes.get().toInt() == 1)
            16 -> {
                val count = bytes.getInt()
                val keep = HashSet<String>(count)
                repeat(count) { keep.add(bytes.text()) }
                val active = airAssets
                if (active != null) {
                    active.onShown(keep)
                } else {
                    AirAssets.evictAsync(File(deviceFolder, "air_assets"), keep)
                }
            }
            else -> throw IllegalStateException("the engine said $kind")
        }
    }

    internal fun failureKind(error: Throwable): String = when (error) {
        is OutOfMemoryError -> "OutOfMemory"
        is StackOverflowError -> "StackOverflow"
        is UnsatisfiedLinkError -> "UnsatisfiedLink"
        is SecurityException -> "Security"
        is IllegalStateException -> "Engine"
        is Error -> "Error"
        else -> "Runtime"
    }

    override fun appInfo(): AppInfo = currentInfo(false)

    private fun currentInfo(published: Boolean): AppInfo {
        val attached = synchronized(this) {
            val p = newest
            if (p != null) p !== nobody else ::phone.isInitialized && phone !== nobody
        }
        return infoNow(attached, published)
    }

    private fun infoNow(hasScreen: Boolean, published: Boolean = false): AppInfo {
        val r = release
        val u = updates
        return AppInfo(
            id = plugins?.app?.context?.packageName ?: "",
            release = r?.number ?: 0,
            build = r?.madeFor ?: "",
            channel = u?.channels?.asks ?: "",
            server = u?.serverUrl,
            undone = r?.undone ?: emptyList(),
            hasScreen = hasScreen,
            published = published,
        )
    }

    private fun notifyStart() {
        val app = plugins?.app ?: return
        if (!app.hasObservers) return
        val first = synchronized(this) {
            if (started) false else { started = true; true }
        }
        if (!first) return
        val info = infoNow(true)
        app.dispatch { it.onStart(info) }
    }

    private fun markShown() {
        val app = plugins?.app ?: return
        if (!app.hasObservers) return
        val first = synchronized(this) {
            if (shown) false else { shown = true; true }
        }
        if (!first) return
        notifyStart()
        val info = infoNow(true)
        app.dispatch { it.onShown(info) }
        // Somebody left before this frame was drawn. That is a good start, as it is for the release.
        if (wasAway) return markWell()
        val task = Runnable { markWell() }
        synchronized(this) {
            if (!well) {
                wellTask = task
                app.handler.postDelayed(task, 10_000L)
            }
        }
    }

    private fun markWell() {
        val app = plugins?.app ?: return
        if (!app.hasObservers) return
        val fire = synchronized(this) {
            wellTask?.let(app.handler::removeCallbacks)
            wellTask = null
            if (well || !shown) false else { well = true; true }
        }
        if (!fire) return
        val info = infoNow(true)
        app.dispatch { it.onWell(info) }
    }

    /**
     * Runs the block when the user has seen what the renderer got last. The renderer does its work on the main thread, so what comes there
     * after it finds the views, and what comes after the next frame finds them drawn. If that ends the app, this never runs.
     */
    private fun drawn(then: () -> Unit) {
        val main = Handler(Looper.getMainLooper())
        main.post { Choreographer.getInstance().postFrameCallback { main.post(then) } }
    }

    /** `drip build` refuses an app in which nobody does this, so only a module from elsewhere comes to the message. */
    private fun asked(call: Long, effect: String, inputs: List<Any?>) {
        // Here and now, so that the first frame is in the right language.
        languages?.asked(effect, inputs)?.let {
            phone.mirrored(languages.mirrored)
            answer(call, listOf(it))
            // Update rules read the app's language locally.
            if (effect == "Phone.language") {
                updates?.language = languages.current
            }
            return
        }
        if (plugins?.asked(call, effect, Slots(inputs.toMutableList())) == true) return
        when (effect) {
            // Told also when no plugin wants them. A bug came to `trouble` already.
            "Log.said" -> Log.i("drip", inputs[0] as String)
            "Log.took" -> Log.i("drip", "${inputs[0]} took ${inputs[1]} ms")
            "Bugs.found" -> {}
            "Phone.has_screen" -> answer(call, listOf(plugins?.app?.activity != null))
            "Updates.check" -> server?.check { answer(call, slots(it)) } ?: answer(call, slots(UpdateState.Nothing))
            "Updates.join" -> {
                val channel = inputs[0] as String?
                val channels = updates?.channels
                val allowed = channels != null && (channel == null || Channels.isJoinName(channel))
                if (allowed) {
                    server?.join(channel, goesBack)
                    tellCurrent()
                }
                answer(call, listOf(if (allowed) 0L else 1L, channels?.asks ?: "main", emptyList<String>(), 0L, null))
            }
            else -> if (permissions?.asked(call, effect, inputs) != true) phone.trouble("nobody does `$effect`")
        }
    }

    private var releaseData = ""
    private fun tellCurrent() {
        val now = Record(listOf(release?.number ?: 0L, updates?.channels?.asks ?: "main", emptyList<String>(), releaseData))
        happened("ReleaseInfo.current", listOf(now))
    }

    private fun tellUpdate(state: UpdateState) = happened("Updates.changed", slots(state))

    /** As `Update` in the file of the language: which case, `done`, the number of the weight or of the error, the data or what went wrong, and no own message. */
    private fun slots(state: UpdateState): List<Any?> = when (state) {
        UpdateState.Nothing -> listOf(0L, 0.0, 0L, "", null)
        is UpdateState.Loading -> listOf(1L, state.done, 0L, "", null)
        is UpdateState.Ready -> listOf(2L, 0.0, state.weight.toLong(), state.data, null)
        is UpdateState.Failed -> listOf(3L, 0.0, state.kind.toLong(), state.message, null)
    }

    @Suppress("unused")
    private fun seal(value: ByteBuffer): ByteBuffer? = vault.seal(value.asReadOnlyBuffer())

    @Suppress("unused")
    private fun unseal(sealed: ByteBuffer): ByteBuffer? = vault.open(sealed.asReadOnlyBuffer())

    private external fun matches(facts: ByteBuffer, key: ByteBuffer, share: Int, rule: ByteBuffer): Boolean
    private external fun open(): Long
    private external fun run(engine: Long, module: ByteBuffer, parts: ByteBuffer, updates: Updates?, cap: Int, observes: Int)
    private external fun send(engine: Long, event: ByteBuffer, size: Int)
    private external fun tell(engine: Long, news: ByteBuffer, size: Int): Boolean
    private external fun close(engine: Long)

    internal companion object {
        init {
            System.loadLibrary("drip")
        }
    }
}
