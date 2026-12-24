package plugin.http_android

import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Image
import drip.plugin.Tries
import java.io.File
import java.security.MessageDigest
import plugin.pictures.Pictures

private const val DAY = 86_400_000L
private const val MOST = 20_000_000
private const val ROOM = 64_000_000L

/**
 * Keeps each picture in a file, in the folder that Android may clear. The start of its name is made from the address, and its time says when
 * the server was asked last. A new picture gets a new name, because the screen may still show the old one.
 */
class PicturesAnswer(app: App) : Pictures {
    private val folder = File(app.context.cacheDir, "pictures")

    /** Once for each start of the app, before the first picture. */
    private val tidied by lazy { makeRoom() }

    override fun load(call: Tries<Image>, url: String) = call.work {
        tidied
        val name = MessageDigest.getInstance("SHA-256").digest(url.toByteArray()).joinToString("") { "%02x".format(it) }
        val old = folder.listFiles { file -> file.name.startsWith(name) }?.maxByOrNull { it.lastModified() }
        val now = System.currentTimeMillis()
        if (old != null && now - old.lastModified() in 0 until DAY) return@work call.done(Image(old))
        val answered = try {
            ask(call, url, null, MOST)
        } catch (error: Broken) {
            // Yesterday's picture is better than none.
            return@work if (old != null) call.done(Image(old)) else call.fail(error.why)
        }
        if (answered.status != 200) return@work call.fail(Error.Failed("There is no picture here (${answered.status})"))
        if (old != null && old.readBytes().contentEquals(answered.body)) {
            old.setLastModified(now)
            return@work call.done(Image(old))
        }
        folder.mkdirs()
        // It gets its name when all of it is there, because the app can end at any time.
        val half = File.createTempFile("half", null, folder)
        half.writeBytes(answered.body)
        val new = File(folder, "$name-$now")
        if (!half.renameTo(new)) return@work call.fail(Error.Full)
        call.done(Image(new))
    }

    /** Those asked for longest ago go first. */
    private fun makeRoom() {
        var room = ROOM
        for (file in folder.listFiles().orEmpty().sortedByDescending { it.lastModified() }) {
            room -= file.length()
            if (room < 0 || file.name.startsWith("half")) file.delete()
        }
    }
}
