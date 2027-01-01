package plugin.downloads_android

import android.content.Context
import android.net.Uri
import android.os.Build
import java.io.FileInputStream
import java.io.FileNotFoundException
import java.io.InputStream
import plugin.downloads.State

/** A finished download that another plugin's code may read. It gives a stream and never a path to write. */
class FinishedDownload internal constructor(
    /** The name the script gave the download. */
    val name: String,
    /** The title the script gave it. */
    val title: String,
    /** The name that another app shows for its file. */
    val fileName: String,
    /** What the server said it is, such as `application/pdf`. */
    val type: String,
    /** Its size in bytes. */
    val size: Long,
    private val openStream: () -> InputStream,
) {
    /** A new read-only stream of its bytes. The caller closes it. */
    fun open(): InputStream = openStream()
}

/**
 * Gives another plugin's Kotlin a finished download by the name the script gave it, with the same checks as `Files.open`:
 * it exists, its state is `Done`, and its file is still there. Gives null otherwise. It may only read the file.
 */
fun finishedDownload(context: Context, name: String): FinishedDownload? {
    val app = context.applicationContext
    val loads = Loads.of(app)
    val load = loads.find(name)?.takeIf { it.state == State.Done && !loads.places.isGone(it) } ?: return null
    val public = load.to == "Public" && Build.VERSION.SDK_INT >= 29
    val file = if (public) null else loads.places.file(load) ?: return null
    val uri = if (public) load.public?.let(Uri::parse) ?: return null else null
    val size = if (file != null) file.length() else load.size ?: load.loaded
    val openStream: () -> InputStream = if (public) {
        { app.contentResolver.openInputStream(uri!!) ?: throw FileNotFoundException() }
    } else {
        { FileInputStream(file!!) }
    }
    return FinishedDownload(load.name, load.title, load.fileName, load.type ?: "application/octet-stream", size, openStream)
}
