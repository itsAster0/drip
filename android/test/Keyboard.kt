package drip.test

import android.inputmethodservice.InputMethodService
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.inputmethod.EditorInfo

/**
 * A keyboard that composes, as those for Hindi, Japanese and Chinese and every one with suggestions. It keeps the word
 * itself, and forgets it only when Android says that the input begins anew, as Samsung's does. After `Listen` it's as
 * Google's, and also forgets a word that the field no longer has. After `Slow` all it hears and all it writes takes so many
 * ms, as on a phone that is busy. It runs in the process of the tests' own app, where Kotlin's library isn't.
 */
class Keyboard : InputMethodService() {
    private val word = StringBuilder()
    private val later = Handler(Looper.getMainLooper())
    private var listens = false
    private var slow = 0L

    override fun onStartInput(info: EditorInfo?, restarting: Boolean) {
        word.setLength(0)
        // A letter that it hasn't handed over yet is lost, as it is with Google's.
        later.removeCallbacksAndMessages(null)
    }

    override fun onUpdateSelection(oldFrom: Int, oldTo: Int, from: Int, to: Int, wordFrom: Int, wordTo: Int) {
        super.onUpdateSelection(oldFrom, oldTo, from, to, wordFrom, wordTo)
        if (listens && wordFrom < 0) if (slow == 0L) word.setLength(0) else later.postDelayed({ word.setLength(0) }, slow)
    }

    /** What a test says with `press`. */
    override fun onAppPrivateCommand(action: String?, data: Bundle?) {
        val to = currentInputConnection
        if (action == null || data == null || to == null) return
        val text = data.getString("text")
        when (action[0]) {
            // One more letter of the word.
            'l' -> to.setComposingText(word.append(text), 1)
            // Another word in place of the letters, as after a tap on a suggestion.
            'w' -> {
                word.setLength(0)
                to.commitText(text, 1)
            }
            'f' -> {
                word.setLength(0)
                to.finishComposingText()
            }
            // A finger that is faster than the app: 40 ms for each letter.
            't' -> if (text != null) for (i in 0 until text.length) {
                later.postDelayed({
                    val all = word.append(text[i]).toString()
                    val field = currentInputConnection
                    if (slow == 0L) field.setComposingText(all, 1) else later.postDelayed({ field.setComposingText(all, 1) }, slow)
                }, 40L * i)
            }
            'L' -> listens = true
            'D' -> listens = false
            'S' -> if (text != null) slow = text.toString().toLong()
            'd' -> to.deleteSurroundingText(1, 0)
        }
    }
}
