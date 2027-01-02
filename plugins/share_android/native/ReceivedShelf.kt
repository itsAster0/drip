package plugin.share_android

import android.content.Context
import java.io.File
import java.util.UUID
import drip.plugin.Error

/** The cache folder for files received from other apps. Completed files are evicted oldest first like `pick` and `camera`. */
internal object ReceivedShelf {
    private val folder = "received"
    private const val BLOCK = 4096L // fixed: minimum disk block charge
    private val lock = Any()
    private var started = false
    private val kept = ArrayDeque<Pair<File, Long>>()
    private var used = 0L

    /** On the first receive of this process, clears leftovers from an earlier run, including a half copy after a crash. */
    fun prepare(context: Context, reserve: Long, cache: Long): File {
        synchronized(lock) {
            val root = File(context.applicationContext.cacheDir, folder)
            if (!started) {
                if (!root.deleteRecursively()) throw BadShare(Error.Full)
                started = true
                kept.clear()
                used = 0
            }
            if (!root.exists() && !root.mkdirs()) throw BadShare(Error.Full)
            if (cache < BLOCK) throw BadShare(Error.Full)
            if (root.usableSpace - reserve < BLOCK) throw BadShare(Error.Full)
            return root
        }
    }

    fun newFile(root: File): File = File(root, UUID.randomUUID().toString().replace("-", ""))

    /** Adds what one share wrote, evicting the oldest files if the cache would grow past `cache`. */
    fun keep(files: List<File>, cache: Long) {
        synchronized(lock) {
            var total = 0L
            val costs = files.map {
                val cost = maxOf(it.length(), BLOCK)
                total += cost
                it to cost
            }
            if (total > cache) throw BadShare(Error.Full)
            while (used + total > cache && kept.isNotEmpty()) {
                val (old, cost) = kept.removeFirst()
                old.delete()
                used -= cost
            }
            kept.addAll(costs)
            used += total
        }
    }

    /** For tests: starts again as a new process would, so the next receive clears the folder. */
    fun forgetForTest() {
        synchronized(lock) {
            started = false
            kept.clear()
            used = 0
        }
    }
}
