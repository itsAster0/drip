// fixed values: barcode patterns and decoding
package plugin.camera

import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/**
 * Pure-Kotlin 1D barcode reader for EAN-13, EAN-8, UPC-A, and Code 128.
 * Scans horizontal and vertical lines with local adaptive thresholding and requires
 * strict quiet zones, exact check digits, and 2-scanline consensus to prevent false reads.
 */
internal class BarcodeReader {
    /** Decodes a requested 1D barcode from [luma] ([width]x[height]), or null. */
    fun decode(luma: ByteArray, width: Int, height: Int, kinds: Set<Kind>): Code? {
        val want128 = Kind.Code128 in kinds
        val wantEan13 = Kind.Ean13 in kinds
        val wantUpcA = Kind.UpcA in kinds
        val wantEan8 = Kind.Ean8 in kinds
        if (!want128 && !wantEan13 && !wantUpcA && !wantEan8) return null
        if (width < 60 || height < 20 || luma.size < width * height) return null

        val votes = HashMap<Code, Int>(4)
        val line = IntArray(max(width, height))
        val runs = IntArray(max(width, height) + 2)

        fun vote(code: Code?): Code? {
            if (code == null) return null
            val n = (votes[code] ?: 0) + 1
            votes[code] = n
            return if (n >= 2) code else null
        }

        // Sample 15 horizontal scanlines across the frame (center-outward for speed).
        val hLines = 15
        val hStep = max(1, height / (hLines + 1))
        val hMid = height / 2
        for (i in 0 until hLines) {
            val offset = if ((i and 1) == 0) (i / 2) * hStep else -((i + 1) / 2) * hStep
            val y = hMid + offset
            if (y !in 0 until height) continue
            val row = y * width
            for (x in 0 until width) line[x] = luma[row + x].toInt() and 0xFF
            vote(scanLine(line, width, runs, want128, wantEan13, wantUpcA, wantEan8))?.let { return it }
        }

        // Sample 15 vertical scanlines for 90°/270° rotated barcodes.
        val vLines = 15
        val vStep = max(1, width / (vLines + 1))
        val vMid = width / 2
        for (i in 0 until vLines) {
            val offset = if ((i and 1) == 0) (i / 2) * vStep else -((i + 1) / 2) * vStep
            val x = vMid + offset
            if (x !in 0 until width) continue
            for (y in 0 until height) line[y] = luma[y * width + x].toInt() and 0xFF
            vote(scanLine(line, height, runs, want128, wantEan13, wantUpcA, wantEan8))?.let { return it }
        }
        return null
    }

    private fun scanLine(
        line: IntArray,
        len: Int,
        runs: IntArray,
        want128: Boolean,
        wantEan13: Boolean,
        wantUpcA: Boolean,
        wantEan8: Boolean,
    ): Code? {
        val runCount = toRuns(line, len, runs)
        if (runCount < 20) return null

        // Try forward, then reversed (handles 180° upside-down barcodes).
        tryRuns(runs, runCount, want128, wantEan13, wantUpcA, wantEan8)?.let { return it }
        reverseRuns(runs, runCount)
        return tryRuns(runs, runCount, want128, wantEan13, wantUpcA, wantEan8)
    }

    /**
     * Converts a 1D luminance profile to alternating [white0, black1, white2, ...] run lengths
     * using a local sliding-window threshold so uneven illumination doesn't break a scanline.
     */
    private fun toRuns(line: IntArray, len: Int, runs: IntArray): Int {
        val halfWin = (len / 14).coerceIn(12, 48)
        val prefix = IntArray(len + 1)
        for (i in 0 until len) prefix[i + 1] = prefix[i] + line[i]

        var count = 0
        var inBlack = false
        var run = 0
        for (i in 0 until len) {
            val lo = max(0, i - halfWin)
            val hi = min(len, i + halfWin + 1)
            val mean = (prefix[hi] - prefix[lo]) / (hi - lo)
            val black = line[i] < mean - 6
            if (black == inBlack) {
                run++
            } else {
                runs[count++] = run
                inBlack = black
                run = 1
            }
        }
        runs[count++] = run
        return count
    }

    private fun reverseRuns(runs: IntArray, count: Int) {
        var i = 0
        var j = count - 1
        while (i < j) {
            val tmp = runs[i]
            runs[i] = runs[j]
            runs[j] = tmp
            i++
            j--
        }
        // Keep index 0 = white quiet zone, index 1 = first black bar.
        // If count was even, original ended on black, so reversed starts on black: shift right by 1.
        if ((count and 1) == 0 && count + 1 < runs.size) {
            for (k in count downTo 1) runs[k] = runs[k - 1]
            runs[0] = 0
        }
    }

    private fun tryRuns(
        runs: IntArray,
        count: Int,
        want128: Boolean,
        wantEan13: Boolean,
        wantUpcA: Boolean,
        wantEan8: Boolean,
    ): Code? {
        if (wantEan13 || wantUpcA) {
            decodeEan13(runs, count, wantEan13, wantUpcA)?.let { return it }
        }
        if (wantEan8) {
            decodeEan8(runs, count)?.let { return it }
        }
        if (want128) {
            decodeCode128(runs, count)?.let { return it }
        }
        return null
    }

    private fun patternError(runs: IntArray, off: Int, pattern: IntArray, unit: Float): Float {
        var totalErr = 0f
        for (i in pattern.indices) {
            val err = abs(runs[off + i] - pattern[i] * unit) / unit
            if (err > 0.55f) return Float.POSITIVE_INFINITY
            totalErr += err
        }
        return totalErr / pattern.size
    }

    // ---- EAN-13 / UPC-A / EAN-8 ----

    private fun decodeEan13(runs: IntArray, count: Int, wantEan13: Boolean, wantUpcA: Boolean): Code? {
        // Need quiet + 3 start + 24 left + 5 center + 24 right + 3 end + quiet = 59 bars/spaces + 2 quiet = 61 runs.
        if (count < 61) return null
        var start = 1
        while (start + 59 < count) {
            val g0 = runs[start]
            val g1 = runs[start + 1]
            val g2 = runs[start + 2]
            val unit = (g0 + g1 + g2) / 3.0f
            if (unit >= 1.0f &&
                runs[start - 1] >= unit * 5.0f &&
                abs(g0 - unit) <= unit * 0.45f &&
                abs(g1 - unit) <= unit * 0.45f &&
                abs(g2 - unit) <= unit * 0.45f
            ) {
                parseEan13At(runs, start + 3, unit, wantEan13, wantUpcA)?.let { return it }
            }
            start += 2
        }
        return null
    }

    private fun parseEan13At(
        runs: IntArray,
        leftStart: Int,
        startUnit: Float,
        wantEan13: Boolean,
        wantUpcA: Boolean,
    ): Code? {
        val digits = IntArray(13)
        var parityBits = 0
        var pos = leftStart
        var totalLeft = 0
        for (i in 0 until 6) {
            val w = runs[pos] + runs[pos + 1] + runs[pos + 2] + runs[pos + 3]
            val u = w / 7.0f
            if (u < startUnit * 0.65f || u > startUnit * 1.55f) return null
            val match = matchEanDigit(runs, pos, u, allowG = true)
            if (match < 0) return null
            if (match >= 10) {
                digits[i + 1] = match - 10
                parityBits = (parityBits shl 1) or 1
            } else {
                digits[i + 1] = match
                parityBits = parityBits shl 1
            }
            totalLeft += w
            pos += 4
        }
        val firstDigit = EAN13_PARITY.indexOf(parityBits)
        if (firstDigit < 0) return null
        digits[0] = firstDigit

        // Center guard: 1:1:1:1:1
        val avgUnit = totalLeft / 42.0f
        for (k in 0 until 5) {
            if (abs(runs[pos + k] - avgUnit) > avgUnit * 0.55f) return null
        }
        pos += 5

        // 6 right digits (R parity = same widths as L, starting with black bar).
        for (i in 0 until 6) {
            val w = runs[pos] + runs[pos + 1] + runs[pos + 2] + runs[pos + 3]
            val u = w / 7.0f
            if (u < avgUnit * 0.65f || u > avgUnit * 1.55f) return null
            val match = matchEanDigit(runs, pos, u, allowG = false)
            if (match < 0) return null
            digits[7 + i] = match
            pos += 4
        }

        // End guard: 1:1:1 + trailing quiet zone >= 5 modules.
        for (k in 0 until 3) {
            if (abs(runs[pos + k] - avgUnit) > avgUnit * 0.55f) return null
        }
        if (runs[pos + 3] < avgUnit * 5.0f) return null

        // Verify Modulo-10 check digit.
        if (!eanCheckOk(digits)) return null

        val text = buildString(13) { for (d in digits) append('0' + d) }
        return if (digits[0] == 0 && wantUpcA) {
            Code(Kind.UpcA, text.substring(1))
        } else if (wantEan13) {
            Code(Kind.Ean13, text)
        } else {
            null
        }
    }

    private fun decodeEan8(runs: IntArray, count: Int): Code? {
        // quiet + 3 start + 16 left + 5 center + 16 right + 3 end + quiet = 45 runs.
        if (count < 45) return null
        var start = 1
        while (start + 43 < count) {
            val g0 = runs[start]
            val g1 = runs[start + 1]
            val g2 = runs[start + 2]
            val unit = (g0 + g1 + g2) / 3.0f
            if (unit >= 1.0f &&
                runs[start - 1] >= unit * 5.0f &&
                abs(g0 - unit) <= unit * 0.45f &&
                abs(g1 - unit) <= unit * 0.45f &&
                abs(g2 - unit) <= unit * 0.45f
            ) {
                parseEan8At(runs, start + 3, unit)?.let { return it }
            }
            start += 2
        }
        return null
    }

    private fun parseEan8At(runs: IntArray, leftStart: Int, startUnit: Float): Code? {
        val digits = IntArray(8)
        var pos = leftStart
        var totalLeft = 0
        for (i in 0 until 4) {
            val w = runs[pos] + runs[pos + 1] + runs[pos + 2] + runs[pos + 3]
            val u = w / 7.0f
            if (u < startUnit * 0.65f || u > startUnit * 1.55f) return null
            val match = matchEanDigit(runs, pos, u, allowG = false)
            if (match < 0) return null
            digits[i] = match
            totalLeft += w
            pos += 4
        }
        val avgUnit = totalLeft / 28.0f
        for (k in 0 until 5) {
            if (abs(runs[pos + k] - avgUnit) > avgUnit * 0.55f) return null
        }
        pos += 5
        for (i in 0 until 4) {
            val w = runs[pos] + runs[pos + 1] + runs[pos + 2] + runs[pos + 3]
            val u = w / 7.0f
            if (u < avgUnit * 0.65f || u > avgUnit * 1.55f) return null
            val match = matchEanDigit(runs, pos, u, allowG = false)
            if (match < 0) return null
            digits[4 + i] = match
            pos += 4
        }
        for (k in 0 until 3) {
            if (abs(runs[pos + k] - avgUnit) > avgUnit * 0.55f) return null
        }
        if (runs[pos + 3] < avgUnit * 5.0f) return null
        if (!eanCheckOk(digits)) return null
        val text = buildString(8) { for (d in digits) append('0' + d) }
        return Code(Kind.Ean8, text)
    }

    private fun matchEanDigit(runs: IntArray, off: Int, unit: Float, allowG: Boolean): Int {
        var bestErr = 0.28f
        var best = -1
        for (d in 0 until 10) {
            val e = patternError(runs, off, EAN_L[d], unit)
            if (e < bestErr) {
                bestErr = e
                best = d
            }
        }
        if (allowG) {
            for (d in 0 until 10) {
                val e = patternError(runs, off, EAN_G[d], unit)
                if (e < bestErr) {
                    bestErr = e
                    best = 10 + d
                }
            }
        }
        return best
    }

    private fun eanCheckOk(digits: IntArray): Boolean {
        var sum = 0
        val n = digits.size
        for (i in 0 until n - 1) {
            val weight = if (((n - 1 - i) and 1) == 1) 3 else 1
            sum += digits[i] * weight
        }
        return (10 - (sum % 10)) % 10 == digits[n - 1]
    }

    // ---- Code 128 ----

    private fun decodeCode128(runs: IntArray, count: Int): Code? {
        // Minimal valid Code 128: quiet + Start(6) + 1 data(6) + check(6) + Stop(7) + quiet = 27 runs.
        if (count < 27) return null
        var start = 1
        while (start + 25 < count) {
            val w = runs[start] + runs[start + 1] + runs[start + 2] + runs[start + 3] + runs[start + 4] + runs[start + 5]
            val unit = w / 11.0f
            if (unit >= 1.0f && runs[start - 1] >= unit * 6.0f) {
                var startCode = -1
                var bestErr = 0.25f
                for (code in 103..105) {
                    val e = patternError(runs, start, CODE128[code], unit)
                    if (e < bestErr) {
                        bestErr = e
                        startCode = code
                    }
                }
                if (startCode >= 103) {
                    parseCode128At(runs, count, start, startCode, unit)?.let { return it }
                }
            }
            start += 2
        }
        return null
    }

    private fun parseCode128At(
        runs: IntArray,
        count: Int,
        start: Int,
        startCode: Int,
        startUnit: Float,
    ): Code? {
        val symbols = IntArray(128)
        var symCount = 0
        var pos = start + 6
        var avgUnit = startUnit

        while (pos + 6 < count && symCount < 120) {
            // Check for Stop pattern (7 runs summing to 13 modules) + trailing quiet zone.
            if (pos + 7 < count) {
                val sw = runs[pos] + runs[pos + 1] + runs[pos + 2] + runs[pos + 3] + runs[pos + 4] + runs[pos + 5] + runs[pos + 6]
                val su = sw / 13.0f
                if (su in (avgUnit * 0.65f)..(avgUnit * 1.55f) &&
                    runs[pos + 7] >= su * 6.0f &&
                    patternError(runs, pos, CODE128_STOP, su) < 0.28f
                ) {
                    return finishCode128(startCode, symbols, symCount)
                }
            }
            val w = runs[pos] + runs[pos + 1] + runs[pos + 2] + runs[pos + 3] + runs[pos + 4] + runs[pos + 5]
            val u = w / 11.0f
            if (u < avgUnit * 0.65f || u > avgUnit * 1.55f) return null
            var bestCode = -1
            var bestErr = 0.28f
            for (c in 0..105) {
                val e = patternError(runs, pos, CODE128[c], u)
                if (e < bestErr) {
                    bestErr = e
                    bestCode = c
                }
            }
            if (bestCode < 0 || bestCode >= 103) return null
            symbols[symCount++] = bestCode
            avgUnit = avgUnit * 0.8f + u * 0.2f
            pos += 6
        }
        return null
    }

    private fun finishCode128(startCode: Int, symbols: IntArray, symCount: Int): Code? {
        // Need at least 1 data symbol + 1 check symbol.
        if (symCount < 2) return null
        val payloadCount = symCount - 1
        var checksum = startCode
        for (i in 0 until payloadCount) checksum += symbols[i] * (i + 1)
        if (checksum % 103 != symbols[payloadCount]) return null

        var set = when (startCode) {
            103 -> 0 // A
            104 -> 1 // B
            105 -> 2 // C
            else -> return null
        }
        var shift = false
        val out = StringBuilder(payloadCount)
        for (i in 0 until payloadCount) {
            val v = symbols[i]
            val active = if (shift) { shift = false; if (set == 0) 1 else 0 } else set
            when (active) {
                0 -> when {
                    v in 0..63 -> out.append((v + 32).toChar())
                    v in 64..95 -> out.append((v - 64).toChar())
                    v == 98 -> shift = true
                    v == 99 -> set = 2
                    v == 100 -> set = 1
                    v == 102 -> Unit // FNC1
                    // FNC2 (97: message append), FNC3 (96: reader init), FNC4 (101: extended ASCII)
                    else -> return null
                }
                1 -> when {
                    v in 0..95 -> out.append((v + 32).toChar())
                    v == 98 -> shift = true
                    v == 99 -> set = 2
                    v == 101 -> set = 0
                    v == 102 -> Unit // FNC1
                    // FNC2 (97: message append), FNC3 (96: reader init), FNC4 (100: extended ASCII)
                    else -> return null
                }
                2 -> when {
                    v in 0..99 -> {
                        out.append(('0'.code + v / 10).toChar())
                        out.append(('0'.code + v % 10).toChar())
                    }
                    v == 100 -> set = 1
                    v == 101 -> set = 0
                    v == 102 -> Unit // FNC1
                    else -> return null
                }
            }
        }
        if (out.isEmpty()) return null
        return Code(Kind.Code128, out.toString())
    }

    companion object {
        private val EAN_L: Array<IntArray> = arrayOf(
            intArrayOf(3, 2, 1, 1), intArrayOf(2, 2, 2, 1), intArrayOf(2, 1, 2, 2),
            intArrayOf(1, 4, 1, 1), intArrayOf(1, 1, 3, 2), intArrayOf(1, 2, 3, 1),
            intArrayOf(1, 1, 1, 4), intArrayOf(1, 3, 1, 2), intArrayOf(1, 2, 1, 3),
            intArrayOf(3, 1, 1, 2),
        )

        private val EAN_G: Array<IntArray> = Array(10) { d ->
            val l = EAN_L[d]
            intArrayOf(l[3], l[2], l[1], l[0])
        }

        /** 6-bit L(0)/G(1) parity mask for the first digit 0..9 of EAN-13. */
        private val EAN13_PARITY = intArrayOf(
            0b000000, 0b001011, 0b001101, 0b001110, 0b010011,
            0b011001, 0b011100, 0b010101, 0b010110, 0b011010,
        )

        private val CODE128_STOP = intArrayOf(2, 3, 3, 1, 1, 1, 2)

        /** ISO/IEC 15417 Code 128 patterns 0..105 (each 6 runs summing to 11 modules). */
        internal val CODE128: Array<IntArray> = arrayOf(
            intArrayOf(2, 1, 2, 2, 2, 2), intArrayOf(2, 2, 2, 1, 2, 2), intArrayOf(2, 2, 2, 2, 2, 1),
            intArrayOf(1, 2, 1, 2, 2, 3), intArrayOf(1, 2, 1, 3, 2, 2), intArrayOf(1, 3, 1, 2, 2, 2),
            intArrayOf(1, 2, 2, 2, 1, 3), intArrayOf(1, 2, 2, 3, 1, 2), intArrayOf(1, 3, 2, 2, 1, 2),
            intArrayOf(2, 2, 1, 2, 1, 3), intArrayOf(2, 2, 1, 3, 1, 2), intArrayOf(2, 3, 1, 2, 1, 2),
            intArrayOf(1, 1, 2, 2, 3, 2), intArrayOf(1, 2, 2, 1, 3, 2), intArrayOf(1, 2, 2, 2, 3, 1),
            intArrayOf(1, 1, 3, 2, 2, 2), intArrayOf(1, 2, 3, 1, 2, 2), intArrayOf(1, 2, 3, 2, 2, 1),
            intArrayOf(2, 2, 3, 2, 1, 1), intArrayOf(2, 2, 1, 1, 3, 2), intArrayOf(2, 2, 1, 2, 3, 1),
            intArrayOf(2, 1, 3, 2, 1, 2), intArrayOf(2, 2, 3, 1, 1, 2), intArrayOf(3, 1, 2, 1, 3, 1),
            intArrayOf(3, 1, 1, 2, 2, 2), intArrayOf(3, 2, 1, 1, 2, 2), intArrayOf(3, 2, 1, 2, 2, 1),
            intArrayOf(3, 1, 2, 2, 1, 2), intArrayOf(3, 2, 2, 1, 1, 2), intArrayOf(3, 2, 2, 2, 1, 1),
            intArrayOf(2, 1, 2, 1, 2, 3), intArrayOf(2, 1, 2, 3, 2, 1), intArrayOf(2, 3, 2, 1, 2, 1),
            intArrayOf(1, 1, 1, 3, 2, 3), intArrayOf(1, 3, 1, 1, 2, 3), intArrayOf(1, 3, 1, 3, 2, 1),
            intArrayOf(1, 1, 2, 3, 1, 3), intArrayOf(1, 3, 2, 1, 1, 3), intArrayOf(1, 3, 2, 3, 1, 1),
            intArrayOf(2, 1, 1, 3, 1, 3), intArrayOf(2, 3, 1, 1, 1, 3), intArrayOf(2, 3, 1, 3, 1, 1),
            intArrayOf(1, 1, 2, 1, 3, 3), intArrayOf(1, 1, 2, 3, 3, 1), intArrayOf(1, 3, 2, 1, 3, 1),
            intArrayOf(1, 1, 3, 1, 2, 3), intArrayOf(1, 1, 3, 3, 2, 1), intArrayOf(1, 3, 3, 1, 2, 1),
            intArrayOf(3, 1, 3, 1, 2, 1), intArrayOf(2, 1, 1, 3, 3, 1), intArrayOf(2, 3, 1, 1, 3, 1),
            intArrayOf(2, 1, 3, 1, 1, 3), intArrayOf(2, 1, 3, 3, 1, 1), intArrayOf(2, 1, 3, 1, 3, 1),
            intArrayOf(3, 1, 1, 1, 2, 3), intArrayOf(3, 1, 1, 3, 2, 1), intArrayOf(3, 3, 1, 1, 2, 1),
            intArrayOf(3, 1, 2, 1, 1, 3), intArrayOf(3, 1, 2, 3, 1, 1), intArrayOf(3, 3, 2, 1, 1, 1),
            intArrayOf(3, 1, 4, 1, 1, 1), intArrayOf(2, 2, 1, 4, 1, 1), intArrayOf(4, 3, 1, 1, 1, 1),
            intArrayOf(1, 1, 1, 2, 2, 4), intArrayOf(1, 1, 1, 4, 2, 2), intArrayOf(1, 2, 1, 1, 2, 4),
            intArrayOf(1, 2, 1, 4, 2, 1), intArrayOf(1, 4, 1, 1, 2, 2), intArrayOf(1, 4, 1, 2, 2, 1),
            intArrayOf(1, 1, 2, 2, 1, 4), intArrayOf(1, 1, 2, 4, 1, 2), intArrayOf(1, 2, 2, 1, 1, 4),
            intArrayOf(1, 2, 2, 4, 1, 1), intArrayOf(1, 4, 2, 1, 1, 2), intArrayOf(1, 4, 2, 2, 1, 1),
            intArrayOf(2, 4, 1, 2, 1, 1), intArrayOf(2, 2, 1, 1, 1, 4), intArrayOf(4, 1, 3, 1, 1, 1),
            intArrayOf(2, 4, 1, 1, 1, 2), intArrayOf(1, 3, 4, 1, 1, 1), intArrayOf(1, 1, 1, 2, 4, 2),
            intArrayOf(1, 2, 1, 1, 4, 2), intArrayOf(1, 2, 1, 2, 4, 1), intArrayOf(1, 1, 4, 2, 1, 2),
            intArrayOf(1, 2, 4, 1, 1, 2), intArrayOf(1, 2, 4, 2, 1, 1), intArrayOf(4, 1, 1, 2, 1, 2),
            intArrayOf(4, 2, 1, 1, 1, 2), intArrayOf(4, 2, 1, 2, 1, 1), intArrayOf(2, 1, 2, 1, 4, 1),
            intArrayOf(2, 1, 4, 1, 2, 1), intArrayOf(4, 1, 2, 1, 2, 1), intArrayOf(1, 1, 1, 1, 4, 3),
            intArrayOf(1, 1, 1, 3, 4, 1), intArrayOf(1, 3, 1, 1, 4, 1), intArrayOf(1, 1, 4, 1, 1, 3),
            intArrayOf(1, 1, 4, 3, 1, 1), intArrayOf(4, 1, 1, 1, 1, 3), intArrayOf(4, 1, 1, 3, 1, 1),
            intArrayOf(1, 1, 3, 1, 4, 1), intArrayOf(1, 1, 4, 1, 3, 1), intArrayOf(3, 1, 1, 1, 4, 1),
            intArrayOf(4, 1, 1, 1, 3, 1),
            intArrayOf(2, 1, 1, 4, 1, 2), // 103: Start A
            intArrayOf(2, 1, 1, 2, 1, 4), // 104: Start B
            intArrayOf(2, 1, 1, 2, 3, 2), // 105: Start C
        )
    }
}
