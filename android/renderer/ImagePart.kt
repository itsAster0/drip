package drip.renderer

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PorterDuff
import android.graphics.PorterDuffColorFilter
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Shader
import android.os.Build
import android.util.LruCache
import java.io.File
import java.util.concurrent.Executors
import kotlin.math.max
import kotlin.math.min

/** A picture. It is decoded on a thread of its own, about as large as it is shown. */
internal class ImagePart(screen: Screen) : Leaf(screen) {
    private var picture: Picture? = null
    private var ready: Decoded? = null
    private var asked = 0

    /** Whether there is something to see. */
    val isPictured get() = ready != null
    private val paint = Paint(Paint.FILTER_BITMAP_FLAG)
    private val roundPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private var shaderBitmap: Bitmap? = null
    private var shader: BitmapShader? = null
    private val shaderMatrix = Matrix()
    private var tinted = -1
    private val whole = Rect()
    private val wholeF = RectF()
    private val target = RectF()
    private val clipRect = RectF()
    private var outline: Path? = null
    private val radii = FloatArray(8)

    /** How much larger it is seen than it is, in a box that zooms. */
    private var larger = 1f

    /** Unregisters an online retry watcher for a missing air picture. */
    private var stopWatching: (() -> Unit)? = null

    fun sharpen(scale: Float) {
        larger = scale
        settle()
    }

    fun show(new: Picture) {
        if (picture?.source != new.source) {
            stopWatching?.invoke()
            stopWatching = null
            ready = null
            asked = 0
        }
        picture = new
        tinted = -1
        invalidate()
    }

    /** After a block, when its size is known. */
    fun settle() {
        val source = picture?.source ?: return
        val size = (max(width, height) * larger).toInt()
        // One that was made small for its old place is made again for a larger one.
        val small = ready?.let { it.bitmap.width < it.width } ?: false
        if (asked > 0 && !(small && size > asked)) return
        val first = asked == 0
        val loader = Pictures.air
        val isAir = loader != null && loader.has(source)
        // Without a size it is made as large as the window.
        asked = if (size == 0) screen.pictures.largest else size
        screen.pictures.get(source, asked) { found ->
            val node = node
            if (node == null || picture?.source != source) return@get
            if (found != null) {
                stopWatching?.invoke()
                stopWatching = null
                ready = found
                invalidate()
            } else if (isAir && stopWatching == null) {
                stopWatching = loader.watchOnline {
                    if (this.node != null && picture?.source == source && ready == null) {
                        asked = 0
                        settle()
                    }
                }
            }
            if (first && (found != null || !isAir)) screen.events.pictured(node, found?.width ?: 0, found?.height ?: 0)
            // It may have grown in the meantime.
            settle()
        }
    }

    override fun recolour() {
        if (Colours.inTable(picture?.tint ?: 0)) invalidate()
    }

    override fun onDraw(canvas: Canvas) {
        val picture = picture ?: return
        val bitmap = ready?.bitmap ?: return
        if (tinted != screen.colours.version) {
            tinted = screen.colours.version
            val tint = screen.colours.of(picture.tint)
            paint.colorFilter = if (picture.tint == 0L) null else PorterDuffColorFilter(tint, PorterDuff.Mode.SRC_IN)
        }
        val across = width.toFloat() / bitmap.width
        val down = height.toFloat() / bitmap.height
        val scale = if (picture.fit == 0) min(across, down) else max(across, down)
        val halfWidth = if (picture.fit == 2) width / 2f else bitmap.width * scale / 2
        val halfHeight = if (picture.fit == 2) height / 2f else bitmap.height * scale / 2
        whole.set(0, 0, bitmap.width, bitmap.height)
        target.set(width / 2f - halfWidth, height / 2f - halfHeight, width / 2f + halfWidth, height / 2f + halfHeight)
        // What `fill` leaves outside isn't shown.
        if (!picture.uniform || picture.corners[0] > 0f) {
            val active = if (shaderBitmap === bitmap) {
                shader!!
            } else {
                BitmapShader(bitmap, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP).also {
                    shader = it
                    shaderBitmap = bitmap
                }
            }
            wholeF.set(0f, 0f, bitmap.width.toFloat(), bitmap.height.toFloat())
            shaderMatrix.setRectToRect(wholeF, target, Matrix.ScaleToFit.FILL)
            active.setLocalMatrix(shaderMatrix)
            roundPaint.shader = active
            roundPaint.colorFilter = paint.colorFilter
            clipRect.set(
                max(0f, target.left),
                max(0f, target.top),
                min(width.toFloat(), target.right),
                min(height.toFloat(), target.bottom),
            )
            val limit = min(clipRect.width(), clipRect.height()) / 2f
            if (picture.uniform) {
                val radius = min(picture.corners[0], limit)
                canvas.drawRoundRect(clipRect, radius, radius, roundPaint)
            } else {
                val path = outline ?: Path().also { outline = it }
                for (i in radii.indices) radii[i] = min(picture.corners[i / 2], limit)
                path.rewind()
                path.addRoundRect(clipRect, radii, Path.Direction.CW)
                canvas.drawPath(path, roundPaint)
            }
        } else {
            val saved = canvas.save()
            canvas.clipRect(0, 0, width, height)
            canvas.drawBitmap(bitmap, whole, target, paint)
            canvas.restoreToCount(saved)
        }
    }

    override fun reset() {
        super.reset()
        stopWatching?.invoke()
        stopWatching = null
        picture = null
        ready = null
        shaderBitmap = null
        shader = null
        roundPaint.shader = null
        asked = 0
        larger = 1f
    }
}

/** A picture in memory, and how large its file says it is. */
internal class Decoded(val bitmap: Bitmap, val width: Int, val height: Int)

/** Loads over-the-air pictures on demand for `image` parts on a screen. */
internal interface AirLoader {
    fun has(source: String): Boolean
    fun load(source: String, size: Int, done: (Decoded?) -> Unit)
    fun watchOnline(callback: () -> Unit): () -> Unit
}

/** Loads pictures: those of the app, or from a file of a plugin, whose name begins with `/`. */
internal class Pictures(private val screen: Screen) {
    private val worker = Executors.newSingleThreadExecutor { Thread(it, "drip pictures").apply { isDaemon = true } }
    val largest = screen.context.resources.displayMetrics.run { max(widthPixels, heightPixels) }

    // An eighth of the app's memory, counted in kilobytes.
    private val kept = object : LruCache<String, Decoded>((Runtime.getRuntime().maxMemory() / 8192).toInt()) {
        override fun sizeOf(key: String, value: Decoded) = value.bitmap.allocationByteCount / 1024 + 1
    }

    private var closed = false

    /** The thread would stay for as long as the process. */
    fun close() {
        closed = true
        worker.shutdownNow()
        kept.evictAll()
    }

    /** Calls [done] on the main thread, with null when there is no such picture, and not at all after [close]. */
    fun get(source: String, size: Int, done: (Decoded?) -> Unit) {
        if (closed) return
        given[source]?.let { return done(it) }
        kept.get(source)?.let {
            if (it.bitmap.width == it.width || max(it.bitmap.width, it.bitmap.height) >= size) return done(it)
        }
        val capped = min(size, 2 * largest)
        val loader = air
        if (loader != null && loader.has(source)) {
            loader.load(source, capped) { found ->
                screen.main.post {
                    if (closed) return@post
                    if (found != null) kept.put(source, found)
                    done(found)
                }
            }
            return
        }
        worker.execute {
            val found = load(screen.context, source, capped)
            screen.main.post {
                if (closed) return@post
                if (found != null) kept.put(source, found)
                done(found)
            }
        }
    }

    private val given = HashMap<String, Decoded>(0)

    /** One that is loaded already, for [Stills], where nobody waits for another. */
    fun keep(source: String, found: Decoded) {
        given[source] = found
    }

    companion object {
        private const val MOST_SIDE = 16_384
        private const val MOST_PIXELS = 16_000_000L

        /** Set by `Engine` when the running release ships pictures over the air. */
        @Volatile
        var air: AirLoader? = null

        fun clearAir(expected: AirLoader) {
            if (air === expected) air = null
        }

        internal fun fitsPixels(width: Int, height: Int): Boolean =
            width in 1..MOST_SIDE && height in 1..MOST_SIDE && width.toLong() * height.toLong() <= MOST_PIXELS

        /**
         * Null for a file that is missing or damaged. The engine hears of it as a size of 0. With [soft], a canvas in memory can draw it, and not
         * only the graphics chip.
         */
        fun load(context: Context, source: String, size: Int, soft: Boolean = false): Decoded? = try {
            val file = if (source.startsWith("/")) File(source).inputStream() else context.assets.open(source)
            file.use { decode(it.readBytes(), size, soft) }
        } catch (_: Exception) {
            null
        } catch (_: OutOfMemoryError) {
            null
        }

        internal fun decode(data: ByteArray, size: Int, soft: Boolean): Decoded? = try {
            if (Build.VERSION.SDK_INT >= 28) {
                From28.decode(data, soft) { width, height -> sample(width, height, size) }
            } else {
                val options = BitmapFactory.Options()
                options.inJustDecodeBounds = true
                BitmapFactory.decodeByteArray(data, 0, data.size, options)
                val width = options.outWidth
                val height = options.outHeight
                if (!fitsPixels(width, height)) {
                    null
                } else {
                    options.inJustDecodeBounds = false
                    options.inSampleSize = sample(width, height, size)
                    BitmapFactory.decodeByteArray(data, 0, data.size, options)?.let { Decoded(it, width, height) }
                }
            }
        } catch (_: Exception) {
            null
        } catch (_: OutOfMemoryError) {
            null
        }

        /** The largest half, quarter and so on that still has [size] pixels on its short side. */
        private fun sample(width: Int, height: Int, size: Int): Int {
            var sample = 1
            while (min(width, height) / (sample * 2) >= size) sample *= 2
            return sample
        }
    }
}
