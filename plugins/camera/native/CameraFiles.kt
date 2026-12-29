package plugin.camera

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import drip.plugin.Error
import java.io.File
import java.io.FileNotFoundException
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

internal class CameraProblem(val why: Error) : Exception()


/**
 * Bounded private cache for photos taken by `Camera.photo`, matching `pick_android`'s rules:
 * first use in a process clears leftovers, and completed photos are evicted oldest first.
 */
internal class PhotoShelf {
    private val kept = ArrayDeque<Pair<File, Long>>()
    private val inFlight = HashMap<File, Long>()
    private var used = 0L
    private var started = false

    internal val pendingCount: Int
        @Synchronized get() = inFlight.size

    @Synchronized
    fun begin(cache: File, bytes: Long, reserve: Long, parallel: Long): File {
        val root = File(cache, "camera")
        if (!started) {
            if (!root.deleteRecursively()) throw CameraProblem(Error.Full)
            started = true
        }
        val dir = File(root, "pending")
        dir.mkdirs()
        if (inFlight.size >= parallel) throw CameraProblem(Error.Failed("Another photo is still in progress"))
        if (root.usableSpace - inFlight.values.sum() - reserve < bytes) throw CameraProblem(Error.Full)
        val file = File(dir, "${UUID.randomUUID()}.jpg")
        if (!file.createNewFile()) throw CameraProblem(Error.Full)
        inFlight[file] = bytes
        return file
    }

    @Synchronized
    fun commit(cache: File, temp: File, bytes: Long, room: Long, source: File = temp): File {
        inFlight.remove(temp)
        val root = File(cache, "camera")
        val keptDir = File(root, "photos").apply { mkdirs() }
        val dest = File(keptDir, "${UUID.randomUUID()}.jpg")
        try {
            val size = maxOf(bytes, 4096L) // fixed: minimum disk block charge
            if (size > room) throw CameraProblem(Error.Full)
            while (used + size > room && kept.isNotEmpty()) {
                val (old, cost) = kept.first()
                if (old.exists() && !old.delete()) throw CameraProblem(Error.Full)
                kept.removeFirst()
                used -= cost
            }
            if (!source.renameTo(dest)) {
                source.copyTo(dest, overwrite = true)
                source.delete()
            }
            if (source != temp) temp.delete()
            kept.addLast(dest to size)
            used += size
            return dest
        } catch (e: Exception) {
            source.delete()
            temp.delete()
            dest.delete()
            throw e
        }
    }

    @Synchronized
    fun abort(temp: File) {
        inFlight.remove(temp)
        temp.delete()
    }
}

/**
 * Minimal private ContentProvider that grants the system camera app access to one pending
 * cache file per capture token, with no outside library.
 */
class CameraFiles : ContentProvider() {
    override fun onCreate() = true

    override fun getType(uri: Uri): String? = if (lookup(uri) != null) "image/jpeg" else null

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        val file = lookup(uri) ?: throw FileNotFoundException()
        val flags = when (mode) {
            "r" -> ParcelFileDescriptor.MODE_READ_ONLY
            "w", "wt" -> ParcelFileDescriptor.MODE_WRITE_ONLY or ParcelFileDescriptor.MODE_CREATE or ParcelFileDescriptor.MODE_TRUNCATE
            "rw" -> ParcelFileDescriptor.MODE_READ_WRITE or ParcelFileDescriptor.MODE_CREATE
            "rwt" -> ParcelFileDescriptor.MODE_READ_WRITE or ParcelFileDescriptor.MODE_CREATE or ParcelFileDescriptor.MODE_TRUNCATE
            else -> throw FileNotFoundException()
        }
        return ParcelFileDescriptor.open(file, flags)
    }

    override fun query(
        uri: Uri,
        projection: Array<String>?,
        selection: String?,
        selectionArgs: Array<String>?,
        sortOrder: String?,
    ): Cursor {
        val cols = projection ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        val cursor = MatrixCursor(cols)
        val file = lookup(uri) ?: return cursor
        cursor.addRow(
            cols.map {
                when (it) {
                    OpenableColumns.DISPLAY_NAME -> "photo.jpg"
                    OpenableColumns.SIZE -> file.length()
                    else -> null
                }
            },
        )
        return cursor
    }

    override fun insert(uri: Uri, values: ContentValues?) = throw UnsupportedOperationException()
    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<String>?) =
        throw UnsupportedOperationException()

    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<String>?): Int {
        val file = lookup(uri) ?: return 0
        return if (file.delete()) 1 else 0
    }

    private fun lookup(uri: Uri): File? {
        val token = uri.pathSegments.singleOrNull() ?: return null
        return tokens[token]
    }

    internal companion object {
        private val tokens = ConcurrentHashMap<String, File>()
        internal val shelf = PhotoShelf()

        fun register(context: Context, file: File): Pair<String, Uri> {
            val token = UUID.randomUUID().toString()
            tokens[token] = file
            val authority = "${context.packageName}.drip.camera.files"
            val uri = Uri.Builder().scheme("content").authority(authority).appendPath(token).build()
            return token to uri
        }

        fun unregister(token: String) {
            tokens.remove(token)
        }
    }
}
