// fixed values: QR symbol tables
package plugin.camera

/**
 * ISO/IEC 18004 tables for QR versions 1 to 40, error-correction levels L/M/Q/H,
 * alignment pattern coordinates, format/version BCH codes, and GF(256) arithmetic.
 */
internal object QrTables {
    /** Format info EC bits: 0=M, 1=L, 2=H, 3=Q (ISO/IEC 18004 Table 9). */
    const val EC_M = 0
    const val EC_L = 1
    const val EC_H = 2
    const val EC_Q = 3

    const val ALPHANUMERIC = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ \$%*+-./:"

    /** GF(256) tables with primitive polynomial x^8 + x^4 + x^3 + x^2 + 1 (0x11D). */
    val EXP = IntArray(512)
    val LOG = IntArray(256)

    /** Format BCH(15,5) valid 15-bit words XORed with mask 0x5412, indexed by 5-bit data (0..31). */
    val FORMAT_WORDS = IntArray(32)

    /** Version BCH(18,6) valid 18-bit words for versions 7..40 (index 0 = version 7). */
    val VERSION_WORDS = IntArray(34)

    init {
        var x = 1
        for (i in 0 until 255) {
            EXP[i] = x
            LOG[x] = i
            x = x shl 1
            if (x >= 256) x = x xor 0x11D
        }
        for (i in 255 until 512) EXP[i] = EXP[i - 255]

        // Format info: 5 data bits, generator polynomial 0x537, XOR mask 0x5412.
        for (data in 0 until 32) {
            var rem = data shl 10
            for (bit in 14 downTo 10) {
                if (((rem ushr bit) and 1) != 0) rem = rem xor (0x537 shl (bit - 10))
            }
            FORMAT_WORDS[data] = ((data shl 10) or rem) xor 0x5412
        }

        // Version info (v7..40): 6 data bits, generator polynomial 0x1F25.
        for (v in 7..40) {
            var rem = v shl 12
            for (bit in 17 downTo 12) {
                if (((rem ushr bit) and 1) != 0) rem = rem xor (0x1F25 shl (bit - 12))
            }
            VERSION_WORDS[v - 7] = (v shl 12) or rem
        }
    }

    /** Alignment pattern centers for version 1..40 (ISO/IEC 18004 Annex E). */
    val ALIGNMENT: Array<IntArray> = arrayOf(
        intArrayOf(),
        intArrayOf(6, 18),
        intArrayOf(6, 22),
        intArrayOf(6, 26),
        intArrayOf(6, 30),
        intArrayOf(6, 34),
        intArrayOf(6, 22, 38),
        intArrayOf(6, 24, 42),
        intArrayOf(6, 26, 46),
        intArrayOf(6, 28, 50),
        intArrayOf(6, 30, 54),
        intArrayOf(6, 32, 58),
        intArrayOf(6, 34, 62),
        intArrayOf(6, 26, 46, 66),
        intArrayOf(6, 26, 48, 70),
        intArrayOf(6, 26, 50, 74),
        intArrayOf(6, 30, 54, 78),
        intArrayOf(6, 30, 56, 82),
        intArrayOf(6, 30, 58, 86),
        intArrayOf(6, 34, 62, 90),
        intArrayOf(6, 28, 50, 72, 94),
        intArrayOf(6, 26, 50, 74, 98),
        intArrayOf(6, 30, 54, 78, 102),
        intArrayOf(6, 28, 54, 80, 106),
        intArrayOf(6, 32, 58, 84, 110),
        intArrayOf(6, 30, 58, 86, 114),
        intArrayOf(6, 34, 62, 90, 118),
        intArrayOf(6, 26, 50, 74, 98, 122),
        intArrayOf(6, 30, 54, 78, 102, 126),
        intArrayOf(6, 26, 52, 78, 104, 130),
        intArrayOf(6, 30, 56, 82, 108, 134),
        intArrayOf(6, 34, 60, 86, 112, 138),
        intArrayOf(6, 30, 58, 86, 114, 142),
        intArrayOf(6, 34, 62, 90, 118, 146),
        intArrayOf(6, 30, 54, 78, 102, 126, 150),
        intArrayOf(6, 24, 50, 76, 102, 128, 154),
        intArrayOf(6, 28, 54, 80, 106, 132, 158),
        intArrayOf(6, 32, 58, 84, 110, 136, 162),
        intArrayOf(6, 26, 54, 82, 110, 138, 166),
        intArrayOf(6, 30, 58, 86, 114, 142, 170),
    )

    /**
     * Error-correction block counts per version (1..40) and EC level (ordered by format bits:
     * 0=M, 1=L, 2=H, 3=Q). Each entry is [ecPerBlock, totalBlocks] — from totalCodewords(v)
     * and these two numbers, ISO/IEC 18004 uniquely determines group1 and group2 sizes:
     *   g2 = totalCodewords % totalBlocks
     *   g1 = totalBlocks - g2
     *   shortTotal = totalCodewords / totalBlocks
     *   g1Data = shortTotal - ecPerBlock
     *   g2Data = shortTotal + 1 - ecPerBlock
     */
    private val EC_PER_BLOCK: Array<IntArray> = arrayOf(
        //       M   L   H   Q
        intArrayOf(10, 7, 17, 13),  // v1
        intArrayOf(16, 10, 28, 22), // v2
        intArrayOf(26, 15, 22, 18), // v3
        intArrayOf(18, 20, 16, 26), // v4
        intArrayOf(24, 26, 22, 18), // v5
        intArrayOf(16, 18, 28, 24), // v6
        intArrayOf(18, 20, 26, 18), // v7
        intArrayOf(22, 24, 26, 22), // v8
        intArrayOf(22, 30, 24, 20), // v9
        intArrayOf(26, 18, 28, 24), // v10
        intArrayOf(30, 20, 24, 28), // v11
        intArrayOf(22, 24, 28, 26), // v12
        intArrayOf(22, 26, 22, 24), // v13
        intArrayOf(24, 30, 24, 20), // v14
        intArrayOf(24, 22, 24, 30), // v15
        intArrayOf(28, 24, 30, 24), // v16
        intArrayOf(28, 28, 28, 28), // v17
        intArrayOf(26, 30, 28, 28), // v18
        intArrayOf(26, 28, 26, 26), // v19
        intArrayOf(26, 28, 28, 30), // v20
        intArrayOf(26, 28, 30, 28), // v21
        intArrayOf(28, 28, 24, 30), // v22
        intArrayOf(28, 30, 30, 30), // v23
        intArrayOf(28, 30, 30, 30), // v24
        intArrayOf(28, 26, 30, 30), // v25
        intArrayOf(28, 28, 30, 28), // v26
        intArrayOf(28, 30, 30, 30), // v27
        intArrayOf(28, 30, 30, 30), // v28
        intArrayOf(28, 30, 30, 30), // v29
        intArrayOf(28, 30, 30, 30), // v30
        intArrayOf(28, 30, 30, 30), // v31
        intArrayOf(28, 30, 30, 30), // v32
        intArrayOf(28, 30, 30, 30), // v33
        intArrayOf(28, 30, 30, 30), // v34
        intArrayOf(28, 30, 30, 30), // v35
        intArrayOf(28, 30, 30, 30), // v36
        intArrayOf(28, 30, 30, 30), // v37
        intArrayOf(28, 30, 30, 30), // v38
        intArrayOf(28, 30, 30, 30), // v39
        intArrayOf(28, 30, 30, 30), // v40
    )

    private val NUM_BLOCKS: Array<IntArray> = arrayOf(
        //       M   L   H   Q
        intArrayOf(1, 1, 1, 1),    // v1
        intArrayOf(1, 1, 1, 1),    // v2
        intArrayOf(1, 1, 2, 2),    // v3
        intArrayOf(2, 1, 4, 2),    // v4
        intArrayOf(2, 1, 4, 4),    // v5
        intArrayOf(4, 2, 4, 4),    // v6
        intArrayOf(4, 2, 5, 6),    // v7
        intArrayOf(4, 2, 6, 6),    // v8
        intArrayOf(5, 2, 8, 8),    // v9
        intArrayOf(5, 4, 8, 8),    // v10
        intArrayOf(5, 4, 11, 8),   // v11
        intArrayOf(8, 4, 11, 10),  // v12
        intArrayOf(9, 4, 16, 12),  // v13
        intArrayOf(9, 4, 16, 16),  // v14
        intArrayOf(10, 6, 18, 12), // v15
        intArrayOf(10, 6, 16, 17), // v16
        intArrayOf(11, 6, 19, 16), // v17
        intArrayOf(13, 6, 21, 18), // v18
        intArrayOf(14, 7, 25, 21), // v19
        intArrayOf(16, 8, 25, 20), // v20
        intArrayOf(17, 8, 25, 23), // v21
        intArrayOf(17, 9, 34, 23), // v22
        intArrayOf(18, 9, 30, 25), // v23
        intArrayOf(20, 10, 32, 27), // v24
        intArrayOf(21, 12, 35, 29), // v25
        intArrayOf(23, 12, 37, 34), // v26
        intArrayOf(25, 12, 40, 34), // v27
        intArrayOf(26, 13, 42, 35), // v28
        intArrayOf(28, 14, 45, 38), // v29
        intArrayOf(29, 15, 48, 40), // v30
        intArrayOf(31, 16, 51, 43), // v31
        intArrayOf(33, 17, 54, 45), // v32
        intArrayOf(35, 18, 57, 48), // v33
        intArrayOf(37, 19, 60, 51), // v34
        intArrayOf(38, 19, 63, 53), // v35
        intArrayOf(40, 20, 66, 56), // v36
        intArrayOf(43, 21, 70, 59), // v37
        intArrayOf(45, 22, 74, 62), // v38
        intArrayOf(47, 24, 77, 65), // v39
        intArrayOf(49, 25, 81, 68), // v40
    )

    /** Total raw data + EC codewords for QR version 1..40 (exact ISO/IEC 18004 formula). */
    fun totalCodewords(version: Int): Int {
        val dim = 17 + 4 * version
        var bits = dim * dim
        // 3 finder patterns + separators (3 * 64) + timing patterns (2 * (dim - 16))
        // + dark module (1) + format info (30) = 192 + 2*(dim - 16) + 31
        bits -= 3 * 64 + 2 * (dim - 16) + 31
        if (version >= 2) {
            val alignCount = ALIGNMENT[version - 1].size
            // Alignment patterns: alignCount^2 - 3 overlap with finders, each is 25 modules,
            // minus 2*(alignCount - 2)*5 where alignment patterns overlap timing patterns.
            bits -= (alignCount * alignCount - 3) * 25 - 2 * (alignCount - 2) * 5
        }
        if (version >= 7) bits -= 36 // two 6x3 version info areas
        return bits / 8
    }

    fun ecCodewordsPerBlock(version: Int, ecLevel: Int): Int = EC_PER_BLOCK[version - 1][ecLevel]

    fun blockCount(version: Int, ecLevel: Int): Int = NUM_BLOCKS[version - 1][ecLevel]

    /**
     * Maximum correctable errors per RS block (ISO/IEC 18004 Table 9).
     * The six smallest symbols reserve `p` check codewords for misdecode detection
     * (`ecPerBlock = 2 * r + p`): 1-L (p=3, r=2), 1-M (p=2, r=4), 1-Q (p=1, r=6),
     * 1-H (p=1, r=8), 2-L (p=2, r=4), and 3-L (p=1, r=7). All larger blocks have p=0.
     */
    fun maxCorrectableErrors(version: Int, ecLevel: Int): Int {
        val ec = ecCodewordsPerBlock(version, ecLevel)
        val p = when {
            version == 1 && ecLevel == EC_L -> 3
            version == 1 && ecLevel == EC_M -> 2
            version == 1 && ecLevel == EC_Q -> 1
            version == 1 && ecLevel == EC_H -> 1
            version == 2 && ecLevel == EC_L -> 2
            version == 3 && ecLevel == EC_L -> 1
            else -> 0
        }
        return (ec - p) / 2
    }

    /** Decodes 15-bit format info to 5-bit (ecLevel shl 3 | mask) if Hamming distance <= 3. */
    fun decodeFormat(bits1: Int, bits2: Int): Int {
        var bestDist = 4
        var bestData = -1
        for (data in 0 until 32) {
            val target = FORMAT_WORDS[data]
            val d1 = Integer.bitCount(bits1 xor target)
            if (d1 < bestDist) {
                bestDist = d1
                bestData = data
            }
            val d2 = Integer.bitCount(bits2 xor target)
            if (d2 < bestDist) {
                bestDist = d2
                bestData = data
            }
        }
        return bestData
    }

    /** Decodes 18-bit version info (v7..40) if Hamming distance <= 3, else -1. */
    fun decodeVersion(bits: Int): Int {
        var bestDist = 4
        var bestVersion = -1
        for (i in VERSION_WORDS.indices) {
            val dist = Integer.bitCount(bits xor VERSION_WORDS[i])
            if (dist < bestDist) {
                bestDist = dist
                bestVersion = i + 7
            }
        }
        return bestVersion
    }

    /** Whether module (x, y) is masked under mask 0..7 (ISO/IEC 18004 Table 10). */
    fun isMasked(mask: Int, x: Int, y: Int): Boolean = when (mask) {
        0 -> ((y + x) and 1) == 0
        1 -> (y and 1) == 0
        2 -> x % 3 == 0
        3 -> (y + x) % 3 == 0
        4 -> (((y ushr 1) + (x / 3)) and 1) == 0
        5 -> ((y * x) and 1) + ((y * x) % 3) == 0
        6 -> ((((y * x) and 1) + ((y * x) % 3)) and 1) == 0
        7 -> ((((y + x) and 1) + ((y * x) % 3)) and 1) == 0
        else -> false
    }

    /** Builds a boolean mask (dim * dim) marking all function (non-data) modules. */
    fun functionMask(version: Int): BooleanArray {
        val dim = 17 + 4 * version
        val fn = BooleanArray(dim * dim)
        fun fill(x0: Int, y0: Int, w: Int, h: Int) {
            for (y in y0 until y0 + h) {
                if (y !in 0 until dim) continue
                val row = y * dim
                for (x in x0 until x0 + w) {
                    if (x in 0 until dim) fn[row + x] = true
                }
            }
        }
        // Top-left finder + separator + format
        fill(0, 0, 9, 9)
        // Top-right finder + separator + format
        fill(dim - 8, 0, 8, 9)
        // Bottom-left finder + separator + format + dark module
        fill(0, dim - 8, 9, 8)
        // Timing patterns
        fill(6, 8, 1, dim - 16)
        fill(8, 6, dim - 16, 1)
        // Alignment patterns
        val centers = ALIGNMENT[version - 1]
        for (cy in centers) {
            for (cx in centers) {
                if ((cx == 6 && cy == 6) || (cx == 6 && cy == dim - 7) || (cx == dim - 7 && cy == 6)) continue
                fill(cx - 2, cy - 2, 5, 5)
            }
        }
        // Version information (v7..40)
        if (version >= 7) {
            fill(dim - 11, 0, 3, 6)
            fill(0, dim - 11, 6, 3)
        }
        return fn
    }
}
