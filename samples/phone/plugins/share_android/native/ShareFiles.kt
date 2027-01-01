package plugin.share_android

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import java.io.File
import java.io.FileNotFoundException
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

/** A file that another app may read through [SharedFiles]. */
internal class SharedFile(val file: File, val name: String, val type: String)

/** The cache folder of shared files. Each file has a random name, and its outside name is only for showing. */
internal object SharedShelf {
    private val folder = "shared"
    private val DAY = 24L * 60 * 60 * 1000 // fixed: a day
    private val entries = ConcurrentHashMap<String, SharedFile>()
    private val lock = Any()

    fun root(context: Context) = File(context.applicationContext.cacheDir, folder).apply { mkdirs() }

    /** Forgets and deletes everything in the folder, as a new share does. */
    fun clear(context: Context) {
        synchronized(lock) {
            entries.clear()
            root(context).listFiles()?.forEach { it.deleteRecursively() }
        }
    }

    /** Deletes files a day old or more, and entries whose file is gone. */
    fun sweep(context: Context) {
        val now = System.currentTimeMillis()
        synchronized(lock) {
            val root = root(context)
            root.listFiles()?.forEach { if (now - it.lastModified() >= DAY) it.deleteRecursively() }
            entries.entries.removeIf { (_, one) -> !one.file.exists() || now - one.file.lastModified() >= DAY }
        }
    }

    /** Makes a new random file in the folder and publishes it for a read-only address. */
    fun publish(context: Context, name: String, type: String, write: (File) -> Unit): Uri {
        val dir = root(context)
        val file = File(dir, UUID.randomUUID().toString())
        try {
            write(file)
        } catch (error: Exception) {
            file.delete()
            throw error
        }
        val token = UUID.randomUUID().toString().replace("-", "")
        entries[token] = SharedFile(file, displayName(name), type)
        return Uri.Builder().scheme("content").authority("${context.packageName}.drip.share.files").appendPath(token).build()
    }

    fun discard(uri: Uri) {
        val token = uri.pathSegments.singleOrNull() ?: return
        entries.remove(token)?.file?.delete()
    }

    fun find(context: Context, uri: Uri): SharedFile? {
        val token = uri.pathSegments.singleOrNull() ?: return null
        val entry = entries[token] ?: return null
        val now = System.currentTimeMillis()
        if (!entry.file.exists() || now - entry.file.lastModified() >= DAY) {
            entries.remove(token)
            entry.file.delete()
            return null
        }
        return entry
    }
}

/** A filename to show. A path, a control character or a bidi mark never reaches it. */
internal fun displayName(value: String?): String {
    val text = value.orEmpty()
    val out = StringBuilder()
    var i = 0
    while (i < text.length && out.length < 120) { // fixed: longest name to show
        val point = text.codePointAt(i)
        i += Character.charCount(point)
        if (point == '/'.code || point == '\\'.code || Character.isISOControl(point) ||
            point in 0xd800..0xdfff || point == 0x061c || point in 0x200e..0x200f ||
            point in 0x202a..0x202e || point in 0x2066..0x2069
        ) continue
        if (out.length + Character.charCount(point) > 120) break // fixed: longest name to show
        out.appendCodePoint(point)
    }
    val name = out.toString()
    return if (name.isBlank() || name.all { it == '.' }) "file" else name
}

/** Serves the one file of the last share, read only. Android gives no other app a way in. */
class SharedFiles : ContentProvider() {
    override fun onCreate(): Boolean {
        context?.let(SharedShelf::sweep)
        return true
    }

    override fun getType(uri: Uri): String? = context?.let { SharedShelf.find(it, uri) }?.type

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        val context = context ?: throw FileNotFoundException()
        val entry = SharedShelf.find(context, uri) ?: throw FileNotFoundException()
        if (mode != "r") throw FileNotFoundException()
        return ParcelFileDescriptor.open(entry.file, ParcelFileDescriptor.MODE_READ_ONLY)
    }

    override fun query(uri: Uri, projection: Array<String>?, selection: String?, selectionArgs: Array<String>?, sortOrder: String?): Cursor {
        val names = projection ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        val rows = MatrixCursor(names)
        val context = context ?: return rows
        val entry = SharedShelf.find(context, uri) ?: return rows
        rows.addRow(names.map {
            when (it) {
                OpenableColumns.DISPLAY_NAME -> entry.name
                OpenableColumns.SIZE -> entry.file.length()
                else -> null
            }
        })
        return rows
    }

    override fun insert(uri: Uri, values: ContentValues?) = throw UnsupportedOperationException()
    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<String>?) = throw UnsupportedOperationException()
    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<String>?) = throw UnsupportedOperationException()
}
