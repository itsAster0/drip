package drip.renderer

/** Converts between Drip character counts (`text.len`) and Android UTF-16 places in one place. */
internal object TextPlaces {
    /** Turns a UTF-16 place in [text] into a count of Unicode characters, clamped to the text. */
    fun fromUtf16(text: CharSequence, utf16: Int): Int {
        val length = text.length
        val end = utf16.coerceIn(0, length)
        var at = 0
        var count = 0
        while (at < end) {
            val unit = text[at]
            if (Character.isHighSurrogate(unit) && at + 1 < length && Character.isLowSurrogate(text[at + 1])) {
                if (at + 1 >= end) break
                at += 2
            } else {
                at++
            }
            count++
        }
        return count
    }

    /** Turns a character place into a UTF-16 place in [text]. Places outside move to the start or end. */
    fun toUtf16(text: CharSequence, place: Int): Int {
        if (place <= 0) return 0
        val length = text.length
        var at = 0
        var count = 0
        while (at < length && count < place) {
            val unit = text[at]
            at += if (Character.isHighSurrogate(unit) && at + 1 < length && Character.isLowSurrogate(text[at + 1])) 2 else 1
            count++
        }
        return at
    }
}
