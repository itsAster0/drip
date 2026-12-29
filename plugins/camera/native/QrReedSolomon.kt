// fixed values: QR error correction
package plugin.camera

/**
 * Reed-Solomon decoder over GF(256) (primitive polynomial 0x11D, first consecutive root 0)
 * for QR codewords. Uses Berlekamp-Massey + Chien search + Forney error evaluator,
 * followed by a mandatory full-syndrome re-check so uncorrectable blocks never pass.
 */
internal object QrReedSolomon {
    private val exp = QrTables.EXP
    private val log = QrTables.LOG

    private fun mul(a: Int, b: Int): Int = if (a == 0 || b == 0) 0 else exp[log[a] + log[b]]

    private fun inv(a: Int): Int = exp[255 - log[a]]

    /**
     * Corrects [received] in place using [ecCount] error-correction codewords, allowing at most
     * [maxErrors] symbol corrections (ISO/IEC 18004 Table 9 limits smaller versions below ecCount/2).
     * Returns true iff all syndromes are zero after correction.
     */
    fun decode(received: IntArray, ecCount: Int, maxErrors: Int = ecCount / 2): Boolean {
        val n = received.size
        if (ecCount <= 0 || ecCount >= n || n > 255 || maxErrors <= 0) return false

        // 1. Compute syndromes S_j = R(alpha^j) for j = 0 .. ecCount-1.
        val syndromes = IntArray(ecCount)
        var hasError = false
        for (j in 0 until ecCount) {
            var eval = 0
            val root = exp[j]
            for (i in 0 until n) {
                eval = mul(eval, root) xor (received[i] and 0xFF)
            }
            syndromes[j] = eval
            if (eval != 0) hasError = true
        }
        if (!hasError) return true

        // 2. Berlekamp-Massey to find error locator polynomial C(x) = 1 + c_1*x + ... + c_L*x^L.
        val c = IntArray(ecCount + 1)
        val b = IntArray(ecCount + 1)
        val t = IntArray(ecCount + 1)
        c[0] = 1
        b[0] = 1
        var l = 0
        var m = 1
        var prevDelta = 1

        for (step in 0 until ecCount) {
            var delta = syndromes[step]
            for (i in 1..l) {
                delta = delta xor mul(c[i], syndromes[step - i])
            }
            if (delta == 0) {
                m++
            } else {
                System.arraycopy(c, 0, t, 0, c.size)
                val factor = mul(delta, inv(prevDelta))
                for (i in 0 until ecCount + 1 - m) {
                    if (b[i] != 0) c[i + m] = c[i + m] xor mul(factor, b[i])
                }
                if (2 * l <= step) {
                    l = step + 1 - l
                    System.arraycopy(t, 0, b, 0, b.size)
                    prevDelta = delta
                    m = 1
                } else {
                    m++
                }
            }
        }

        val limit = minOf(maxErrors, ecCount / 2)
        if (l == 0 || l > limit) return false

        // 3. Chien search for all roots x_k = X_k^{-1} of C(x) in GF(256)*.
        val invRoots = IntArray(l)
        val positions = IntArray(l)
        var found = 0
        for (i in 1 until 256) {
            var sum = c[0]
            var pow = i
            for (j in 1..l) {
                sum = sum xor mul(c[j], pow)
                pow = mul(pow, i)
            }
            if (sum == 0) {
                // Root is x = i = alpha^{log[i]}, so X = x^{-1} = alpha^{(255 - log[i]) % 255}.
                val xPos = (255 - log[i]) % 255
                val arrayIndex = n - 1 - xPos
                if (arrayIndex !in 0 until n) return false
                if (found >= l) return false
                invRoots[found] = i
                positions[found] = arrayIndex
                found++
            }
        }
        if (found != l) return false

        // 4. Error evaluator polynomial Omega(x) = C(x) * S(x) mod x^{ecCount}.
        val omega = IntArray(l)
        for (i in 0 until l) {
            var sum = 0
            for (j in 0..i) {
                sum = sum xor mul(c[j], syndromes[i - j])
            }
            omega[i] = sum
        }

        // 5. Forney's formula (FCR = 0): e_k = X_k * Omega(x_k) / C'(x_k), where x_k = X_k^{-1}.
        val magnitudes = IntArray(l)
        for (k in 0 until l) {
            val xInv = invRoots[k]
            var num = 0
            var pow = 1
            for (i in 0 until l) {
                num = num xor mul(omega[i], pow)
                pow = mul(pow, xInv)
            }
            // Formal derivative in GF(2^8): C'(x) = sum_{odd j} c_j * x^{j - 1}.
            var den = 0
            var pow2 = 1
            val xInvSq = mul(xInv, xInv)
            var j = 1
            while (j <= l) {
                den = den xor mul(c[j], pow2)
                pow2 = mul(pow2, xInvSq)
                j += 2
            }
            if (den == 0) return false
            val xVal = inv(xInv)
            magnitudes[k] = mul(xVal, mul(num, inv(den)))
        }

        // Apply corrections.
        for (k in 0 until l) {
            received[positions[k]] = (received[positions[k]] xor magnitudes[k]) and 0xFF
        }

        // 6. Strict post-correction verification: every syndrome must now be 0.
        for (j in 0 until ecCount) {
            var eval = 0
            val root = exp[j]
            for (i in 0 until n) {
                eval = mul(eval, root) xor (received[i] and 0xFF)
            }
            if (eval != 0) return false
        }
        return true
    }
}
