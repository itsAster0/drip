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
import org.json.JSONObject

/** A file that another app may read through [SharedFiles]. */
internal class SharedFile(val file: File, val name: String, val type: String)

/** The cache of shared files. Each share is a folder named by a random token, with its bytes and a small text of its name and type. */
internal object SharedShelf {
    private val folder = "shared"
    private val DAY = 24L * 60 * 60 * 1000 // fixed: a day
    private val TOKEN = Regex("[0-9a-f]{32}")
    private val DATA = "file"
    private val ABOUT = "about"
    private val lock = Any()

    fun root(context: Context) = File(context.applicationContext.cacheDir, folder).apply { mkdirs() }

    private fun token() = UUID.randomUUID().toString().replace("-", "")

    /** Forgets and deletes everything in the folder, as a new share does. */
    fun clear(context: Context) {
        synchronized(lock) {
            root(context).listFiles()?.forEach { it.deleteRecursively() }
        }
    }

    /** Deletes shares a day old or more, and anything that doesn't belong to a token. */
    fun sweep(context: Context) {
        val now = System.currentTimeMillis()
        synchronized(lock) {
            root(context).listFiles()?.forEach {
                if (!TOKEN.matches(it.name) || now - it.lastModified() >= DAY) it.deleteRecursively()
            }
        }
    }

    /** Makes a new random folder, writes the bytes and their about text, and publishes a read-only address. */
    fun publish(context: Context, name: String, type: String, write: (File) -> Unit): Uri {
        val dir = root(context)
        val token = synchronized(lock) { token() }
        val home = File(dir, token)
        val file = File(home, DATA)
        val about = File(home, ABOUT)
        try {
            if (!home.mkdirs()) throw IllegalStateException()
            write(file)
            about.writeText(JSONObject().put("name", displayName(name)).put("type", type).toString())
        } catch (error: Exception) {
            home.deleteRecursively()
            throw error
        }
        return Uri.Builder().scheme("content").authority("${context.packageName}.drip.share.files").appendPath(token).build()
    }

    fun discard(context: Context, uri: Uri) {
        val token = uri.pathSegments.singleOrNull() ?: return
        if (!TOKEN.matches(token)) return
        File(root(context), token).deleteRecursively()
    }

    fun find(context: Context, uri: Uri): SharedFile? {
        val token = uri.pathSegments.singleOrNull() ?: return null
        if (!TOKEN.matches(token)) return null
        val home = File(root(context), token)
        return synchronized(lock) {
            if (!home.isDirectory) return@synchronized null
            val now = System.currentTimeMillis()
            if (now - home.lastModified() >= DAY) {
                home.deleteRecursively()
                return@synchronized null
            }
            val file = File(home, DATA)
            if (!file.isFile) return@synchronized null
            val about = runCatching { JSONObject(File(home, ABOUT).readText()) }.getOrNull() ?: return@synchronized null
            val name = about.optString("name").takeIf { it.isNotEmpty() } ?: "file"
            val type = about.optString("type").takeIf { it.isNotEmpty() } ?: return@synchronized null
            SharedFile(file, name, type)
        }
    }

    /** There is no memory to forget; this lets a test check that a new process finds everything on the disk. */
    internal fun forgetMemory() = Unit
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
