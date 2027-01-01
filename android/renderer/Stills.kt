package drip.renderer

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.hardware.display.DisplayManager
import android.os.Looper
import android.util.DisplayMetrics
import android.view.Display
import android.view.View
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.FutureTask
import java.util.concurrent.TimeUnit

/**
 * Draws pictures of views that are on no screen, for `still` of a script. It works without an activity. Everything here is called on the
 * engine's thread, and only the views of a picture are made and drawn on the main one.
 */
class Stills(private val context: Context) {
    /** What one picture needs from the first question on. Its letters are measured with what draws them. */
    private class Sheet(context: Context, mirrored: Boolean?) {
        val colours = Colours()
        val texts = Texts(context, colours).also { if (mirrored != null) it.mirrored = mirrored }
        val measuring = Measuring(texts)
        val images = HashMap<String, Decoded>()
    }

    private var sheet: Sheet? = null
    private val folder = File(context.cacheDir, "stills")

    /** The first byte says what is asked. The other side is `JavaPaper` in Rust. All of the answer counts. */
    fun answer(question: ByteBuffer, mirrored: Boolean?): ByteBuffer {
        val bytes = question.order(ByteOrder.LITTLE_ENDIAN)
        return when (val kind = bytes.get().toInt()) {
            0 -> scale(Sheet(context, mirrored).also { sheet = it })
            1 -> copy((sheet ?: Sheet(context, mirrored).also { sheet = it }).measuring.answer(bytes.slice()))
            2 -> image(sheet!!, bytes.rest().decodeToString())
            3 -> paint(sheet!!, bytes).also { sheet = null }
            else -> throw IllegalStateException("a picture has no question $kind")
        }
    }

    private fun scale(sheet: Sheet): ByteBuffer {
        val resources = context.resources
        val metrics = DisplayMetrics()
        @Suppress("DEPRECATION") // What replaces it needs an activity.
        context.getSystemService(DisplayManager::class.java).getDisplay(Display.DEFAULT_DISPLAY)?.getRealMetrics(metrics)
        return room(13).apply {
            putFloat(resources.displayMetrics.density)
            putFloat(resources.configuration.fontScale)
            putInt(minOf(metrics.widthPixels, metrics.heightPixels))
            put(if (sheet.texts.mirrored) 1 else 0)
            flip()
        }
    }

    private fun image(sheet: Sheet, source: String): ByteBuffer {
        val size = context.resources.displayMetrics.run { maxOf(widthPixels, heightPixels) }
        val found = sheet.images[source] ?: Pictures.load(context, source, size, soft = true) ?: return room(0)
        sheet.images[source] = found
        return room(8).apply { putInt(found.width).putInt(found.height).flip() }
    }

    private fun paint(sheet: Sheet, bytes: ByteBuffer): ByteBuffer = try {
        val width = bytes.getInt()
        val height = bytes.getInt()
        val tree = Tree(sheet.texts, emptySet())
        val changes = tree.read(bytes.slice()) { throw it }
        val bitmap = onMain { draw(sheet, tree.window, changes, width, height) }
        said(1, save(bitmap).path)
    } catch (why: Exception) {
        said(0, "Android can't draw the picture: ${why.cause ?: why}")
    } catch (_: OutOfMemoryError) {
        said(0, "the phone has no memory for the picture")
    }

    private fun draw(sheet: Sheet, window: Node, changes: List<Change>, width: Int, height: Int): Bitmap {
        val screen = Screen(context, window, sheet.texts, sheet.colours, emptyMap(), {}, { _, _ -> }, {})
        try {
            screen.mirrored = sheet.texts.mirrored
            for ((source, found) in sheet.images) screen.pictures.keep(source, found)
            screen.root.measure(exactly(width), exactly(height))
            screen.root.layout(0, 0, width, height)
            screen.show(changes)
            return Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888).also { screen.root.draw(Canvas(it)) }
        } finally {
            screen.close()
        }
    }

    private fun exactly(size: Int) = View.MeasureSpec.makeMeasureSpec(size, View.MeasureSpec.EXACTLY)

    /** The main thread never waits for the engine for long, so this one may wait for it. */
    private fun <T> onMain(work: () -> T): T {
        if (Looper.myLooper() == Looper.getMainLooper()) return work()
        val task = FutureTask(work)
        val main = android.os.Handler(Looper.getMainLooper())
        main.post(task)
        try {
            return task.get(PATIENCE, TimeUnit.SECONDS)
        } finally {
            main.removeCallbacks(task)
        }
    }

    private fun save(bitmap: Bitmap): File {
        folder.mkdirs()
        val now = System.currentTimeMillis()
        // Whoever wants to keep one has made a copy by now. One from the future is from before the clock was set back.
        folder.listFiles()?.forEach { if (it.lastModified() !in now - DAY..now + DAY) it.delete() }
        val file = File.createTempFile("still", ".png", folder)
        file.outputStream().use { if (!bitmap.compress(Bitmap.CompressFormat.PNG, 100, it)) throw IllegalStateException("no file") }
        return file
    }

    private fun said(good: Int, text: String): ByteBuffer {
        val words = text.encodeToByteArray()
        return room(1 + words.size).apply { put(good.toByte()).put(words).flip() }
    }

    private fun room(size: Int) = ByteBuffer.allocateDirect(size).order(ByteOrder.LITTLE_ENDIAN)
    private fun copy(bytes: ByteBuffer) = room(bytes.remaining()).apply { put(bytes).flip() }
    private fun ByteBuffer.rest() = ByteArray(remaining()).also { get(it) }

    private companion object {
        const val PATIENCE = 5L
        const val DAY = 24 * 3_600_000L
    }
}
