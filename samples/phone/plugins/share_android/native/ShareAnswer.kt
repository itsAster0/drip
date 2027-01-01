package plugin.share_android

import android.app.Application
import android.content.ClipData
import android.content.Intent
import android.net.Uri
import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Image
import drip.plugin.Tries
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import plugin.share.Share

private val MIME = Regex("[a-z0-9][a-z0-9!#$&^_.+-]*/[a-z0-9][a-z0-9!#$&^_.+-]*")

private class TooLarge : Exception()

private fun cleanType(value: String): String? {
    val type = value.trim().lowercase()
    return type.takeIf { it.length <= 127 && MIME.matches(it) } // fixed: no registered type is longer
}

class ShareAnswer(private val app: App) : Share {
    init {
        (app.context.applicationContext as? Application)?.let(Inbox::watch)
    }

    override fun send(call: Tries<Unit>, words: String, title: String, most: Long) {
        if (words.length > most) return call.fail(Error.Failed("This is too long to share"))
        val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, words)
        call.main {
            val activity = app.activity ?: return@main call.fail(Error.Denied)
            val chooser = Intent.createChooser(send, if (title == "") null else title)
            try {
                activity.startActivity(chooser)
                call.done(Unit)
            } catch (_: Exception) {
                call.fail(Error.Failed("No app on this phone can take it"))
            }
        }
    }

    override fun send_file(call: Tries<Unit>, name: String, type: String, words: String, title: String, most: Long) {
        val mime = cleanType(type) ?: return call.fail(Error.Failed("Give the type as `text/plain`"))
        val bytes = words.toByteArray(Charsets.UTF_8)
        if (bytes.size.toLong() > most) return call.fail(Error.Failed("This file is too large to share"))
        call.work {
            try {
                val context = app.context.applicationContext
                SharedShelf.clear(context)
                val uri = SharedShelf.publish(context, name, mime) { file -> FileOutputStream(file).use { it.write(bytes) } }
                sendFile(call, uri, mime, name, title)
            } catch (_: Exception) {
                call.fail(Error.Failed("This file can't be shared"))
            }
        }
    }

    override fun send_image(call: Tries<Unit>, name: String, type: String, image: Image, title: String, most: Long) {
        val mime = cleanType(type) ?: return call.fail(Error.Failed("Give the type as `text/plain`"))
        val source = File(image.path)
        if (!source.isFile) return call.fail(Error.Failed("This file isn't there any more"))
        if (source.length() > most) return call.fail(Error.Failed("This file is too large to share"))
        call.work {
            try {
                val context = app.context.applicationContext
                SharedShelf.clear(context)
                val uri = SharedShelf.publish(context, name, mime) { out ->
                    var left = most
                    FileInputStream(source).use { input ->
                        FileOutputStream(out).use { output ->
                            val buffer = ByteArray(65536) // fixed: copy buffer size
                            while (true) {
                                val count = input.read(buffer)
                                if (count < 0) break
                                left -= count
                                if (left < 0) throw TooLarge()
                                output.write(buffer, 0, count)
                            }
                        }
                    }
                }
                sendFile(call, uri, mime, name, title)
            } catch (_: TooLarge) {
                call.fail(Error.Failed("This file is too large to share"))
            } catch (_: Exception) {
                call.fail(Error.Failed("This file can't be shared"))
            }
        }
    }

    private fun sendFile(call: Tries<Unit>, uri: Uri, mime: String, name: String, title: String) {
        call.main {
            val activity = app.activity ?: run {
                SharedShelf.discard(app.context.applicationContext, uri)
                return@main call.fail(Error.Denied)
            }
            val send = Intent(Intent.ACTION_SEND).setType(mime)
                .putExtra(Intent.EXTRA_STREAM, uri)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            send.clipData = ClipData.newRawUri(displayName(name), uri)
            val chooser = Intent.createChooser(send, if (title == "") null else title)
            try {
                activity.startActivity(chooser)
                call.done(Unit)
            } catch (_: Exception) {
                SharedShelf.discard(app.context.applicationContext, uri)
                call.fail(Error.Failed("No app on this phone can take it"))
            }
        }
    }
}
