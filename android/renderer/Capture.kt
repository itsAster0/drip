package drip.renderer

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Picture
import android.os.Build
import android.view.View
import android.view.ViewGroup
import java.io.File
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/**
 * Captures a marked part on screen for `capture("mark")`. Only created when an app uses `capture`.
 * Records only the marked view and what is inside it synchronously when its block is shown, so
 * nothing overlapping from outside and no later block can enter the picture. From Android 9 on,
 * turns the recorded `Picture` into a hardware bitmap through the GPU and reads it back on a
 * background thread to write the PNG, recycling every bitmap right after.
 */
internal class Captures(private val screen: Screen) {
    private val folder = File(screen.context.cacheDir, "stills")
    private var writer: ExecutorService? = null
    private var closed = false

    fun record(token: Int, view: View) {
        if (closed) return
        val part = view as? Part
        if (part?.node == null || part.access.exiting) {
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
        val suspended = if (Build.VERSION.SDK_INT < 31) ArrayList<BoxPart>().also { suspendLayers(view, it) } else null
        val bitmap = try {
            if (Build.VERSION.SDK_INT >= 28) {
                val picture = Picture()
                val canvas = picture.beginRecording(width, height)
                screen.capturing = true
                try {
                    view.clipBounds?.let(canvas::clipRect)
                    view.draw(canvas)
                } finally {
                    screen.capturing = false
                    picture.endRecording()
                }
                try {
                    From28.hardwareBitmap(picture, width, height)
                } catch (error: OutOfMemoryError) {
                    throw error
                } catch (_: Throwable) {
                    drawSoftware(view, width, height)
                }
            } else {
                drawSoftware(view, width, height)
            }
        } catch (_: OutOfMemoryError) {
            screen.events.captured(token, false, "the phone has no memory for the picture")
            return
        } catch (why: Throwable) {
            screen.events.captured(token, false, "Android can't draw the picture: ${why.message ?: why.javaClass.simpleName}")
            return
        } finally {
            if (suspended != null) {
                for (i in suspended.indices) suspended[i].restoreEffectLayer()
            }
        }
        saveInBackground(token, bitmap)
    }

    fun close() {
        closed = true
        writer?.shutdown()
        writer = null
    }

    private fun drawSoftware(view: View, width: Int, height: Int): Bitmap {
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        screen.capturing = true
        try {
            val canvas = Canvas(bitmap)
            view.clipBounds?.let(canvas::clipRect)
            view.draw(canvas)
            return bitmap
        } catch (why: Throwable) {
            bitmap.recycle()
            throw why
        } finally {
            screen.capturing = false
        }
    }

    private fun saveInBackground(token: Int, bitmap: Bitmap) {
        val pool = writer ?: Executors.newSingleThreadExecutor { runnable ->
            Thread(runnable, "drip-capture").apply { isDaemon = true }
        }.also { writer = it }
        try {
            pool.execute {
                var file: File? = null
                var readable: Bitmap? = null
                val answer: Pair<Boolean, String> = try {
                    val software = if (bitmap.config == Bitmap.Config.HARDWARE) {
                        bitmap.copy(Bitmap.Config.ARGB_8888, false)
                            ?: throw IllegalStateException("Android couldn't read back the picture")
                    } else {
                        bitmap
                    }
                    readable = software
                    folder.mkdirs()
                    val now = System.currentTimeMillis()
                    folder.listFiles()?.forEach { existing ->
                        if (existing.lastModified() !in now - DAY..now + DAY) existing.delete()
                    }
                    val target = File.createTempFile("capture", ".png", folder)
                    file = target
                    val wrote = target.outputStream().use { stream ->
                        software.compress(Bitmap.CompressFormat.PNG, 100, stream)
                    }
                    if (!wrote) {
                        target.delete()
                        false to "Android couldn't save the picture"
                    } else {
                        true to target.path
                    }
                } catch (_: OutOfMemoryError) {
                    file?.delete()
                    false to "the phone has no memory for the picture"
                } catch (why: Throwable) {
                    file?.delete()
                    false to "Android couldn't save the picture: ${why.message ?: why.javaClass.simpleName}"
                } finally {
                    if (readable != null && readable !== bitmap) readable.recycle()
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

    private fun suspendLayers(view: View, target: ArrayList<BoxPart>) {
        if (view is BoxPart && view.suspendEffectLayer()) target += view
        if (view is ViewGroup) {
            for (i in 0 until view.childCount) suspendLayers(view.getChildAt(i), target)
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

    private companion object {
        const val MOST_PIXELS = 16_000_000L
        const val DAY = 24 * 3_600_000L
    }
}
