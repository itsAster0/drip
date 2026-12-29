package drip.test

import android.os.Build
import android.os.SystemClock
import android.view.KeyEvent
import android.view.ViewGroup
import drip.demo.DemoActivity
import java.util.concurrent.atomic.AtomicInteger

private const val GESTURES = "com.android.internal.systemui.navbar.gestural"

/** Runs this while the phone goes back with a finger from the edge, as most phones do. */
private fun World.withGestures(work: () -> Unit) {
    val mode = { shell("settings get secure navigation_mode") }
    val before = mode()
    val old = shell("cmd overlay list").lines().firstOrNull { it.startsWith("[x] com.android.internal.systemui.navbar.") }?.substringAfter("] ")
    shell("cmd overlay enable-exclusive --category $GESTURES")
    try {
        until("the gestures of the phone") { mode() == "2" }
        // Android makes its own bars anew, and with them what watches the edge.
        SystemClock.sleep(2500)
        until("the window") { activity.hasWindowFocus() }
        work()
    } finally {
        if (old != null) shell("cmd overlay enable-exclusive --category $old") else shell("cmd overlay disable $GESTURES")
        until("the navigation from before") { mode() == before }
        SystemClock.sleep(1500)
    }
}

/** A finger from the left edge that goes so far, in Android's own way, so that Android decides what it is. Runs [on] while it moves. */
private fun World.fromEdge(on: () -> Unit) {
    val (width, height) = main { renderer.view.width to renderer.view.height }
    val finger = Thread { shell("input swipe 1 ${height / 2} ${width * 2 / 3} ${height / 2} 700") }
    finger.start()
    while (finger.isAlive) {
        main(on)
        SystemClock.sleep(10)
    }
    settle()
}

/** What `on back` does with the phone's back. */
internal val backTests: List<Pair<String, World.() -> Unit>> = listOf(
    "backs: an on back runs instead of leaving, and then Android leaves by itself" to {
        val heard = AtomicInteger()
        DemoActivity.watch = { what, bytes -> if (what == "event" && bytes.duplicate().get(0).toInt() == 8) heard.incrementAndGet() }
        press("Week")
        shows("tab 1")
        key(KeyEvent.KEYCODE_BACK)
        shows("tab 0")
        same(1, heard.get(), "presses that the app heard")
        same(false, finishing, "the end")
        key(KeyEvent.KEYCODE_BACK)
        until("the end") { finishing || !activity.hasWindowFocus() }
        // From Android 13 on, nobody asks an app that has no use for it. That's what lets Android show what is behind it.
        same(if (Build.VERSION.SDK_INT >= 33) 1 else 2, heard.get(), "presses that the app heard")
        DemoActivity.watch = null
    },

    "backs: a dialog closes first, and a bug holds nobody" to {
        press("Form")
        press("Further")
        press("Ask")
        shows("Lies over it")
        key(KeyEvent.KEYCODE_BACK)
        until("the end of the dialog") { renderer.view.words().none { "Lies over it" in it } }
        shows("step 1")
        key(KeyEvent.KEYCODE_BACK)
        shows("step 0")
        press("Break")
        settle()
        // This one has a bug, so the same press closes the page.
        key(KeyEvent.KEYCODE_BACK)
        shows("tab 0")
        until("the page alone") { (renderer.view as ViewGroup).childCount == 1 }
        same(false, finishing, "the end")
    },

    "backs: a finger from the edge moves no page when an on back hears it" to {
        if (Build.VERSION.SDK_INT >= 34) withGestures {
            press("Form")
            press("Further")
            shows("step 1")
            until("the page alone") { (renderer.view as ViewGroup).childCount == 1 }
            settle()
            fun page() = (renderer.view as ViewGroup).run { getChildAt(childCount - 1) }
            var moved = 0
            fromEdge { if (page().scaleX != 1f || (renderer.view as ViewGroup).childCount > 1) moved++ }
            shows("step 0")
            same(0, moved, "frames in which the page moved")
            // Now nothing hears it, so the page follows the finger and closes. The emulator can draw one frame for longer than the finger is
            // there, above all the first in which a page moves over another. Then nobody saw it move, and it goes again.
            for (i in 1..4) if (moved == 0) {
                if (i > 1) press("Form")
                shows("step 0")
                until("the page alone") { (renderer.view as ViewGroup).childCount == 1 }
                settle()
                fromEdge { if (page().scaleX != 1f) moved++ }
                shows("tab 0")
            }
            check(moved > 0) { "the page never moved" }
            same(false, finishing, "the end")
            // Android itself takes the last one. It gives up a finger that isn't far enough after 0.4 seconds, as on a slow emulator.
            val over = { finishing || !activity.hasWindowFocus() }
            for (i in 1..3) if (!main(over)) {
                fromEdge {}
                SystemClock.sleep(500)
            }
            until("the end") { over() }
        }
    },
)
