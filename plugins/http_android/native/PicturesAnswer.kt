package plugin.http_android

import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Image
import drip.plugin.Tries
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.atomic.AtomicLong
import plugin.pictures.Pictures

/**
 * Keeps each picture in a file, in the folder that Android may clear. The start of its name is made from the address, and its time says when
 * the server was asked last. A new picture gets a new name, because the screen may still show the old one.
 */
class PicturesAnswer(app: App) : Pictures {
    private val folder = File(app.context.cacheDir, "pictures")
    private val lock = Any()
    private val writing = HashSet<File>()

    /** What the app has got since it began. The screen may still show it, and reads it again when it comes back. */
    private val given = HashSet<File>()

    /** Cleans leftovers from earlier runs before the first picture. */
    private var tidied = false
    private val seq = AtomicLong()

    override fun load(call: Tries<Image>, url: String, each: Long, room: Long, connect: Long, wait: Long, redirects: Long, fresh: Long) = call.work {
        synchronized(lock) {
            if (!tidied) makeRoom(room, cleanHalf = true)
            tidied = true
        }
        val name = MessageDigest.getInstance("SHA-256").digest(url.toByteArray()).joinToString("") { "%02x".format(it) }
        val old = synchronized(lock) {
            folder.listFiles { file -> file.name.startsWith(name) && file.isFile }?.maxByOrNull { it.lastModified() }?.also { given += it }
        }
        val now = System.currentTimeMillis()
        if (old != null && old.isFile && now - old.lastModified() in 0 until fresh) return@work call.done(Image(old))
        folder.mkdirs()
        // It gets its name when all of it is there, because the app can end at any time.
        val half = synchronized(lock) {
            File.createTempFile("half", null, folder).also { writing += it }
        }
        var kept = false
        try {
            val status = try {
                askInto(call, url, each.toInt(), half, connect.toInt(), wait.toInt(), redirects.toInt())
            } catch (error: Broken) {
                // Yesterday's picture is better than none.
                return@work if (old != null && old.isFile) call.done(Image(old)) else call.fail(error.why)
            }
            if (status != 200) return@work call.fail(Error.Failed("There is no picture here ($status)"))
            if (old != null && runCatching { sameBytes(old, half) }.getOrDefault(false)) {
                old.setLastModified(now)
                return@work call.done(Image(old))
            }
            val new = File(folder, "$name-$now-${seq.incrementAndGet()}")
            synchronized(lock) { given += new }
            if (!half.renameTo(new)) return@work call.fail(Error.Full)
            kept = true
            makeRoom(room)
            call.done(Image(new))
        } finally {
            synchronized(lock) { writing -= half }
            if (!kept) half.delete()
        }
    }

    private fun sameBytes(a: File, b: File): Boolean {
        if (a.length() != b.length()) return false
        val one = ByteArray(16_384) // fixed: comparison buffer only
        val two = ByteArray(one.size)
        a.inputStream().use { first ->
            b.inputStream().use { second ->
                while (true) {
                    val count = first.read(one)
                    if (count < 0) return second.read() < 0
                    var at = 0
                    while (at < count) {
                        val got = second.read(two, at, count - at)
                        if (got < 0) return false
                        at += got
                    }
                    for (i in 0 until count) if (one[i] != two[i]) return false
                }
            }
        }
    }

    /** Those asked for longest ago go first, but none that the app has got. When these alone are too many, the next run clears them. */
    private fun makeRoom(room: Long, cleanHalf: Boolean = false) = synchronized(lock) {
        var left = room - given.sumOf { it.length() }
        for (file in folder.listFiles().orEmpty().sortedByDescending { it.lastModified() }) {
            if (file in given || file in writing) continue
            if (file.name.startsWith("half")) {
                if (cleanHalf) file.delete()
                continue
            }
            left -= file.length()
            if (left < 0) file.delete()
        }
    }
}
