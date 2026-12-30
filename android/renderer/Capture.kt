package drip.renderer

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Rect
import android.view.PixelCopy
import android.view.View
import android.view.ViewGroup
import java.io.File
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/**
 * Captures a marked part on screen for `capture("mark")`. Only created when an app uses `capture`.
 * Double-checks plugin views and non-empty secret fields on the main thread, uses `PixelCopy` when
 * the view sits inside a hardware window so frames aren't held up, encodes PNG off the main thread,
 * and recycles every bitmap immediately after writing.
 */
internal class Captures(private val screen: Screen) {
    private class Pending(val token: Int, val view: View, var runnable: Runnable?)

    private val pending = ArrayList<Pending>()
    private val folder = File(screen.context.cacheDir, "stills")
    private var writer: ExecutorService? = null
    private var closed = false

    fun start(token: Int, view: View) {
        if (closed) return
        val entry = Pending(token, view, null)
        val task = Runnable {
            pending -= entry
            entry.runnable = null
            runCapture(token, view)
        }
        entry.runnable = task
        pending += entry
        view.post(task)
    }

    fun dropped(view: View) {
        if (pending.isEmpty()) return
        for (i in pending.indices.reversed()) {
            val entry = pending[i]
            if (entry.view === view || isInside(entry.view, view)) {
                entry.runnable?.let { entry.view.removeCallbacks(it) }
                entry.runnable = null
                pending.removeAt(i)
                if (!closed) screen.events.captured(entry.token, false, "the part left the screen before it could be captured")
            }
        }
    }

    fun close() {
        closed = true
        for (i in pending.indices) {
            val entry = pending[i]
            entry.runnable?.let { entry.view.removeCallbacks(it) }
            entry.runnable = null
        }
        pending.clear()
        writer?.shutdown()
        writer = null
    }

    private fun runCapture(token: Int, view: View) {
        if (closed) return
        val part = view as? Part
        if (part?.node == null || !view.isAttachedToWindow) {
            screen.events.captured(token, false, "the part left the screen before it could be captured")
            return
        }
        val width = view.width
        val height = view.height
        if (width <= 0 || height <= 0) {
            screen.events.captured(token, false, "the marked part has no size")
            return
        }
        if (width.toLong() * height.toLong() > MOST_PIXELS) {
            screen.events.captured(token, false, "the picture has too many pixels")
            return
        }
        unsafeReason(view)?.let { reason ->
            screen.events.captured(token, false, reason)
            return
        }
        val bitmap = try {
            Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        } catch (_: OutOfMemoryError) {
            screen.events.captured(token, false, "the phone has no memory for the picture")
            return
        }
        val window = (screen.context as? Activity)?.window
        val decor = window?.decorView
        val where = IntArray(2)
        view.getLocationInWindow(where)
        val rect = Rect(where[0], where[1], where[0] + width, where[1] + height)
        val canCopy = window != null && decor != null && view.isHardwareAccelerated &&
            rect.left >= 0 && rect.top >= 0 && rect.right <= decor.width && rect.bottom <= decor.height
        if (canCopy) {
            try {
                PixelCopy.request(window!!, rect, bitmap, { copyResult ->
                    if (closed) {
                        bitmap.recycle()
                        return@request
                    }
                    if (copyResult == PixelCopy.SUCCESS) {
                        saveInBackground(token, bitmap)
                    } else {
                        drawFallback(token, view, bitmap)
                    }
                }, screen.main)
                return
            } catch (_: Throwable) {
                // Fall through to software draw below.
            }
        }
        drawFallback(token, view, bitmap)
    }

    private fun drawFallback(token: Int, view: View, bitmap: Bitmap) {
        if (closed || (view as? Part)?.node == null || !view.isAttachedToWindow) {
            bitmap.recycle()
            if (!closed) screen.events.captured(token, false, "the part left the screen before it could be captured")
            return
        }
        unsafeReason(view)?.let { reason ->
            bitmap.recycle()
            screen.events.captured(token, false, reason)
            return
        }
        try {
            bitmap.eraseColor(0)
            view.draw(Canvas(bitmap))
        } catch (why: Throwable) {
            bitmap.recycle()
            screen.events.captured(token, false, "Android can't draw the picture: ${why.message ?: why.javaClass.simpleName}")
            return
        }
        saveInBackground(token, bitmap)
    }

    private fun saveInBackground(token: Int, bitmap: Bitmap) {
        val pool = writer ?: Executors.newSingleThreadExecutor { runnable ->
            Thread(runnable, "drip-capture").apply { isDaemon = true }
        }.also { writer = it }
        try {
            pool.execute {
                var file: File? = null
                val answer: Pair<Boolean, String> = try {
                    folder.mkdirs()
                    val now = System.currentTimeMillis()
                    folder.listFiles()?.forEach { existing ->
                        if (existing.lastModified() !in now - DAY..now + DAY) existing.delete()
                    }
                    val target = File.createTempFile("capture", ".png", folder)
                    file = target
                    val wrote = target.outputStream().use { stream ->
                        bitmap.compress(Bitmap.CompressFormat.PNG, 100, stream)
                    }
                    if (!wrote) {
                        target.delete()
                        false to "Android couldn't save the picture"
                    } else {
                        true to target.path
                    }
                } catch (why: Throwable) {
                    file?.delete()
                    false to "Android couldn't save the picture: ${why.message ?: why.javaClass.simpleName}"
                } finally {
                    bitmap.recycle()
                }
                screen.main.post {
                    if (closed) {
                        if (answer.first) File(answer.second).delete()
                    } else {
                        screen.events.captured(token, answer.first, answer.second)
                    }
                }
            }
        } catch (_: Throwable) {
            bitmap.recycle()
            if (!closed) screen.events.captured(token, false, "the screen closed before the capture finished")
        }
    }

    private fun unsafeReason(view: View): String? {
        if (view is PhonePart || view is HolderPart) return "can't capture a native view of a plugin"
        if (view is InputPart && view.hasSecretText) return "can't capture a secret field with text in it"
        if (view is ViewGroup) {
            for (i in 0 until view.childCount) {
                unsafeReason(view.getChildAt(i))?.let { return it }
            }
        }
        return null
    }

    private fun isInside(child: View, ancestor: View): Boolean {
        var step = child.parent
        while (step is View) {
            if (step === ancestor) return true
            step = step.parent
        }
        return false
    }

    private companion object {
        const val MOST_PIXELS = 16_000_000L
        const val DAY = 24 * 3_600_000L
    }
}
