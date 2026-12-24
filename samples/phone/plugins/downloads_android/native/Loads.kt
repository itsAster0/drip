package plugin.downloads_android

import android.app.DownloadManager
import android.content.Context
import android.net.Uri
import android.os.Environment
import java.io.File
import java.util.UUID
import org.json.JSONObject
import plugin.downloads.Download
import plugin.downloads.State

/** The downloads of this app that Android has. Android keeps all about them but the name. */
internal class Loads(private val context: Context) {
    private val manager = context.getSystemService(DownloadManager::class.java)
    private val kept = context.getSharedPreferences("drip.downloads", Context.MODE_PRIVATE)

    /** The numbers that Android gave them, by their names, oldest first. */
    private fun names(): Map<String, Long> = JSONObject(kept.getString("names", null) ?: "{}").run { keys().asSequence().associateWith(::getLong) }
        .entries.sortedBy { it.value }.associate { it.toPair() }

    /** On the disk at once: without its name, nobody could ever cancel one. */
    private fun keep(names: Map<String, Long>) = kept.edit().putString("names", JSONObject(names).toString()).commit()

    fun start(url: String, name: String, title: String, onMobile: Boolean, cookies: String) = synchronized(LOCK) {
        if (all().any { it.name == name && it.state.isOpen }) return@synchronized
        remove(name)
        // The name of the file is another one each time, so a new one never meets what is left of an old one.
        val request = DownloadManager.Request(Uri.parse(url)).setTitle(title).setAllowedOverMetered(onMobile)
            .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE)
            .setDestinationInExternalFilesDir(context, Environment.DIRECTORY_DOWNLOADS, "${UUID.randomUUID()}")
        if (cookies != "") request.addRequestHeader("Cookie", cookies)
        val number = manager.enqueue(request)
        if (!keep(names() + (name to number))) {
            manager.remove(number)
            throw java.io.IOException("the name can't be written")
        }
    }

    /** Android stops it and deletes the file, also a half one. */
    fun remove(name: String) = synchronized(LOCK) {
        val names = names()
        names[name]?.let { number ->
            manager.remove(number)
            keep(names - name)
        }
        Unit
    }

    fun all(): List<Download> = synchronized(LOCK) {
        val names = names()
        val found = HashMap<Long, (String) -> Download>()
        manager.query(DownloadManager.Query()).use { rows ->
            fun number(column: String) = rows.getLong(rows.getColumnIndexOrThrow(column))
            while (rows.moveToNext()) {
                val title = rows.getString(rows.getColumnIndexOrThrow(DownloadManager.COLUMN_TITLE)) ?: ""
                val state = when (number(DownloadManager.COLUMN_STATUS).toInt()) {
                    DownloadManager.STATUS_RUNNING -> State.Loading
                    DownloadManager.STATUS_SUCCESSFUL -> State.Done
                    DownloadManager.STATUS_FAILED -> State.Failed
                    else -> State.Waiting
                }
                val loaded = maxOf(number(DownloadManager.COLUMN_BYTES_DOWNLOADED_SO_FAR), 0)
                val size = number(DownloadManager.COLUMN_TOTAL_SIZE_BYTES).takeIf { it >= 0 }
                found[number(DownloadManager.COLUMN_ID)] = { name -> Download(name, title, state, loaded, size) }
            }
        }
        // Android was asked for these, but the phone stopped the app before it wrote down their names.
        (found.keys - names.values.toSet()).forEach { manager.remove(it) }
        // The user or Android can have taken away others.
        names.mapNotNull { (name, number) -> found[number]?.invoke(name) }
    }

    fun nameOf(number: Long) = synchronized(LOCK) { names().entries.firstOrNull { it.value == number }?.key }

    /** What another app can read, and its type. Nothing before it's done. */
    fun shared(name: String): Pair<Uri, String?>? {
        val number = synchronized(LOCK) { names()[name] } ?: return null
        val address = manager.getUriForDownloadedFile(number) ?: return null
        return address to manager.getMimeTypeForDownloadedFile(number)
    }

    companion object {
        /** Each answer and the receiver have one of these. */
        private val LOCK = Any()

        /** Looks what is new, when one has begun. */
        @Volatile var look: () -> Unit = {}
    }
}

internal val State.isOpen get() = this == State.Waiting || this == State.Loading
