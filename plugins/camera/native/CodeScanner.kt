package plugin.camera

/**
 * Coordinates QR and 1D barcode decoding and enforces:
 * - Multi-code duplicate suppression: up to [maxRemembered] recently seen `(kind, text)` codes
 *   are remembered with their last-seen monotonic timestamp, so alternating codes in view
 *   (A, B, A, B) stay suppressed until each has been out of sight for [cooldownMs] (default 2 s).
 * - 1D multi-frame consensus: EAN-13, EAN-8, UPC-A, and Code 128 must agree across two separate
 *   frames within [confirm1dWindowMs] (default 1 s) before delivery.
 * - Thread safety: [reset] (called from the main thread) never blocks on frame decoding and
 *   invalidates any in-flight scan started before the reset.
 */
internal class CodeScanner(
    private val cooldownMs: Long = 2_000L,
    private val confirm1dWindowMs: Long = 1_000L,
    private val maxRemembered: Int = 32,
) {
    private val qr = QrReader()
    private val barcode = BarcodeReader()
    private val filterLock = Any()
    private val seenAt = LinkedHashMap<Code, Long>()
    private var pending1d: Code? = null
    private var pending1dMs = Long.MIN_VALUE
    private var resetEpoch = 0L

    /** Decodes a raw luminance frame without applying cooldown or 1D consensus (for unit tests). */
    fun decodeRaw(luma: ByteArray, width: Int, height: Int, kinds: Set<Kind>): Code? {
        if (kinds.isEmpty()) return null
        if (Kind.Qr in kinds) {
            qr.decode(luma, width, height)?.let { return Code(Kind.Qr, it) }
        }
        return barcode.decode(luma, width, height, kinds)
    }

    /**
     * Decodes a frame and applies 1D consensus + out-of-sight cooldown using monotonic time [nowMs].
     * Returns the code only when it should be delivered to the script.
     */
    fun scan(luma: ByteArray, width: Int, height: Int, kinds: Set<Kind>, nowMs: Long): Code? {
        val epoch = synchronized(filterLock) { resetEpoch }
        val found = decodeRaw(luma, width, height, kinds)
        return filterIfCurrent(found, nowMs, epoch)
    }

    /** Applies 1D 2-frame consensus and multi-code out-of-sight deduplication. */
    internal fun filter(found: Code?, nowMs: Long): Code? = synchronized(filterLock) {
        filterLocked(found, nowMs)
    }

    private fun filterIfCurrent(found: Code?, nowMs: Long, epoch: Long): Code? = synchronized(filterLock) {
        if (epoch != resetEpoch) return null
        filterLocked(found, nowMs)
    }

    private fun filterLocked(found: Code?, nowMs: Long): Code? {
        // Prune codes that have been out of sight for at least cooldownMs.
        val iter = seenAt.entries.iterator()
        while (iter.hasNext()) {
            if (nowMs - iter.next().value >= cooldownMs) iter.remove()
        }
        if (found == null) return null

        // Already remembered within cooldown: refresh last-seen time and suppress.
        if (seenAt.containsKey(found)) {
            seenAt.remove(found)
            seenAt[found] = nowMs
            return null
        }

        // Line barcodes have a weak check digit; require two separate frames within 1 second to agree.
        if (found.kind !is Kind.Qr) {
            val prev = pending1d
            if (prev == found && nowMs >= pending1dMs && (nowMs - pending1dMs) <= confirm1dWindowMs) {
                pending1d = null
                pending1dMs = Long.MIN_VALUE
            } else {
                pending1d = found
                pending1dMs = nowMs
                return null
            }
        }

        seenAt[found] = nowMs
        while (seenAt.size > maxRemembered) {
            val oldest = seenAt.keys.iterator().next()
            seenAt.remove(oldest)
        }
        return found
    }

    /** Clears suppression and 1D consensus state safely from any thread. */
    fun reset() {
        synchronized(filterLock) {
            resetEpoch++
            seenAt.clear()
            pending1d = null
            pending1dMs = Long.MIN_VALUE
        }
    }
}
