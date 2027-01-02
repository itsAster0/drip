package plugin.camera

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Rect
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.os.Build
import android.util.Range
import kotlin.math.min
import kotlin.math.roundToInt

/** Zoom range of one lens, and whether requests use `CONTROL_ZOOM_RATIO` or crop. */
internal data class ZoomBounds(
    val min: Float,
    val max: Float,
    val usesRatio: Boolean,
)

/** Exposure compensation range of one lens, in hardware steps and EV per step. */
internal data class ExposureBounds(
    val min: Int,
    val max: Int,
    val step: Double,
)

internal data class LensBounds(
    val zoom: ZoomBounds,
    val exposure: ExposureBounds,
    val activeArray: Rect,
)

private object ZoomApi30 {
    fun range(chars: CameraCharacteristics): Range<Float>? =
        runCatching { chars.get(CameraCharacteristics.CONTROL_ZOOM_RATIO_RANGE) }.getOrNull()

    fun apply(builder: CaptureRequest.Builder, ratio: Float) {
        builder.set(CaptureRequest.CONTROL_ZOOM_RATIO, ratio)
    }
}

/** Clamps [ratio] into [bounds], mapping NaN and infinities to a valid zoom. */
internal fun clampZoom(ratio: Double, bounds: ZoomBounds): Float {
    val lo = if (bounds.min.isFinite() && bounds.min > 0f) bounds.min else 1f
    val hi = if (bounds.max.isFinite() && bounds.max >= lo) bounds.max else lo
    val value = if (ratio.isFinite()) ratio else 1.0
    return value.coerceIn(lo.toDouble(), hi.toDouble()).toFloat()
}

/** Builds the centered crop region for [zoom] on a camera without `CONTROL_ZOOM_RATIO`. */
internal fun cropRegionForZoom(active: Rect, zoom: Float): Rect {
    if (active.width() <= 0 || active.height() <= 0) return active
    val z = if (zoom.isFinite() && zoom >= 1f) zoom else 1f
    val width = (active.width() / z).roundToInt().coerceIn(1, active.width())
    val height = (active.height() / z).roundToInt().coerceIn(1, active.height())
    val left = active.left + (active.width() - width) / 2
    val top = active.top + (active.height() - height) / 2
    return Rect(left, top, left + width, top + height)
}

internal fun clampExposure(steps: Long, bounds: ExposureBounds): Int {
    val lo = min(bounds.min, bounds.max).toLong()
    val hi = maxOf(bounds.min, bounds.max).toLong()
    return steps.coerceIn(lo, hi).toInt()
}

internal fun zoomBoundsOf(
    maxDigital: Float?,
    rangeMin: Float?,
    rangeMax: Float?,
    usesRatio: Boolean,
): ZoomBounds {
    val digital = maxDigital?.takeIf { it.isFinite() && it >= 1f }
    if (usesRatio && rangeMin != null && rangeMax != null && rangeMin.isFinite() && rangeMax.isFinite() && rangeMax > 0f && rangeMax >= rangeMin) {
        val lo = maxOf(1f, rangeMin)
        var hi = maxOf(lo, rangeMax)
        if (digital != null) hi = min(hi, digital).coerceAtLeast(lo)
        return ZoomBounds(lo, hi, true)
    }
    return ZoomBounds(1f, (digital ?: 1f).coerceAtLeast(1f), false)
}

internal fun exposureBoundsOf(minSteps: Int?, maxSteps: Int?, step: Double?): ExposureBounds {
    if (minSteps == null || maxSteps == null) return ExposureBounds(0, 0, 0.0)
    val lo = min(minSteps, maxSteps)
    val hi = maxOf(minSteps, maxSteps)
    val ev = step?.takeIf { it.isFinite() && it > 0.0 } ?: 0.0
    return ExposureBounds(lo, hi, ev)
}

internal fun lensBounds(chars: CameraCharacteristics): LensBounds {
    val maxDigital = runCatching {
        chars.get(CameraCharacteristics.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM)
    }.getOrNull()
    var rangeMin: Float? = null
    var rangeMax: Float? = null
    var usesRatio = false
    if (Build.VERSION.SDK_INT >= 30) {
        ZoomApi30.range(chars)?.let {
            rangeMin = it.lower
            rangeMax = it.upper
            usesRatio = true
        }
    }
    val zoom = zoomBoundsOf(maxDigital, rangeMin, rangeMax, usesRatio)
    val range = runCatching {
        chars.get(CameraCharacteristics.CONTROL_AE_COMPENSATION_RANGE)
    }.getOrNull()
    val step = runCatching {
        chars.get(CameraCharacteristics.CONTROL_AE_COMPENSATION_STEP)
    }.getOrNull()?.let { rational ->
        if (rational.denominator != 0) rational.numerator.toDouble() / rational.denominator else 0.0
    }
    val exposure = exposureBoundsOf(range?.lower, range?.upper, step)
    val active = runCatching {
        chars.get(CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE)
    }.getOrNull() ?: Rect(0, 0, 0, 0)
    return LensBounds(zoom, exposure, active)
}

/** Applies zoom to a request builder, using `CONTROL_ZOOM_RATIO` where supported. */
internal fun applyZoom(builder: CaptureRequest.Builder, bounds: LensBounds, zoom: Double) {
    val ratio = clampZoom(zoom, bounds.zoom)
    if (bounds.zoom.usesRatio && Build.VERSION.SDK_INT >= 30) {
        ZoomApi30.apply(builder, ratio)
    } else {
        builder.set(CaptureRequest.SCALER_CROP_REGION, cropRegionForZoom(bounds.activeArray, ratio))
    }
}

/** Applies exposure compensation to a request builder. */
internal fun applyExposure(builder: CaptureRequest.Builder, bounds: LensBounds, steps: Long) {
    builder.set(CaptureRequest.CONTROL_AE_EXPOSURE_COMPENSATION, clampExposure(steps, bounds.exposure))
}

internal fun cameraCharacteristics(context: Context, facing: Facing): CameraCharacteristics? {
    val manager = context.getSystemService(Context.CAMERA_SERVICE) as? CameraManager ?: return null
    val wanted = if (facing is Facing.Front) {
        CameraCharacteristics.LENS_FACING_FRONT
    } else {
        CameraCharacteristics.LENS_FACING_BACK
    }
    return runCatching {
        manager.cameraIdList.asSequence()
            .map { manager.getCameraCharacteristics(it) }
            .firstOrNull { it.get(CameraCharacteristics.LENS_FACING) == wanted }
    }.getOrNull()
}

internal fun queryZoom(context: Context, facing: Facing): Zoom {
    val chars = cameraCharacteristics(context, facing) ?: return Zoom(1.0, 1.0)
    val zoom = lensBounds(chars).zoom
    return Zoom(zoom.min.toDouble(), zoom.max.toDouble())
}

internal fun queryExposure(context: Context, facing: Facing): Exposure {
    val chars = cameraCharacteristics(context, facing) ?: return Exposure(0L, 0L, 0.0)
    val exposure = lensBounds(chars).exposure
    return Exposure(exposure.min.toLong(), exposure.max.toLong(), exposure.step)
}

internal fun hasAudioPermission(context: Context): Boolean =
    context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
