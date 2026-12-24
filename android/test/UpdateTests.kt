package drip.test

import android.widget.TextView
import drip.demo.DemoActivity
import drip.engine.Updates
import drip.engine.Want
import java.io.FileNotFoundException
import java.nio.ByteBuffer

/** What a server has after so many releases. `tools/apk` made them, and `android/demo/updates` has their sources. */
private fun World.server(number: Int, change: (Want, ByteArray) -> ByteArray = { _, bytes -> bytes }) = { want: Want, piece: (Long, ByteArray, Int) -> Unit ->
    try {
        val all = change(want, runner.context.assets.open("server/$number/${want.path}").use { it.readBytes() })
        val rest = all.copyOfRange(want.from.toInt(), all.size)
        check(rest.size <= want.most) { "${want.path}: ${rest.size} bytes, and ${want.most} are the most" }
        piece(want.from, rest, rest.size)
        true
    } catch (_: FileNotFoundException) {
        false
    }
}

private fun World.updates() = Updates(runner.targetContext, "updates")
private fun World.brings(number: Int) = check(updates().look(server(number))) { "release $number didn't come" }

private fun World.refuses(why: String, get: (Want, (Long, ByteArray, Int) -> Unit) -> Boolean) {
    val said = try {
        "${updates().look(get)}"
    } catch (error: IllegalStateException) {
        error.message!!
    }
    check(why in said) { "\"$said\" without \"$why\"" }
}

/** The app has this text, and what runs now is good. */
private fun World.good(text: String, number: Long) {
    until("\"$text\"") { activity.renderer.view.isAttachedToWindow && text in activity.renderer.view.words() }
    until("release $number") { activity.engine.release.let { it?.number == number && !it.isNew } }
}

private fun World.hits(words: String) {
    val at = main {
        val part = activity.window.decorView.parts().last { it is TextView && it.text.toString() == words || it is drip.renderer.TextPart && it.lines?.words == words }
        IntArray(2).also(part::getLocationInWindow).let { (x, y) -> x + part.width / 2 to y + part.height / 2 }
    }
    tap(at.first, at.second)
}

val updateTests: List<Pair<String, World.() -> Unit>> = listOf(
    "updates: a release runs from the next start on, and a broken one is undone" to {
        good("One 0", 1)
        hits("Tap")
        good("One 1", 1)
        same(false, updates().look(server(2) { want, bytes -> if (want.path.startsWith("files")) bytes else throw FileNotFoundException() }), "a server without a list")
        brings(2)
        same(false, updates().look(server(2)), "the same one again")
        good("One 1", 1)
        restart()
        good("Two 1", 2)

        // It ends with a bug. The app begins again by itself, twice, and what it saved is gone.
        brings(3)
        restart()
        good("Two 1", 2)
        val bugs = DemoActivity.troubles.filter { "the app has no screen after a bug Range" in it }
        same(2, bugs.size, "tries of the broken release in ${DemoActivity.troubles}")
        refuses("didn't work", server(3))

        // It shows nothing, so the user leaves.
        brings(4)
        repeat(2) {
            restart()
            until("release 4") { activity.engine.release?.number == 4L }
            Thread.sleep(300)
            same(true, activity.engine.release!!.isNew, "a new release with an empty screen")
        }
        restart()
        good("Two 1", 2)

        brings(5)
        restart()
        good("Five 1", 5)
        // The two that the user left before they had shown anything, and nothing else.
        val held = "not saved: nothing is saved before the first screen of a new release is there"
        same(listOf(held, held), DemoActivity.troubles.filter { "bug" !in it }, "troubles")
    },

    "updates: a new release goes on in another activity" to {
        good("One 0", 1)
        brings(2)
        restart()
        good("Two 0", 2)
        hits("Tap")
        good("Two 1", 2)
        recreate()
        good("Two 1", 2)
        restart()
        good("Two 1", 2)
    },

    "updates: three crashes lead back to what was good" to {
        good("One 0", 1)
        brings(2)
        restart()
        good("Two 0", 2)
        hits("Tap")
        good("Two 1", 2)
        restart()
        repeat(3) {
            good("Two 1", 2)
            // The engine can't go on after this. The user sees that, because the release was good.
            activity.engine.deliver(ByteBuffer.allocateDirect(2).put(1).put(2).apply { flip() })
            until("the page") { activity.window.decorView.parts().any { it is TextView && it.text.toString() == "Try again" } }
            hits("Try again")
        }
        good("One 1", 1)
        refuses("didn't work", server(2))
        // Another one is welcome.
        brings(5)
        restart()
        good("Five 1", 5)
    },

    "updates: the phone checks every byte that comes" to {
        good("One 0", 1)
        fun changed(list: Boolean, at: (ByteArray) -> Int) = server(2) { want, bytes ->
            if (want.path.endsWith(".list") == list) bytes[at(bytes)] = (bytes[at(bytes)] + 1).toByte()
            bytes
        }
        refuses("the signature is wrong", changed(true) { it.size - 1 })
        // The first bytes of the signature, which is DER, and its length.
        refuses("the signature is wrong", changed(true) { 4 })
        refuses("the signature is wrong", changed(true) { 0 })
        refuses("wrong bytes", changed(false) { it.size / 2 })
        restart()
        good("One 0", 1)
        brings(2)
    },
)
