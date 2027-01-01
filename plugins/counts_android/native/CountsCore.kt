package plugin.counts_android

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.Context
import android.os.Build
import android.os.Process
import drip.plugin.App
import drip.plugin.AppInfo
import drip.plugin.AppObserver
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.SecureRandom
import java.util.Calendar
import java.util.Locale
import java.util.TimeZone
import java.util.concurrent.CountDownLatch
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import plugin.counts.Phones

internal enum class ExitKind { CRASH, CUT }

/**
 * Collects, queues and sends counts for one engine. All disk and network work runs off the engine and main threads, in FIFO order.
 * `docs/counts.md` has the wire format and bounds.
 */
class CountsCore internal constructor(
    private val folder: File,
    private val context: Context? = null,
    private val clock: () -> Long = System::currentTimeMillis,
    private val pidOf: () -> Int = Process::myPid,
    private val exitOf: (Int, Long) -> ExitKind = { pid, startedAt ->
        context?.let { exitKind(it, pid, startedAt) } ?: ExitKind.CUT
    },
    internal val phoneId: PhoneId = PhoneId(folder),
) : AppObserver {
    private val lock = ReentrantLock()
    private val sendLock = ReentrantLock()
    private val tasks = ArrayDeque<() -> Unit>()
    private var running = false

    private val openFile = File(folder, "open")
    private val aliveFile = File(folder, "alive")
    private val queueFile = File(folder, "queue")
    private val metaFile = File(folder, "meta")
    private val deniedFile = File(folder, "denied")
    private val ownIdFile = File(folder, "own_id")

    private var loaded: Boolean = false
    private var metaBroken: Boolean = false
    private var phones: Phones = Phones.Month
    private var ask: Boolean = false
    private var consent: Boolean? = null
    private var initialized: Boolean = false
    private var ownId: String? = null
    private var ownIdLoaded: Boolean = false
    private var pendingOwnId: Boolean = false
    private var pendingOwnValue: String? = null
    private var lastSent: Long = 0L
    private var lastTry: Long = 0L
    private var fails: Int = 0
    private val seenUndone = LinkedHashSet<Long>()
    private val queue = ArrayList<Bucket>()

    @Volatile
    private var customServer: String? = null
    @Volatile
    private var lastInfo: AppInfo = AppInfo(context?.packageName ?: "")

    /** Current in-flight screen start, kept in memory until the running module supplies its settings on a cold install or finalized once. */
    private var current: OpenStart? = null
    private var alive: AliveStart? = null
    private var finalizedCurrent: Boolean = false
    private var settledCold: Boolean = false

    private class OpenStart(
        val pid: Int,
        val startedAt: Long,
        val app: String,
        val build: String,
        val release: Long,
        val channel: String,
        val day: String,
        var hadBug: Boolean = false,
        val bugs: LinkedHashSet<String> = LinkedHashSet(),
        var peak: Int = -1,
        var warned: Boolean = false,
        var lowered: Boolean = false,
        var over: Boolean = false,
    )

    private class AliveStart(
        val pid: Int,
        val startedAt: Long,
        val app: String,
        val build: String,
        val release: Long,
        val channel: String,
        val day: String,
    )

    private class Bucket(
        val app: String,
        val build: String,
        val release: Long,
        val channel: String,
        val day: String,
        var msg: String = "",
        var frozen: Boolean = false,
        var starts: Int = 0,
        var bad: Int = 0,
        var bugStarts: Int = 0,
        var crashes: Int = 0,
        var lateCrashes: Int = 0,
        var cut: Int = 0,
        val memory: IntArray = IntArray(8), // fixed: memory fields in the counts format
        val bugs: LinkedHashMap<String, Int> = LinkedHashMap(),
        val undone: LinkedHashSet<Long> = LinkedHashSet(),
    ) {
        fun hasBad() = bad > 0 || lateCrashes > 0 || undone.isNotEmpty()
        fun isEmpty() = starts == 0 && lateCrashes == 0 && undone.isEmpty()
    }

    private enum class PostResult { OK, DROP, RETRY }

    /** Enqueues work off the engine and main threads in strict FIFO order. Never lets a throwable kill the thread or app. */
    internal fun enqueue(work: () -> Unit) {
        val start = synchronized(tasks) {
            tasks.addLast(work)
            if (running) false else { running = true; true }
        }
        if (start) try {
            Thread({
                try {
                    Process.setThreadPriority(Process.THREAD_PRIORITY_BACKGROUND)
                } catch (_: Throwable) {
                }
                while (true) {
                    val next = synchronized(tasks) { tasks.removeFirstOrNull() ?: run { running = false; return@Thread } }
                    try {
                        next()
                    } catch (_: Throwable) {
                        // A counter must never crash the app or strand the worker queue.
                    }
                }
            }, "counts-io").apply { isDaemon = true }.start()
        } catch (_: Throwable) {
            synchronized(tasks) { running = false }
        }
    }

    /** Waits until all queued async work ahead of this call has completed. */
    internal fun drain() {
        val latch = CountDownLatch(1)
        enqueue { latch.countDown() }
        latch.await()
    }

    private fun ensureLoadedLocked() {
        if (loaded) return
        loaded = true
        readMetaLocked()
        readQueueLocked()
    }

    fun allowAsync(yes: Boolean) = enqueue { allow(yes) }

    fun setIdAsync(id: String?) = enqueue { setId(id) }

    internal fun awaitSettings() = lock.withLock {
        initialized = false
        settledCold = false
        current = null
        alive = null
        pendingOwnId = false
        pendingOwnValue = null
    }

    private fun validOwnId(id: String): Boolean {
        val characters = id.codePointCount(0, id.length)
        // fixed: the counts wire format allows an own id of 1 to 64 characters
        if (characters !in 1..64) return false
        var at = 0
        while (at < id.length) {
            val character = id.codePointAt(at)
            if (Character.isISOControl(character)) return false
            at += Character.charCount(character)
        }
        return true
    }

    private fun loadOwnIdLocked(): String? {
        if (ownIdLoaded) return ownId
        ownIdLoaded = true
        ownId = try {
            if (ownIdFile.isFile) ownIdFile.readText(Charsets.UTF_8).takeIf { validOwnId(it) } else null
        } catch (_: Throwable) {
            null
        }
        return ownId
    }

    private fun applyOwnIdLocked(id: String?) {
        ownId = id
        ownIdLoaded = true
        if (id == null) {
            ownIdFile.delete()
            File(folder, "own_id.new").delete()
        } else {
            writeAtomic(ownIdFile, id.toByteArray(Charsets.UTF_8))
        }
    }

    private fun clearOwnIdLocked() {
        pendingOwnId = false
        pendingOwnValue = null
        applyOwnIdLocked(null)
    }

    /** Uses an id of the app's own while allowed, or remembers it until consent. `nil` returns to the random id. */
    internal fun setId(id: String?) {
        if (id != null && !validOwnId(id)) return
        lock.withLock {
            ensureLoadedLocked()
            if (!isAllowedLocked()) {
                pendingOwnId = true
                pendingOwnValue = id
                return
            }
            pendingOwnId = false
            pendingOwnValue = null
            applyOwnIdLocked(id)
        }
    }

    private var intervalMs = 0L
    private var retryMs = 0L
    private var backoffMs = 0L
    @Volatile private var timeoutMs = 0

    internal fun begin(phones: Phones, ask: Boolean, interval: Long, retry: Long, backoff: Long, timeout: Long) {
        var deleteId = false
        var deleteOwnId = false
        lock.withLock {
            ensureLoadedLocked()
            intervalMs = interval.coerceAtLeast(1L)
            retryMs = retry.coerceAtLeast(1L)
            backoffMs = backoff.coerceAtLeast(retryMs)
            timeoutMs = timeout.coerceIn(1L, Int.MAX_VALUE.toLong()).toInt()
            if (initialized && this.phones == phones && this.ask == ask) return
            this.phones = phones
            this.ask = ask
            initialized = true
            if (phones == Phones.Off || !isAllowedLocked()) deleteId = true
            if (!isAllowedLocked()) {
                current = null
                alive = null
                finalizedCurrent = false
                settledCold = false
                queue.clear()
                openFile.delete()
                aliveFile.delete()
                queueFile.delete()
                deleteOwnId = true
            } else if (!settledCold && current != null) {
                settledCold = true
                finishLeftoverLocked(current!!.pid)
                persistOpenLocked(current!!)
                processUndoneLocked(lastInfo)
            }
            if (deleteOwnId) clearOwnIdLocked()
            saveMetaLocked()
        }
        if (deleteId) phoneId.delete()
    }

    fun allow(yes: Boolean) {
        lock.withLock {
            ensureLoadedLocked()
            consent = yes
            metaBroken = false
            if (!yes) {
                // Create the empty marker before removing files so opt-out survives even a full disk.
                createDeniedMarkerLocked()
                current = null
                alive = null
                finalizedCurrent = false
                settledCold = false
                queue.clear()
                openFile.delete()
                aliveFile.delete()
                queueFile.delete()
                clearOwnIdLocked()
                saveMetaLocked()
            } else {
                if (pendingOwnId) {
                    val id = pendingOwnValue
                    pendingOwnId = false
                    pendingOwnValue = null
                    applyOwnIdLocked(id)
                }
                if (saveMetaLocked()) deniedFile.delete()
            }
        }
        if (!yes) phoneId.delete()
    }

    fun isAllowed(wait: Boolean = ask): Boolean = lock.withLock {
        ensureLoadedLocked()
        !metaBroken && (consent ?: !wait)
    }

    private fun isAllowedLocked(): Boolean = !metaBroken && (consent ?: !ask)

    fun setServer(url: String?) {
        customServer = url?.trimEnd('/')
    }

    override fun onStart(info: AppInfo) = enqueue { handleStart(info) }

    override fun onShown(info: AppInfo) = enqueue { handleShown(info) }

    override fun onBug(bug: String, release: String) = enqueue { handleBug(bug) }

    override fun onMemory(band: Int, warned: Boolean, lowered: Boolean) = enqueue {
        lock.withLock {
            val open = current ?: return@withLock
            if (!isAllowedLocked() || band !in BANDS.indices) return@withLock
            open.peak = maxOf(open.peak, band)
            open.warned = open.warned || warned
            open.lowered = open.lowered || lowered
            if (settledCold) persistOpenLocked(open)
        }
    }

    override fun onWell(info: AppInfo) = enqueue { handleWell(info) }

    override fun onFailed(kind: String) = enqueue { handleFailed() }

    override fun onSync(info: AppInfo) {
        drain()
        lock.withLock {
            ensureLoadedLocked()
            lastInfo = info
            if (initialized && isAllowedLocked()) processUndoneLocked(info)
        }
        sendDue(info)
    }

    internal fun handleStart(info: AppInfo): Unit = lock.withLock {
        ensureLoadedLocked()
        lastInfo = info
        if (!info.hasScreen) return
        if (initialized && !isAllowedLocked()) return
        val myPid = pidOf()
        if (initialized) finishLeftoverLocked(myPid)
        val now = clock()
        val open = OpenStart(
            pid = myPid,
            startedAt = now,
            app = info.id,
            build = info.build,
            release = info.release,
            channel = info.channel,
            day = utcDay(now),
        )
        current = open
        alive = null
        finalizedCurrent = false
        settledCold = initialized
        if (initialized && isAllowedLocked()) {
            persistOpenLocked(open)
            processUndoneLocked(info)
        }
    }

    internal fun handleShown(info: AppInfo) {
        var shouldSend = false
        lock.withLock {
            ensureLoadedLocked()
            lastInfo = info
            if (!initialized) return
            if (!isAllowedLocked()) return
            if (!settledCold) {
                settledCold = true
                if (finishLeftoverLocked(current?.pid ?: pidOf())) shouldSend = true
                current?.let(::persistOpenLocked)
                if (processUndoneLocked(info)) shouldSend = true
            } else {
                if (processUndoneLocked(info)) shouldSend = true
            }
            if (queue.any { it.hasBad() }) shouldSend = true
        }
        if (shouldSend && info.server == null && customServer != null) sendInBackground(info)
    }

    internal fun handleBug(bug: String): Unit = lock.withLock {
        ensureLoadedLocked()
        if (!isAllowedLocked()) return
        // A deep stack can exceed the wire limit. Keep whole frames starting at the fault.
        val place = if (bug.length > MAX_BUG_LEN) bug.take(MAX_BUG_LEN + 1).substringBeforeLast(' ', "") else bug
        if (!BUG_PLACE.matches(place)) return
        val open = current ?: return
        open.hadBug = true
        if (place.substringBefore(' ') == "Memory") {
            open.over = true
            if (open.bugs.size == MAX_BUGS && place !in open.bugs) open.bugs.remove(open.bugs.last())
        }
        if (open.bugs.size < MAX_BUGS) open.bugs += place
        if (settledCold) persistOpenLocked(open)
    }

    internal fun handleWell(info: AppInfo) {
        var shouldSend = false
        lock.withLock {
            ensureLoadedLocked()
            lastInfo = info
            if (!initialized || !isAllowedLocked()) return
            finalizeCurrentLocked(crashed = false, cut = false)
            if (isDueLocked(clock())) shouldSend = true
        }
        if (shouldSend && info.server == null && customServer != null) sendInBackground(info)
    }

    internal fun handleFailed() {
        var info: AppInfo
        var shouldSend = false
        lock.withLock {
            ensureLoadedLocked()
            info = lastInfo
            if (!initialized || !isAllowedLocked()) return
            if (!finalizedCurrent && current != null) {
                finalizeCurrentLocked(crashed = true, cut = false)
            } else {
                val settled = alive ?: readAliveLocked()
                alive = null
                aliveFile.delete()
                if (settled != null) recordLateCrashLocked(settled)
            }
            shouldSend = isDueLocked(clock())
        }
        // When Updates has a server, Server.failed() triggers onSync on its background thread.
        if (shouldSend && info.server == null && customServer != null) sendInBackground(info)
    }

    private fun finishLeftoverLocked(currentPid: Int): Boolean {
        val old = readOpenLocked()
        if (old != null) {
            openFile.delete()
            aliveFile.delete()
            alive = null
            val kind = if (old.pid == currentPid) ExitKind.CUT else exitOf(old.pid, old.startedAt)
            val crashed = kind == ExitKind.CRASH
            val cut = kind == ExitKind.CUT && !old.hadBug
            recordFinalizedLocked(old, crashed = crashed, cut = cut)
            return crashed || old.hadBug
        }
        val settled = readAliveLocked() ?: return false
        aliveFile.delete()
        alive = null
        if (settled.pid != currentPid && exitOf(settled.pid, settled.startedAt) == ExitKind.CRASH) {
            recordLateCrashLocked(settled)
            return true
        }
        return false
    }

    private fun finalizeCurrentLocked(crashed: Boolean, cut: Boolean) {
        if (finalizedCurrent) return
        val open = current ?: return
        finalizedCurrent = true
        current = null
        openFile.delete()
        if (!crashed && !cut) {
            val settled = AliveStart(open.pid, open.startedAt, open.app, open.build, open.release, open.channel, open.day)
            alive = settled
            persistAliveLocked(settled)
        } else {
            alive = null
            aliveFile.delete()
        }
        recordFinalizedLocked(open, crashed = crashed, cut = cut)
    }

    private fun recordLateCrashLocked(settled: AliveStart) {
        val bucket = openBucketLocked(settled.app, settled.build, settled.release, settled.channel, settled.day)
        bucket.lateCrashes += 1
        trimAndSaveQueueLocked()
    }

    private fun recordFinalizedLocked(open: OpenStart, crashed: Boolean, cut: Boolean) {
        val bucket = openBucketLocked(open.app, open.build, open.release, open.channel, open.day)
        bucket.starts += 1
        if (open.warned) bucket.memory[0]++
        if (open.over) bucket.memory[1]++
        if (open.lowered) bucket.memory[2]++
        if (open.peak in BANDS.indices) bucket.memory[3 + open.peak]++ // fixed: memory fields in the counts format
        val isBad = open.hadBug || crashed
        if (isBad) bucket.bad += 1
        if (open.hadBug) bucket.bugStarts += 1
        if (crashed) bucket.crashes += 1
        if (cut && !isBad) bucket.cut += 1
        for (bug in open.bugs) {
            val prev = bucket.bugs[bug]
            if (prev != null) bucket.bugs[bug] = prev + 1
            else {
                if (bucket.bugs.size == MAX_BUGS && bug.startsWith("Memory ")) bucket.bugs.remove(bucket.bugs.keys.last())
                if (bucket.bugs.size < MAX_BUGS) bucket.bugs[bug] = 1
            }
        }
        if (lastSent == 0L && !isBad) {
            // Healthy first install waits a full day before its first daily report.
            lastSent = clock()
            saveMetaLocked()
        }
        trimAndSaveQueueLocked()
    }

    private fun processUndoneLocked(info: AppInfo): Boolean {
        var added = false
        for (num in info.undone) {
            if (seenUndone.add(num)) {
                val bucket = openBucketLocked(info.id, info.build, info.release, info.channel, utcDay(clock()))
                if (bucket.undone.size < MAX_UNDONE) {
                    bucket.undone += num
                    added = true
                }
            }
        }
        if (added) {
            saveMetaLocked()
            trimAndSaveQueueLocked()
        }
        return added
    }

    private fun openBucketLocked(app: String, build: String, release: Long, channel: String, day: String): Bucket {
        queue.lastOrNull {
            !it.frozen && it.app == app && it.build == build && it.release == release && it.channel == channel && it.day == day
        }?.let { return it }
        return Bucket(app, build, release, channel, day).also { queue += it }
    }

    private fun isDueLocked(now: Long): Boolean {
        if (!initialized || !isAllowedLocked()) return false
        if (queue.none { !it.isEmpty() }) return false
        var wait = retryMs
        for (attempt in 1 until fails) {
            if (wait >= backoffMs) break
            wait += minOf(wait, backoffMs - wait)
        }
        if (lastTry > 0 && now - lastTry in 0 until wait) return false
        if (queue.any { it.hasBad() }) return true
        return lastSent == 0L || now - lastSent >= intervalMs || now < lastSent
    }

    private fun sendInBackground(info: AppInfo) {
        try {
            Thread({
                try {
                    Process.setThreadPriority(Process.THREAD_PRIORITY_BACKGROUND)
                    sendDue(info)
                } catch (_: Throwable) {
                }
            }, "counts").apply { isDaemon = true }.start()
        } catch (_: Throwable) {
        }
    }

    /** Sends every queued batch when due. Safe to call from any background thread (and from tests). */
    fun sendDue(info: AppInfo = lastInfo, force: Boolean = false): Int {
        return sendLock.withLock {
            val base = (customServer ?: info.server)?.trimEnd('/') ?: return@withLock 0
            if (!isAllowedUrl(base)) return@withLock 0
            var sent = 0
            while (true) {
                val batch = lock.withLock {
                    ensureLoadedLocked()
                    val now = clock()
                    if (!force && sent == 0 && !isDueLocked(now)) return@withLock null
                    if (!initialized || !isAllowedLocked()) return@withLock null
                    val next = queue.firstOrNull { !it.isEmpty() } ?: return@withLock null
                    if (!next.frozen) {
                        next.frozen = true
                        next.msg = randomHex(8) // fixed: message id width for deduplication
                        trimAndSaveQueueLocked()
                    }
                    val mode = phones
                    val own = if (mode == Phones.Off) null else loadOwnIdLocked()
                    Triple(next, mode, own)
                } ?: break
                val (bucket, mode, own) = batch
                val idVal = when {
                    mode == Phones.Off -> null
                    own != null -> IdValue(own, "own")
                    else -> phoneId.idFor(mode, bucket.app, bucket.day)
                }
                if (!isAllowed()) {
                    lock.withLock { clearOwnIdLocked() }
                    phoneId.delete()
                    break
                }
                val body = formatBatch(bucket, idVal)
                val result = post("$base/ext/counts/${bucket.app}", body)
                val keepGoing = lock.withLock {
                    val now = clock()
                    lastTry = now
                    when (result) {
                        PostResult.OK -> {
                            queue.remove(bucket)
                            fails = 0
                            lastSent = now
                            sent++
                            trimAndSaveQueueLocked()
                            saveMetaLocked()
                            true
                        }
                        PostResult.DROP -> {
                            queue.remove(bucket)
                            fails = 0
                            trimAndSaveQueueLocked()
                            saveMetaLocked()
                            true
                        }
                        PostResult.RETRY -> {
                            fails = (fails + 1).coerceAtMost(Long.SIZE_BITS)
                            saveMetaLocked()
                            false
                        }
                    }
                }
                if (!keepGoing) break
            }
            sent
        }
    }

    private fun formatBatch(bucket: Bucket, idVal: IdValue?): ByteArray {
        val bugs = bucket.bugs.entries.sortedByDescending { it.key.startsWith("Memory ") }
        var take = bugs.size
        while (true) {
            val sb = StringBuilder(256) // fixed: initial buffer capacity
            sb.append("drip counts 1\n")
            sb.append("msg ").append(bucket.msg).append('\n')
            sb.append("app ").append(bucket.app).append('\n')
            if (bucket.build.isNotEmpty()) sb.append("build ").append(bucket.build).append('\n')
            sb.append("release ").append(bucket.release).append('\n')
            if (bucket.channel.isNotEmpty()) sb.append("channel ").append(bucket.channel).append('\n')
            sb.append("day ").append(bucket.day).append('\n')
            if (idVal != null) {
                sb.append("id ").append(idVal.hex).append('\n')
                sb.append("id_source ").append(idVal.source).append('\n')
            }
            sb.append("starts ").append(bucket.starts).append('\n')
            sb.append("bad ").append(bucket.bad).append('\n')
            sb.append("bug_starts ").append(bucket.bugStarts).append('\n')
            sb.append("crashes ").append(bucket.crashes).append('\n')
            if (bucket.lateCrashes > 0) sb.append("late_crashes ").append(bucket.lateCrashes).append('\n')
            if (bucket.cut > 0) sb.append("cut ").append(bucket.cut).append('\n')
            for ((i, n) in bucket.memory.withIndex()) {
                if (n > 0) sb.append(MEMORY[i]).append(' ').append(n).append('\n')
            }
            for (i in 0 until take) {
                val (place, count) = bugs[i]
                sb.append("bug ").append(count).append(' ').append(place).append('\n')
            }
            for (num in bucket.undone) sb.append("undone ").append(num).append('\n')
            val bytes = sb.toString().toByteArray(Charsets.UTF_8)
            if (bytes.size <= MAX_MSG_BYTES || take == 0) return bytes
            take--
        }
    }

    private fun post(url: String, body: ByteArray): PostResult {
        val connection = try {
            URL(url).openConnection() as HttpURLConnection
        } catch (_: Throwable) {
            return PostResult.RETRY
        }
        return try {
            connection.requestMethod = "POST"
            connection.doOutput = true
            connection.connectTimeout = timeoutMs
            connection.readTimeout = timeoutMs
            connection.useCaches = false
            connection.instanceFollowRedirects = false
            connection.setRequestProperty("Content-Type", "text/plain; charset=utf-8")
            connection.setRequestProperty("User-Agent", "drip")
            connection.setRequestProperty("Accept-Encoding", "identity")
            connection.setFixedLengthStreamingMode(body.size)
            connection.outputStream.use { it.write(body) }
            val code = connection.responseCode
            val stream = if (code in 200..299) connection.inputStream else connection.errorStream // fixed: HTTP response codes
            stream?.close()
            when {
                code in 200..299 -> PostResult.OK // fixed: HTTP response codes
                code == 400 || code == 413 || code == 422 -> PostResult.DROP // fixed: HTTP response codes
                else -> PostResult.RETRY
            }
        } catch (_: Throwable) {
            PostResult.RETRY
        } finally {
            connection.disconnect()
        }
    }

    private fun createDeniedMarkerLocked() {
        try {
            folder.mkdirs()
            deniedFile.createNewFile()
        } catch (_: Throwable) {
        }
    }

    private fun readMetaLocked() {
        val denied = deniedFile.exists()
        if (denied) {
            consent = false
        }
        if (!metaFile.exists()) return
        val text = try {
            metaFile.readText(Charsets.UTF_8)
        } catch (_: Throwable) {
            // An existing meta file that cannot be read must never fall back to allowed.
            metaBroken = true
            consent = false
            return
        }
        var parsedAny = false
        for (line in text.lineSequence()) {
            val k = line.substringBefore('=', "")
            val v = line.substringAfter('=', "")
            when (k) {
                "consent" -> {
                    parsedAny = true
                    if (!denied) {
                        consent = when (v) {
                            "1" -> true
                            "0" -> false
                            else -> null
                        }
                    }
                }
                "last_sent" -> {
                    parsedAny = true
                    lastSent = v.toLongOrNull() ?: 0L
                }
                "last_try" -> {
                    parsedAny = true
                    lastTry = v.toLongOrNull() ?: 0L
                }
                "fails" -> {
                    parsedAny = true
                    fails = v.toIntOrNull() ?: 0
                }
                "undone" -> {
                    parsedAny = true
                    v.split(',').mapNotNull { it.toLongOrNull() }.forEach(seenUndone::add)
                }
            }
        }
        if (text.isNotEmpty() && !parsedAny) {
            metaBroken = true
            consent = false
        }
    }

    private fun saveMetaLocked(): Boolean {
        val sb = StringBuilder()
        sb.append("consent=").append(when (consent) { true -> "1"; false -> "0"; null -> "none" }).append('\n')
        sb.append("last_sent=").append(lastSent).append('\n')
        sb.append("last_try=").append(lastTry).append('\n')
        sb.append("fails=").append(fails).append('\n')
        if (seenUndone.isNotEmpty()) sb.append("undone=").append(seenUndone.joinToString(",")).append('\n')
        return writeAtomic(metaFile, sb.toString().toByteArray(Charsets.UTF_8))
    }

    private fun persistOpenLocked(open: OpenStart) {
        val sb = StringBuilder()
        sb.append("pid=").append(open.pid).append('\n')
        sb.append("started_at=").append(open.startedAt).append('\n')
        sb.append("app=").append(open.app).append('\n')
        sb.append("build=").append(open.build).append('\n')
        sb.append("release=").append(open.release).append('\n')
        sb.append("channel=").append(open.channel).append('\n')
        sb.append("day=").append(open.day).append('\n')
        sb.append("had_bug=").append(if (open.hadBug) "1" else "0").append('\n')
        sb.append("peak=").append(open.peak).append('\n')
        if (open.warned) sb.append("warned=1\n")
        if (open.lowered) sb.append("lowered=1\n")
        if (open.over) sb.append("over=1\n")
        for (bug in open.bugs) sb.append("bug=").append(bug).append('\n')
        writeAtomic(openFile, sb.toString().toByteArray(Charsets.UTF_8))
    }

    private fun persistAliveLocked(settled: AliveStart) {
        // Written atomically after `open` is removed so power loss never leaves half a line.
        val line = "${settled.pid}|${settled.startedAt}|${settled.app}|${settled.build}|${settled.release}|${settled.channel}|${settled.day}\n"
        writeAtomic(aliveFile, line.toByteArray(Charsets.UTF_8))
    }

    private fun readAliveLocked(): AliveStart? {
        val line = readText(aliveFile)?.lineSequence()?.firstOrNull() ?: return null
        val parts = line.split('|')
        // fixed: seven fields in the alive marker line
        if (parts.size != 7) return null
        val fields = parts.iterator()
        val pid = fields.next().toIntOrNull() ?: return null
        val startedAt = fields.next().toLongOrNull() ?: return null
        val app = fields.next()
        val build = fields.next()
        val release = fields.next().toLongOrNull() ?: return null
        val channel = fields.next()
        val day = fields.next()
        if (pid <= 0 || startedAt <= 0L || app.isEmpty() || day.isEmpty()) return null
        return AliveStart(pid, startedAt, app, build, release, channel, day)
    }

    private fun readOpenLocked(): OpenStart? {
        val text = readText(openFile) ?: return null
        var pid = 0
        var startedAt = 0L
        var app = ""
        var build = ""
        var release = 0L
        var channel = ""
        var day = ""
        var hadBug = false
        var peak = -1
        var warned = false
        var lowered = false
        var over = false
        val bugs = LinkedHashSet<String>()
        for (line in text.lineSequence()) {
            val k = line.substringBefore('=', "")
            val v = line.substringAfter('=', "")
            when (k) {
                "pid" -> pid = v.toIntOrNull() ?: 0
                "started_at" -> startedAt = v.toLongOrNull() ?: 0L
                "app" -> app = v
                "build" -> build = v
                "release" -> release = v.toLongOrNull() ?: 0L
                "channel" -> channel = v
                "day" -> day = v
                "peak" -> peak = v.toIntOrNull() ?: -1
                "warned" -> warned = v == "1"
                "lowered" -> lowered = v == "1"
                "over" -> over = v == "1"
                "had_bug" -> hadBug = v == "1"
                "bug" -> if (v.length <= MAX_BUG_LEN && BUG_PLACE.matches(v) && bugs.size < MAX_BUGS) bugs += v
            }
        }
        if (app.isEmpty() || day.isEmpty()) return null
        return OpenStart(pid, startedAt, app, build, release, channel, day, hadBug, bugs, peak, warned, lowered, over)
    }

    private fun readQueueLocked() {
        val text = readText(queueFile) ?: return
        var cur: Bucket? = null
        for (line in text.lineSequence()) {
            if (line == "---") {
                cur = null
                continue
            }
            val k = line.substringBefore('=', "")
            val v = line.substringAfter('=', "")
            if (k == "header") {
                val p = v.split('|')
                if (p.size >= 5) { // fixed: five bucket fields in the queue format
                    cur = Bucket(p[0], p[1], p[2].toLongOrNull() ?: 0L, p[3], p[4]).also { queue += it } // fixed: five bucket fields in the queue format
                }
                continue
            }
            val b = cur ?: continue
            when (k) {
                "msg" -> b.msg = v
                "frozen" -> b.frozen = v == "1"
                "starts" -> b.starts = v.toIntOrNull() ?: 0
                "bad" -> b.bad = v.toIntOrNull() ?: 0
                "bug_starts" -> b.bugStarts = v.toIntOrNull() ?: 0
                "crashes" -> b.crashes = v.toIntOrNull() ?: 0
                "late_crashes" -> b.lateCrashes = v.toIntOrNull() ?: 0
                "memory" -> v.split(',').take(b.memory.size).forEachIndexed { i, n -> b.memory[i] = n.toIntOrNull() ?: 0 }
                "cut" -> b.cut = v.toIntOrNull() ?: 0
                "bug" -> {
                    val count = v.substringBefore(' ', "").toIntOrNull() ?: continue
                    val place = v.substringAfter(' ', "")
                    if (place.length <= MAX_BUG_LEN && BUG_PLACE.matches(place) && b.bugs.size < MAX_BUGS) b.bugs[place] = count
                }
                "undone" -> v.toLongOrNull()?.let { if (b.undone.size < MAX_UNDONE) b.undone += it }
            }
        }
    }

    private fun trimAndSaveQueueLocked() {
        if (queue.isEmpty()) {
            queueFile.delete()
            return
        }
        var bytes = encodeQueueLocked()
        while (bytes.size > MAX_QUEUE_BYTES && queue.size > 1) {
            queue.removeAt(0)
            bytes = encodeQueueLocked()
        }
        writeAtomic(queueFile, bytes)
    }

    private fun encodeQueueLocked(): ByteArray {
        val sb = StringBuilder()
        for (b in queue) {
            sb.append("header=").append(b.app).append('|').append(b.build).append('|').append(b.release).append('|').append(b.channel).append('|').append(b.day).append('\n')
            if (b.msg.isNotEmpty()) sb.append("msg=").append(b.msg).append('\n')
            if (b.frozen) sb.append("frozen=1\n")
            sb.append("starts=").append(b.starts).append('\n')
            sb.append("bad=").append(b.bad).append('\n')
            sb.append("bug_starts=").append(b.bugStarts).append('\n')
            sb.append("crashes=").append(b.crashes).append('\n')
            if (b.lateCrashes > 0) sb.append("late_crashes=").append(b.lateCrashes).append('\n')
            sb.append("memory=").append(b.memory.joinToString(",")).append('\n')
            if (b.cut > 0) sb.append("cut=").append(b.cut).append('\n')
            for ((place, count) in b.bugs) sb.append("bug=").append(count).append(' ').append(place).append('\n')
            for (num in b.undone) sb.append("undone=").append(num).append('\n')
            sb.append("---\n")
        }
        return sb.toString().toByteArray(Charsets.UTF_8)
    }

    private fun readText(file: File): String? = try {
        if (file.isFile) file.readText(Charsets.UTF_8) else null
    } catch (_: IOException) {
        null
    }

    private fun writeAtomic(file: File, bytes: ByteArray): Boolean {
        return try {
            folder.mkdirs()
            val tmp = File(file.path + ".new")
            tmp.writeBytes(bytes)
            if (tmp.renameTo(file)) true else {
                tmp.delete()
                false
            }
        } catch (_: Throwable) {
            // Never crash the app because counts couldn't be written.
            false
        }
    }

    internal fun queueCount(): Int = lock.withLock {
        ensureLoadedLocked()
        queue.size
    }

    companion object {
        private const val MAX_QUEUE_BYTES = 16 * 1024 // fixed: bound private data retained on disk
        private const val MAX_MSG_BYTES = 4 * 1024 // fixed: counts wire format and privacy bounds
        private const val MAX_BUGS = 16 // fixed: counts wire format and privacy bounds
        private const val MAX_UNDONE = 16 // fixed: counts wire format and privacy bounds
        private const val MAX_BUG_LEN = 256 // fixed: counts wire format and privacy bounds

        private val BANDS = listOf("32", "64", "96", "128", "more")
        private val MEMORY = listOf("mem_warn", "mem_over", "mem_lower") + BANDS.map { "mem_peak $it" }
        private val BUG_PLACE = Regex("[A-Za-z][A-Za-z0-9]*( [0-9]+:[0-9]+){0,32}")
        private val random = SecureRandom()
        private val HEX = "0123456789abcdef".toCharArray()
        private val instances = HashMap<String, CountsCore>()

        fun of(app: App): CountsCore = synchronized(instances) {
            val dir = File(app.context.noBackupFilesDir, "counts")
            val key = try { dir.canonicalPath } catch (_: IOException) { dir.absolutePath }
            val core = instances.getOrPut(key) { CountsCore(dir, app.context) }
            app.observe(core)
            core
        }

        /** For tests that clear the counts folder in the same process. */
        fun forget() = synchronized(instances) { instances.clear() }

        internal fun utcDay(ms: Long): String {
            val cal = Calendar.getInstance(TimeZone.getTimeZone("UTC"))
            cal.timeInMillis = ms
            val y = cal.get(Calendar.YEAR)
            val m = cal.get(Calendar.MONTH) + 1
            val d = cal.get(Calendar.DAY_OF_MONTH)
            return String.format(Locale.US, "%04d-%02d-%02d", y, m, d)
        }

        internal fun randomHex(bytes: Int): String {
            val raw = ByteArray(bytes).also(random::nextBytes)
            val out = CharArray(bytes * 2)
            for (i in raw.indices) {
                val b = raw[i].toInt() and 0xFF
                out[i * 2] = HEX[b ushr 4] // fixed: high hex digit
                out[i * 2 + 1] = HEX[b and 0x0F]
            }
            return String(out)
        }

        internal fun isAllowedUrl(url: String): Boolean = try {
            val u = URL(url)
            u.protocol == "https" || (u.protocol == "http" && u.host == "127.0.0.1")
        } catch (_: Exception) {
            false
        }

        internal fun exitKind(context: Context, pid: Int, startedAt: Long): ExitKind {
            if (pid <= 0 || startedAt <= 0L || Build.VERSION.SDK_INT < 30) return ExitKind.CUT
            return try {
                val am = context.getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager ?: return ExitKind.CUT
                val list = am.getHistoricalProcessExitReasons(context.packageName, pid, 1)
                val info = list.firstOrNull() ?: return ExitKind.CUT
                if (info.pid != pid || info.timestamp < startedAt) return ExitKind.CUT
                when (info.reason) {
                    ApplicationExitInfo.REASON_CRASH,
                    ApplicationExitInfo.REASON_CRASH_NATIVE,
                    ApplicationExitInfo.REASON_ANR,
                    ApplicationExitInfo.REASON_INITIALIZATION_FAILURE,
                    -> ExitKind.CRASH
                    else -> ExitKind.CUT
                }
            } catch (_: Exception) {
                ExitKind.CUT
            }
        }
    }
}
