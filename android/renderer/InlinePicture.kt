package drip.renderer

import android.graphics.Bitmap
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
import android.text.style.ReplacementSpan
import kotlin.math.max
import kotlin.math.min

/**
 * Reserves a fixed pixel box for an inline picture inside a paragraph so `measure` never loads images,
 * then draws the decoded bitmap when it is ready.
 */
internal class InlinePictureSpan(
    val picture: InlinePicture,
    private val part: Float,
    private val colours: Colours,
) : ReplacementSpan() {
    val pixelWidth = max(1, Math.round(picture.width * part))
    val pixelHeight = max(1, Math.round(picture.height * part))

    private val lineMetrics = Paint.FontMetricsInt()
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private val roundPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private var shaderBitmap: Bitmap? = null
    private var shader: BitmapShader? = null
    private var tintColor = 0
    private var tintFilter: PorterDuffColorFilter? = null
    private val shaderMatrix = Matrix()
    private val whole = Rect()
    private val wholeRect = RectF()
    private val target = RectF()
    private val clipRect = RectF()
    private var outline: Path? = null
    private val radii = FloatArray(8)

    override fun getSize(
        paint: Paint,
        text: CharSequence,
        start: Int,
        end: Int,
        metrics: Paint.FontMetricsInt?,
    ): Int {
        if (metrics != null) {
            paint.getFontMetricsInt(lineMetrics)
            val middle = (lineMetrics.ascent + lineMetrics.descent) / 2
            val pictureTop = middle - pixelHeight / 2
            val pictureBottom = pictureTop + pixelHeight
            metrics.ascent = min(lineMetrics.ascent, pictureTop)
            metrics.descent = max(lineMetrics.descent, pictureBottom)
            metrics.top = min(lineMetrics.top, pictureTop)
            metrics.bottom = max(lineMetrics.bottom, pictureBottom)
        }
        return pixelWidth
    }

    override fun draw(
        canvas: Canvas,
        text: CharSequence,
        start: Int,
        end: Int,
        x: Float,
        top: Int,
        y: Int,
        bottom: Int,
        paint: Paint,
    ) {
        val bitmap = activeBitmaps?.get(picture.source) ?: return
        paint.getFontMetricsInt(lineMetrics)
        val middle = y + (lineMetrics.ascent + lineMetrics.descent) / 2f
        val boxTop = middle - pixelHeight / 2f
        val boxWidth = pixelWidth.toFloat()
        val boxHeight = pixelHeight.toFloat()

        this.paint.colorFilter = if (picture.tint == 0L) {
            null
        } else {
            val color = colours.of(picture.tint)
            val cached = tintFilter
            if (cached != null && tintColor == color) {
                cached
            } else {
                tintColor = color
                PorterDuffColorFilter(color, PorterDuff.Mode.SRC_IN).also { tintFilter = it }
            }
        }

        val across = boxWidth / bitmap.width
        val down = boxHeight / bitmap.height
        val scale = if (picture.fit == 0) min(across, down) else max(across, down)
        val halfWidth = if (picture.fit == 2) boxWidth / 2f else bitmap.width * scale / 2f
        val halfHeight = if (picture.fit == 2) boxHeight / 2f else bitmap.height * scale / 2f
        val centerX = x + boxWidth / 2f
        val centerY = boxTop + boxHeight / 2f
        whole.set(0, 0, bitmap.width, bitmap.height)
        target.set(centerX - halfWidth, centerY - halfHeight, centerX + halfWidth, centerY + halfHeight)

        if (!picture.uniform || picture.corners[0] > 0f) {
            val active = if (shaderBitmap === bitmap) {
                shader!!
            } else {
                BitmapShader(bitmap, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP).also {
                    shader = it
                    shaderBitmap = bitmap
                }
            }
            wholeRect.set(0f, 0f, bitmap.width.toFloat(), bitmap.height.toFloat())
            shaderMatrix.setRectToRect(wholeRect, target, Matrix.ScaleToFit.FILL)
            active.setLocalMatrix(shaderMatrix)
            roundPaint.shader = active
            roundPaint.colorFilter = this.paint.colorFilter
            clipRect.set(
                max(x, target.left),
                max(boxTop, target.top),
                min(x + boxWidth, target.right),
                min(boxTop + boxHeight, target.bottom),
            )
            val limit = min(clipRect.width(), clipRect.height()) / 2f
            if (picture.uniform) {
                val radius = min(picture.corners[0] * part, limit)
                canvas.drawRoundRect(clipRect, radius, radius, roundPaint)
            } else {
                val path = outline ?: Path().also { outline = it }
                for (i in radii.indices) radii[i] = min(picture.corners[i / 2] * part, limit)
                path.rewind()
                path.addRoundRect(clipRect, radii, Path.Direction.CW)
                canvas.drawPath(path, roundPaint)
            }
        } else {
            val saved = canvas.save()
            canvas.clipRect(x, boxTop, x + boxWidth, boxTop + boxHeight)
            canvas.drawBitmap(bitmap, whole, target, this.paint)
            canvas.restoreToCount(saved)
        }
    }

    companion object {
        /** Set on the main thread right around drawing a paragraph that holds inline pictures. */
        var activeBitmaps: Map<String, Bitmap>? = null
    }
}
