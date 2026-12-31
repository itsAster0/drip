package drip.engine

import android.os.Handler
import android.os.Looper
import android.os.Process
import android.os.SystemClock
import java.io.File
import java.io.FilterInputStream
import java.io.IOException
import java.io.InputStream
import java.net.ConnectException
import java.net.HttpURLConnection
import java.net.NoRouteToHostException
import java.net.SocketTimeoutException
import java.net.URL
import java.net.UnknownHostException
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import java.util.zip.GZIPInputStream
import java.util.zip.ZipException
import kotlin.concurrent.withLock

/**
 * Looks for updates at [address], a folder of files that docs/release.md describes, or a server with channels. It goes on when the engine has failed: a broken
 * release must not stop its repair. So a script can ask for more looks, with [check] and [setup], but it can't stop, delay or hide one.
 *
 * When: at the start of an engine, after the first screen, each time that the user comes back, and while the app is open. But not within
 * [every] of the last look, unless the app didn't end well. [told] hears for the developer what became of each look, on a thread of its own.
 */
internal class Server(private val updates: Updates, address: String, folder: File, private val told: (String) -> Unit) {
    private val address = if (address.endsWith("/")) address else "$address/"

    init {
        val url = URL(address)
        // A signature protects the release, and this the user: nobody on the way sees which app is there, or keeps an update away in silence.
        require(url.protocol == "https" || url.host == "127.0.0.1") { "updates come over https, and not from $address" }
    }

    /** The time of the last look that went through. It's only here while the app is in the background, so after a crash there is none. */
    private val note = File(folder.path + ".looked")

    /** Milliseconds since 1970, and the same for a look that native code began. */
    @Volatile
    private var looked = 0L
    @Volatile
    private var tried = 0L

    /** What a script may ask for depends on this. */
    private class Joined(val pick: String?, val digest: ByteArray, val answer: List<Any?>, val whenAnswered: Long)

    private class Last(@Volatile var began: Long = 0, @Volatile var state: UpdateState = UpdateState.Nothing) {
        /** The channel that the last look used, and when a change brought a look. */
        @Volatile
        var channel: String? = null
        @Volatile
        var changed = 0L
        val questions = ArrayDeque<Long>()
        var joined: Joined? = null
    }
    private val last = lasts.getOrPut(folder.path) { Last() }

    /** Changes when the user sees the first screen, and with [setup]. The next three are only for whoever holds it. */
    private val lock = ReentrantLock()
    private val changed = lock.newCondition()
    private var seen = false
    private val waiting = ArrayList<(UpdateState) -> Unit>()
    private var busy = false
    private var pending = false
    private val watch = updates.appId?.takeIf { updates.delivery == Updates.Delivery.WS && updates.channels != null }?.let {
        Watch(URL("${this.address}$it/watch"), ::onPublished)
    }

    /** Coalesce changes during a download, including one that just read the previous list. */
    private fun onPublished() {
        lock.withLock {
            if (!visible || over) return
            if (busy) {
                pending = true
                return
            }
            busy = true
        }
        thread { now(asked = false, published = true) }
    }

    private val channels = updates.channels

    @Volatile
    private var begun = false
    @Volatile
    private var visible = false
    @Volatile
    private var over = false
    @Volatile
    private var after = PATIENCE
    @Volatile
    private var every = PAUSE
    private var isSet = false

    /** Whether a ready release starts when the user comes back. */
    @Volatile
    var onLeave = false
        private set

    /** The script of the engine, for `Updates.changed`. What it heard last. */
    var hears: (UpdateState) -> Unit = {}
    private var heard: UpdateState = UpdateState.Nothing

    /** Runs on this background thread right after each look finishes. */
    @Volatile
    var onLooked: ((Boolean) -> Unit)? = null

    /** Runs when no update look or download is in progress, so background picture prefetch yields to updates. */
    @Volatile
    var onIdle: (() -> Unit)? = null

    /** True while an update look or module download is running or queued. */
    val isBusy: Boolean
        get() = lock.withLock { busy || pending }

    /** What the next start will show. */
    @Volatile
    var waits: UpdateState.Ready? = null
        private set

    private val main = Handler(Looper.getMainLooper())
    private val again = object : Runnable {
        override fun run() {
            look()
            plan()
        }
    }

    /** An engine starts. Called on its thread. */
    fun begins() {
        if (begun) return
        // Nothing here may stop the app from starting.
        looked = try {
            note.readText().toLong()
        } catch (_: Exception) {
            0
        }
        val well = note.delete()
        begun = true
        // One that came during a job, or behind one that is tried a second time.
        waits = updates.ready()?.also(::tell)
        // The app's own first requests go before it. Not when it may be about to crash again.
        look(patient = well)
        plan()
    }

    /** The user sees the first screen. */
    fun drawn() = lock.withLock {
        seen = true
        if (visible && !over) watch?.start()
        changed.signalAll()
    }

    /** The engine can't go on, so a repair is needed now. */
    fun failed() {
        looked = 0
        // Also when the one before didn't go through a moment ago.
        tried = 0
        look()
    }

    /** The engine is over. A look goes on. */
    fun ends() {
        lock.withLock {
            over = true
            watch?.stop()
        }
        main.removeCallbacks(again)
    }

    fun active() {
        lock.withLock {
            visible = true
            if (seen && !over) watch?.start()
        }
        if (!begun) return
        note.delete()
        // Often the activity only starts after the engine, so the first screen may still be to come.
        look(patient = true)
        plan()
    }

    fun background() {
        lock.withLock {
            visible = false
            watch?.stop()
        }
        main.removeCallbacks(again)
        val last = looked
        try {
            if (last > 0) note.writeText("$last")
        } catch (_: IOException) {
            // Then the next start looks at once.
        }
    }

    /** The next look while the app stays open. */
    private fun plan() {
        main.removeCallbacks(again)
        val next = if (isElsewhere()) last.changed + AGAIN else looked + every
        val left = next - System.currentTimeMillis()
        if (visible && !over) main.postDelayed(again, if (left in 1..every) left else every)
    }

    /** The release settings. Whatever a script gives, no look comes later than without it. On the engine's thread, as [check]. */
    fun setup(after: Long, every: Long, onLeave: Boolean) {
        if (isSet) return
        isSet = true
        this.every = every.coerceIn(AGAIN, PAUSE)
        this.onLeave = onLeave
        lock.withLock {
            this.after = after.coerceIn(0, PATIENCE)
            changed.signalAll()
        }
        plan()
    }

    /** The current pick, if any. */
    val joined get() = channels?.joined

    private class Route(
        val path: Pair<String, String?>?,
        val files: Map<String, ByteArray> = emptyMap(),
        val same: String? = null,
        val unchanged: Boolean = false,
        val facts: String? = null,
    )
    // Only acknowledge a complete, verified download. An interrupted one must get the files again.
    private var seenAnswer: Pair<String, String>? = null
    private class Refused(val names: List<String>) : Exception()
    var current: () -> Unit = {}

    /** Never pass a request body or an error from the server to a log or a script. */
    private fun post(app: String, body: ByteArray): List<ByteArray>? {
        val connection = URL("$address$app/look").openConnection() as HttpURLConnection
        try {
            connection.connectTimeout = WAIT
            connection.readTimeout = WAIT
            connection.useCaches = false
            connection.instanceFollowRedirects = false
            connection.requestMethod = "POST"
            connection.doOutput = true
            connection.setFixedLengthStreamingMode(body.size)
            connection.setRequestProperty("User-Agent", "drip")
            connection.setRequestProperty("Content-Type", "application/octet-stream")
            connection.setRequestProperty("Accept-Encoding", "identity")
            connection.outputStream.use { it.write(body) }
            when (connection.responseCode) {
                404, 405 -> return null
                200 -> return updates.readLook(Whole(connection.inputStream, 2L shl 20).use { it.readBytes() })
                else -> throw IOException("look failed")
            }
        } finally {
            connection.disconnect()
        }
    }

    private fun resolve(join: Boolean, pick: String?, data: String): Route {
        val names = channels ?: return Route(null)
        val (app, build, turn, runs, ready) = updates.question()
        // Use the same snapshot when checking the share, even if the language changes during the request.
        val facts = updates.facts()
        val seen = if (join) null else seenAnswer?.takeIf { it.second == facts }?.first
        seenAnswer = null
        val payload = data.encodeToByteArray()
        val head = buildString {
            append("drip look 1\nbuild $build\nturn $turn\nown ${names.own}\nruns $runs\nready $ready\n")
            if (pick != null) append("channel $pick\n")
            if (join) append("join\n")
            if (seen != null) append("seen $seen\n")
            append("data ${payload.size}\n")
        }
        val answer = post(app, head.encodeToByteArray() + payload)
        if (answer == null) {
            if (join && data.isNotEmpty()) throw IOException("no channel service")
            names.change(Channels.Choice(pick, if (join) "" else data, pick ?: names.own, emptyList()))
            return Route(null)
        }
        val status = answer[0].decodeToString()
        val allowed = answer[1].decodeToString().split(' ').filter(String::isNotEmpty)
        val channel = answer[2].decodeToString()
        val same = answer[3].decodeToString()
        val unchanged = answer[4].decodeToString() == "1"
        if (unchanged && seen != same || status == "unknown" && join ||
            status != "unknown" && (status == "none") != (pick == null) ||
            status == "allowed" && channel != pick) throw IOException("invalid look")
        if (join && status == "refused") throw Refused(allowed)
        if (status != "unknown") names.change(Channels.Choice(if (status == "refused") null else pick, data, channel, allowed))
        val files = mutableMapOf<String, ByteArray>()
        fun add(name: String, at: Int) {
            val base = "$app/$name/$build/$turn"
            files["$base.list"] = answer[at]
            files["$base.next"] = answer[at + 1]
        }
        add(channel, 5)
        if (channel != "main") add("main", 7)
        return Route("main" to channel.takeUnless { it == "main" }, files, same, unchanged, facts)
    }

    private fun ordinary(): Route {
        val choice = channels?.choice ?: return Route(null)
        return try {
            resolve(false, choice.pick, choice.data)
        } catch (error: Exception) {
            if (error is UnknownHostException || error is ConnectException || error is NoRouteToHostException) throw error
            Route("main" to null)
        }
    }

    /** Serialize changes with scheduled looks so an older answer cannot replace a newer choice. */
    fun join(channel: String?, data: String?, done: (List<Any?>) -> Unit) {
        val names = channels
        if (names == null || channel != null && !Channels.isJoinName(channel)) {
            done(listOf(1L, "", names?.choice?.allowed.orEmpty(), 0L, null))
            return
        }
        thread {
            synchronized(this) {
                val pick = channel ?: if (data != null) names.joined else null
                val payload = data ?: if (channel == null) "" else names.choice.data
                val previous = names.asks
                val route = synchronized(last) {
                    val now = SystemClock.elapsedRealtime()
                    val digest = MessageDigest.getInstance("SHA-256").digest(payload.encodeToByteArray())
                    val cached = last.joined
                    // A choice made by a release that rolled back must never become a later release's choice.
                    if (cached != null && now - cached.whenAnswered < AGAIN && cached.pick == pick &&
                        cached.digest.contentEquals(digest) && (cached.answer[0] != 0L ||
                            names.joined == pick && names.choice.data == payload && names.asks == cached.answer[1] &&
                                names.choice.allowed == cached.answer[2])) {
                        done(cached.answer)
                        return@thread
                    }
                    while (last.questions.isNotEmpty() && now - last.questions.first() >= AGAIN) last.questions.removeFirst()
                    if (last.questions.size >= 10) {
                        done(listOf(2L, "", emptyList<String>(), 0L, null))
                        return@thread
                    }
                    last.questions.addLast(now)
                    fun reply(answer: List<Any?>) {
                        last.joined = Joined(pick, digest, answer, SystemClock.elapsedRealtime())
                        done(answer)
                    }
                    val result = try {
                        resolve(true, pick, payload)
                    } catch (refused: Refused) {
                        reply(listOf(1L, "", refused.names, 0L, null))
                        return@thread
                    } catch (error: Exception) {
                        // Not kept, so a tap after the network is back asks again. The limit still holds for a loop.
                        done(listOf(2L, "", emptyList<String>(), if (error is SocketTimeoutException) 1L else 0L, null))
                        return@thread
                    }
                    current()
                    reply(listOf(0L, names.asks, names.choice.allowed, 0L, null))
                    result
                }
                if (route.path == null) {
                    if (last.channel == null) last.channel = previous
                    if (isElsewhere()) {
                        if (!begun) note.delete()
                        else {
                            looked = 0
                            tried = maxOf(tried, last.changed)
                            look()
                            plan()
                        }
                    }
                } else {
                    last.channel = names.asks
                    try {
                        waits = download(route)
                        tell(waits ?: UpdateState.Nothing)
                    } catch (_: Exception) {
                        tell(UpdateState.Failed(0))
                    }
                }
            }
        }
    }

    private fun download(route: Route, gone: () -> Unit = {}): UpdateState.Ready? {
        if (route.unchanged) {
            seenAnswer = route.same?.let { it to requireNotNull(route.facts) }
            return updates.ready()
        }
        var percent = -1
        val result = updates.look({ want, piece ->
            val bytes = route.files[want.path]
            when {
                bytes == null -> get(want, piece, gone)
                bytes.isEmpty() -> Came(Came.MISSING)
                else -> {
                    piece(0, bytes, bytes.size)
                    Came(Came.BODY)
                }
            }
        }, route.path, route.facts ?: updates.facts()) { done ->
            val next = (done * 100).toInt()
            if (next > percent) tell(UpdateState.Loading(done))
            percent = maxOf(percent, next)
        }
        seenAnswer = route.same?.let { it to requireNotNull(route.facts) }
        return result
    }

    /** The release has proved itself and may keep its channel and data. */
    fun settles() {
        try {
            channels?.keep()
        } catch (error: IOException) {
            told("the channel isn't kept: ${error.message}")
        }
    }

    /** Whether the last look used another channel. */
    private fun isElsewhere() = channels != null && (last.channel ?: channels.asks) != channels.asks

    /** So that a look after a change of the channel doesn't wait. A script can change it in a loop, so this too is once a minute. */
    private fun isChanged(now: Long) = (isElsewhere() && now - last.changed !in 0 until AGAIN).also { if (it) last.changed = now }

    /** `Updates.check`. [done] hears what came of it, at once when the server was asked a moment ago. */
    fun check(done: (UpdateState) -> Unit) {
        val isEarly = lock.withLock {
            // One that native code began is as good.
            val isEarly = !busy && isEarly()
            if (!isEarly) waiting += done
            if (busy) return
            busy = !isEarly
            isEarly
        }
        if (!isEarly) return thread { now(asked = true) }
        val state = waits ?: last.state.takeUnless { it is UpdateState.Ready } ?: UpdateState.Nothing
        // A look that nobody asked for keeps its mistake to itself. Now somebody asks, so `Updates.state` says the same as the answer.
        tell(state)
        done(state)
    }

    /** So a loop in a script can't ask the server all the time. Without a connection nobody was asked, and the user may have one by now. */
    private fun isEarly(): Boolean {
        val rest = if (last.state == OFFLINE) SOON else AGAIN
        val now = System.currentTimeMillis()
        return now - last.began in 0 until rest && !isChanged(now)
    }

    private fun look(patient: Boolean = false) = thread {
        if (patient) waitsForScreen()
        val isDue = lock.withLock {
            val now = System.currentTimeMillis()
            // One at a time. The user can change the clock, so a time that is still to come says nothing.
            val isDue = !busy && (isChanged(now) || now - looked !in 0 until every && now - tried !in 0 until AGAIN)
            if (isDue) {
                busy = true
                tried = now
            }
            isDue
        }
        if (isDue) now(asked = false)
    }

    private fun waitsForScreen() = lock.withLock {
        val began = System.nanoTime()
        while (!seen) {
            val left = TimeUnit.MILLISECONDS.toNanos(after) - (System.nanoTime() - began)
            if (left <= 0) break
            changed.awaitNanos(left)
        }
    }

    private fun thread(work: () -> Unit) = Thread({
        Process.setThreadPriority(Process.THREAD_PRIORITY_BACKGROUND)
        work()
    }, "updates").apply { isDaemon = true }.start()

    /** Whoever calls it has set [busy]. The script hears of a mistake only when it [asked]: nobody can do anything about any other one. */
    @Synchronized
    private fun now(asked: Boolean, published: Boolean = false) {
        val now = System.currentTimeMillis()
        last.began = now
        val asks = channels?.asks
        val joinedAtStart = channels?.joined
        last.channel = asks
        var previewEnded = false
        val (state, line) = try {
            val route = ordinary()
            last.channel = channels?.asks
            current()
            val new = download(route) { previewEnded = true }
            if (previewEnded && joinedAtStart != null) {
                channels?.leavePreview(joinedAtStart)
                current()
                last.channel = channels?.asks
            }
            // Not when the user has joined another channel meanwhile.
            val sameChannel = channels?.asks == asks || (previewEnded && channels?.joined == null)
            if (sameChannel) looked = now
            waits = new
            if (new != null) new to "an update is here for the next start" else UpdateState.Nothing to "there is no update"
        } catch (error: Exception) {
            if (previewEnded && joinedAtStart != null) {
                channels?.leavePreview(joinedAtStart)
                current()
                last.channel = channels?.asks
            }
            // Offline, a server that is broken, or a file that isn't what was signed.
            waits = updates.ready()
            val why = error.message ?: error.javaClass.name
            (waits ?: mistake(error, why)) to "no update: $why"
        }
        // One that an ending engine began may have ended because of that, which says nothing about the server.
        if (over) last.began = 0 else last.state = state
        val all = lock.withLock {
            busy = false
            waiting.toList().also { waiting.clear() }
        }
        if (state !is UpdateState.Failed || asked || all.isNotEmpty()) tell(state) else if (heard is UpdateState.Loading) tell(UpdateState.Nothing)
        for (done in all) done(state)
        told(line)
        onLooked?.invoke(published)
        val more = lock.withLock { pending.also { pending = false } }
        if (more) {
            onPublished()
        } else if (isElsewhere()) {
            look()
            plan()
        } else {
            onIdle?.invoke()
        }
    }

    private fun tell(state: UpdateState) {
        if (state != heard) hears(state)
        heard = state
    }

    /** The case of `Error` for the script. The words are those of `release.rs`. */
    private fun mistake(error: Exception, why: String) = when {
        // For the user the app is the newest one that works here.
        "didn't work" in why -> UpdateState.Nothing
        error is UnknownHostException || error is ConnectException || error is NoRouteToHostException -> OFFLINE
        error is SocketTimeoutException -> UpdateState.Failed(1)
        "no space left" in why -> UpdateState.Failed(3)
        else -> UpdateState.Failed(4, why)
    }

    /** Knows whether the server's answer came to its end. A connection that breaks off throws instead, when the server told a length. */
    private class Whole(input: InputStream, private var room: Long = Long.MAX_VALUE) : FilterInputStream(input) {
        private val began = System.nanoTime()

        // A tiny unpacked answer can hide an endless gzip header or empty blocks.
        private fun left(): Long {
            if (room != Long.MAX_VALUE && System.nanoTime() - began > TimeUnit.MILLISECONDS.toNanos(WAIT.toLong())) {
                throw IOException("the patch took too long")
            }
            return room
        }

        private fun took(count: Int) {
            if (count < 0) ended = true
            else if (room != Long.MAX_VALUE) {
                room -= count
                if (room < 0) throw IOException("the packed patch is too long")
            }
        }

        var ended = false
            private set

        override fun read(): Int {
            left()
            return super.read().also { took(if (it < 0) -1 else 1) }
        }

        override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
            val count = minOf(length.toLong(), left()).toInt()
            return super.read(buffer, offset, if (count == 0 && length > 0) 1 else count).also(::took)
        }

        override fun skip(count: Long): Long {
            if (room == Long.MAX_VALUE) return super.skip(count)
            val bytes = ByteArray(1024)
            val read = read(bytes, 0, minOf(count, bytes.size.toLong()).toInt())
            return maxOf(0, read).toLong()
        }
    }

    /** Asks the server for one file, and returns whether it was missing, came with a body, or was unchanged (`304`). */
    private fun get(want: Want, piece: (Long, ByteArray, Int) -> Unit, onPreviewGone: () -> Unit): Came =
        try {
            fetch(want, onPreviewGone = onPreviewGone, piece = piece)
        } catch (error: Exception) {
            if (!want.path.startsWith("patches/")) throw error
            Came(Came.MISSING)
        }

    /**
     * Fetches one path from the app's release server with the same rules as module updates: HTTPS only (except
     * `127.0.0.1`), no redirects, `User-Agent: drip`, 15 s timeouts, `Range` resume, and a hard cap at `want.most`.
     * With [plain], asks for `identity` (never `.gz` or `gzip`), treats 404/403 as missing, and rejects extra bytes.
     */
    internal fun fetch(
        want: Want,
        plain: Boolean = false,
        cancelled: () -> Boolean = { false },
        onConnection: ((HttpURLConnection?) -> Unit)? = null,
        onPreviewGone: () -> Unit = {},
        piece: (Long, ByteArray, Int) -> Unit,
    ): Came {
        val connection = URL(address + want.path).openConnection() as HttpURLConnection
        onConnection?.invoke(connection)
        try {
            connection.connectTimeout = WAIT
            connection.readTimeout = WAIT
            connection.useCaches = false
            // The page of a hotel's network, or another server than the one that the app was built for.
            connection.instanceFollowRedirects = false
            val isFile = want.path.startsWith("files/")
            val patch = want.path.startsWith("patches/")
            val isPackedFile = !plain && (isFile || patch) && want.path.endsWith(".gz")
            val isList = !plain && want.path.endsWith(".list")
            // A pre-packed `.gz` comes as raw bytes (`identity`) and is unpacked here; a whole plain file may still come gzipped.
            // Resumed downloads (`from > 0`) and [plain] files (such as already-packed pictures) always come plain.
            val packs = !plain && want.from == 0L && isFile && !isPackedFile
            connection.setRequestProperty("Accept-Encoding", if (packs) "gzip" else "identity")
            // Android's own would tell the phone's model.
            connection.setRequestProperty("User-Agent", "drip")
            if (want.from > 0) connection.setRequestProperty("Range", "bytes=${want.from}-")
            // Only `.list` ever sends `If-None-Match`; `.next` and files are always fetched whole.
            val askedTag = want.etag?.takeIf { isList && want.from == 0L }
            if (askedTag != null) connection.setRequestProperty("If-None-Match", "\"$askedTag\"")
            val code = connection.responseCode
            if (patch && code != 200) return Came(Came.MISSING)
            var at = when {
                code == 304 && askedTag != null -> {
                    // Drain any empty stream cleanly so keep-alive connections can be reused.
                    try {
                        connection.inputStream?.close()
                    } catch (_: IOException) {
                    }
                    return Came(Came.UNCHANGED)
                }
                code == 200 -> 0L
                code == 206 && connection.getHeaderField("Content-Range").orEmpty().startsWith("bytes ${want.from}-") -> want.from
                // Only HTTP 410 Gone on a joined preview channel's `.list` ends that preview on the phone.
                code == 410 && want.previewList -> {
                    onPreviewGone()
                    connection.errorStream?.use { page -> repeat(4) { if (page.read(ByteArray(1024)) < 0) return Came(Came.MISSING) } }
                    return Came(Came.MISSING)
                }
                // A bucket says 403 when it hasn't something, unless one may ask it for all names.
                want.spare && code in 400..599 || code == 404 && !isFile || plain && (code == 404 || code == 403) -> {
                    // A connection is only used again when all of its answer was read, and the next question comes at once.
                    connection.errorStream?.use { page -> repeat(4) { if (page.read(ByteArray(1024)) < 0) return Came(Came.MISSING) } }
                    return Came(Came.MISSING)
                }
                else -> throw IOException("the server said $code")
            }
            val headerPacked = when (val how = connection.contentEncoding?.lowercase()) {
                null, "identity" -> false
                "gzip" -> when {
                    // Never accept `Content-Encoding: gzip` on a `.gz` URL; fall back to the plain file once.
                    isPackedFile -> return Came(Came.MISSING)
                    packs -> true
                    else -> throw IOException("the server packed what was asked for plain")
                }
                else -> if (isPackedFile) return Came(Came.MISSING) else throw IOException("the server packed it as $how")
            }
            val rawEtag = if (isList && code == 200) connection.getHeaderField("ETag")?.takeIf { it.length <= 128 } else null
            val shaDigest = if (rawEtag != null) MessageDigest.getInstance("SHA-256") else null
            val md5Digest = if (rawEtag != null) MessageDigest.getInstance("MD5") else null
            val unpack = isPackedFile || headerPacked
            val end = want.from + want.most
            val bytes = ByteArray(1 shl 16)
            if (patch && connection.contentLengthLong > want.most) return Came(Came.MISSING)
            val whole = Whole(connection.inputStream, if (patch) want.most else Long.MAX_VALUE)
            try {
                val input = if (unpack) GZIPInputStream(whole, 1 shl 15) else whole
                input.use {
                    while (at < end) {
                        if (cancelled()) throw IOException("cancelled")
                        val count = it.read(bytes, 0, minOf(bytes.size.toLong(), end - at).toInt())
                        if (count < 0) break
                        shaDigest?.update(bytes, 0, count)
                        md5Digest?.update(bytes, 0, count)
                        piece(at, bytes, count)
                        at += count
                    }
                    // Stop any gzip bomb or oversized plain response strictly at the signed file size.
                    if ((unpack || plain) && at == end && it.read() >= 0) {
                        if (isPackedFile) return Came(Came.MISSING)
                        throw IOException("the file is larger than the list says")
                    }
                    if (patch && whole.read() >= 0) return Came(Came.MISSING)
                }
            } catch (error: IOException) {
                // A `.gz` that is broken, or came to its end too early, is the server's mistake and stays one. So the plain file comes instead, or
                // each look would ask for the same bytes again. After a connection that broke off, the next look goes on in the plain one.
                if (isPackedFile && (error is ZipException || whole.ended)) {
                    return Came(Came.MISSING)
                }
                throw error
            }
            // Keep an ETag only when it matches SHA-256 or MD5 of the exact bytes that arrived; return our own lowercase hex.
            val verifiedTag = if (rawEtag != null && shaDigest != null && md5Digest != null) {
                matchingHash(rawEtag, shaDigest.digest(), md5Digest.digest())
            } else {
                ""
            }
            return Came(Came.BODY, verifiedTag)
        } finally {
            onConnection?.invoke(null)
            connection.disconnect()
        }
    }

    /** Returns canonical lowercase hex if [raw] matches [sha256] (64 hex) or [md5] (32 hex), else empty string. */
    private fun matchingHash(raw: String, sha256: ByteArray, md5: ByteArray): String {
        val trimmed = raw.trim()
        val quoted = trimmed.removePrefix("W/")
        if (quoted.length < 2 || !quoted.startsWith("\"") || !quoted.endsWith("\"")) return ""
        val inner = quoted.substring(1, quoted.length - 1)
        val shaHex = sha256.toHex()
        if (inner.length == 64 && inner.equals(shaHex, ignoreCase = true)) return shaHex
        val md5Hex = md5.toHex()
        if (inner.length == 32 && inner.equals(md5Hex, ignoreCase = true)) return md5Hex
        return ""
    }

    private fun ByteArray.toHex(): String {
        val digits = "0123456789abcdef"
        val out = CharArray(size * 2)
        for (index in indices) {
            val byte = this[index].toInt() and 0xff
            out[index * 2] = digits[byte ushr 4]
            out[index * 2 + 1] = digits[byte and 0x0f]
        }
        return String(out)
    }

    companion object {
        /** Between two looks, and after one that didn't go through. */
        const val PAUSE = 30 * 60_000L
        const val AGAIN = 60_000L

        /** After one that found no connection, when the script asks. */
        private const val SOON = 5_000L

        /** So long the first look waits for the first screen. */
        private const val PATIENCE = 3_000L

        /** For the server to answer, and between two pieces. */
        private const val WAIT = 15_000

        private val OFFLINE = UpdateState.Failed(0)

        /** By folder, for all engines of this process: a start anew gives a script no more looks. */
        private val lasts = ConcurrentHashMap<String, Last>()

        /** A test begins as a phone that has asked nobody yet. */
        fun forget() = lasts.values.forEach {
            it.began = 0
            it.state = UpdateState.Nothing
            it.channel = null
            it.changed = 0
            synchronized(it) {
                it.questions.clear()
                it.joined = null
            }
        }
    }
}
