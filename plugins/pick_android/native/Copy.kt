package plugin.pick_android

import android.content.Context
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import android.system.Os
import android.system.OsConstants
import android.system.StructPollfd
import drip.plugin.Error
import drip.plugin.Image
import drip.plugin.Photos
import java.io.File
import java.io.IOException
import java.util.UUID
import java.util.concurrent.atomic.AtomicBoolean
import plugin.pick.Chosen

internal class Problem(val why: Error) : Exception()

private const val LIMIT = 20L * 1024 * 1024
private const val RESERVE = 2L * 1024 * 1024

/** Only completed batches count towards the cache. Never evict another caller's work in progress. */
internal class Shelf(private val room: Long = 200L * 1024 * 1024) {
    private val kept = ArrayDeque<Pair<File, Long>>()
    private var used = 0L
    private var copying = 0
    private var started = false

    @Synchronized
    fun begin(cache: File): File {
        val root = File(cache, "picked")
        if (!started) {
            if (!root.deleteRecursively()) throw Problem(Error.Full)
            started = true
        }
        root.mkdirs()
        if (copying >= 3) throw Problem(Error.Failed("Other files are still being copied"))
        if (root.usableSpace < LIMIT * (copying + 1) + RESERVE) throw Problem(Error.Full)
        val folder = File(root, UUID.randomUUID().toString())
        if (!folder.mkdir()) throw Problem(Error.Full)
        copying++
        return folder
    }

    @Synchronized
    fun end(folder: File, bytes: Long?) {
        copying--
        try {
            if (bytes == null) return
            // Charge at least one disk block, even for an empty document.
            val size = maxOf(bytes, 4096L)
            while (used + size > room) {
                val (old, cost) = kept.first()
                if (!old.deleteRecursively()) throw Problem(Error.Full)
                kept.removeFirst()
                used -= cost
            }
            kept.addLast(folder to size)
            used += size
        } finally {
            if (kept.lastOrNull()?.first != folder) folder.deleteRecursively()
        }
    }
}

private val shelf = Shelf()

internal fun displayName(value: String?): String = buildString {
    val text = value.orEmpty()
    var i = 0
    while (i < text.length && length < 120) {
        val point = text.codePointAt(i)
        i += Character.charCount(point)
        if (point == '/'.code || point == '\\'.code || Character.isISOControl(point) ||
            point in 0xd800..0xdfff || point == 0x061c || point in 0x200e..0x200f ||
            point in 0x202a..0x202e || point in 0x2066..0x2069) continue
        if (length + Character.charCount(point) > 120) break
        appendCodePoint(point)
    }
}.ifBlank { "file" }.let { if (it.all { c -> c == '.' }) "file" else it }

internal class Copy(private val context: Context) {
    private val resolver = context.contentResolver
    private val signal = CancellationSignal()
    val stopped = AtomicBoolean()
    private var left = LIMIT

    fun cancel() = signal.cancel()

    private fun checkWaiting() {
        if (stopped.get()) throw IOException()
    }

    fun read(items: List<Uri>, types: List<String>?, maxSide: Int = 0, maxSize: Long = 0L): List<Chosen> {
        checkWaiting()
        val folder = shelf.begin(context.cacheDir)
        var keptBytes: Long? = null
        try {
            val all = items.mapIndexed { index, uri -> one(uri, folder, index, types, maxSide, maxSize) }
            checkWaiting()
            keptBytes = all.sumOf { it.size }
            return all
        } finally {
            shelf.end(folder, keptBytes)
        }
    }

    private fun one(uri: Uri, folder: File, index: Int, types: List<String>?, maxSide: Int, maxSize: Long): Chosen {
        checkWaiting()
        val mime = resolver.getType(uri)?.takeIf { it.length <= 127 }?.lowercase().orEmpty()
        if (!validType(mime) || (types ?: listOf("image/*")).none {
                it == mime || it == "*/*" || it == mime.substringBefore('/') + "/*"
            }) throw Problem(Error.Failed("This file is of the wrong type"))
        val column = OpenableColumns.DISPLAY_NAME
        val name = resolver.query(uri, arrayOf(column), null, null, null, signal)?.use {
            val at = it.getColumnIndex(column)
            if (at >= 0 && it.moveToFirst()) it.getString(at) else null
        }
        checkWaiting()
        val file = File(folder, index.toString())
        val descriptor = resolver.openFileDescriptor(uri, "r", signal) ?: throw IOException()
        ParcelFileDescriptor.AutoCloseInputStream(descriptor).use { input ->
            val poll = StructPollfd().apply { fd = descriptor.fileDescriptor; events = OsConstants.POLLIN.toShort() }
            val watch = arrayOf(poll)
            val buffer = ByteArray(65536)
            file.outputStream().use { output ->
                var idle = 0
                while (true) {
                    checkWaiting()
                    // Cloud providers can return pipes. Don't wait forever on a silent writer.
                    if (Os.poll(watch, 200) == 0) {
                        if (++idle >= 150) throw Problem(Error.TimedOut)
                        continue
                    }
                    idle = 0
                    val n = input.read(buffer, 0, minOf(buffer.size.toLong(), left + 1).toInt())
                    if (n < 0) break
                    if (n == 0) throw IOException()
                    left -= n
                    if (left < 0) throw Problem(Error.Failed("Choose at most 20 MiB in total"))
                    if (file.usableSpace < RESERVE + n) throw Problem(Error.Full)
                    output.write(buffer, 0, n)
                }
            }
        }
        if (types == null) {
            if (maxSide > 0 || maxSize > 0L) {
                val out = File(folder, "$index.jpg")
                try {
                    Photos.shrink(file, out, maxSide, maxSize, RESERVE) { stopped.get() }?.let { throw Problem(it) }
                } finally {
                    file.delete()
                }
                return Chosen(Photos.jpegName(displayName(name)), "image/jpeg", out.length(), Image(out))
            }
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeFile(file.path, bounds)
            if (bounds.outWidth <= 0 || bounds.outHeight <= 0) throw Problem(Error.Failed("This isn't a readable photo"))
        }
        return Chosen(displayName(name), mime, file.length(), Image(file))
    }
}
