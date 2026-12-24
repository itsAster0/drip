package drip.renderer

import android.annotation.TargetApi
import android.graphics.Canvas
import android.graphics.Path
import android.graphics.RenderEffect
import android.graphics.RenderNode
import android.graphics.Shader

/**
 * The blur behind a box. Android has none for a single view, so what is under the box is drawn a second time, blurred. The
 * graphics chip does that from Android 12 on. Before, the box shows only its fill.
 */
@TargetApi(31)
internal class Glass(private val box: BoxPart) {
    private val node = RenderNode("glass")
    private var blur = 0f
    val shape = Path()

    /** Before each frame, because anything under the box can have changed. */
    fun record(window: Group, radius: Float) {
        // Nothing is behind the window, and it can't be drawn inside itself.
        if (box === window) return
        if (box.width == 0 || box.height == 0 || !box.isHardwareAccelerated || !box.isAttachedToWindow) return
        node.setPosition(0, 0, box.width, box.height)
        if (blur != radius) {
            blur = radius
            node.setRenderEffect(if (radius > 0) RenderEffect.createBlurEffect(radius, radius, Shader.TileMode.CLAMP) else null)
        }
        var x = 0f
        var y = 0f
        // Inside a view of a plugin only the plugin knows what is behind it, so it begins at what that holds.
        var from: Group = box
        while (from !== window) {
            val step = from
            val parent = step.parent as? Group ?: break
            x += step.left + step.translationX - parent.scrollX
            y += step.top + step.translationY - parent.scrollY
            from = parent
        }
        val canvas = node.beginRecording()
        try {
            canvas.translate(-x, -y)
            from.drawBehind(canvas, box)
        } finally {
            node.endRecording()
        }
    }

    fun draw(canvas: Canvas) {
        if (!canvas.isHardwareAccelerated || !node.hasDisplayList()) return
        val saved = canvas.save()
        canvas.clipPath(shape)
        canvas.drawRenderNode(node)
        canvas.restoreToCount(saved)
    }
}
