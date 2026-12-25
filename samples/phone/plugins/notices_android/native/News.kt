package plugin.notices_android

import android.content.Context
import android.util.AtomicFile
import org.json.JSONObject
import java.io.File

/** Which news each notice told last. Not in a backup, because another phone hasn't shown them. */
internal class News(context: Context) {
    private val file = AtomicFile(File(context.noBackupFilesDir, "notices"))

    /** The one that was told longest ago is first. */
    private val all = LinkedHashMap<String, String>().also { all ->
        // Without a file, or with one that is damaged, nothing was told yet.
        val saved = runCatching { JSONObject(file.readFully().decodeToString()) }.getOrNull() ?: return@also
        for (name in saved.keys()) all[name] = saved.getString(name)
    }

    fun last(name: String) = all[name]

    fun keep(name: String, news: String) {
        all.remove(name)
        all[name] = news
        // An app can make up a name for each message.
        if (all.size > MOST) all.remove(all.keys.first())
        val out = file.startWrite()
        out.write(JSONObject(all as Map<*, *>).toString().encodeToByteArray())
        file.finishWrite(out)
    }

    private companion object {
        const val MOST = 500
    }
}
