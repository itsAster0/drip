package drip.plugin

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Matrix
import android.media.ExifInterface
import java.io.File
import java.io.IOException

/** Shared photo resizing and EXIF stripping for plugins such as `pick` and `camera`. R8 drops this from apps that don't call it. */
object Photos {
    const val MIN_SIDE = 64L
    const val MAX_SIDE = 16_384L
    const val MIN_SIZE = 4_096L
    const val MAX_SIZE = 20L * 1024 * 1024
    const val DEFAULT_RESERVE = 2L * 1024 * 1024
    const val MAX_DECODE_PIXELS = 16_000_000L

    /** Power-of-2 `BitmapFactory.Options.inSampleSize` so decoded pixels stay within 16 MP and near [cap]. */
    fun sampleSize(width: Int, height: Int, cap: Int): Int {
        if (width <= 0 || height <= 0) return 1
        var sample = 1
        val longest = maxOf(width, height)
        while (cap > 0 && longest / (sample * 2) >= cap && sample < 1_073_741_824) sample *= 2
        while (sample < 1_073_741_824) {
            val sw = (width.toLong() + sample - 1) / sample
            val sh = (height.toLong() + sample - 1) / sample
            if (sw * sh <= MAX_DECODE_PIXELS || (sw <= 1L && sh <= 1L)) break
            sample *= 2
        }
        return sample
    }

    /** Validates optional `max_side` (pixels, 0 = off) and `max_size` (bytes, 0 = off). Returns null when valid. */
    fun checkLimits(maxSide: Long, maxSize: Long): Error? {
        if (maxSide != 0L && maxSide !in MIN_SIDE..MAX_SIDE) {
            return Error.Failed("max_side must be between $MIN_SIDE and $MAX_SIDE pixels")
        }
        if (maxSize != 0L && maxSize !in MIN_SIZE..MAX_SIZE) {
            return Error.Failed("max_size must be between 4 KB and 20 MB")
        }
        return null
    }

    /** Updates an image display name to end in `.jpg` after JPEG re-encoding. */
    fun jpegName(name: String): String {
        val dot = name.lastIndexOf('.')
        val ext = if (dot > 0) name.substring(dot + 1).lowercase() else ""
        if (ext == "jpg" || ext == "jpeg") return name
        val stem = if (ext in setOf("png", "webp", "heic", "heif", "gif", "bmp")) name.substring(0, dot) else name
        val suffix = ".jpg"
        return (if (stem.length + suffix.length <= 120) stem else stem.take(120 - suffix.length)) + suffix
    }

    /**
     * Decodes [raw] with bounded heap, bakes EXIF rotation into pixels, composites alpha onto white,
     * scales down without upscaling to [maxSide] (0 = keep), and writes a fresh JPEG to [out] within
     * [maxSize] bytes (0 = quality 85). Writing a fresh JPEG strips all EXIF metadata, including GPS.
     *
     * Returns null on success, or the [Error] to report. Throws [IOException] if [cancelled] becomes true.
     */
    fun shrink(
        raw: File,
        out: File,
        maxSide: Int = 0,
        maxSize: Long = 0L,
        reserve: Long = DEFAULT_RESERVE,
        cancelled: () -> Boolean = { false },
    ): Error? {
        if (cancelled()) throw IOException("cancelled")
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(raw.path, bounds)
        val srcW = bounds.outWidth
        val srcH = bounds.outHeight
        if (srcW <= 0 || srcH <= 0) return Error.Failed("This isn't a readable photo")

        val orientation = runCatching {
            ExifInterface(raw.path).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)
        }.getOrDefault(ExifInterface.ORIENTATION_NORMAL)
        val swapped = orientation == ExifInterface.ORIENTATION_ROTATE_90 ||
            orientation == ExifInterface.ORIENTATION_ROTATE_270 ||
            orientation == ExifInterface.ORIENTATION_TRANSPOSE ||
            orientation == ExifInterface.ORIENTATION_TRANSVERSE
        val effW = if (swapped) srcH else srcW
        val effH = if (swapped) srcW else srcH
        val cap = when {
            maxSide > 0 -> maxSide
            maxOf(effW, effH) > 4096 -> 4096
            else -> maxOf(effW, effH)
        }
        val sample = sampleSize(effW, effH, cap)
        try {
            var current = BitmapFactory.decodeFile(raw.path, BitmapFactory.Options().apply { inSampleSize = sample })
                ?: return Error.Failed("This isn't a readable photo")
            try {
                val oriented = orientAndScale(current, orientation, cap)
                if (oriented !== current) {
                    current.recycle()
                    current = oriented
                }
                if (current.hasAlpha()) {
                    val opaque = Bitmap.createBitmap(current.width, current.height, Bitmap.Config.ARGB_8888)
                    Canvas(opaque).apply {
                        drawColor(Color.WHITE)
                        drawBitmap(current, 0f, 0f, null)
                    }
                    current.recycle()
                    current = opaque
                }
                if (maxSize == 0L) {
                    return writeJpeg(current, 85, out, reserve)
                }
                val qualities = intArrayOf(85, 72, 58, 44, 30, 18, 10)
                for (round in 0..4) {
                    for (quality in qualities) {
                        if (cancelled()) throw IOException("cancelled")
                        writeJpeg(current, quality, out, reserve)?.let { return it }
                        if (out.length() <= maxSize) return null
                    }
                    val nextW = (current.width * 7 / 10).coerceAtLeast(1)
                    val nextH = (current.height * 7 / 10).coerceAtLeast(1)
                    if (maxOf(nextW, nextH) < 64 || (nextW == current.width && nextH == current.height)) break
                    val smaller = Bitmap.createScaledBitmap(current, nextW, nextH, true)
                    if (smaller !== current) {
                        current.recycle()
                        current = smaller
                    }
                }
                out.delete()
                return Error.Failed("The photo couldn't be shrunk to fit")
            } finally {
                if (!current.isRecycled) current.recycle()
            }
        } catch (_: OutOfMemoryError) {
            out.delete()
            return Error.Failed("Not enough memory to shrink this photo")
        }
    }

    private fun orientAndScale(source: Bitmap, orientation: Int, cap: Int): Bitmap {
        val matrix = Matrix()
        when (orientation) {
            ExifInterface.ORIENTATION_FLIP_HORIZONTAL -> matrix.postScale(-1f, 1f)
            ExifInterface.ORIENTATION_ROTATE_180 -> matrix.postRotate(180f)
            ExifInterface.ORIENTATION_FLIP_VERTICAL -> matrix.postScale(1f, -1f)
            ExifInterface.ORIENTATION_TRANSPOSE -> {
                matrix.postRotate(90f)
                matrix.postScale(-1f, 1f)
            }
            ExifInterface.ORIENTATION_ROTATE_90 -> matrix.postRotate(90f)
            ExifInterface.ORIENTATION_TRANSVERSE -> {
                matrix.postRotate(270f)
                matrix.postScale(-1f, 1f)
            }
            ExifInterface.ORIENTATION_ROTATE_270 -> matrix.postRotate(270f)
        }
        val oriented = if (matrix.isIdentity) source else {
            Bitmap.createBitmap(source, 0, 0, source.width, source.height, matrix, true)
        }
        val longest = maxOf(oriented.width, oriented.height)
        if (longest <= cap) return oriented
        val targetW = (oriented.width.toLong() * cap / longest).toInt().coerceAtLeast(1)
        val targetH = (oriented.height.toLong() * cap / longest).toInt().coerceAtLeast(1)
        val scaled = Bitmap.createScaledBitmap(oriented, targetW, targetH, true)
        if (oriented !== source && oriented !== scaled) oriented.recycle()
        return scaled
    }

    private fun writeJpeg(bitmap: Bitmap, quality: Int, out: File, reserve: Long): Error? {
        if ((out.parentFile ?: out).usableSpace < reserve) return Error.Full
        out.outputStream().use { stream ->
            if (!bitmap.compress(Bitmap.CompressFormat.JPEG, quality, stream)) throw IOException()
        }
        return null
    }
}
