package plugin.audio_android

import android.content.Context
import drip.plugin.Image
import plugin.audio.Playback
import java.io.File
import java.io.IOException

/** A file that a headset button can play again after Android ends the app. */
internal class Restored(val item: Item, val how: Playback)

/**
 * Saves only what is already public in the notification: a local file, its title and byline and its picture path.
 * Web addresses can hold private parts and are never kept.
 */
internal object LastTrack {
    // fixed: preferences file of this plugin only
    private const val FILE = "drip.audio"

    private fun prefs(context: Context) = context.getSharedPreferences(FILE, Context.MODE_PRIVATE)

    fun update(context: Context, item: Item, how: Playback) {
        if (!how.keep) return forget(context)
        val source = item.source as? FileSource ?: return forget(context)
        prefs(context).edit()
            .putBoolean("keep", true)
            .putString("path", source.path)
            .putString("title", item.title)
            .putString("by", item.by)
            .putString("artwork", item.artwork?.path ?: "")
            .putLong("letters", how.letters)
            .putLong("queue", how.queue)
            .putLong("paused", how.paused)
            .putLong("tick", how.tick)
            .putLong("slowest", how.slowest)
            .putLong("fastest", how.fastest)
            .putBoolean("duck", how.duck)
            .commit()
    }

    fun forget(context: Context) {
        val prefs = prefs(context)
        if (prefs.all.isNotEmpty()) prefs.edit().clear().commit()
    }

    fun read(context: Context): Restored? {
        val prefs = prefs(context)
        if (!prefs.getBoolean("keep", false)) return null
        val path = prefs.getString("path", null)?.takeIf { it.isNotEmpty() } ?: return null
        val file = File(path)
        if (!file.isFile || runCatching { file.length() }.getOrNull().let { it == null || it <= 0L }) return null
        val letters = prefs.getLong("letters", -1L)
        val queue = prefs.getLong("queue", -1L)
        val paused = prefs.getLong("paused", -1L)
        val tick = prefs.getLong("tick", -1L)
        val slowest = prefs.getLong("slowest", -1L)
        val fastest = prefs.getLong("fastest", -1L)
        if (letters <= 0 || queue < 0 || paused <= 0 || tick <= 0 || slowest <= 0 || fastest < slowest) return null
        val title = prefs.getString("title", "") ?: ""
        val by = prefs.getString("by", "") ?: ""
        if (title.codePointCount(0, title.length) > letters || by.codePointCount(0, by.length) > letters) return null
        val how = Playback(
            letters = letters,
            queue = queue,
            paused = paused,
            tick = tick,
            slowest = slowest,
            fastest = fastest,
            duck = prefs.getBoolean("duck", false),
            keep = true,
        )
        val source = try {
            FileSource(file.path)
        } catch (_: IOException) {
            return null
        } catch (_: SecurityException) {
            return null
        }
        val artwork = prefs.getString("artwork", "")?.takeIf { it.isNotEmpty() }?.let { Artwork.read(Image(it)) }
        return Restored(Item(source, title, by, artwork), how)
    }
}
