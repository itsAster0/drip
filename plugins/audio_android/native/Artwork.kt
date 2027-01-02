package plugin.audio_android

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import drip.plugin.Image
import java.io.File

/** A track picture, decoded small enough that a notification can't run out of memory. */
internal class Artwork(val picture: Bitmap, val path: String, val uri: String) {
    companion object {
        // fixed: largest artwork file that is decoded
        private const val MOST_BYTES = 4 * 1024 * 1024
        // fixed: largest side before sampling, so a damaged header can't allocate a huge bitmap
        private const val LONGEST_SIDE = 32_768
        // fixed: most pixels before sampling, as photos allow
        private const val MOST_PIXELS = 64_000_000L
        // fixed: largest decoded side shown in a notification
        private const val SIDE = 512

        /** Null when there is no picture, or when it is too large or can't be decoded. */
        fun read(image: Image?): Artwork? {
            val path = image?.path?.takeIf { it.isNotEmpty() } ?: return null
            val file = File(path)
            if (!file.isFile) return null
            val bytes = runCatching { file.length() }.getOrNull() ?: return null
            if (bytes <= 0L || bytes > MOST_BYTES) return null
            return try {
                val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                BitmapFactory.decodeFile(path, bounds)
                val width = bounds.outWidth
                val height = bounds.outHeight
                if (width <= 0 || height <= 0 || width > LONGEST_SIDE || height > LONGEST_SIDE) return null
                if (width.toLong() * height > MOST_PIXELS) return null
                var sample = 1
                while ((width + sample - 1) / sample > SIDE || (height + sample - 1) / sample > SIDE) sample *= 2
                val picture = BitmapFactory.decodeFile(path, BitmapFactory.Options().apply { inSampleSize = sample }) ?: return null
                if (picture.width <= 0 || picture.height <= 0 || picture.width > SIDE * 2 || picture.height > SIDE * 2) {
                    picture.recycle()
                    return null
                }
                Artwork(picture, path, Uri.fromFile(file).toString())
            } catch (_: OutOfMemoryError) {
                null
            } catch (_: RuntimeException) {
                null
            }
        }
    }
}
