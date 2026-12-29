package plugin.pick_android

import android.content.Context
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.CancellationSignal
import android.os.OperationCanceledException
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import android.system.StructPollfd
import android.webkit.MimeTypeMap
import drip.plugin.Error
import drip.plugin.Image
import drip.plugin.Photos
import java.io.File
import java.io.IOException
import java.util.UUID
import java.util.concurrent.atomic.AtomicBoolean
import plugin.pick.Chosen
import plugin.pick.Limits

internal class Problem(val why: Error) : Exception()


/** Only completed batches count towards the cache. Never evict another caller's work in progress. */
internal class Shelf {
    private val kept = ArrayDeque<Pair<File, Long>>()
    private var used = 0L
    private val copying = HashMap<File, Long>()
    private var started = false

    @Synchronized
    fun begin(cache: File, bytes: Long, reserve: Long, parallel: Long): File {
        val root = File(cache, "picked")
        if (!started) {
            if (!root.deleteRecursively()) throw Problem(Error.Full)
            started = true
        }
        root.mkdirs()
        if (copying.size >= parallel) throw Problem(Error.Failed("Other files are still being copied"))
        if (root.usableSpace - copying.values.sum() - reserve < bytes) throw Problem(Error.Full)
        val folder = File(root, UUID.randomUUID().toString())
        if (!folder.mkdir()) throw Problem(Error.Full)
        copying[folder] = bytes
        return folder
    }

    @Synchronized
    fun end(folder: File, bytes: Long?, room: Long) {
        copying.remove(folder)
        try {
            if (bytes == null) return
            // Charge at least one disk block, even for an empty document.
            val size = maxOf(bytes, 4096L) // fixed: minimum disk block charge
            if (size > room) throw Problem(Error.Full)
            while (used + size > room && kept.isNotEmpty()) {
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

private const val LONGEST = 120 // fixed: a name to show, and one that every disk takes

internal fun displayName(value: String?): String = buildString {
    val text = value.orEmpty()
    var i = 0
    while (i < text.length && length < LONGEST) {
        val point = text.codePointAt(i)
        i += Character.charCount(point)
        if (point == '/'.code || point == '\\'.code || Character.isISOControl(point) ||
            point in 0xd800..0xdfff || point == 0x061c || point in 0x200e..0x200f ||
            point in 0x202a..0x202e || point in 0x2066..0x2069) continue
        if (length + Character.charCount(point) > LONGEST) break
        appendCodePoint(point)
    }
}.ifBlank { "file" }.let { if (it.all { c -> c == '.' }) "file" else it }

internal fun resolveMime(reported: String?, name: String?): String {
    val clean = reported?.substringBefore(';')?.trim()?.lowercase().orEmpty()
    if (clean.isNotEmpty()) return clean
    val ext = name?.substringAfterLast('.', "")?.lowercase().orEmpty()
    return if (ext.isNotEmpty()) MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)?.lowercase().orEmpty() else ""
}

internal class Copy(private val context: Context, private val limits: Limits) {
    private val resolver = context.contentResolver
    private val signal = CancellationSignal()
    val stopped = AtomicBoolean()
    private var left = limits.bytes

    fun cancel() = signal.cancel()

    private fun checkWaiting() {
        if (stopped.get()) throw IOException()
    }

    fun read(items: List<Uri>, types: List<String>?, maxSide: Int = 0, maxSize: Long = 0L): List<Chosen> {
        checkWaiting()
        val folder = shelf.begin(context.cacheDir, limits.bytes, limits.reserve, limits.parallel)
        var keptBytes: Long? = null
        try {
            val all = items.mapIndexed { index, uri -> one(uri, folder, index, types, maxSide, maxSize) }
            checkWaiting()
            keptBytes = all.sumOf { it.size }
            return all
        } finally {
            shelf.end(folder, keptBytes, limits.cache)
        }
    }

    private fun one(uri: Uri, folder: File, index: Int, types: List<String>?, maxSide: Int, maxSize: Long): Chosen {
        checkWaiting()
        val column = OpenableColumns.DISPLAY_NAME
        val name = try {
            resolver.query(uri, arrayOf(column), null, null, null, signal)?.use {
                val at = it.getColumnIndex(column)
                if (at >= 0 && it.moveToFirst()) it.getString(at) else null
            }
        } catch (cancelled: OperationCanceledException) {
            throw cancelled
        } catch (_: Exception) {
            uri.lastPathSegment
        }
        checkWaiting()
        val mime = resolveMime(resolver.getType(uri), name)
        if (!validType(mime) || (types ?: listOf("image/*")).none {
                it == mime || it == "*/*" || it == mime.substringBefore('/') + "/*"
            }) throw Problem(Error.Failed("This file is of the wrong type"))
        val file = File(folder, index.toString())
        val descriptor = resolver.openFileDescriptor(uri, "r", signal) ?: throw IOException()
        ParcelFileDescriptor.AutoCloseInputStream(descriptor).use { input ->
            val poll = StructPollfd().apply { fd = descriptor.fileDescriptor; events = OsConstants.POLLIN.toShort() }
            val watch = arrayOf(poll)
            val buffer = ByteArray(65536) // fixed: stream buffer size
            file.outputStream().use { output ->
                var remaining = limits.timeout
                while (true) {
                    checkWaiting()
                    // Cloud providers can return pipes. Don't wait forever on a silent writer.
                    val slice = minOf(remaining, 200L).toInt() // fixed: wake to check cancellation
                    val ready = try {
                        Os.poll(watch, slice)
                    } catch (error: ErrnoException) {
                        if (error.errno == OsConstants.EINTR) continue
                        throw IOException("poll failed")
                    }
                    if (ready == 0) {
                        remaining -= slice
                        if (remaining <= 0) throw Problem(Error.TimedOut)
                        continue
                    }
                    remaining = limits.timeout
                    val n = input.read(buffer, 0, minOf(buffer.size.toLong(), left + 1).toInt())
                    if (n < 0) break
                    if (n == 0) throw IOException()
                    left -= n
                    if (left < 0) throw Problem(Error.Failed("Choose at most ${limits.bytes} bytes in total"))
                    if (file.usableSpace < limits.reserve + n) throw Problem(Error.Full)
                    output.write(buffer, 0, n)
                }
            }
        }
        if (types == null) {
            if (maxSide > 0 || maxSize > 0L) {
                val out = File(folder, "$index.jpg")
                try {
                    Photos.shrink(file, out, maxSide, maxSize, limits.reserve) { stopped.get() }?.let { throw Problem(it) }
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
