package drip.renderer

import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputConnectionWrapper
import android.view.inputmethod.TextAttribute

/**
 * What a keyboard writes into a field. It runs in another process and has the word that it's composing itself. With each letter it
 * writes the whole word again. So when the engine takes the word out of the field, the next letters can still come with it, and they
 * lose it here.
 *
 * Android would tell the keyboard at once that the word is gone. That can cross with a letter, and then some keyboards write the
 * next one in its place. So it hears nothing until its next letter is here, or until none has come for a while.
 */
internal class Composing(private val field: InputConnection, private val input: InputPart) : InputConnectionWrapper(field, false) {
    /** The word as the keyboard has it, which begins with what the engine has taken out of the field. */
    private var word = ""
    private var taken = 0

    private var holds = false
    private var gone = false
    private val rest = Runnable {
        letGo()
        // Some keyboards don't listen to the field, and would suggest words for the old one until they begin anew.
        if (gone) input.restart()
    }

    /** The engine changes the text in [change]. With [emptied] it only takes away what comes first. */
    fun around(emptied: Boolean, change: () -> Unit) {
        val before = composed()
        if (before == 0) return change()
        beginBatchEdit()
        change()
        val left = composed()
        gone = left == 0
        if (gone) taken = word.length else if (emptied) taken = minOf(word.length, taken + before - left)
        if (!gone && !emptied || holds) endBatchEdit()
        if (!gone && !emptied) return
        holds = true
        // Android draws nothing new by itself meanwhile.
        input.invalidate()
        input.removeCallbacks(rest)
        input.postDelayed(rest, WAITS)
    }

    /** The keyboard may hear of everything again. */
    fun letGo() {
        if (!holds) return
        holds = false
        input.removeCallbacks(rest)
        endBatchEdit()
    }

    /** How many letters in the field the keyboard is composing. */
    private fun composed(): Int = input.text.let { BaseInputConnection.getComposingSpanEnd(it) - BaseInputConnection.getComposingSpanStart(it) }

    /** Only what is new of the word. */
    private fun fresh(text: CharSequence): CharSequence {
        if (taken == 0) return text
        val old = word.substring(0, taken)
        if (text.startsWith(old)) return text.subSequence(taken, text.length)
        // It takes back a letter that isn't there any more. A single one is a new word.
        if (text.length > 1 && text.length == word.length - 1 && old.startsWith(text)) {
            taken = text.length
            return ""
        }
        taken = 0
        return text
    }

    private inline fun writes(text: CharSequence, stays: Boolean, write: (CharSequence) -> Boolean): Boolean {
        val good = write(fresh(text))
        word = if (stays) text.toString() else ""
        if (!stays) taken = 0
        letGo()
        return good
    }

    override fun setComposingText(text: CharSequence, cursor: Int) = writes(text, true) { super.setComposingText(it, cursor) }
    override fun setComposingText(text: CharSequence, cursor: Int, more: TextAttribute?) =
        writes(text, true) { From33.composes(field, it, cursor, more) }

    override fun commitText(text: CharSequence, cursor: Int) = writes(text, false) { super.commitText(it, cursor) }
    override fun commitText(text: CharSequence, cursor: Int, more: TextAttribute?) = writes(text, false) { From33.commits(field, it, cursor, more) }

    override fun finishComposingText() = writes("", false) { super.finishComposingText() }

    override fun setComposingRegion(start: Int, end: Int) = takesUp(super.setComposingRegion(start, end))
    override fun setComposingRegion(start: Int, end: Int, more: TextAttribute?) = takesUp(From33.takesUp(field, start, end, more))

    /** The keyboard goes on with a word that is in the field. */
    private fun takesUp(good: Boolean): Boolean {
        val text = input.text
        word = if (composed() > 0) text.substring(BaseInputConnection.getComposingSpanStart(text), BaseInputConnection.getComposingSpanEnd(text)) else ""
        taken = 0
        letGo()
        return good
    }

    private companion object {
        /** Longer than from one letter to the next, and shorter than the way from a button back to the keyboard, in ms. */
        const val WAITS = 200L
    }
}
