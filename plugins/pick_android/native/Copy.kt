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
import java.io.File
import java.io.IOException
import java.util.UUID
import java.util.concurrent.atomic.AtomicBoolean
import plugin.pick.Chosen

internal class Problem(val why: Error) : Exception()

private const val LIMIT = 20L * 1024 * 1024
private const val RESERVE = 2L * 1024 * 1024

/** Each choice has its own folder. Reserve the whole allowance before copying, even for providers that give no size. */
private object Shelf {
    private val busy = HashSet<File>()

    @Synchronized
    fun begin(cache: File): File {
        val root = File(cache, "picked")
        root.mkdirs()
        val old = root.listFiles()?.filterNot { it in busy }?.sortedBy { it.lastModified() } ?: throw Problem(Error.Full)
        // Three batches at most, including unfinished ones from a process Android stopped.
        for (folder in old.take((old.size + busy.size - 2).coerceAtLeast(0))) {
            if (!folder.deleteRecursively()) throw Problem(Error.Full)
        }
        if (busy.size >= 3 || root.usableSpace < LIMIT * (busy.size + 1) + RESERVE) throw Problem(Error.Full)
        val folder = File(root, UUID.randomUUID().toString())
        if (!folder.mkdir()) throw Problem(Error.Full)
        busy += folder
        return folder
    }

    @Synchronized
    fun end(folder: File) {
        busy -= folder
    }
}

internal fun displayName(value: String?): String = value.orEmpty().take(120)
    .filter { it.isLetterOrDigit() || it in " ._-()" }.replace("..", "").trim(' ', '.').ifEmpty { "file" }

internal class Copy(private val context: Context) {
    private val resolver = context.contentResolver
    private val signal = CancellationSignal()
    val stopped = AtomicBoolean()
    private var left = LIMIT

    fun cancel() = signal.cancel()

    private fun checkWaiting() {
        if (stopped.get()) throw IOException()
    }

    fun read(items: List<Uri>, types: List<String>?): List<Chosen> {
        checkWaiting()
        val folder = Shelf.begin(context.cacheDir)
        var complete = false
        try {
            val all = items.mapIndexed { index, uri -> one(uri, File(folder, index.toString()), types) }
            checkWaiting()
            complete = true
            return all
        } finally {
            if (!complete) folder.deleteRecursively()
            Shelf.end(folder)
        }
    }

    private fun one(uri: Uri, file: File, types: List<String>?): Chosen {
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
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeFile(file.path, bounds)
            if (bounds.outWidth <= 0 || bounds.outHeight <= 0) throw Problem(Error.Failed("This isn't a readable photo"))
        }
        return Chosen(displayName(name), mime, file.length(), Image(file))
    }
}
