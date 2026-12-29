// fixed values: QR geometry and decoding
package plugin.camera

import java.nio.ByteBuffer
import java.nio.charset.Charset
import java.nio.charset.CodingErrorAction
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sqrt

/**
 * Pure-Kotlin QR code reader (ISO/IEC 18004 versions 1..40, EC levels L/M/Q/H,
 * Numeric / Alphanumeric / Byte (UTF-8, ISO-8859-1, and standard ECIs) / Kanji).
 * Operates directly on 8-bit grayscale luminance frames, never throws on arbitrary input,
 * and never returns a text unless all BCH and Reed-Solomon checks verify cleanly.
 *
 * The 8x8 local adaptive threshold ([binarizeLocal]) and finder-pattern scan/cross-check
 * ([findFinders], [crossCheckVertical], [crossCheckHorizontal], [crossCheckDiagonal])
 * are adapted from ZXing (`HybridBinarizer` and `FinderPatternFinder`),
 * Copyright 2007-2009 ZXing authors, licensed under the Apache License, Version 2.0
 * (see `NOTICE` in this plugin and at the repository root).
 */
internal class QrReader {
    private var bits = ByteArray(0)
    private var blockMins = IntArray(0)
    private var blockMaxs = IntArray(0)
    private var blockMeans = IntArray(0)
    private var blockThresh = IntArray(0)
    private val checkState = IntArray(5)

    /** Decodes the first valid QR code in a [width]x[height] 8-bit grayscale [luma] image, or null. */
    fun decode(luma: ByteArray, width: Int, height: Int): String? {
        if (width < 21 || height < 21 || luma.size < width * height) return null
        val size = width * height
        if (bits.size < size) bits = ByteArray(size)

        // Pass 1: Hybrid 8x8 local adaptive threshold (handles shadows, uneven light, normal scenes).
        binarizeLocal(luma, width, height)
        decodeBinary(luma, width, height, inverted = false)?.let { return it }

        // Pass 2: Inverted (white-on-black) on local binarization.
        decodeBinary(luma, width, height, inverted = true)?.let { return it }

        // Pass 3: Global Otsu / mid-range threshold (rescues blurred, tiny, or low-contrast codes).
        if (binarizeGlobal(luma, width, height)) {
            decodeBinary(luma, width, height, inverted = false)?.let { return it }
            decodeBinary(luma, width, height, inverted = true)?.let { return it }
        }
        return null
    }

    /** Adaptive local threshold on 8x8 blocks smoothed across a 5x5 block neighborhood. */
    private fun binarizeLocal(luma: ByteArray, width: Int, height: Int) {
        val bw = (width + 7) ushr 3
        val bh = (height + 7) ushr 3
        val bCount = bw * bh
        if (blockMeans.size < bCount) {
            blockMins = IntArray(bCount)
            blockMaxs = IntArray(bCount)
            blockMeans = IntArray(bCount)
            blockThresh = IntArray(bCount)
        }
        for (by in 0 until bh) {
            val y0 = by shl 3
            val y1 = min(y0 + 8, height)
            val bRow = by * bw
            for (bx in 0 until bw) {
                val x0 = bx shl 3
                val x1 = min(x0 + 8, width)
                var lo = 255
                var hi = 0
                var sum = 0
                var n = 0
                for (y in y0 until y1) {
                    val row = y * width
                    for (x in x0 until x1) {
                        val v = luma[row + x].toInt() and 0xFF
                        sum += v
                        if (v < lo) lo = v
                        if (v > hi) hi = v
                        n++
                    }
                }
                val idx = bRow + bx
                blockMins[idx] = lo
                blockMaxs[idx] = hi
                var avg = if (n > 0) sum / n else 128
                if (hi - lo <= 16) {
                    // Flat block: bias toward half of min so white quiet zones stay white,
                    // and consult already-computed neighbors so dark interiors stay black.
                    avg = lo ushr 1
                    if (by > 0 && bx > 0) {
                        val nb = (blockMeans[idx - bw] + 2 * blockMeans[idx - 1] + blockMeans[idx - bw - 1]) ushr 2
                        if (lo < nb) avg = nb
                    }
                }
                blockMeans[idx] = avg
            }
        }
        for (by in 0 until bh) {
            val y0 = max(0, by - 2)
            val y1 = min(bh - 1, by + 2)
            val bRow = by * bw
            for (bx in 0 until bw) {
                val x0 = max(0, bx - 2)
                val x1 = min(bw - 1, bx + 2)
                var sum = 0
                var count = 0
                for (yy in y0..y1) {
                    val r = yy * bw
                    for (xx in x0..x1) {
                        sum += blockMeans[r + xx]
                        count++
                    }
                }
                blockThresh[bRow + bx] = sum / count
            }
        }
        for (by in 0 until bh) {
            val y0 = by shl 3
            val y1 = min(y0 + 8, height)
            val bRow = by * bw
            for (bx in 0 until bw) {
                val x0 = bx shl 3
                val x1 = min(x0 + 8, width)
                val t = blockThresh[bRow + bx]
                for (y in y0 until y1) {
                    val row = y * width
                    for (x in x0 until x1) {
                        val v = luma[row + x].toInt() and 0xFF
                        bits[row + x] = if (v <= t) 1 else 0
                    }
                }
            }
        }
    }

    /** Fast Otsu threshold on a 64-bin histogram. Returns false if image is completely flat. */
    private fun binarizeGlobal(luma: ByteArray, width: Int, height: Int): Boolean {
        val hist = IntArray(64)
        val step = if (width * height > 200_000) 2 else 1
        var total = 0
        var y = 0
        while (y < height) {
            val row = y * width
            var x = 0
            while (x < width) {
                hist[(luma[row + x].toInt() and 0xFF) ushr 2]++
                total++
                x += step
            }
            y += step
        }
        if (total == 0) return false
        var sumAll = 0L
        for (i in 0 until 64) sumAll += i.toLong() * hist[i]
        var sumB = 0L
        var wB = 0
        var maxVar = -1.0
        var bestBin = 32
        for (i in 0 until 64) {
            wB += hist[i]
            if (wB == 0) continue
            val wF = total - wB
            if (wF == 0) break
            sumB += i.toLong() * hist[i]
            val mB = sumB.toDouble() / wB
            val mF = (sumAll - sumB).toDouble() / wF
            val diff = mB - mF
            val between = wB.toDouble() * wF * diff * diff
            if (between > maxVar) {
                maxVar = between
                bestBin = i
            }
        }
        if (maxVar <= 0.0) return false
        val t = (bestBin shl 2) + 2
        val n = width * height
        for (i in 0 until n) {
            bits[i] = if ((luma[i].toInt() and 0xFF) <= t) 1 else 0
        }
        return true
    }

    private class Finder(var x: Float, var y: Float, var mod: Float, var count: Int)

    private fun isBlack(x: Int, y: Int, width: Int, inverted: Boolean): Boolean {
        val b = bits[y * width + x].toInt()
        return if (inverted) b == 0 else b != 0
    }

    private fun decodeBinary(luma: ByteArray, width: Int, height: Int, inverted: Boolean): String? {
        // Fast scan first; if at least one finder was seen, retry every row to catch tiny/tilted corners.
        val skip = max(1, min(width, height) / 220)
        val finders = findFinders(width, height, inverted, skip)
        tryFinders(finders, luma, width, height, inverted)?.let { return it }
        if (skip > 1 && finders.size in 1..11) {
            val dense = findFinders(width, height, inverted, 1)
            tryFinders(dense, luma, width, height, inverted)?.let { return it }
        }
        return null
    }

    private fun findFinders(width: Int, height: Int, inverted: Boolean, rowSkip: Int): List<Finder> {
        val found = ArrayList<Finder>(16)
        val state = IntArray(5)
        var y = rowSkip - 1
        while (y < height) {
            state.fill(0)
            var current = 0
            val row = y * width
            for (x in 0 until width) {
                val black = if (inverted) bits[row + x].toInt() == 0 else bits[row + x].toInt() != 0
                if (black) {
                    if ((current and 1) == 1) current++
                    state[current]++
                } else {
                    if ((current and 1) == 0) {
                        if (current == 4) {
                            if (ratioOk(state)) {
                                handlePossibleFinder(state, y, x, width, height, inverted, found)
                                state.fill(0)
                                current = 0
                            } else {
                                state[0] = state[2]
                                state[1] = state[3]
                                state[2] = state[4]
                                state[3] = 1
                                state[4] = 0
                                current = 3
                            }
                        } else {
                            current++
                            state[current]++
                        }
                    } else {
                        state[current]++
                    }
                }
            }
            if (ratioOk(state)) {
                handlePossibleFinder(state, y, width, width, height, inverted, found)
            }
            y += rowSkip
        }
        return found
    }

    /** Checks 1:1:3:1:1 finder ratio with tolerance for mild blur and tilt. */
    private fun ratioOk(s: IntArray): Boolean {
        var total = 0
        for (i in 0 until 5) {
            val c = s[i]
            if (c == 0) return false
            total += c
        }
        if (total < 7) return false
        val mod = total / 7.0f
        val maxVar = mod * 0.62f
        return abs(mod - s[0]) < maxVar &&
            abs(mod - s[1]) < maxVar &&
            abs(3.0f * mod - s[2]) < 3.0f * maxVar &&
            abs(mod - s[3]) < maxVar &&
            abs(mod - s[4]) < maxVar
    }

    private fun centerFromEnd(s: IntArray, end: Int): Float = (end - s[4] - s[3]) - s[2] * 0.5f

    private fun handlePossibleFinder(
        s: IntArray,
        y: Int,
        xEnd: Int,
        width: Int,
        height: Int,
        inverted: Boolean,
        found: ArrayList<Finder>,
    ) {
        val total = s[0] + s[1] + s[2] + s[3] + s[4]
        var cx = centerFromEnd(s, xEnd)
        val cxInt = cx.toInt()
        if (cxInt !in 0 until width) return

        val cy = crossCheckVertical(y, cxInt, s[2], total, width, height, inverted)
        if (cy.isNaN()) return
        val cyInt = cy.toInt()
        if (cyInt !in 0 until height) return

        cx = crossCheckHorizontal(cxInt, cyInt, s[2], total, width, inverted)
        if (cx.isNaN()) return
        if (!crossCheckDiagonal(cyInt, cx.toInt(), width, height, inverted)) return

        val mod = total / 7.0f
        for (f in found) {
            val diff = max(abs(cy - f.y), abs(cx - f.x))
            if (diff <= max(mod, f.mod) * 1.4f && abs(mod - f.mod) <= max(1.5f, f.mod * 0.5f)) {
                val n = f.count + 1
                f.x = (f.count * f.x + cx) / n
                f.y = (f.count * f.y + cy) / n
                f.mod = (f.count * f.mod + mod) / n
                f.count = n
                return
            }
        }
        if (found.size < 64) {
            found.add(Finder(cx, cy, mod, 1))
        } else {
            // Keep scanning all rows so bottom-left finders on dense v40 codes are never missed:
            // replace the oldest single-hit candidate when the table is full.
            val victim = found.indexOfFirst { it.count <= 1 }
            if (victim >= 0) found[victim] = Finder(cx, cy, mod, 1)
        }
    }

    private fun crossCheckVertical(
        startY: Int,
        x: Int,
        maxCount: Int,
        origTotal: Int,
        width: Int,
        height: Int,
        inverted: Boolean,
    ): Float {
        val s = checkState
        s.fill(0)
        var y = startY
        while (y >= 0 && isBlack(x, y, width, inverted)) { s[2]++; y-- }
        if (y < 0) return Float.NaN
        while (y >= 0 && !isBlack(x, y, width, inverted) && s[1] <= maxCount) { s[1]++; y-- }
        if (y < 0 || s[1] > maxCount) return Float.NaN
        while (y >= 0 && isBlack(x, y, width, inverted) && s[0] <= maxCount) { s[0]++; y-- }
        if (s[0] > maxCount) return Float.NaN

        y = startY + 1
        while (y < height && isBlack(x, y, width, inverted)) { s[2]++; y++ }
        if (y == height) return Float.NaN
        while (y < height && !isBlack(x, y, width, inverted) && s[3] < maxCount) { s[3]++; y++ }
        if (y == height || s[3] >= maxCount) return Float.NaN
        while (y < height && isBlack(x, y, width, inverted) && s[4] < maxCount) { s[4]++; y++ }
        if (s[4] >= maxCount) return Float.NaN

        val total = s[0] + s[1] + s[2] + s[3] + s[4]
        if (5 * abs(total - origTotal) >= 3 * origTotal) return Float.NaN
        return if (ratioOk(s)) centerFromEnd(s, y) else Float.NaN
    }

    private fun crossCheckHorizontal(
        startX: Int,
        y: Int,
        maxCount: Int,
        origTotal: Int,
        width: Int,
        inverted: Boolean,
    ): Float {
        val s = checkState
        s.fill(0)
        var x = startX
        while (x >= 0 && isBlack(x, y, width, inverted)) { s[2]++; x-- }
        if (x < 0) return Float.NaN
        while (x >= 0 && !isBlack(x, y, width, inverted) && s[1] <= maxCount) { s[1]++; x-- }
        if (x < 0 || s[1] > maxCount) return Float.NaN
        while (x >= 0 && isBlack(x, y, width, inverted) && s[0] <= maxCount) { s[0]++; x-- }
        if (s[0] > maxCount) return Float.NaN

        x = startX + 1
        while (x < width && isBlack(x, y, width, inverted)) { s[2]++; x++ }
        if (x == width) return Float.NaN
        while (x < width && !isBlack(x, y, width, inverted) && s[3] < maxCount) { s[3]++; x++ }
        if (x == width || s[3] >= maxCount) return Float.NaN
        while (x < width && isBlack(x, y, width, inverted) && s[4] < maxCount) { s[4]++; x++ }
        if (s[4] >= maxCount) return Float.NaN

        val total = s[0] + s[1] + s[2] + s[3] + s[4]
        if (5 * abs(total - origTotal) >= 3 * origTotal) return Float.NaN
        return if (ratioOk(s)) centerFromEnd(s, x) else Float.NaN
    }

    private fun crossCheckDiagonal(
        centerY: Int,
        centerX: Int,
        width: Int,
        height: Int,
        inverted: Boolean,
    ): Boolean = crossCheckDiagDir(centerY, centerX, 1, 1, width, height, inverted) ||
        crossCheckDiagDir(centerY, centerX, 1, -1, width, height, inverted)

    private fun crossCheckDiagDir(
        centerY: Int,
        centerX: Int,
        dx: Int,
        dy: Int,
        width: Int,
        height: Int,
        inverted: Boolean,
    ): Boolean {
        val s = checkState
        s.fill(0)
        var i = 0
        while (true) {
            val x = centerX - i * dx
            val y = centerY - i * dy
            if (x !in 0 until width || y !in 0 until height || !isBlack(x, y, width, inverted)) break
            s[2]++; i++
        }
        if (s[2] == 0) return false
        while (true) {
            val x = centerX - i * dx
            val y = centerY - i * dy
            if (x !in 0 until width || y !in 0 until height || isBlack(x, y, width, inverted)) break
            s[1]++; i++
        }
        if (s[1] == 0) return false
        while (true) {
            val x = centerX - i * dx
            val y = centerY - i * dy
            if (x !in 0 until width || y !in 0 until height || !isBlack(x, y, width, inverted)) break
            s[0]++; i++
        }
        if (s[0] == 0) return false

        i = 1
        while (true) {
            val x = centerX + i * dx
            val y = centerY + i * dy
            if (x !in 0 until width || y !in 0 until height || !isBlack(x, y, width, inverted)) break
            s[2]++; i++
        }
        while (true) {
            val x = centerX + i * dx
            val y = centerY + i * dy
            if (x !in 0 until width || y !in 0 until height || isBlack(x, y, width, inverted)) break
            s[3]++; i++
        }
        if (s[3] == 0) return false
        while (true) {
            val x = centerX + i * dx
            val y = centerY + i * dy
            if (x !in 0 until width || y !in 0 until height || !isBlack(x, y, width, inverted)) break
            s[4]++; i++
        }
        if (s[4] == 0) return false

        var total = 0
        for (c in s) total += c
        if (total < 7 || s[2] < 2) return false
        val mod = total / 7.0f
        val maxVar = mod * 0.72f
        return abs(mod - s[0]) < maxVar &&
            abs(mod - s[1]) < maxVar &&
            abs(3.0f * mod - s[2]) < 3.0f * maxVar &&
            abs(mod - s[3]) < maxVar &&
            abs(mod - s[4]) < maxVar
    }

    private fun dist(a: Finder, b: Finder): Float {
        val dx = a.x - b.x
        val dy = a.y - b.y
        return sqrt(dx * dx + dy * dy)
    }

    private fun tryFinders(
        raw: List<Finder>,
        luma: ByteArray,
        width: Int,
        height: Int,
        inverted: Boolean,
    ): String? {
        if (raw.size < 3) return null
        val sorted = raw.sortedByDescending { it.count }.take(16)
        val n = sorted.size
        var tried = 0
        var singleHitTried = 0
        for (i in 0 until n - 2) {
            val a = sorted[i]
            for (j in i + 1 until n - 1) {
                val b = sorted[j]
                val dab = dist(a, b)
                if (dab < 8f) continue
                for (k in j + 1 until n) {
                    val c = sorted[k]
                    val minMod = min(a.mod, min(b.mod, c.mod))
                    val maxMod = max(a.mod, max(b.mod, c.mod))
                    if (maxMod > minMod * 2.4f) continue
                    val dbc = dist(b, c)
                    val dca = dist(c, a)
                    if (dbc < 8f || dca < 8f) continue
                    // Identify top-left (opposite longest side), then order TL, TR, BL clockwise.
                    var tl: Finder
                    var p1: Finder
                    var p2: Finder
                    when {
                        dab >= dbc && dab >= dca -> { tl = c; p1 = a; p2 = b }
                        dbc >= dab && dbc >= dca -> { tl = a; p1 = b; p2 = c }
                        else -> { tl = b; p1 = a; p2 = c }
                    }
                    val leg1 = dist(tl, p1)
                    val leg2 = dist(tl, p2)
                    if (leg1 < leg2 * 0.42f || leg2 < leg1 * 0.42f) continue
                    val cross = (p1.x - tl.x) * (p2.y - tl.y) - (p1.y - tl.y) * (p2.x - tl.x)
                    if (abs(cross) < leg1 * leg2 * 0.25f) continue
                    val tr = if (cross > 0f) p1 else p2
                    val bl = if (cross > 0f) p2 else p1

                    if (tl.count == 1 && tr.count == 1 && bl.count == 1 && ++singleHitTried > 6) continue
                    if (++tried > 24) return null
                    tryTrio(tl, tr, bl, luma, width, height, inverted)?.let { return it }
                }
            }
        }
        return null
    }

    private fun tryTrio(
        tl: Finder,
        tr: Finder,
        bl: Finder,
        luma: ByteArray,
        width: Int,
        height: Int,
        inverted: Boolean,
    ): String? {
        val avgMod = (tl.mod + tr.mod + bl.mod) / 3.0f
        if (avgMod < 0.8f) return null
        val dTop = dist(tl, tr)
        val dLeft = dist(tl, bl)
        val estDim = (((dTop + dLeft) / (2.0f * avgMod)).roundToInt() + 7).let { d ->
            val rem = d and 3
            when (rem) {
                0 -> d + 1
                2 -> d - 1
                3 -> d + 2
                else -> d
            }
        }.coerceIn(21, 177)

        // Probe estimated dimension and neighboring versions in case of perspective foreshortening.
        val allSingleHit = tl.count == 1 && tr.count == 1 && bl.count == 1
        val candidates = if (allSingleHit) {
            intArrayOf(estDim)
        } else {
            intArrayOf(estDim, estDim - 4, estDim + 4, estDim - 8, estDim + 8)
        }
        val seenDims = BooleanArray(180)
        for (candDim in candidates) {
            if (candDim !in 21..177 || (candDim - 17) % 4 != 0 || seenDims[candDim]) continue
            seenDims[candDim] = true
            tryDimension(tl, tr, bl, candDim, avgMod, luma, width, height, inverted)?.let { return it }
        }
        return null
    }

    private fun tryDimension(
        tl: Finder,
        tr: Finder,
        bl: Finder,
        dim: Int,
        avgMod: Float,
        luma: ByteArray,
        width: Int,
        height: Int,
        inverted: Boolean,
    ): String? {
        val version = (dim - 17) / 4
        val affineBrX = tr.x + bl.x - tl.x
        val affineBrY = tr.y + bl.y - tl.y

        if (version >= 2) {
            val scale = (dim - 10).toFloat() / (dim - 7).toFloat()
            val estX = tl.x + (affineBrX - tl.x) * scale
            val estY = tl.y + (affineBrY - tl.y) * scale
            val align = findAlignment(estX, estY, avgMod, width, height, inverted)
            if (align != null) {
                val tx = Perspective.quadToQuad(
                    3.5f, 3.5f, dim - 3.5f, 3.5f, dim - 6.5f, dim - 6.5f, 3.5f, dim - 3.5f,
                    tl.x, tl.y, tr.x, tr.y, align.first, align.second, bl.x, bl.y,
                )
                if (tx != null) {
                    decodeSampled(tx, dim, tl, tr, bl, avgMod, luma, width, height, inverted)?.let { return it }
                }
            }
        }
        // Fallback: affine 4th corner (also primary path for version 1, or occluded alignment pattern).
        val tx = Perspective.quadToQuad(
            3.5f, 3.5f, dim - 3.5f, 3.5f, dim - 3.5f, dim - 3.5f, 3.5f, dim - 3.5f,
            tl.x, tl.y, tr.x, tr.y, affineBrX, affineBrY, bl.x, bl.y,
        ) ?: return null
        return decodeSampled(tx, dim, tl, tr, bl, avgMod, luma, width, height, inverted)
    }

    private fun findAlignment(
        estX: Float,
        estY: Float,
        mod: Float,
        width: Int,
        height: Int,
        inverted: Boolean,
    ): Pair<Float, Float>? {
        for (mult in intArrayOf(4, 8, 13)) {
            val r = (mod * mult).toInt().coerceAtLeast(6)
            val left = max(0, estX.toInt() - r)
            val right = min(width - 1, estX.toInt() + r)
            val top = max(0, estY.toInt() - r)
            val bottom = min(height - 1, estY.toInt() + r)
            if (right - left < 3 || bottom - top < 3) continue

            val found = searchAlignmentBox(left, top, right, bottom, mod, width, height, inverted)
            if (found != null) return found
        }
        return null
    }

    private fun searchAlignmentBox(
        left: Int,
        top: Int,
        right: Int,
        bottom: Int,
        mod: Float,
        width: Int,
        height: Int,
        inverted: Boolean,
    ): Pair<Float, Float>? {
        val state = IntArray(3)
        val midY = (top + bottom) ushr 1
        val maxOff = (bottom - top) ushr 1
        for (step in 0..maxOff) {
            for (dir in intArrayOf(1, -1)) {
                if (step == 0 && dir == -1) continue
                val y = midY + step * dir
                if (y !in top..bottom) continue
                state.fill(0)
                var cur = 0
                var x = left
                while (x <= right && !isBlack(x, y, width, inverted)) x++
                while (x <= right) {
                    if (isBlack(x, y, width, inverted)) {
                        if (cur == 1) {
                            state[1]++
                        } else if (cur == 2) {
                            if (alignRatioOk(state, mod)) {
                                confirmAlign(state, y, x, mod, width, height, inverted)?.let { return it }
                            }
                            state[0] = state[2]
                            state[1] = 1
                            state[2] = 0
                            cur = 1
                        } else {
                            cur++
                            state[cur]++
                        }
                    } else {
                        if (cur == 1) cur++
                        state[cur]++
                    }
                    x++
                }
                if (alignRatioOk(state, mod)) {
                    confirmAlign(state, y, right + 1, mod, width, height, inverted)?.let { return it }
                }
            }
        }
        return null
    }

    private fun alignRatioOk(s: IntArray, mod: Float): Boolean {
        val maxVar = mod * 0.65f
        for (i in 0 until 3) {
            if (s[i] == 0 || abs(mod - s[i]) >= maxVar) return false
        }
        return true
    }

    private fun confirmAlign(
        s: IntArray,
        y: Int,
        xEnd: Int,
        mod: Float,
        width: Int,
        height: Int,
        inverted: Boolean,
    ): Pair<Float, Float>? {
        val cx = (xEnd - s[2]) - s[1] * 0.5f
        val cxInt = cx.toInt()
        if (cxInt !in 0 until width) return null
        val vs = IntArray(3)
        val maxCount = (s[1] * 2).coerceAtLeast(3)
        var yy = y
        while (yy >= 0 && isBlack(cxInt, yy, width, inverted) && vs[1] <= maxCount) { vs[1]++; yy-- }
        if (yy < 0 || vs[1] > maxCount) return null
        while (yy >= 0 && !isBlack(cxInt, yy, width, inverted) && vs[0] <= maxCount) { vs[0]++; yy-- }
        if (vs[0] == 0 || vs[0] > maxCount) return null
        yy = y + 1
        while (yy < height && isBlack(cxInt, yy, width, inverted) && vs[1] <= maxCount) { vs[1]++; yy++ }
        if (yy == height || vs[1] > maxCount) return null
        while (yy < height && !isBlack(cxInt, yy, width, inverted) && vs[2] <= maxCount) { vs[2]++; yy++ }
        if (vs[2] == 0 || vs[2] > maxCount) return null
        if (!alignRatioOk(vs, mod)) return null
        val cy = (yy - vs[2]) - vs[1] * 0.5f
        return cx to cy
    }

    private fun decodeSampled(
        tx: Perspective,
        dim: Int,
        tl: Finder,
        tr: Finder,
        bl: Finder,
        avgMod: Float,
        luma: ByteArray,
        width: Int,
        height: Int,
        inverted: Boolean,
        allowResample: Boolean = true,
    ): String? {
        // Fast 30-pixel format-info pre-check avoids sampling up to 31,329 pixels on noise trios.
        if (hasValidFormatSampled(tx, dim, width, height, inverted)) {
            val grid = sampleBinary(tx, dim, width, height, inverted)
            if (grid != null) {
                decodeGrid(grid, dim)?.let { return it }

                // For v7..40, check if BCH version info reveals the true dimension under perspective distortion.
                if (allowResample && dim >= 41) {
                    val trueVer = readVersionInfo(grid, dim)
                    if (trueVer in 7..40) {
                        val trueDim = 17 + 4 * trueVer
                        if (trueDim != dim) {
                            val scale = (trueDim - 10).toFloat() / (trueDim - 7).toFloat()
                            val affineBrX = tr.x + bl.x - tl.x
                            val affineBrY = tr.y + bl.y - tl.y
                            val align = findAlignment(
                                tl.x + (affineBrX - tl.x) * scale,
                                tl.y + (affineBrY - tl.y) * scale,
                                avgMod, width, height, inverted,
                            )
                            val tx2 = if (align != null) {
                                Perspective.quadToQuad(
                                    3.5f, 3.5f, trueDim - 3.5f, 3.5f, trueDim - 6.5f, trueDim - 6.5f, 3.5f, trueDim - 3.5f,
                                    tl.x, tl.y, tr.x, tr.y, align.first, align.second, bl.x, bl.y,
                                )
                            } else {
                                Perspective.quadToQuad(
                                    3.5f, 3.5f, trueDim - 3.5f, 3.5f, trueDim - 3.5f, trueDim - 3.5f, 3.5f, trueDim - 3.5f,
                                    tl.x, tl.y, tr.x, tr.y, affineBrX, affineBrY, bl.x, bl.y,
                                )
                            }
                            if (tx2 != null) {
                                decodeSampled(tx2, trueDim, tl, tr, bl, avgMod, luma, width, height, inverted, allowResample = false)
                                    ?.let { return it }
                            }
                        }
                    }
                }
            }
        }

        // Grayscale sub-pixel adaptive re-sampling rescues blurred and low-contrast codes;
        // gate with a 12-pixel timing check so noise trios reject immediately.
        if (!hasPlausibleTimingGray(tx, luma, width, height, inverted)) return null
        val grayGrid = sampleGrayscale(tx, dim, luma, width, height, inverted) ?: return null
        return decodeGrid(grayGrid, dim)
    }

    private fun sampleBitAt(tx: Perspective, mx: Int, my: Int, width: Int, height: Int, inverted: Boolean): Int {
        val fx = mx + 0.5f
        val fy = my + 0.5f
        val d = tx.c * fx + tx.f * fy + tx.i
        if (abs(d) < 1e-6f) return -1
        val ix = ((tx.a * fx + tx.d * fy + tx.g) / d).toInt()
        val iy = ((tx.b * fx + tx.e * fy + tx.h) / d).toInt()
        if (ix !in 0 until width || iy !in 0 until height) return -1
        return if (isBlack(ix, iy, width, inverted)) 1 else 0
    }

    private fun hasValidFormatSampled(tx: Perspective, dim: Int, width: Int, height: Int, inverted: Boolean): Boolean {
        // Check 12 timing-pattern modules near TL first (never covered by a center logo).
        var timingOk = 0
        for (i in 0 until 6) {
            val expect = if ((i and 1) == 0) 1 else 0
            val hBit = sampleBitAt(tx, 8 + i, 6, width, height, inverted)
            val vBit = sampleBitAt(tx, 6, 8 + i, width, height, inverted)
            if (hBit < 0 || vBit < 0) return false
            if (hBit == expect) timingOk++
            if (vBit == expect) timingOk++
        }
        if (timingOk < 9) return false

        var b1 = 0
        for (x in 0..5) {
            val bit = sampleBitAt(tx, x, 8, width, height, inverted)
            if (bit < 0) return false
            b1 = (b1 shl 1) or bit
        }
        for (pair in arrayOf(7 to 8, 8 to 8, 8 to 7)) {
            val bit = sampleBitAt(tx, pair.first, pair.second, width, height, inverted)
            if (bit < 0) return false
            b1 = (b1 shl 1) or bit
        }
        for (y in 5 downTo 0) {
            val bit = sampleBitAt(tx, 8, y, width, height, inverted)
            if (bit < 0) return false
            b1 = (b1 shl 1) or bit
        }
        var b2 = 0
        for (y in dim - 1 downTo dim - 7) {
            val bit = sampleBitAt(tx, 8, y, width, height, inverted)
            if (bit < 0) return false
            b2 = (b2 shl 1) or bit
        }
        for (x in dim - 8 until dim) {
            val bit = sampleBitAt(tx, x, 8, width, height, inverted)
            if (bit < 0) return false
            b2 = (b2 shl 1) or bit
        }
        return QrTables.decodeFormat(b1, b2) >= 0
    }

    private fun hasPlausibleTimingGray(
        tx: Perspective,
        luma: ByteArray,
        width: Int,
        height: Int,
        inverted: Boolean,
    ): Boolean {
        var sum = 0
        val vals = IntArray(12)
        for (i in 0 until 6) {
            val v1 = sampleLumaAt(tx, 8 + i, 6, luma, width, height)
            val v2 = sampleLumaAt(tx, 6, 8 + i, luma, width, height)
            if (v1 < 0 || v2 < 0) return false
            vals[i] = v1
            vals[6 + i] = v2
            sum += v1 + v2
        }
        val mean = sum / 12
        var matches = 0
        for (i in 0 until 6) {
            val expectDark = (i and 1) == 0
            val d1 = if (inverted) vals[i] > mean else vals[i] < mean
            val d2 = if (inverted) vals[6 + i] > mean else vals[6 + i] < mean
            if (d1 == expectDark) matches++
            if (d2 == expectDark) matches++
        }
        return matches >= 9
    }

    private fun sampleLumaAt(tx: Perspective, mx: Int, my: Int, luma: ByteArray, width: Int, height: Int): Int {
        val fx = mx + 0.5f
        val fy = my + 0.5f
        val d = tx.c * fx + tx.f * fy + tx.i
        if (abs(d) < 1e-6f) return -1
        val ix = ((tx.a * fx + tx.d * fy + tx.g) / d).toInt()
        val iy = ((tx.b * fx + tx.e * fy + tx.h) / d).toInt()
        if (ix !in 0 until width || iy !in 0 until height) return -1
        return luma[iy * width + ix].toInt() and 0xFF
    }

    private fun sampleBinary(tx: Perspective, dim: Int, width: Int, height: Int, inverted: Boolean): ByteArray? {
        val grid = ByteArray(dim * dim)
        for (my in 0 until dim) {
            val fy = my + 0.5f
            val row = my * dim
            for (mx in 0 until dim) {
                val fx = mx + 0.5f
                val d = tx.c * fx + tx.f * fy + tx.i
                if (abs(d) < 1e-6f) return null
                val ix = ((tx.a * fx + tx.d * fy + tx.g) / d).toInt()
                val iy = ((tx.b * fx + tx.e * fy + tx.h) / d).toInt()
                if (ix !in 0 until width || iy !in 0 until height) return null
                grid[row + mx] = if (isBlack(ix, iy, width, inverted)) 1 else 0
            }
        }
        return grid
    }

    /** Samples bilinear grayscale at each module center and thresholds locally against a 7x7 module window. */
    private fun sampleGrayscale(
        tx: Perspective,
        dim: Int,
        luma: ByteArray,
        width: Int,
        height: Int,
        inverted: Boolean,
    ): ByteArray? {
        val vals = IntArray(dim * dim)
        for (my in 0 until dim) {
            val fy = my + 0.5f
            val row = my * dim
            for (mx in 0 until dim) {
                val fx = mx + 0.5f
                val d = tx.c * fx + tx.f * fy + tx.i
                if (abs(d) < 1e-6f) return null
                val px = (tx.a * fx + tx.d * fy + tx.g) / d
                val py = (tx.b * fx + tx.e * fy + tx.h) / d
                val ix = px.toInt()
                val iy = py.toInt()
                if (ix !in 0 until width || iy !in 0 until height) return null
                val ix1 = min(ix + 1, width - 1)
                val iy1 = min(iy + 1, height - 1)
                val wx = px - ix
                val wy = py - iy
                val v00 = luma[iy * width + ix].toInt() and 0xFF
                val v10 = luma[iy * width + ix1].toInt() and 0xFF
                val v01 = luma[iy1 * width + ix].toInt() and 0xFF
                val v11 = luma[iy1 * width + ix1].toInt() and 0xFF
                val top = v00 + (v10 - v00) * wx
                val bot = v01 + (v11 - v01) * wx
                vals[row + mx] = (top + (bot - top) * wy).roundToInt()
            }
        }
        // Prefix sum on dim x dim for O(1) 9x9 local mean threshold.
        val stride = dim + 1
        val sat = IntArray(stride * stride)
        for (y in 0 until dim) {
            var rowSum = 0
            val src = y * dim
            val dst = (y + 1) * stride
            val prev = y * stride
            for (x in 0 until dim) {
                rowSum += vals[src + x]
                sat[dst + x + 1] = sat[prev + x + 1] + rowSum
            }
        }
        val grid = ByteArray(dim * dim)
        val r = 4
        for (y in 0 until dim) {
            val y0 = max(0, y - r)
            val y1 = min(dim, y + r + 1)
            val row = y * dim
            for (x in 0 until dim) {
                val x0 = max(0, x - r)
                val x1 = min(dim, x + r + 1)
                val sum = sat[y1 * stride + x1] - sat[y0 * stride + x1] - sat[y1 * stride + x0] + sat[y0 * stride + x0]
                val mean = sum / ((y1 - y0) * (x1 - x0))
                val dark = vals[row + x] <= mean
                grid[row + x] = if (if (inverted) !dark else dark) 1 else 0
            }
        }
        return grid
    }

    private fun readVersionInfo(grid: ByteArray, dim: Int): Int {
        // Copy 1: top-right (cols dim-11..dim-9, rows 0..5).
        var bits1 = 0
        for (y in 5 downTo 0) {
            for (x in dim - 9 downTo dim - 11) {
                bits1 = (bits1 shl 1) or (grid[y * dim + x].toInt() and 1)
            }
        }
        QrTables.decodeVersion(bits1).let { if (it in 7..40) return it }
        // Copy 2: bottom-left (rows dim-11..dim-9, cols 0..5).
        var bits2 = 0
        for (x in 5 downTo 0) {
            for (y in dim - 9 downTo dim - 11) {
                bits2 = (bits2 shl 1) or (grid[y * dim + x].toInt() and 1)
            }
        }
        return QrTables.decodeVersion(bits2)
    }

    /**
     * Decodes a dim x dim binary QR grid. Verifies format BCH, version BCH (for v>=7),
     * every Reed-Solomon block, and every bitstream segment. Also tries mirrored orientation.
     */
    internal fun decodeGrid(grid: ByteArray, dim: Int): String? {
        decodeOrientedGrid(grid, dim)?.let { return it }
        // Mirrored (e.g. front camera mirror or reflected label).
        val mirrored = ByteArray(dim * dim)
        for (y in 0 until dim) {
            for (x in 0 until dim) {
                mirrored[x * dim + y] = grid[y * dim + x]
            }
        }
        return decodeOrientedGrid(mirrored, dim)
    }

    private fun decodeOrientedGrid(grid: ByteArray, dim: Int): String? {
        val version = (dim - 17) / 4
        if (version !in 1..40 || 17 + 4 * version != dim) return null

        // For v7..40, version info must match if cleanly decodable.
        if (version >= 7) {
            val decodedVer = readVersionInfo(grid, dim)
            if (decodedVer != -1 && decodedVer != version) return null
        }

        // Read both 15-bit format information copies.
        var f1 = 0
        for (x in 0..5) f1 = (f1 shl 1) or (grid[8 * dim + x].toInt() and 1)
        f1 = (f1 shl 1) or (grid[8 * dim + 7].toInt() and 1)
        f1 = (f1 shl 1) or (grid[8 * dim + 8].toInt() and 1)
        f1 = (f1 shl 1) or (grid[7 * dim + 8].toInt() and 1)
        for (y in 5 downTo 0) f1 = (f1 shl 1) or (grid[y * dim + 8].toInt() and 1)

        var f2 = 0
        for (y in dim - 1 downTo dim - 7) f2 = (f2 shl 1) or (grid[y * dim + 8].toInt() and 1)
        for (x in dim - 8 until dim) f2 = (f2 shl 1) or (grid[8 * dim + x].toInt() and 1)

        val format = QrTables.decodeFormat(f1, f2)
        if (format < 0) return null
        val ecLevel = (format ushr 3) and 3
        val mask = format and 7

        // Extract raw codewords in zigzag order, unmasking data modules.
        val fnMask = QrTables.functionMask(version)
        val totalCw = QrTables.totalCodewords(version)
        val rawCw = IntArray(totalCw)
        var cwIdx = 0
        var curByte = 0
        var bitCount = 0
        var up = true
        var col = dim - 1
        while (col > 0) {
            if (col == 6) col-- // Skip vertical timing column.
            for (step in 0 until dim) {
                val y = if (up) dim - 1 - step else step
                for (dx in 0..1) {
                    val x = col - dx
                    val idx = y * dim + x
                    if (!fnMask[idx]) {
                        var bit = grid[idx].toInt() and 1
                        if (QrTables.isMasked(mask, x, y)) bit = bit xor 1
                        curByte = (curByte shl 1) or bit
                        if (++bitCount == 8) {
                            if (cwIdx < totalCw) rawCw[cwIdx++] = curByte
                            curByte = 0
                            bitCount = 0
                        }
                    }
                }
            }
            up = !up
            col -= 2
        }
        if (cwIdx != totalCw) return null

        // De-interleave into RS blocks and error-correct every single block.
        val ecPerBlock = QrTables.ecCodewordsPerBlock(version, ecLevel)
        val numBlocks = QrTables.blockCount(version, ecLevel)
        val g2 = totalCw % numBlocks
        val g1 = numBlocks - g2
        val shortTotal = totalCw / numBlocks
        val shortData = shortTotal - ecPerBlock
        val longData = shortData + 1
        if (shortData <= 0) return null

        val blocks = Array(numBlocks) { i -> IntArray(if (i < g1) shortTotal else shortTotal + 1) }
        var pos = 0
        for (j in 0 until shortData) {
            for (b in 0 until numBlocks) blocks[b][j] = rawCw[pos++]
        }
        for (b in g1 until numBlocks) blocks[b][shortData] = rawCw[pos++]
        for (j in 0 until ecPerBlock) {
            for (b in 0 until numBlocks) {
                val dLen = if (b < g1) shortData else longData
                blocks[b][dLen + j] = rawCw[pos++]
            }
        }
        if (pos != totalCw) return null

        val totalData = g1 * shortData + g2 * longData
        val data = ByteArray(totalData)
        val maxErrors = QrTables.maxCorrectableErrors(version, ecLevel)
        var outPos = 0
        for (b in 0 until numBlocks) {
            if (!QrReedSolomon.decode(blocks[b], ecPerBlock, maxErrors)) return null
            val dLen = if (b < g1) shortData else longData
            for (j in 0 until dLen) data[outPos++] = blocks[b][j].toByte()
        }

        return decodeBits(data, version)
    }

    /** Decodes ISO/IEC 18004 data segments from error-corrected bytes. */
    private fun decodeBits(data: ByteArray, version: Int): String? {
        val reader = BitReader(data)
        val out = StringBuilder()
        var eciCharset: Charset? = null
        val tier = when {
            version <= 9 -> 0
            version <= 26 -> 1
            else -> 2
        }
        while (reader.available() >= 4) {
            val mode = reader.read(4)
            when (mode) {
                0 -> break // Terminator
                1 -> { // Numeric
                    val bits = when (tier) { 0 -> 10; 1 -> 12; else -> 14 }
                    if (reader.available() < bits) return null
                    var count = reader.read(bits)
                    while (count >= 3) {
                        if (reader.available() < 10) return null
                        val v = reader.read(10)
                        if (v >= 1000) return null
                        out.append(('0'.code + v / 100).toChar())
                        out.append(('0'.code + (v / 10) % 10).toChar())
                        out.append(('0'.code + v % 10).toChar())
                        count -= 3
                    }
                    if (count == 2) {
                        if (reader.available() < 7) return null
                        val v = reader.read(7)
                        if (v >= 100) return null
                        out.append(('0'.code + v / 10).toChar())
                        out.append(('0'.code + v % 10).toChar())
                    } else if (count == 1) {
                        if (reader.available() < 4) return null
                        val v = reader.read(4)
                        if (v >= 10) return null
                        out.append(('0'.code + v).toChar())
                    }
                }
                2 -> { // Alphanumeric
                    val bits = when (tier) { 0 -> 9; 1 -> 11; else -> 13 }
                    if (reader.available() < bits) return null
                    var count = reader.read(bits)
                    while (count >= 2) {
                        if (reader.available() < 11) return null
                        val v = reader.read(11)
                        if (v >= 45 * 45) return null
                        out.append(QrTables.ALPHANUMERIC[v / 45])
                        out.append(QrTables.ALPHANUMERIC[v % 45])
                        count -= 2
                    }
                    if (count == 1) {
                        if (reader.available() < 6) return null
                        val v = reader.read(6)
                        if (v >= 45) return null
                        out.append(QrTables.ALPHANUMERIC[v])
                    }
                }
                4 -> { // Byte
                    val bits = if (tier == 0) 8 else 16
                    if (reader.available() < bits) return null
                    val count = reader.read(bits)
                    if (reader.available() < count * 8) return null
                    val raw = ByteArray(count)
                    for (i in 0 until count) raw[i] = reader.read(8).toByte()
                    val decoded = decodeBytes(raw, eciCharset) ?: return null
                    out.append(decoded)
                }
                8 -> { // Kanji (Shift_JIS)
                    val bits = when (tier) { 0 -> 8; 1 -> 10; else -> 12 }
                    if (reader.available() < bits) return null
                    val count = reader.read(bits)
                    if (reader.available() < count * 13) return null
                    val sjis = ByteArray(count * 2)
                    for (i in 0 until count) {
                        val v = reader.read(13)
                        val assembled = ((v / 0xC0) shl 8) or (v % 0xC0)
                        val code = if (assembled < 0x1F00) assembled + 0x8140 else assembled + 0xC140
                        sjis[i * 2] = (code ushr 8).toByte()
                        sjis[i * 2 + 1] = (code and 0xFF).toByte()
                    }
                    val cs = runCatching { Charset.forName("Shift_JIS") }.getOrNull() ?: return null
                    out.append(String(sjis, cs))
                }
                7 -> { // ECI
                    if (reader.available() < 8) return null
                    val first = reader.read(8)
                    val eci = when {
                        (first and 0x80) == 0 -> first and 0x7F
                        (first and 0xC0) == 0x80 -> {
                            if (reader.available() < 8) return null
                            ((first and 0x3F) shl 8) or reader.read(8)
                        }
                        (first and 0xE0) == 0xC0 -> {
                            if (reader.available() < 16) return null
                            ((first and 0x1F) shl 16) or reader.read(16)
                        }
                        else -> return null
                    }
                    eciCharset = charsetForEci(eci) ?: return null
                }
                3 -> return null // Structured Append carries only one fragment of a longer text.
                5, 9 -> { // FNC1 first / second position
                }
                else -> return null
            }
        }
        if (out.isEmpty()) return null
        return out.toString()
    }

    private fun decodeBytes(raw: ByteArray, eci: Charset?): String? {
        if (eci != null) {
            return try {
                eci.newDecoder()
                    .onMalformedInput(CodingErrorAction.REPORT)
                    .onUnmappableCharacter(CodingErrorAction.REPORT)
                    .decode(ByteBuffer.wrap(raw))
                    .toString()
            } catch (_: Exception) {
                null
            }
        }
        // Strict UTF-8 first, ISO-8859-1 fallback (standard QR byte-mode convention).
        return try {
            Charsets.UTF_8.newDecoder()
                .onMalformedInput(CodingErrorAction.REPORT)
                .onUnmappableCharacter(CodingErrorAction.REPORT)
                .decode(ByteBuffer.wrap(raw))
                .toString()
        } catch (_: Exception) {
            String(raw, Charsets.ISO_8859_1)
        }
    }

    private fun charsetForEci(eci: Int): Charset? {
        val name = when (eci) {
            3 -> return Charsets.ISO_8859_1
            4 -> "ISO-8859-2"
            5 -> "ISO-8859-3"
            6 -> "ISO-8859-4"
            7 -> "ISO-8859-5"
            8 -> "ISO-8859-6"
            9 -> "ISO-8859-7"
            10 -> "ISO-8859-8"
            11 -> "ISO-8859-9"
            12 -> "ISO-8859-10"
            13 -> "ISO-8859-11"
            15 -> "ISO-8859-13"
            16 -> "ISO-8859-14"
            17 -> "ISO-8859-15"
            18 -> "ISO-8859-16"
            20 -> "Shift_JIS"
            21 -> "windows-1250"
            22 -> "windows-1251"
            23 -> "windows-1252"
            24 -> "windows-1256"
            25 -> return Charsets.UTF_16BE
            26 -> return Charsets.UTF_8
            27, 170 -> return Charsets.US_ASCII
            28 -> "Big5"
            29 -> "GB18030"
            30 -> "EUC-KR"
            else -> return null
        }
        return runCatching { Charset.forName(name) }.getOrNull()
    }

    private class BitReader(private val bytes: ByteArray) {
        private var bitOffset = 0
        private val totalBits = bytes.size * 8

        fun available(): Int = totalBits - bitOffset

        fun read(n: Int): Int {
            var res = 0
            var left = n
            while (left > 0) {
                val byteIdx = bitOffset ushr 3
                val bitInByte = bitOffset and 7
                val take = min(left, 8 - bitInByte)
                val shift = 8 - bitInByte - take
                val mask = (1 shl take) - 1
                res = (res shl take) or ((bytes[byteIdx].toInt() ushr shift) and mask)
                bitOffset += take
                left -= take
            }
            return res
        }
    }

    /** 2D projective homography mapping module coordinates (mx, my) -> image coordinates (px, py). */
    private class Perspective(
        val a: Float, val b: Float, val c: Float,
        val d: Float, val e: Float, val f: Float,
        val g: Float, val h: Float, val i: Float,
    ) {
        companion object {
            fun squareToQuad(
                x0: Float, y0: Float, x1: Float, y1: Float,
                x2: Float, y2: Float, x3: Float, y3: Float,
            ): Perspective? {
                val dx3 = x0 - x1 + x2 - x3
                val dy3 = y0 - y1 + y2 - y3
                if (abs(dx3) < 1e-6f && abs(dy3) < 1e-6f) {
                    return Perspective(
                        x1 - x0, y1 - y0, 0f,
                        x2 - x1, y2 - y1, 0f,
                        x0, y0, 1f,
                    )
                }
                val dx1 = x1 - x2
                val dx2 = x3 - x2
                val dy1 = y1 - y2
                val dy2 = y3 - y2
                val denom = dx1 * dy2 - dx2 * dy1
                if (abs(denom) < 1e-6f) return null
                val c = (dx3 * dy2 - dx2 * dy3) / denom
                val f = (dx1 * dy3 - dx3 * dy1) / denom
                return Perspective(
                    x1 - x0 + c * x1, y1 - y0 + c * y1, c,
                    x3 - x0 + f * x3, y3 - y0 + f * y3, f,
                    x0, y0, 1f,
                )
            }

            fun quadToQuad(
                x0: Float, y0: Float, x1: Float, y1: Float,
                x2: Float, y2: Float, x3: Float, y3: Float,
                u0: Float, v0: Float, u1: Float, v1: Float,
                u2: Float, v2: Float, u3: Float, v3: Float,
            ): Perspective? {
                val qToS = squareToQuad(x0, y0, x1, y1, x2, y2, x3, y3)?.adjoint() ?: return null
                val sToQ = squareToQuad(u0, v0, u1, v1, u2, v2, u3, v3) ?: return null
                return sToQ.times(qToS)
            }
        }

        private fun adjoint() = Perspective(
            e * i - f * h, c * h - b * i, b * f - c * e,
            f * g - d * i, a * i - c * g, c * d - a * f,
            d * h - e * g, b * g - a * h, a * e - b * d,
        )

        private fun times(o: Perspective) = Perspective(
            a * o.a + d * o.b + g * o.c,
            b * o.a + e * o.b + h * o.c,
            c * o.a + f * o.b + i * o.c,
            a * o.d + d * o.e + g * o.f,
            b * o.d + e * o.e + h * o.f,
            c * o.d + f * o.e + i * o.f,
            a * o.g + d * o.h + g * o.i,
            b * o.g + e * o.h + h * o.i,
            c * o.g + f * o.h + i * o.i,
        )
    }
}
