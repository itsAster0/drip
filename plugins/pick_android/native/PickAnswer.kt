package plugin.pick_android

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.MediaStore
import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Photos
import drip.plugin.Tries
import plugin.pick.Chosen
import plugin.pick.Pick

private val mime = Regex("[a-z0-9][a-z0-9!#$&^_.+-]*/[a-z0-9][a-z0-9!#$&^_.+-]*")

internal fun validType(value: String) = value.length <= 127 && mime.matches(value)

private fun filterType(value: String): Boolean {
    if (value.length > 127) return false
    return value == "*/*" || validType(if (value.endsWith("/*")) value.dropLast(1) + "x" else value)
}

class PickAnswer(private val app: App) : Pick {
    override fun photo(call: Tries<Chosen?>, max_side: Long, max_size: Long) {
        Photos.checkLimits(max_side, max_size)?.let { return call.fail(it) }
        choose(call, 1, null, max_side.toInt(), max_size) { it.singleOrNull() }
    }

    override fun photos(call: Tries<List<Chosen>>, limit: Long, max_side: Long, max_size: Long) {
        if (limit !in 1L..10L) return call.fail(Error.Failed("Choose between 1 and 10 photos"))
        Photos.checkLimits(max_side, max_size)?.let { return call.fail(it) }
        choose(call, limit.toInt(), null, max_side.toInt(), max_size) { it }
    }

    override fun file(call: Tries<Chosen?>, types: List<String>) {
        if (types.size !in 1..16 || !types.all(::filterType)) return call.fail(Error.Failed("Give 1 to 16 MIME types"))
        choose(call, 1, types, 0, 0L) { it.singleOrNull() }
    }

    private fun <T> choose(
        call: Tries<T>,
        limit: Int,
        types: List<String>?,
        maxSide: Int,
        maxSize: Long,
        result: (List<Chosen>) -> T,
    ) {
        val intent = if (types == null && Build.VERSION.SDK_INT >= 33) {
            Intent(MediaStore.ACTION_PICK_IMAGES).setType("image/*").apply {
                if (limit > 1) putExtra(MediaStore.EXTRA_PICK_IMAGES_MAX, limit)
            }
        } else {
            Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).apply {
                type = if (types == null) "image/*" else types.singleOrNull() ?: "*/*"
                if (types != null && types.size > 1) putExtra(Intent.EXTRA_MIME_TYPES, types.toTypedArray())
                if (limit > 1) putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
            }
        }
        call.launch(intent) { status, data ->
            if (status == Activity.RESULT_CANCELED) return@launch call.done(result(emptyList()))
            if (status != Activity.RESULT_OK || data == null) return@launch call.fail(Error.Failed("No file came back"))
            val copy = Copy(app.context.applicationContext)
            call.onCancel { copy.stopped.set(true); call.work { copy.cancel() } }
            call.work {
                try {
                    val items = addresses(data, limit)
                    val chosen = copy.read(items, types, maxSide, maxSize)
                    call.done(result(chosen))
                } catch (problem: Problem) {
                    call.fail(problem.why)
                } catch (_: Exception) {
                    call.fail(Error.Failed("This file can't be read"))
                }
            }
        }
    }

    private fun addresses(data: Intent, limit: Int): List<Uri> {
        val clip = data.clipData
        val count = clip?.itemCount ?: 1
        if (count !in 1..limit) throw Problem(Error.Failed("Choose at most $limit"))
        return List(count) {
            val uri = if (clip == null) data.data else clip.getItemAt(it).uri
            if (uri == null || uri.scheme != "content" || uri.authority.isNullOrEmpty() || uri.toString().length > 4096) {
                throw Problem(Error.Failed("Invalid file address"))
            }
            uri
        }
    }
}
