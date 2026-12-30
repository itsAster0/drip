package drip.test

import android.os.SystemClock
import android.view.ViewConfiguration
import drip.renderer.BoxPart

private fun World.boxNamed(label: String): BoxPart = main {
    renderer.view.parts().filterIsInstance<BoxPart>().last {
        it.parts().any { child -> (child as? drip.renderer.TextPart)?.lines?.words?.toString() == label }
    }
}

private fun World.centerOf(box: BoxPart): Pair<Int, Int> = main {
    val place = IntArray(2).also(box::getLocationOnScreen)
    place[0] + box.width / 2 to place[1] + box.height / 2
}

internal val tapTwiceTests: List<Pair<String, World.() -> Unit>> = listOf(
    "double_taps: plain tap has no delay while tap_twice waits, cancels on double tap and offers a screen reader action" to {
        val timeout = ViewConfiguration.getDoubleTapTimeout().toLong()

        // 1. A part without tap_twice fires its single tap at once, without waiting for the double-tap timeout.
        val plain = boxNamed("PlainTap")
        val (plainX, plainY) = centerOf(plain)
        down(plainX, plainY)
        SystemClock.sleep(20)
        val releasedAt = SystemClock.uptimeMillis()
        up(plainX, plainY)
        until("plain tap fired") { "p=1 s=0 d=0 o=0" in renderer.view.words() }
        val elapsed = SystemClock.uptimeMillis() - releasedAt
        check(elapsed < timeout) { "plain tap waited too long: ${elapsed}ms vs timeout ${timeout}ms" }

        // 2. A part with both tap and tap_twice waits for double-tap timeout before firing single tap.
        val both = boxNamed("BothTaps")
        val (bothX, bothY) = centerOf(both)
        down(bothX, bothY)
        SystemClock.sleep(20)
        up(bothX, bothY)
        SystemClock.sleep(timeout / 3)
        same("p=1 s=0 d=0 o=0", main { renderer.view.words().first() }, "single tap fired before timeout")
        until("delayed single tap fired") { "p=1 s=1 d=0 o=0" in renderer.view.words() }

        // 3. Two quick taps run tap_twice and cancel the single tap.
        down(bothX, bothY)
        SystemClock.sleep(20)
        up(bothX, bothY)
        SystemClock.sleep(40)
        down(bothX, bothY)
        SystemClock.sleep(20)
        up(bothX, bothY)
        until("double tap fired") { "p=1 s=1 d=1 o=0" in renderer.view.words() }
        SystemClock.sleep(timeout + 80)
        same("p=1 s=1 d=1 o=0", main { renderer.view.words().first() }, "single tap ran after double tap")

        // 4. Screen reader gets custom action name on BothTaps and translated default on OnlyTwice, and can invoke it.
        val bothActionId = main {
            val info = both.createAccessibilityNodeInfo()
            info.actionList.firstOrNull { it.label?.toString() == "Zoom card" }?.id
        }
        check(bothActionId != null) { "missing Zoom card accessibility action" }
        main { both.performAccessibilityAction(bothActionId!!, null) }
        until("accessibility action ran tap_twice") { "p=1 s=1 d=2 o=0" in renderer.view.words() }

        val only = boxNamed("OnlyTwice")
        val (onlyClick, onlyActionId) = main {
            val info = only.createAccessibilityNodeInfo()
            val clickable = info.isClickable
            val found = info.actionList.firstOrNull { it.label?.toString() == "Double tap" }?.id
            clickable to found
        }
        same(false, onlyClick, "tap_twice-only part should not look clickable to TalkBack")
        check(onlyActionId != null) { "missing Double tap accessibility action" }
        main { only.performAccessibilityAction(onlyActionId!!, null) }
        until("default accessibility action ran tap_twice") { "p=1 s=1 d=2 o=1" in renderer.view.words() }
    },
)
