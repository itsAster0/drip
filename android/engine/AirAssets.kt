package drip.engine

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Handler
import android.os.Looper
import android.os.Process
import drip.renderer.AirLoader
import drip.renderer.Decoded
import drip.renderer.Pictures
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.RandomAccessFile
import java.net.HttpURLConnection
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/**
 * Fetches, verifies and caches over-the-air pictures (`release/air_assets`) for the running release.
 *
 * Security and crash-safety rules:
 * - Every filename on disk is strictly our own 64 lowercase hex digits (`<sha256>`), plus `<sha256>.part`
 *   while downloading and `<sha256>.new` while syncing before atomic rename.
 * - Power loss at any step is safe: `<sha256>` is only created by atomic rename after SHA-256 matches
 *   and `<sha256>.new` has synced (`fd.sync()`).
 * - SHA-256 is checked before decoding on arrival AND once per process before the first decode, always on
 *   the exact same [ByteArray] in memory that is handed to [Pictures.decode].
 * - A single serial worker runs at most one download at a time; on-demand requests from a visible screen
 *   always go before background prefetch, and prefetch runs only after `shown()`, only when no module update
 *   is running, and only on an unmetered network (`NET_CAPABILITY_NOT_METERED`).
 */
internal class AirAssets(
    private val folder: File,
    entries: Map<String, Entry>,
    private val server: Server?,
    private val serverKey: String,
    private val isUnmetered: () -> Boolean,
) : AirLoader {
    data class Entry(val hash: String, val size: Int, val width: Int, val height: Int)

    private class Demand(val entry: Entry, val size: Int, val done: (Decoded?) -> Unit)

    private val entries: Map<String, Entry> = entries.filterValues {
        isHex64(it.hash) && it.size in 1..MOST_FILE && Pictures.fitsPixels(it.width, it.height)
    }

    private val lock = ReentrantLock()
    private val wake = lock.newCondition()
    private val demand = ArrayDeque<Demand>()
    private val prefetch = ArrayDeque<Entry>()
    private val watchers = CopyOnWriteArrayList<() -> Unit>()
    private val main = Handler(Looper.getMainLooper())

    private var pendingKeep: Set<String>? = null
    private var shown = false
    private var started = false
    @Volatile
    private var closed = false
    @Volatile
    private var activeConnection: HttpURLConnection? = null

    private val idleHook: () -> Unit = {
        lock.withLock { wake.signalAll() }
    }

    init {
        server?.onIdle = idleHook
    }

    override fun has(source: String): Boolean = entries.containsKey(source)

    override fun load(source: String, size: Int, done: (Decoded?) -> Unit) {
        val entry = entries[source] ?: return done(null)
        lock.withLock {
            if (closed) return done(null)
            demand.addLast(Demand(entry, size, done))
            ensureWorkerLocked()
            wake.signalAll()
        }
    }

    override fun watchOnline(callback: () -> Unit): () -> Unit {
        watchers.add(callback)
        return { watchers.remove(callback) }
    }

    /** Called after `Releases::shown()` succeeds: evicts unneeded cached pictures and queues unmetered prefetch. */
    fun onShown(keep: Set<String>) {
        lock.withLock {
            if (closed) return
            pendingKeep = keep
            shown = true
            queueMissingLocked()
            ensureWorkerLocked()
            wake.signalAll()
        }
    }

    /** Called when the network returns: clears per-server 404 memory, re-checks prefetch, and notifies blank views. */
    fun online() {
        val prefix = "$serverKey|"
        missing.keys.removeIf { it.startsWith(prefix) }
        lock.withLock {
            if (!closed && shown) {
                queueMissingLocked()
                ensureWorkerLocked()
                wake.signalAll()
            }
        }
        if (watchers.isNotEmpty()) {
            main.post {
                if (closed) return@post
                for (watcher in watchers) watcher()
            }
        }
    }

    /** Cancels any in-flight download and detaches from [Pictures] when this engine ends or rolls back. */
    fun close() {
        val leftover: List<Demand>
        lock.withLock {
            if (closed) return
            closed = true
            leftover = demand.toList()
            demand.clear()
            prefetch.clear()
            wake.signalAll()
        }
        activeConnection?.disconnect()
        if (server?.onIdle === idleHook) server.onIdle = null
        watchers.clear()
        Pictures.clearAir(this)
        for (item in leftover) item.done(null)
    }

    private fun queueMissingLocked() {
        prefetch.clear()
        val seen = HashSet<String>()
        for (entry in entries.values) {
            if (!seen.add(entry.hash)) continue
            val file = File(folder, entry.hash)
            if (!file.isFile || file.length() != entry.size.toLong()) {
                prefetch.addLast(entry)
            }
        }
    }

    private fun ensureWorkerLocked() {
        if (started) return
        started = true
        Thread({
            Process.setThreadPriority(Process.THREAD_PRIORITY_BACKGROUND)
            loop()
        }, "drip air assets").apply { isDaemon = true }.start()
    }

    private fun loop() {
        while (true) {
            var evictKeep: Set<String>? = null
            var batch: List<Demand>? = null
            var nextPrefetch: Entry? = null
            lock.withLock {
                while (true) {
                    if (closed) return
                    val keep = pendingKeep
                    if (keep != null) {
                        pendingKeep = null
                        evictKeep = keep
                        break
                    }
                    if (demand.isNotEmpty()) {
                        val first = demand.removeFirst()
                        val same = ArrayList<Demand>()
                        same.add(first)
                        val cursor = demand.iterator()
                        while (cursor.hasNext()) {
                            val item = cursor.next()
                            if (item.entry.hash == first.entry.hash) {
                                same.add(item)
                                cursor.remove()
                            }
                        }
                        batch = same
                        break
                    }
                    if (shown && prefetch.isNotEmpty() && server != null && !server.isBusy && isUnmetered()) {
                        nextPrefetch = prefetch.removeFirst()
                        break
                    }
                    try {
                        wake.await()
                    } catch (_: InterruptedException) {
                        return
                    }
                }
            }
            evictKeep?.let { evictFolder(folder, it) }
            batch?.let { items ->
                val bytes = loadVerifiedBytes(items[0].entry)
                for (item in items) {
                    val decoded = if (bytes != null && !closed) decodeSafe(bytes, item.size) else null
                    item.done(decoded)
                }
            }
            nextPrefetch?.let { entry ->
                // Prefetch stops at the signed hash and file on disk; never decodes an off-screen picture.
                loadVerifiedBytes(entry)
            }
        }
    }

    private fun decodeSafe(bytes: ByteArray, size: Int): Decoded? = try {
        Pictures.decode(bytes, size, soft = false)
    } catch (_: Exception) {
        null
    } catch (_: OutOfMemoryError) {
        null
    }

    /**
     * Returns the exact verified [ByteArray] for [entry], checking SHA-256 on arrival and once per process
     * before first decode on the exact bytes that will be decoded. Returns `null` on offline, 404, bad hash,
     * cancellation, or full disk (never throwing).
     */
    private fun loadVerifiedBytes(entry: Entry): ByteArray? {
        if (closed) return null
        val file = File(folder, entry.hash)
        if (file.isFile) {
            if (file.length() != entry.size.toLong()) {
                file.delete()
            } else {
                val local = try {
                    file.readBytes()
                } catch (_: IOException) {
                    null
                }
                if (local != null && local.size == entry.size) {
                    if (verified.containsKey(entry.hash)) return local
                    if (sha256Hex(local) == entry.hash) {
                        verified[entry.hash] = true
                        return local
                    }
                    // Damaged on disk between starts: delete and re-download.
                    file.delete()
                }
            }
        }
        val activeServer = server ?: return null
        val missingKey = "$serverKey|${entry.hash}"
        if (missing.containsKey(missingKey)) return null
        return download(activeServer, entry, missingKey)
    }

    private fun download(activeServer: Server, entry: Entry, missingKey: String): ByteArray? {
        if (closed) return null
        try {
            if (!folder.isDirectory && !folder.mkdirs() && !folder.isDirectory) return null
        } catch (_: SecurityException) {
            return null
        }
        val part = File(folder, "${entry.hash}.part")
        val start = if (part.isFile && part.length() in 1L until entry.size.toLong()) {
            part.length()
        } else {
            part.delete()
            0L
        }
        val want = Want(
            path = "files/${entry.hash}",
            from = start,
            most = entry.size.toLong() - start,
        )
        var opened: RandomAccessFile? = null
        val status = try {
            opened = RandomAccessFile(part, "rw")
            val randomFile = opened
            var wroteAny = false
            activeServer.fetch(
                want = want,
                plain = true,
                cancelled = { closed },
                onConnection = { activeConnection = it },
            ) { at, buffer, count ->
                if (!wroteAny && at == 0L) {
                    // Server returned 200 instead of 206: overwrite from byte 0.
                    randomFile.setLength(0L)
                }
                wroteAny = true
                randomFile.seek(at)
                randomFile.write(buffer, 0, count)
            }.status
        } catch (_: IOException) {
            // Leave partial `.part` for `Range` resume unless oversized, empty, or cancelled.
            if (closed || part.length() !in 1L until entry.size.toLong()) part.delete()
            return null
        } finally {
            try {
                opened?.close()
            } catch (_: IOException) {
            }
        }
        if (status == Came.MISSING) {
            part.delete()
            missing[missingKey] = true
            return null
        }
        if (closed || status != Came.BODY || !part.isFile) {
            if (closed || part.length() !in 1L until entry.size.toLong()) part.delete()
            return null
        }
        if (part.length() != entry.size.toLong()) {
            // Keep a shorter `.part` so the next try resumes via `Range`; drop an empty or oversized file.
            if (part.length() !in 1L until entry.size.toLong()) part.delete()
            return null
        }
        val bytes = try {
            part.readBytes()
        } catch (_: IOException) {
            part.delete()
            return null
        }
        if (bytes.size != entry.size || sha256Hex(bytes) != entry.hash) {
            part.delete()
            return null
        }
        // Power-loss safe order: write `<hash>.new`, sync its bytes, atomically rename to `<hash>`, then remove `.part`.
        val fresh = File(folder, "${entry.hash}.new")
        val target = File(folder, entry.hash)
        try {
            FileOutputStream(fresh).use { out ->
                out.write(bytes)
                out.fd.sync()
            }
            if (!fresh.renameTo(target)) {
                fresh.delete()
                part.delete()
                return null
            }
        } catch (_: IOException) {
            // Full disk or I/O error: picture stays empty and everything else goes on.
            fresh.delete()
            part.delete()
            return null
        }
        part.delete()
        verified[entry.hash] = true
        return bytes
    }

    companion object {
        private const val MOST_FILE = 4 shl 20

        /** Hashes already checked by SHA-256 in this process before first decode. */
        internal val verified = ConcurrentHashMap<String, Boolean>()

        /** `<serverKey>|<sha256>` entries that returned 404/403 in this process, cleared on [online]. */
        internal val missing = ConcurrentHashMap<String, Boolean>()

        /** Overridden only in tests to simulate metered vs unmetered networks. */
        @Volatile
        internal var unmeteredOf: ((Context?) -> Boolean)? = null

        internal fun isHex64(name: String): Boolean =
            name.length == 64 && name.all { it in '0'..'9' || it in 'a'..'f' }

        internal fun isUnmetered(context: Context?): Boolean {
            unmeteredOf?.let { return it(context) }
            val app = context ?: return false
            return try {
                val manager = app.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager ?: return false
                val active = manager.activeNetwork ?: return false
                val capabilities = manager.getNetworkCapabilities(active) ?: return false
                capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
            } catch (_: SecurityException) {
                // Without ACCESS_NETWORK_STATE, never spend metered mobile data in the background.
                false
            } catch (_: Exception) {
                false
            }
        }

        /** Deletes every cached file in [folder] whose 64-hex name is not in [keep] (and any stale `.new`/unneeded `.part`). */
        internal fun evictFolder(folder: File, keep: Set<String>) {
            val files = folder.listFiles() ?: return
            for (file in files) {
                val name = file.name
                val keepIt = when {
                    isHex64(name) -> name in keep
                    name.endsWith(".part") -> {
                        val stem = name.removeSuffix(".part")
                        isHex64(stem) && stem in keep
                    }
                    else -> false
                }
                if (!keepIt) file.delete()
            }
        }

        /** Evicts unneeded files on a background daemon thread when the running release itself has no `air_assets`. */
        internal fun evictAsync(folder: File, keep: Set<String>) {
            if (!folder.isDirectory) return
            Thread({
                Process.setThreadPriority(Process.THREAD_PRIORITY_BACKGROUND)
                evictFolder(folder, keep)
            }, "drip air evict").apply { isDaemon = true }.start()
        }

        internal fun sha256Hex(bytes: ByteArray): String {
            val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
            val digits = "0123456789abcdef"
            val out = CharArray(digest.size * 2)
            for (at in digest.indices) {
                val value = digest[at].toInt() and 0xff
                out[at * 2] = digits[value ushr 4]
                out[at * 2 + 1] = digits[value and 0x0f]
            }
            return String(out)
        }

        /** Resets process-wide verification and 404 caches between tests. */
        internal fun forget() {
            verified.clear()
            missing.clear()
            unmeteredOf = null
        }
    }
}
