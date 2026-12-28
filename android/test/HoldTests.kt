package drip.test

import android.os.SystemClock
import android.view.KeyEvent
import android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction
import drip.renderer.BoxPart
import drip.renderer.ScrollPart

/** The middle of what shows this text. */
internal fun World.middleOf(text: String): Pair<Int, Int> {
    until("\"$text\"") { showing(text)?.isShown == true }
    return main {
        val view = showing(text)!!
        val at = IntArray(2).also(view::getLocationOnScreen)
        at[0] + view.width / 2 to at[1] + view.height / 2
    }
}

/** Keeps a finger on this place for longer than Android waits before it is a long press. */
private fun World.rest(text: String) {
    val (x, y) = middleOf(text)
    down(x, y)
    SystemClock.sleep(900)
    up(x, y)
    settle()
}

/** What a long press does beside a tap. */
internal val holdTests: List<Pair<String, World.() -> Unit>> = listOf(
    "presses: a long press runs the hold and no tap" to {
        press("Both")
        shows("tapped both")
        rest("Both")
        shows("held both")
        SystemClock.sleep(300)
        // The finger went up after that, and that is no tap.
        shows("held both")
        rest("Inside")
        shows("held inside")
        rest("Around")
        shows("held around")
        // An inner part that takes only taps gets a slow tap, as Android has it.
        rest("Only taps")
        shows("tapped inside")
        // The part with only a hold leaves the tap to the one around it.
        press("Inside")
        shows("tapped around")
        press("Off")
        until("off") { showing("Both")!!.let { (it.parent as BoxPart).run { !isLongClickable && !isClickable } } }
        rest("Both")
        shows("tapped around")
    },

    "presses: a finger that scrolls holds nothing" to {
        val (x, y) = middleOf("Song 2")
        fun list() = renderer.view.parts().filterIsInstance<ScrollPart>().single()
        down(x, y)
        move(x, y, x, y - 200)
        SystemClock.sleep(900)
        up(x, y - 200)
        settle()
        check(main { list().scrollY } > 100) { "it scrolled" }
        shows("nothing")
        press("Song 5")
        shows("tapped Song 5")
        rest("Song 5")
        shows("held Song 5")
    },

    "presses: a screen reader and the keyboard reach a hold" to {
        val both = spoken().first { it.text == "Both" || it.contentDescription == "Both" }
        check(both.isLongClickable) { "$both" }
        check(AccessibilityAction.ACTION_LONG_CLICK in both.actionList) { "${both.actionList}" }
        check(both.performAction(AccessibilityAction.ACTION_LONG_CLICK.id)) { "it does" }
        shows("held both")
        main { check((showing("Inside")!!.parent as BoxPart).requestFocusFromTouch()) { "the Tab key stops there" } }
        key(KeyEvent.KEYCODE_ENTER)
        shows("held inside")
        main { check((showing("Both")!!.parent as BoxPart).requestFocusFromTouch()) { "and here" } }
        key(KeyEvent.KEYCODE_ENTER)
        shows("tapped both")
        key(KeyEvent.KEYCODE_MENU)
        shows("held both")
    },
)
