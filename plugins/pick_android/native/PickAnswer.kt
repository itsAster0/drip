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
import plugin.pick.Limits
import plugin.pick.Pick

private val mime = Regex("[a-z0-9][a-z0-9!#$&^_.+-]*/[a-z0-9][a-z0-9!#$&^_.+-]*")

internal fun validType(value: String) = value.length <= 127 && mime.matches(value) // fixed: no registered type is longer

private fun filterType(value: String) =
    value == "*/*" || validType(if (value.endsWith("/*")) value.dropLast(1) + "x" else value)

class PickAnswer(private val app: App) : Pick {
    override fun photo(call: Tries<Chosen?>, max_side: Long, max_size: Long, limits: Limits) {
        Photos.checkLimits(max_side, max_size)?.let { return call.fail(it) }
        choose(call, limits, 1, null, max_side.toInt(), max_size) { it.singleOrNull() }
    }

    override fun photos(call: Tries<List<Chosen>>, limit: Long, max_side: Long, max_size: Long, limits: Limits) {
        if (limit !in 1L..limits.photos || limit > Int.MAX_VALUE) return call.fail(Error.Failed("Choose between 1 and ${limits.photos} photos"))
        Photos.checkLimits(max_side, max_size)?.let { return call.fail(it) }
        choose(call, limits, limit.toInt(), null, max_side.toInt(), max_size) { it }
    }

    override fun file(call: Tries<Chosen?>, types: List<String>, limits: Limits) {
        if (types.size !in 1..16 || !types.all(::filterType)) return call.fail(Error.Failed("Give 1 to 16 MIME types")) // fixed: Android shows the same picker for more
        choose(call, limits, 1, types, 0, 0L) { it.singleOrNull() }
    }

    private fun <T> choose(
        call: Tries<T>,
        limits: Limits,
        limit: Int,
        types: List<String>?,
        maxSide: Int,
        maxSize: Long,
        result: (List<Chosen>) -> T,
    ) {
        if (limits.bytes <= 0 || limits.reserve < 0 || limits.timeout <= 0) return call.fail(Error.Full)
        val picker = if (types == null && Build.VERSION.SDK_INT >= 33 && limit <= MediaStore.getPickImagesMaxLimit()) {
            Intent(MediaStore.ACTION_PICK_IMAGES).setType("image/*").apply {
                if (limit > 1) putExtra(MediaStore.EXTRA_PICK_IMAGES_MAX, limit)
            }.takeIf { it.resolveActivity(app.context.packageManager) != null }
        } else {
            null
        }
        val intent = picker ?: Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).apply {
            type = if (types == null) "image/*" else types.singleOrNull() ?: "*/*"
            if (types != null && types.size > 1) putExtra(Intent.EXTRA_MIME_TYPES, types.toTypedArray())
            if (limit > 1) putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
        }
        call.launch(intent) { status, data ->
            if (status == Activity.RESULT_CANCELED) return@launch call.done(result(emptyList()))
            if (status != Activity.RESULT_OK || data == null) return@launch call.fail(Error.Failed("No file came back"))
            val copy = Copy(app.context.applicationContext, limits)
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
        val clip = data.clipData?.takeIf { it.itemCount > 0 }
        val count = clip?.itemCount ?: 1
        if (count !in 1..limit) throw Problem(Error.Failed("Choose at most $limit"))
        return List(count) {
            val uri = if (clip == null) data.data else clip.getItemAt(it).uri
            // fixed: longer than any address of another app
            if (uri == null || uri.scheme != "content" || uri.authority.isNullOrEmpty() || uri.toString().length > 4096) {
                throw Problem(Error.Failed("Invalid file address"))
            }
            uri
        }
    }
}
