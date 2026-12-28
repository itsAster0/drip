package drip.renderer

import android.graphics.Canvas
import kotlin.math.abs

/** Where a number counts from and to, and how the phone's language writes it. */
internal class Count(
    val run: Int,
    val motion: Motion?,
    val from: Double,
    val to: Double,
    private val decimals: Int,
    /** 0 to 9. Some languages have digits of two chars. */
    val digits: String,
    private val point: String,
    private val group: String,
    private val lastGroup: Int,
    private val otherGroups: Int,
    private val leastBefore: Int,
    private val minus: String,
    private val before: String,
    private val after: String,
) {
    private var ten = 1L

    init {
        repeat(decimals) { ten *= 10 }
    }

    /** Smaller steps than this can't be seen. */
    val step get() = 1.0 / ten

    /** Writes [number] as `show` does, with the decimals of the last number. It makes no objects, because it runs in every frame. */
    fun write(number: Double, out: StringBuilder) {
        val all = Math.round(abs(number) * ten)
        var unit = ten
        var whole = 1
        while (all / unit >= 10) {
            unit *= 10
            whole++
        }
        out.append(before)
        if (number < 0 && all > 0) out.append(minus)
        val size = digits.length / 10
        for (right in whole - 1 downTo -decimals) {
            if (right == -1) out.append(point)
            val digit = (all / unit % 10).toInt() * size
            out.append(digits, digit, digit + size)
            unit /= 10
            val grouped = lastGroup > 0 && whole >= lastGroup + leastBefore && right >= lastGroup
            if (grouped && (right - lastGroup) % maxOf(otherGroups, 1) == 0) out.append(group)
        }
        out.append(after)
    }
}

internal fun Reader.count(motion: () -> Motion?): Count {
    val start = at
    val count = Count(
        i32(), motion(), f64(), f64(), u8(18, "the decimals of a count"), text(), text(), text(), u8(), u8(), u8(), text(), text(), text(),
    )
    if (count.digits.codePointCount(0, count.digits.length) != 10 || count.digits.length % 10 != 0) fail("a count needs ten digits", start)
    return count
}

/** A text whose number counts to a new one. At rest it is a text like any other, and on the way it only draws: no script and no layout runs. */
internal class CountingPart(screen: Screen) : TextPart(screen) {
    var count: Count? = null
        private set
    private var moving: MotionRun? = null
    private var way = 0.0
    private val written = StringBuilder()

    /** The number that is seen. */
    var number = 0.0
        private set
    val counts get() = moving?.done == false

    fun show(next: Count) {
        val old = count
        count = next
        invalidate()
        if (old?.run == next.run && next.motion != null) return
        val from = if (old == null) next.from else number
        // A spring goes on as fast as the number is seen to go.
        val speed = way * (moving?.vel?.get(0) ?: 0f)
        moving?.stop()
        moving = null
        number = next.to
        way = next.to - from
        if (next.motion == null || way == 0.0) return
        // A float can't hold a large number, so the run has only which part of the way is done.
        moving = MotionRun(
            screen.movers, next.motion, floatArrayOf(0f), floatArrayOf(1f), floatArrayOf((speed / way).toFloat()),
            floatArrayOf((next.step / 4 / abs(way)).toFloat()),
        ) { now, done ->
            number = if (done) next.to else from + way * now[0]
            invalidate()
        }.start()
    }

    override fun onDraw(canvas: Canvas) {
        val lines = lines ?: return
        if (!counts || width <= 0 || height <= 0) return super.onDraw(canvas)
        written.setLength(0)
        // `drawText` finds the direction in the first letter, and this one can't be seen.
        if (lines.layout.getParagraphDirection(0) < 0) written.append('\u200F')
        count!!.write(number, written)
        val paint = lines.layout.paint
        val wide = paint.measureText(written, 0, written.length)
        val x = (width - wide) * lines.lean
        // Only a place that is too narrow for the number makes it smaller.
        if (wide > width) canvas.scale(width / wide, width / wide, width * lines.lean, lines.baseline.toFloat())
        val behind = lines.paragraph.pieces.firstOrNull()?.style?.behind ?: 0L
        if (behind != 0L) {
            paint.color = screen.colours.of(behind)
            canvas.drawRect(x, 0f, x + wide, lines.layout.getLineBottom(0).toFloat(), paint)
        }
        paint.color = screen.colours.of(lines.ink)
        canvas.drawText(written, 0, written.length, x, lines.baseline.toFloat(), paint)
    }

    /** `written` for tests: what is seen, on the way too. */
    fun seen(): String = if (counts) written.toString().removePrefix("\u200F") else lines?.words.orEmpty()

    override fun reset() {
        super.reset()
        moving?.stop()
        moving = null
        count = null
    }
}
