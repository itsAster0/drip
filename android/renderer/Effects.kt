package drip.renderer

import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.Paint
import android.graphics.Rect
import android.os.Build
import android.view.View

/** One visual effect on a [BoxPart], read on the engine thread from change 38 (`effects`). */
internal sealed class BoxEffect {
    /** Blur radius in pixels (`0..=200`). */
    class Blur(val radius: Float) : BoxEffect()

    /** Colour table of 20 numbers in 0..1 offset space, each in `-100..=100`. */
    class Colors(val matrix: FloatArray) : BoxEffect()

    /** Place in `paints` for an effect shader. */
    class Shader(val paint: Int) : BoxEffect()
}

internal fun Reader.effects(): List<BoxEffect> {
    val count = u8(8, "the number of effects")
    if (count == 0) return emptyList()
    val list = ArrayList<BoxEffect>(count)
    repeat(count) {
        val start = at
        list += when (val kind = u8()) {
            0 -> BoxEffect.Blur(f32(0f, 200f, "a blur radius"))
            1 -> BoxEffect.Colors(FloatArray(20) { f32(-100f, 100f, "a colour matrix number") })
            2 -> BoxEffect.Shader(paintIndex())
            else -> fail("there is no effect $kind", start)
        }
    }
    return list
}

/**
 * Visual effects state of one box. Made only when the box has effects, so a box without effects
 * allocates nothing and uses no layer or `RenderEffect`.
 */
internal class BoxEffects(private val box: BoxPart, private val screen: Screen) {
    private var list: List<BoxEffect> = emptyList()
    private var layerPaint: Paint? = null
    private var hasLayer = false
    private val clipRect = Rect()

    val hasShader get() = list.any { it is BoxEffect.Shader }

    fun show(new: List<BoxEffect>) {
        list = new
        apply()
    }

    fun collectShaderTracks(target: ArrayList<ShaderTrack>) {
        val shaders = screen.shaders ?: return
        for (i in list.indices) {
            val effect = list[i] as? BoxEffect.Shader ?: continue
            val fill = shaders.paint(effect.paint) ?: continue
            for (uniform in fill.uniforms) {
                if (uniform is ShaderUniform.TrackVal) target += uniform.track
            }
        }
    }

    fun usesTableColor(): Boolean {
        val shaders = screen.shaders ?: return false
        for (i in list.indices) {
            val effect = list[i] as? BoxEffect.Shader ?: continue
            if (shaders.usesTableColor(effect.paint)) return true
        }
        return false
    }

    fun apply() {
        if (list.isEmpty()) {
            clear()
            return
        }
        if (Build.VERSION.SDK_INT >= 31) {
            if (box.width <= 0 || box.height <= 0) {
                From31.setRenderEffect(box, null)
                return
            }
            var chain: Any? = null
            for (i in list.indices) {
                val next: Any? = when (val effect = list[i]) {
                    is BoxEffect.Blur -> {
                        val radius = box.effectValue(i, effect.radius).coerceIn(0f, 200f)
                        if (radius > 0.01f) From31.blurEffect(radius) else null
                    }
                    is BoxEffect.Colors -> From31.colorEffect(scaledMatrix(effect.matrix))
                    is BoxEffect.Shader -> {
                        if (Build.VERSION.SDK_INT >= 33) {
                            val bound = screen.shaders?.bindPaint(
                                effect.paint,
                                0f,
                                0f,
                                box.width.toFloat(),
                                box.height.toFloat(),
                                screen.unit,
                                box.layoutDirection == View.LAYOUT_DIRECTION_RTL,
                                screen.colours,
                                box.shaderTracksForEffects,
                                screen.back,
                                true,
                            )
                            bound?.let { From33.Shaders.runtimeEffect(it) }
                        } else {
                            null
                        }
                    }
                }
                if (next != null) {
                    chain = if (chain == null) next else From31.chainEffect(next, chain)
                }
            }
            if (chain != null) {
                clipRect.set(0, 0, box.width, box.height)
                box.clipBounds = clipRect
            } else {
                box.clipBounds = null
            }
            From31.setRenderEffect(box, chain)
        } else {
            // Before Android 12, colour tables run through a hardware layer; blur and shader effects are skipped.
            var combined: ColorMatrix? = null
            for (i in list.indices) {
                val effect = list[i] as? BoxEffect.Colors ?: continue
                val table = ColorMatrix(scaledMatrix(effect.matrix))
                if (combined == null) {
                    combined = table
                } else {
                    combined.postConcat(table)
                }
            }
            if (combined != null) {
                val paint = layerPaint ?: Paint().also { layerPaint = it }
                paint.colorFilter = ColorMatrixColorFilter(combined)
                box.setLayerType(View.LAYER_TYPE_HARDWARE, paint)
                hasLayer = true
            } else if (hasLayer) {
                box.setLayerType(View.LAYER_TYPE_NONE, null)
                hasLayer = false
            }
        }
    }

    fun clear() {
        list = emptyList()
        box.clipBounds = null
        if (Build.VERSION.SDK_INT >= 31) {
            From31.setRenderEffect(box, null)
        } else if (hasLayer) {
            box.setLayerType(View.LAYER_TYPE_NONE, null)
            hasLayer = false
        }
    }

    companion object {
        /** Turns Drip's 0..1 offsets (`[4, 9, 14, 19]`) into Android `ColorMatrix`'s 0..255 offsets. */
        internal fun scaledMatrix(matrix: FloatArray): FloatArray {
            val scaled = matrix.copyOf()
            scaled[4] *= 255f
            scaled[9] *= 255f
            scaled[14] *= 255f
            scaled[19] *= 255f
            return scaled
        }
    }
}
