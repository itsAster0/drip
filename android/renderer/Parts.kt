package drip.renderer

import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Rect
import android.os.Bundle
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo

/** What all parts share. */
internal interface Part {
    /** Null once the node is dropped. A finger or a timer may still reach the view after that. */
    var node: Node?
    val access: Access

    /** It lies over the screen, as a dialog does. */
    val covers get() = access.over

    /** Draws again what uses the table of colours. */
    fun recolour()

    /** Forgets everything about the last node, so that a new one can have this view. */
    fun reset() {
        access.says(null)
    }
}

/**
 * A view with children that the engine has placed. Android would lay out the whole window again when one child asks for it,
 * so [requestLayout] ends here.
 */
internal abstract class Group(protected val screen: Screen, style: Int = 0) :
    ViewGroup(screen.context, null, style), Part {
    override var node: Node? = null

    init {
        // A child may draw outside its parent, such as its shadow.
        clipChildren = false
        clipToPadding = false
        // Android takes this over from the parent only when it measures, which it never does here. A screen reader goes by it.
        layoutDirection = screen.direction
    }

    override fun requestLayout() = Unit

    /**
     * Gives a mouse wheel to the part under it. Android 14 looks for that part with the x of the mouse in place of its y, so it would only be
     * found by luck.
     */
    override fun dispatchGenericPointerEvent(event: MotionEvent): Boolean {
        for (i in childCount - 1 downTo 0) {
            val child = getChildAt(i)
            if (child.visibility != VISIBLE) continue
            val inside = MotionEvent.obtain(event)
            inside.offsetLocation((scrollX - child.left).toFloat(), (scrollY - child.top).toFloat())
            if (!child.matrix.isIdentity) inside.transform(Matrix().also(child.matrix::invert))
            val hit = inside.x >= 0 && inside.y >= 0 && inside.x < child.width && inside.y < child.height
            val done = hit && child.dispatchGenericMotionEvent(inside)
            inside.recycle()
            if (done) return true
        }
        return false
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) = Unit

    /** Puts [view] before the child at [index], counted without the view itself. */
    open fun put(view: View, index: Int) {
        val old = view.parent as Group?
        if (old === this) {
            // This keeps the focus and what the view has drawn.
            detachViewFromParent(view)
            attachViewToParent(view, index, view.layoutParams)
        } else {
            val focused = view.findFocus()
            screen.quietly {
                old?.take(view)
                addViewInLayout(view, index, view.layoutParams ?: SIZE, true)
                focused?.requestFocus()
            }
        }
        invalidate()
    }

    fun take(view: View) {
        removeViewInLayout(view)
        invalidate()
    }

    /** What is drawn before the child on the way to [box], for the blur behind it. */
    fun drawBehind(canvas: Canvas, box: View) {
        onDraw(canvas)
        canvas.translate(-scrollX.toFloat(), -scrollY.toFloat())
        for (i in 0 until childCount) {
            val child = getChildAt(i)
            if (child === box) return
            if (child is Group && box.isInside(child)) {
                canvas.translate(child.left + child.translationX, child.top + child.translationY)
                return child.drawBehind(canvas, box)
            }
            drawChild(canvas, child, drawingTime)
        }
    }

    private fun View.isInside(group: Group): Boolean {
        var step = parent
        while (step != null && step !== group) step = step.parent
        return step != null
    }

    override fun getAccessibilityClassName(): CharSequence = access.className ?: "android.view.ViewGroup"
    override fun isImportantForAccessibility() = access.important(super.isImportantForAccessibility())

    override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        access.fill(info)
    }

    override fun performAccessibilityAction(action: Int, arguments: Bundle?) =
        access.act(action) || super.performAccessibilityAction(action, arguments)

    private companion object {
        val SIZE = LayoutParams(0, 0)
    }
}

/** A part without children that draws itself. */
internal abstract class Leaf(protected val screen: Screen) : View(screen.context), Part {
    override var node: Node? = null
    final override val access = Access(this, screen)

    override fun getAccessibilityClassName(): CharSequence = access.className ?: "android.view.View"
    override fun isImportantForAccessibility() = access.important(super.isImportantForAccessibility())

    override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        access.fill(info)
    }
}

/** A text. It draws the layout that was measured. */
internal class TextPart(screen: Screen) : Leaf(screen) {
    var lines: Lines? = null
        set(value) {
            val changed = screen.spoken && field?.words != value?.words
            field = value
            if (value?.links.isNullOrEmpty()) links = null else if (links == null) links = Links(this, screen)
            // The Tab key stops here, and then at each link.
            isFocusable = links != null
            invalidate()
            access.weigh()
            if (changed) access.changed(AccessibilityEvent.CONTENT_CHANGE_TYPE_TEXT)
        }

    /** Several pieces can use different colours, so those are drawn again with every new table. */
    override fun recolour() {
        val lines = lines ?: return
        if (lines.paragraph.pieces.size > 1 || lines.links.isNotEmpty() || Colours.inTable(lines.ink)) invalidate()
        else if (lines.paragraph.pieces.any { Colours.inTable(it.style.behind) }) invalidate()
    }

    override fun onDraw(canvas: Canvas) {
        val lines = lines ?: return
        if (width <= 0 || height <= 0) return
        lines.layout.paint.color = screen.colours.of(lines.ink)
        val shift = lines.shift(width)
        canvas.translate(shift, 0f)
        links?.draw(canvas, lines)
        lines.layout.draw(canvas)
        canvas.translate(-shift, 0f)
    }

    /** Only for a text that has any. */
    private var links: Links? = null

    override fun onTouchEvent(event: MotionEvent) = links?.touched(event) == true || super.onTouchEvent(event)
    override fun onKeyDown(code: Int, event: KeyEvent) = links?.pressed(code, event) == true || super.onKeyDown(code, event)

    override fun onFocusChanged(on: Boolean, direction: Int, from: Rect?) {
        super.onFocusChanged(on, direction, from)
        links?.focused(on, direction)
    }

    override fun reset() {
        super.reset()
        lines = null
    }

    override fun getAccessibilityClassName(): CharSequence = access.className ?: "android.widget.TextView"

    override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        info.text = links?.spoken() ?: lines?.words
    }
}

/** Lines and shapes, such as an icon or a chart. */
internal class CanvasPart(screen: Screen) : Leaf(screen) {
    private val dashLine = android.graphics.Path()

    var shapes: List<Shape> = emptyList()
        set(value) {
            field = value
            invalidate()
        }

    override fun recolour() {
        if (shapes.any(Shape::usesTable)) invalidate()
    }

    override fun onDraw(canvas: Canvas) {
        for (i in shapes.indices) {
            val shape = shapes[i]
            if (shape.kind != 1) {
                val fg = shape.fillGradient
                if (fg != null) {
                    val paint = screen.fill
                    val shader = fg.shader(screen.colours)
                    if (shader != null) {
                        paint.color = 0xFF000000.toInt()
                        paint.shader = shader
                        shape.draw(canvas, paint)
                        paint.shader = null
                    } else {
                        val fallback = fg.fallback(screen.colours)
                        if (fallback ushr 24 != 0) {
                            paint.color = fallback
                            shape.draw(canvas, paint)
                        }
                    }
                } else {
                    val fill = screen.colours.of(shape.fill)
                    if (fill ushr 24 != 0) {
                        screen.fill.color = fill
                        shape.draw(canvas, screen.fill)
                    }
                }
            }
            if (shape.width > 0) {
                val lg = shape.lineGradient
                val line = if (lg == null) screen.colours.of(shape.line) else 0
                if (lg != null || line ushr 24 != 0) {
                    val paint = screen.line
                    val shader = lg?.shader(screen.colours)
                    var drawStroke = true
                    if (lg != null) {
                        if (shader != null) {
                            paint.color = 0xFF000000.toInt()
                            paint.shader = shader
                        } else {
                            val fallback = lg.fallback(screen.colours)
                            if (fallback ushr 24 != 0) paint.color = fallback else drawStroke = false
                        }
                    } else {
                        paint.color = line
                    }
                    if (drawStroke) {
                        paint.strokeWidth = shape.width
                        paint.strokeCap = if (shape.round) Paint.Cap.ROUND else Paint.Cap.BUTT
                        paint.strokeJoin = if (shape.round) Paint.Join.ROUND else Paint.Join.MITER
                        paint.pathEffect = shape.dash
                        if (shape.kind == 1 && shape.dash != null) {
                            val n = shape.numbers
                            dashLine.rewind()
                            dashLine.moveTo(n[0], n[1])
                            dashLine.lineTo(n[2], n[3])
                            canvas.drawPath(dashLine, paint)
                        } else {
                            shape.draw(canvas, paint)
                        }
                        paint.pathEffect = null
                    }
                    paint.shader = null
                }
            }
        }
    }

    private fun Shape.draw(canvas: Canvas, paint: Paint) {
        val n = numbers
        when (kind) {
            1 -> canvas.drawLine(n[0], n[1], n[2], n[3], paint)
            2 -> canvas.drawRoundRect(n[0], n[1], n[0] + n[2], n[1] + n[3], n[4], n[4], paint)
            3 -> canvas.drawCircle(n[0], n[1], n[2], paint)
            else -> canvas.drawPath(path!!, paint)
        }
    }

    override fun reset() {
        super.reset()
        shapes = emptyList()
    }
}
