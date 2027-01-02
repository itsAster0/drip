package plugin.share_android

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import android.system.StructPollfd
import drip.plugin.Error
import drip.plugin.Image
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import plugin.share.Received
import plugin.share.ReceivedFile

private val MIME = Regex("[a-z0-9][a-z0-9!#$&^_.+-]*/[a-z0-9][a-z0-9!#$&^_.+-]*")
private const val WAIT = 30_000L // fixed: how long a silent stream may wait for one read
private const val SLICE = 200L // fixed: wake to check cancellation
private const val MOST_FILES = 100 // fixed: a stranger can name thousands of empty files
private const val LONGEST_URI = 4096 // fixed: longer than any address of another app
internal const val DEFAULT_CACHE = 200L * 1024 * 1024 // fixed: default of share.cache when no metadata came
internal const val DEFAULT_RESERVE = 2L * 1024 * 1024 // fixed: default of share.reserve when no metadata came

internal class BadShare(val why: Error) : Exception()

internal fun parseTypes(raw: String): List<String> =
    raw.split(',').map { it.trim().lowercase() }.filter { it.isNotEmpty() }

internal fun allowedType(type: String?, types: List<String>): Boolean {
    val value = type?.substringBefore(';')?.trim()?.lowercase().orEmpty()
    if (!MIME.matches(value)) return false
    return types.any { pattern ->
        pattern == "*/*" || pattern == value || (pattern.endsWith("/*") && value.startsWith(pattern.dropLast(1)))
    }
}

private fun pattern(type: String?) = type?.substringBefore(';')?.trim()?.lowercase().orEmpty()

private fun textOf(intent: Intent): String {
    val direct = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
    if (!direct.isNullOrEmpty()) return direct
    val clip = intent.clipData ?: return ""
    for (at in 0 until clip.itemCount) {
        val item = clip.getItemAt(at)
        val text = item.text?.toString().orEmpty()
        if (text.isNotEmpty()) return text
    }
    return ""
}

private fun namesOf(resolver: ContentResolver, uri: Uri): String? = try {
    resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
        val at = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
        if (at >= 0 && cursor.moveToFirst()) cursor.getString(at) else null
    }
} catch (_: Exception) {
    null
}

private fun sizeOf(resolver: ContentResolver, uri: Uri): Long? = try {
    resolver.query(uri, arrayOf(OpenableColumns.SIZE), null, null, null)?.use { cursor ->
        val at = cursor.getColumnIndex(OpenableColumns.SIZE)
        if (at >= 0 && cursor.moveToFirst() && !cursor.isNull(at)) cursor.getLong(at) else null
    }
} catch (_: Exception) {
    null
}

/** Reads one share from a stranger. Every check is repeated here, because the manifest is only a filter. */
internal class Receiving(
    private val context: Context,
    private val types: List<String>,
    private val bytes: Long,
    private val cache: Long = DEFAULT_CACHE,
    private val reserve: Long = DEFAULT_RESERVE,
) {
    private val resolver = context.contentResolver

    fun receive(intent: Intent): Received {
        val text = textOf(intent)
        val action = intent.action
        if (action != Intent.ACTION_SEND && action != Intent.ACTION_SEND_MULTIPLE) {
            return Received("", emptyList(), Error.Failed("This isn't a share"))
        }
        val declared = pattern(intent.type)
        val broad = declared == "*/*"
        if (!broad && !allowedType(declared, types)) {
            return Received("", emptyList(), Error.Failed("This type isn't taken"))
        }
        if (text.isNotEmpty() && broad && "*/*" !in types) {
            return Received("", emptyList(), Error.Failed("This type isn't taken"))
        }
        val uris = urisOf(intent)
        if (uris.isEmpty()) {
            if (text.isEmpty()) return Received("", emptyList(), Error.Failed("Nothing was shared"))
            return Received(text, emptyList(), null)
        }
        if (uris.size > MOST_FILES) return Received("", emptyList(), Error.Failed("At most 100 files can be shared at once"))
        if (types.isEmpty()) return Received("", emptyList(), Error.Failed("This type isn't taken"))
        val made = ArrayList<ReceivedFile>()
        var left = bytes
        try {
            if (bytes <= 0) throw BadShare(Error.Failed("This file is too large to share"))
            val incoming = ReceivedShelf.prepare(context, reserve, cache)
            for (uri in uris) {
                checkAddress(uri)
                val actual = pattern(resolver.getType(uri) ?: declared.takeIf { it != "*/*" })
                if (!allowedType(actual, types)) throw BadShare(Error.Failed("This type isn't taken"))
                val size = sizeOf(resolver, uri)
                if (size != null && size > left) throw BadShare(Error.Failed("This file is too large to share"))
                val file = ReceivedShelf.newFile(incoming)
                val count = copy(uri, file, left, reserve)
                left -= count
                val name = displayName(namesOf(resolver, uri) ?: uri.lastPathSegment)
                made.add(ReceivedFile(name, actual, count, Image(file.path)))
            }
            ReceivedShelf.keep(made.map { File(it.image.path) }, cache)
        } catch (bad: BadShare) {
            for (one in made) File(one.image.path).delete()
            return Received(text, emptyList(), bad.why)
        } catch (_: Exception) {
            for (one in made) File(one.image.path).delete()
            return Received(text, emptyList(), Error.Failed("This file can't be read"))
        }
        return Received(text, made, null)
    }

    private fun urisOf(intent: Intent): List<Uri> {
        val all = ArrayList<Uri>()
        if (intent.action == Intent.ACTION_SEND) {
            @Suppress("DEPRECATION")
            intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)?.let { all.add(it) }
        } else {
            @Suppress("DEPRECATION")
            intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)?.let { all.addAll(it) }
        }
        val clip = intent.clipData
        if (clip != null) for (at in 0 until clip.itemCount) clip.getItemAt(at).uri?.let { all.add(it) }
        return all.distinctBy { it.toString() }
    }

    private fun checkAddress(uri: Uri) {
        val own = context.packageName
        val authority = uri.authority.orEmpty()
        val encoded = uri.encodedAuthority.orEmpty()
        val at = '@' in authority || '@' in encoded
        val provider = if (authority.isEmpty() || at) {
            null
        } else {
            runCatching { context.packageManager.resolveContentProvider(authority, 0) }.getOrNull()
        }
        val bad = uri.scheme?.lowercase() != "content" || authority.isEmpty() ||
            at || authority == own || authority.startsWith("$own.") ||
            provider?.packageName == own || uri.toString().length > LONGEST_URI
        if (bad) throw BadShare(Error.Failed("This file address isn't allowed"))
    }

    private fun copy(uri: Uri, file: File, left: Long, reserve: Long): Long {
        val descriptor = try {
            resolver.openFileDescriptor(uri, "r")
        } catch (_: Exception) {
            null
        } ?: throw BadShare(Error.Failed("This file can't be read"))
        var count = 0L
        var remaining = WAIT
        try {
            ParcelFileDescriptor.AutoCloseInputStream(descriptor).use { input ->
                val poll = StructPollfd().apply {
                    fd = descriptor.fileDescriptor
                    events = OsConstants.POLLIN.toShort()
                }
                val watch = arrayOf(poll)
                val buffer = ByteArray(65536) // fixed: copy buffer size
                FileOutputStream(file).use { output ->
                    while (true) {
                        // A provider can return a pipe that never ends. Stop at the limit or when it stalls.
                        val ready = try {
                            Os.poll(watch, minOf(remaining, SLICE).toInt())
                        } catch (error: ErrnoException) {
                            if (error.errno == OsConstants.EINTR) continue
                            throw IOException()
                        }
                        if (ready == 0) {
                            remaining -= SLICE.toInt()
                            if (remaining <= 0) throw BadShare(Error.TimedOut)
                            continue
                        }
                        remaining = WAIT
                        val want = minOf(buffer.size.toLong(), left - count + 1).toInt()
                        val read = input.read(buffer, 0, want)
                        if (read < 0) break
                        if (read == 0) throw IOException()
                        count += read
                        if (count > left) throw BadShare(Error.Failed("This file is too large to share"))
                        if (file.usableSpace < reserve + read) throw BadShare(Error.Full)
                        output.write(buffer, 0, read)
                    }
                }
            }
        } catch (bad: BadShare) {
            file.delete()
            throw bad
        } catch (_: Exception) {
            file.delete()
            throw BadShare(Error.Failed("This file can't be read"))
        }
        if (!file.exists() || file.length() != count) {
            file.delete()
            throw BadShare(Error.Failed("The file couldn't be saved"))
        }
        return count
    }
}
