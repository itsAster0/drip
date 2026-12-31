package drip.test

import android.content.Intent
import android.os.Build
import android.os.SystemClock
import drip.demo.DemoActivity
import java.io.File
import plugin.stand_in.SECRET

private fun World.recording(name: String) = File(activity.noBackupFilesDir, "saved/replay/$name")

/** The recording of this start and what the screen shows at its end, for `tools/android-replay`. */
private fun World.keeps(name: String) {
    settle()
    recording("now").copyTo(File(shots(), "$name.replay"), overwrite = true)
    File(shots(), "$name.shows").writeText(main { renderer.view.words() }.joinToString("\n"))
}

/** The user goes to the home screen and comes back, and the app stays open. */
private fun World.leaves() {
    runner.uiAutomation.performGlobalAction(android.accessibilityservice.AccessibilityService.GLOBAL_ACTION_HOME)
    until("the app hears of it") { recording("now").readLines().any { it.endsWith(" background") } }
    runner.targetContext.startActivity(Intent().setClassName("drip.demo", "drip.demo.DemoActivity").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    until("the app") { activity.window.decorView.hasWindowFocus() }
    settle()
}

/** A finger that throws the list, which then flies on. */
private fun World.throws() {
    val (width, height) = main { renderer.view.width to renderer.view.height }
    down(width / 2, height * 4 / 5)
    move(width / 2, height * 4 / 5, width / 2, height * 2 / 5, rest = false)
    up(width / 2, height * 2 / 5)
}

/** A course in the middle of the list, once the list stands still. */
private fun World.course(): String {
    var last = emptyList<String>()
    var looked = 0L
    until("the end of the flight") {
        val now = renderer.view.words().filter { Regex("Course \\d+").matches(it) }
        val rests = now == last && now.isNotEmpty() && SystemClock.uptimeMillis() - looked > 200
        if (now != last) looked = SystemClock.uptimeMillis()
        last = now
        rests
    }
    return last[last.size / 2]
}

internal val replayTests: List<Pair<String, World.() -> Unit>> = listOf(
    "report: what a user does is written down" to {
        if (Build.VERSION.SDK_INT >= 33) runner.uiAutomation.grantRuntimePermission("drip.demo", NOTIFICATIONS)
        // Nobody has agreed yet, so it's only in memory, without what they type.
        write("reader 7", "Name")
        press("What happened")
        until("what happened") { renderer.view.words().any { it.startsWith("drip replay 1") } }
        val lately = main { renderer.view.words() }.first { it.startsWith("drip replay 1") }
        check(" typed " in lately && " tap " in lately) { "it isn't all there: $lately" }
        check("reader" !in lately) { "what somebody typed is there: $lately" }
        same(false, recording("now").exists(), "a file")
        press("Write down what I do")
        until("the wish") { recording("on").exists() }
        same(false, recording("now").exists(), "it begins with the next start")
        restart()
        write("reader 7", "Name")
        write(SECRET, "Password")
        for (key in listOf("Key 3", "Key 1", "Key 1", "Key 2")) press(key)
        press("Sign in")
        press("Load")
        shows("150 courses, 2 cards")
        repeat(3) {
            throws()
            course()
        }
        press(course())
        press("Look")
        until("the number") { renderer.view.words().any { "Lucky" in it && "Lucky 0" !in it } }
        leaves()
        shows("away 1")
        recreate()
        press("Back")
        press(course())
        shows("points")
        press("Look")
        shows("written true")
        keeps("report-used")

        // Android wakes the app for a job, the user presses a button on what it shows, and then opens the app.
        val job = planned("Refresh", "report").single()
        restart {
            begins(job)
            notice("news").actions[0].actionIntent.send()
        }
        press("Load")
        shows("150 courses, 2 cards")
        press("Course 2")
        press("Look")
        shows("written true")
        shows("Pressed news/later")
        check(recording("before").exists()) { "the start before is gone" }
        keeps("report-woken")
        val used = File(shots(), "report-used.replay").readText()
        val woken = File(shots(), "report-woken.replay").readText()
        for (kind in listOf(" tap ", " typed ", " scrolled ", " answer ", " happened ", " background", " active", " renderer")) check(kind in used) { "no$kind in $used" }
        for (kind in listOf(" job report.Refresh ", " wakes os.Os.woken ", " renderer")) check(kind in woken) { "no$kind in $woken" }
        check(SECRET !in used + woken) { "something private is written down" }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    // The app itself has no button for it, so the test says yes in its place.
    "phone, recorded: marks from the web, a notice and a link" to {
        if (Build.VERSION.SDK_INT >= 33) runner.uiAutomation.grantRuntimePermission("drip.demo", NOTIFICATIONS)
        restart { recording("on").run { parentFile!!.mkdirs(); createNewFile() } }
        shows("7 / 10")
        until("the picture") { renderer.view.parts().any { it is drip.renderer.ImagePart && it.isPictured } }
        begins(planned("Refresh", "phone").single())
        notice("marks").actions[0].actionIntent.send()
        until("the end of the notice") { activity.getSystemService(android.app.NotificationManager::class.java).activeNotifications.isEmpty() }
        leaves()
        shows("7 / 10")
        keeps("phone-used")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
)
