package plugin.downloads_android

import android.Manifest.permission.WRITE_EXTERNAL_STORAGE
import android.content.ContentValues
import android.content.Context
import android.content.pm.PackageManager
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.ParcelFileDescriptor
import android.provider.MediaStore
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import java.util.UUID

/** Where the files are. Each of the app's own is alone in a folder with its number, so two with the same name never meet. */
internal class Places(private val context: Context, private val home: File) {
    private val resolver get() = context.contentResolver

    /** Null while the storage of the phone isn't there. */
    private fun base(to: String) = if (to == "Private") File(home, "files") else context.getExternalFilesDir(null)?.let { File(it, "downloads") }

    private fun folder(load: Load) = File(base(load.to) ?: throw IOException("no storage"), "${load.number}")

    /** The file of one that isn't in Android's own list of Downloads. */
    fun file(load: Load): File? = when {
        load.to != "Public" -> File(folder(load), load.fileName)
        Build.VERSION.SDK_INT < 29 -> load.public?.let(::File)
        else -> null
    }

    /** Makes an empty one, with a name that fits what the server sends. */
    fun begin(load: Load, type: String?) {
        delete(load)
        load.fileName = fileName(load.fileName, type)
        load.type = typeOf(load.fileName, type)
        if (load.to != "Public") return make(folder(load))
        val folder = folderName(context.applicationInfo.loadLabel(context.packageManager).toString())
        load.public = if (Build.VERSION.SDK_INT >= 29) {
            val values = ContentValues().apply {
                // Its real name comes at the end. Android would put two into one file that begin in the same second with the same name.
                put(MediaStore.MediaColumns.DISPLAY_NAME, "${UUID.randomUUID()}")
                put(MediaStore.MediaColumns.MIME_TYPE, load.type)
                put(MediaStore.MediaColumns.RELATIVE_PATH, "${Environment.DIRECTORY_DOWNLOADS}/$folder")
                // Nobody else sees a half one.
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }
            resolver.insert(MediaStore.Downloads.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY), values)?.toString()
                ?: throw IOException("Android gives it no place")
        } else {
            @Suppress("DEPRECATION")
            val all = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), folder)
            make(all)
            File(all, ".${UUID.randomUUID()}").path
        }
    }

    private fun make(folder: File) {
        if (!folder.isDirectory && !folder.mkdirs()) throw IOException("the folder can't be made")
    }

    /** For the bytes that come. The file of one that already loads is there, or this throws. */
    fun open(load: Load): ParcelFileDescriptor {
        val file = file(load)
        if (file == null) return resolver.openFileDescriptor(Uri.parse(load.public ?: throw FileNotFoundException()), "rw") ?: throw FileNotFoundException()
        val how = ParcelFileDescriptor.MODE_READ_WRITE
        return ParcelFileDescriptor.open(file, if (load.loaded == 0L) how or ParcelFileDescriptor.MODE_CREATE else how)
    }

    fun space(load: Load): Long = runCatching {
        val dir = when (load.to) {
            "Private" -> home
            "App" -> base("App")?.takeIf { it.exists() || it.mkdirs() } ?: context.getExternalFilesDir(null) ?: Environment.getExternalStorageDirectory()
            else -> Environment.getExternalStorageDirectory()
        }
        dir.usableSpace
    }.getOrDefault(0L)

    /** All of it is there, so the user may see it. */
    fun finish(load: Load) {
        val at = load.public ?: return
        if (Build.VERSION.SDK_INT >= 29) {
            // When another file has the name, Android puts a number behind this one.
            val done = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, load.fileName)
                put(MediaStore.MediaColumns.IS_PENDING, 0)
            }
            if (resolver.update(Uri.parse(at), done, null, null) != 1) throw FileNotFoundException()
            return
        }
        val half = File(at)
        val end = load.fileName.substringAfterLast('.', "").let { if (it == "") "" else ".$it" }
        val start = load.fileName.dropLast(end.length)
        // `createNewFile` takes a name that nobody has, and nobody else can take it in between.
        val file = generateSequence(0) { it + 1 }.map { File(half.parentFile, if (it == 0) load.fileName else "$start ($it)$end") }.first { it.createNewFile() }
        if (!half.renameTo(file)) {
            file.delete()
            throw IOException("it can't have its name")
        }
        load.public = file.path
        MediaScannerConnection.scanFile(context, arrayOf(file.path), null, null)
    }

    fun delete(load: Load) {
        val public = load.public
        when {
            load.to != "Public" -> base(load.to)?.let { File(it, "${load.number}").deleteRecursively() }
            public == null -> {}
            Build.VERSION.SDK_INT >= 29 -> runCatching { resolver.delete(Uri.parse(public), null, null) }.let {}
            else -> File(public).delete()
        }
        load.public = null
    }

    /** Whether the user, or an app that may do so, has taken this one away. Android itself does so with a half one after a week. Not when nobody can say so now. */
    fun isGone(load: Load): Boolean {
        val file = when {
            load.to == "Private" -> file(load)
            Environment.getExternalStorageState() != Environment.MEDIA_MOUNTED -> return false
            load.to == "Public" && Build.VERSION.SDK_INT < 29 && context.checkSelfPermission(WRITE_EXTERNAL_STORAGE) != PackageManager.PERMISSION_GRANTED -> return false
            else -> file(load)
        }
        if (file != null) return !file.exists()
        val public = load.public ?: return true
        return runCatching {
            resolver.query(Uri.parse(public), arrayOf(MediaStore.MediaColumns._ID), null, null, null)?.use { it.count == 0 } ?: false
        }.getOrDefault(false)
    }

    /** What another app gets to read. */
    fun address(load: Load): Uri = if (load.to == "Public" && Build.VERSION.SDK_INT >= 29) {
        Uri.parse(load.public)
    } else {
        Uri.Builder().scheme("content").authority("${context.packageName}.downloads").appendPath("${load.number}").appendPath(load.fileName).build()
    }

    /** Deletes the app's own files of those that aren't there any more. */
    fun sweep(there: Set<Int>) {
        for (to in listOf("App", "Private")) for (folder in base(to)?.listFiles().orEmpty()) if (folder.name.toIntOrNull() !in there) folder.deleteRecursively()
    }
}
