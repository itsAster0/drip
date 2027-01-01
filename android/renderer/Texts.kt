package drip.renderer

import android.content.Context
import android.graphics.Paint
import android.graphics.Typeface
import android.icu.text.BreakIterator
import android.os.Build
import android.text.Layout
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.StaticLayout
import android.text.TextDirectionHeuristics
import android.text.TextPaint
import android.text.TextUtils
import android.text.style.AlignmentSpan
import android.text.style.LineHeightSpan
import android.text.style.MetricAffectingSpan
import android.view.View
import kotlin.math.ceil
import kotlin.math.max

/** A text that is laid out. It is measured on the engine's thread and drawn on the main one, without a second layout. */
internal class Lines(
    val paragraph: Paragraph,
    val layout: StaticLayout,
    private val given: Int,
    private val side: Int,
    shrunk: Boolean,
) {
    val width: Int

    /** What it says. The text of [layout] can have a letter more. */
    val words = paragraph.pieces.joinToString("") { it.text }
    val hasPictures = paragraph.pieces.any { it.picture != null }
    /** Where each link is in [layout]: its number, and from where to where. */
    val links: List<Link> = buildList {
        var start = 0
        for (piece in paragraph.pieces) {
            val end = start + if (piece.picture != null) 1 else piece.text.length
            val last = lastOrNull()
            if (piece.link != 0 && end > start) {
                if (last?.number == piece.link && last.end == start) set(size - 1, Link(piece.link, last.start, end)) else add(Link(piece.link, start, end))
            }
            start = end
        }
    }

    class Link(val number: Int, val start: Int, val end: Int)

    val height get() = layout.height
    val baseline get() = layout.getLineBaseline(0)
    val lineCount get() = layout.lineCount

    /** The colour of all of it. A text of several pieces has a span with its own colour on each. */
    val ink = (paragraph.pieces.singleOrNull()?.takeIf { it.picture == null }?.style ?: paragraph.style).colour

    /** No line was broken or cut off for lack of space, so more space changes nothing. */
    private val whole: Boolean

    init {
        var widest = 0f
        for (line in 0 until layout.lineCount) widest = max(widest, layout.getLineMax(line))
        width = ceil(widest).toInt()
        val last = layout.lineCount - 1
        // With more space, smaller letters could be larger again.
        whole = !shrunk && layout.getEllipsisCount(last) == 0 &&
            layout.lineCount == layout.text.count { it == '\n' } + 1
    }

    /** Whether a layout for [space] would break the same lines. */
    fun fit(space: Int) = space == given || (space >= width && (space < given || whole))

    /** Every line leans to the same side, so one step moves all of them when the space isn't what it was. */
    fun shift(space: Int): Float = (space - given) * lean

    /** Which part of the free space is on the left. */
    val lean get() = side / 2f

    companion object {
        const val LEFT = 0
        const val CENTRE = 1
        const val RIGHT = 2
    }
}

/** Makes and keeps layouts. Only the engine's thread uses it, except for [mirrored]. */
internal class Texts(private val context: Context, private val colours: Colours) {
    /** Whether the phone's language is written from right to left. The main thread sets it. */
    @Volatile
    var mirrored = context.resources.configuration.layoutDirection == View.LAYOUT_DIRECTION_RTL

    /** How much larger the user wants letters. The main thread sets it. */
    @Volatile
    var larger = context.resources.configuration.fontScale

    /** Extra weight asked for in the phone's settings (Android 12+). The main thread sets it. */
    @Volatile
    var bolder = if (Build.VERSION.SDK_INT >= 31) context.resources.configuration.fontWeightAdjustment else 0

    private var madeMirrored = false
    private var madeBolder = bolder

    /** Making it takes milliseconds, and only larger letters need it. */
    private val breaks by lazy(LazyThreadSafetyMode.NONE) { BreakIterator.getLineInstance() }
    private val faces = HashMap<Triple<String, Int, Boolean>, Typeface>()

    // A screen is measured first and shown afterwards, so this has to hold the texts of a few screens.
    private val made = object : LinkedHashMap<Paragraph, ArrayList<Lines>>(64, 0.75f, true) {
        override fun removeEldestEntry(eldest: Map.Entry<Paragraph, ArrayList<Lines>>) = size > 1000
    }

    /** Whether the kept layouts are for right to left. When the phone has changed that or bold text, every one is out of date. */
    fun direction(): Boolean {
        if (madeMirrored != mirrored || madeBolder != bolder) {
            madeMirrored = mirrored
            madeBolder = bolder
            made.clear()
            faces.clear()
        }
        return madeMirrored
    }

    /** The layout of [paragraph] in [space] pixels, or without a limit when it is negative. */
    fun lines(paragraph: Paragraph, space: Int): Lines {
        val known = made.getOrPut(paragraph) { ArrayList(1) }
        for (i in known.indices) {
            if (if (space < 0) known[i].fit(FREE) else known[i].fit(space)) return known[i]
        }
        val lines = layOut(paragraph, space)
        // The engine may ask for a few widths before it decides.
        if (known.size == 3) known.removeAt(0)
        known += lines
        return lines
    }

    /**
     * Letters that the user made larger can be too large for a word in a narrow place. They shrink until the word fits, because half a word is
     * harder to read than a smaller one. They never get smaller than the app wrote them.
     */
    private fun layOut(paragraph: Paragraph, space: Int): Lines {
        val lines = layOut(paragraph, space, 1f)
        val larger = larger
        if (space <= 0 || larger <= 1f || lines.layout.lineCount < 2) return lines
        val text = lines.layout.text
        breaks.setText(text.toString())
        if ((0 until lines.layout.lineCount - 1).all { breaks.isBoundary(lines.layout.getLineEnd(it)) }) return lines
        val widest = widestWord(text, lines.layout.paint)
        // Widths don't shrink evenly, as letters are fitted to pixels.
        return layOut(paragraph, space, (space / widest * 0.98f).coerceIn(1 / larger, 1f))
    }

    /** Width of the widest unbroken word in [paragraph] at its natural size. */
    fun widestWord(paragraph: Paragraph): Int {
        val paint = TextPaint(Paint.ANTI_ALIAS_FLAG)
        val only = paragraph.pieces.singleOrNull()?.takeIf { it.picture == null }
        val style = only?.style ?: paragraph.style
        setUp(paint, style, face(style), 1f)
        val text = text(paragraph, Lines.LEFT, 1f)
        if (text.isEmpty()) return 0
        if (text.all { it.code < 128 && !it.isWhitespace() && it != '-' }) {
            return ceil(Layout.getDesiredWidth(text, paint)).toInt()
        }
        return ceil(widestWord(text, paint)).toInt()
    }

    private fun widestWord(text: CharSequence, paint: TextPaint): Float {
        if (text.isEmpty()) return 0f
        breaks.setText(text.toString())
        var widest = 0f
        var start = breaks.first()
        while (true) {
            val end = breaks.next()
            if (end == BreakIterator.DONE) break
            var letters = end
            while (letters > start && text[letters - 1].isWhitespace()) letters--
            if (letters > start) widest = max(widest, Layout.getDesiredWidth(text, start, letters, paint))
            start = end
        }
        return widest
    }

    private fun layOut(paragraph: Paragraph, space: Int, part: Float): Lines {
        val paint = TextPaint(Paint.ANTI_ALIAS_FLAG)
        val only = paragraph.pieces.singleOrNull()?.takeIf { it.picture == null }
        val style = only?.style ?: paragraph.style
        setUp(paint, style, face(style), part)

        val side = when {
            paragraph.align == 1 -> Lines.CENTRE
            (paragraph.align == 0) != madeMirrored -> Lines.LEFT
            else -> Lines.RIGHT
        }
        val text = text(paragraph, side, part)
        val width = if (space >= 0) space else ceil(Layout.getDesiredWidth(text, paint)).toInt() + 1
        val builder = StaticLayout.Builder.obtain(text, 0, text.length, paint, width)
            .setIncludePad(false)
            .setTextDirection(heuristic())
            .setBreakStrategy(Layout.BREAK_STRATEGY_SIMPLE)
            .setHyphenationFrequency(Layout.HYPHENATION_FREQUENCY_NONE)
            .setAlignment(if (side == Lines.CENTRE) Layout.Alignment.ALIGN_CENTER else lean(text, 0, text.length, side))
        if (paragraph.lines > 0) {
            builder.setMaxLines(paragraph.lines).setEllipsize(TextUtils.TruncateAt.END).setEllipsizedWidth(width)
        }
        // Without it, letters of a taller font such as Arabic run into the line above.
        if (Build.VERSION.SDK_INT >= 28) From28.tallFonts(builder)
        return Lines(paragraph, builder.build(), width, side, shrunk = part < 1f)
    }

    /** The plain text when one style says it all. Android draws that quicker than a text with spans. */
    private fun text(paragraph: Paragraph, side: Int, part: Float): CharSequence {
        val pieces = paragraph.pieces
        val hasPictures = pieces.any { it.picture != null }
        var plain = if (pieces.size == 1 && !hasPictures) {
            pieces[0].text
        } else {
            buildString {
                for (piece in pieces) {
                    if (piece.picture != null) append('\uFFFC') else append(piece.text)
                }
            }
        }
        val heights = if (pieces.isEmpty()) {
            paragraph.style.lineHeight > 0
        } else {
            pieces.any { it.picture == null && it.style.lineHeight > 0 }
        }
        // Android asks nobody for the height of a line without letters. This one can't be seen.
        if (heights && (plain.isEmpty() || plain.endsWith('\n'))) plain += "\u200B"
        val turns = side != Lines.CENTRE && plain.contains('\n')
        val only = pieces.singleOrNull()
        val simple = only == null || only.picture == null && only.link == 0 && only.style.behind == 0L
        if (pieces.size < 2 && simple && !heights && !turns && !hasPictures) return plain

        val text = SpannableStringBuilder(plain)
        if (pieces.size > 1 || !simple || hasPictures) {
            var start = 0
            for (piece in pieces) {
                val picture = piece.picture
                if (picture != null) {
                    val end = start + 1
                    text.setSpan(InlinePictureSpan(picture, part, colours), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                    start = end
                } else {
                    val end = start + piece.text.length
                    val span = PieceSpan(piece.style, face(piece.style), part, colours)
                    if (end > start) text.setSpan(span, start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                    start = end
                }
            }
        }
        if (heights) text.setSpan(LineHeights(paragraph, part), 0, text.length, Spanned.SPAN_INCLUSIVE_INCLUSIVE)
        if (turns) {
            var start = 0
            while (start < text.length) {
                val end = plain.indexOf('\n', start).let { if (it < 0) text.length else it + 1 }
                val lean = AlignmentSpan.Standard(lean(plain, start, end, side))
                text.setSpan(lean, start, end, Spanned.SPAN_PARAGRAPH)
                start = end
            }
        }
        return text
    }

    /** Android can only align to where a text starts or ends. This finds which of them is [side] for this text. */
    private fun lean(text: CharSequence, start: Int, end: Int, side: Int): Layout.Alignment {
        val fromRight = heuristic().isRtl(text, start, end - start)
        return if (fromRight == (side == Lines.RIGHT)) Layout.Alignment.ALIGN_NORMAL else Layout.Alignment.ALIGN_OPPOSITE
    }

    private fun heuristic() =
        if (madeMirrored) TextDirectionHeuristics.FIRSTSTRONG_RTL else TextDirectionHeuristics.FIRSTSTRONG_LTR

    fun face(style: Style): Typeface = faces.getOrPut(Triple(style.font, style.weight, style.slanted)) {
        val family = when {
            style.font.isEmpty() -> Typeface.DEFAULT
            else -> try {
                Typeface.createFromAsset(context.assets, "fonts/${style.font}.ttf")
            } catch (_: RuntimeException) {
                // Not a font of the app. The phone gives its own when it doesn't know the name either.
                Typeface.create(style.font, Typeface.NORMAL)
            }
        }
        if (Build.VERSION.SDK_INT >= 28) {
            // The user can ask for bolder text in the phone's settings.
            val weight = if (madeBolder in 1..1000) minOf(style.weight + madeBolder, 1000) else style.weight
            From28.face(family, weight, style.slanted)
        } else {
            val bold = if (style.weight >= 600) Typeface.BOLD else 0
            Typeface.create(family, bold or if (style.slanted) Typeface.ITALIC else 0)
        }
    }

    companion object {
        private const val FREE = Int.MAX_VALUE

        /** Everything of a style but its colour, which can change without a layout. [part] makes the letters smaller. */
        fun setUp(paint: TextPaint, style: Style, face: Typeface, part: Float = 1f) {
            paint.typeface = face
            paint.textSize = style.size * part
            paint.letterSpacing = style.spacing / style.size
            paint.isUnderlineText = style.bits and 1 != 0
            paint.isStrikeThruText = style.bits and 2 != 0
            paint.fontFeatureSettings = if (style.bits and 4 != 0) "tnum" else null
        }
    }
}

private class PieceSpan(
    private val style: Style, private val face: Typeface, private val part: Float, private val colours: Colours,
) : MetricAffectingSpan() {
    override fun updateMeasureState(paint: TextPaint) = Texts.setUp(paint, style, face, part)

    override fun updateDrawState(paint: TextPaint) {
        Texts.setUp(paint, style, face, part)
        paint.color = colours.of(style.colour)
        paint.bgColor = colours.of(style.behind)
    }
}

/** Gives each line the height that its pieces ask for, with the letters in the middle of it. */
private class LineHeights(private val paragraph: Paragraph, private val part: Float) : LineHeightSpan {
    override fun chooseHeight(
        text: CharSequence, start: Int, end: Int, spanStart: Int, lineTop: Int, metrics: Paint.FontMetricsInt,
    ) {
        val natural = metrics.descent - metrics.ascent
        var height = 0f
        var from = 0
        for (piece in paragraph.pieces) {
            val picture = piece.picture
            val to = from + if (picture != null) 1 else piece.text.length
            if (from < end && to > start) {
                if (picture != null) {
                    height = max(height, ceil(picture.height * part))
                } else {
                    height = max(height, wanted(piece.style, natural))
                }
            }
            from = to
        }
        if (height == 0f) height = wanted(paragraph.style, natural)
        val more = Math.round(height) - natural
        metrics.ascent -= Math.floorDiv(more, 2)
        metrics.descent = metrics.ascent + natural + more
        metrics.top = metrics.ascent
        metrics.bottom = metrics.descent
    }

    private fun wanted(style: Style, natural: Int) = if (style.lineHeight > 0) style.lineHeight * part else natural.toFloat()
}
