package drip.test

import android.accessibilityservice.AccessibilityService
import android.widget.TextView
import drip.demo.DemoActivity
import drip.engine.Languages
import drip.engine.Server
import drip.engine.UpdateState
import drip.engine.Updates
import drip.engine.Want
import java.io.File
import java.io.FileNotFoundException
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.nio.ByteBuffer
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import plugin.hears.Heard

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

private fun World.updates() = Updates(runner.targetContext, assets = "updates")
private fun World.takes(get: (Want, (Long, ByteArray, Int) -> Unit) -> Boolean) = updates().look(get) != null
private fun World.brings(number: Int) = check(takes(server(number))) { "release $number didn't come" }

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
    // Another one after an update that the app started itself.
    renderer = main { activity.renderer }
}

private fun World.hits(words: String) {
    val at = main {
        val part = activity.window.decorView.parts().last { it is TextView && it.text.toString() == words || it is drip.renderer.TextPart && it.lines?.words == words }
        IntArray(2).also(part::getLocationInWindow).let { (x, y) -> x + part.width / 2 to y + part.height / 2 }
    }
    tap(at.first, at.second)
}

/** A web server on the phone itself, with what `tools/apk` made after so many releases. */
private class Folder(private val world: World, var number: Int) : AutoCloseable {
    private val socket = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))

    /** Each request: the path without the names, and what it asked for of it. */
    val asked = CopyOnWriteArrayList<String>()

    /** What it answers in place of the file, by the path. */
    var says: (String) -> String? = { null }

    /** Closes the connection after so many bytes of a file. */
    var cut = Int.MAX_VALUE
    var knowsRange = true

    init {
        Thread {
            while (true) {
                val one = try {
                    socket.accept()
                } catch (_: java.io.IOException) {
                    break
                }
                try {
                    one.use(::answer)
                } catch (_: java.io.IOException) {
                    // Whoever asked has gone.
                }
            }
        }.start()
        DemoActivity.server = "http://127.0.0.1:${socket.localPort}/updates"
    }

    private fun answer(one: Socket) {
        val lines = one.getInputStream().bufferedReader()
        val path = lines.readLine().split(" ")[1].removePrefix("/updates/")
        val said = generateSequence { lines.readLine().takeIf(String::isNotEmpty) }.associate { it.substringBefore(": ").lowercase() to it.substringAfter(": ") }
        val from = said["range"]?.removePrefix("bytes=")?.removeSuffix("-")?.toInt() ?: 0
        asked += (if (path.startsWith("files/")) "file" else "list") + (if (from > 0) " $from" else "")
        same("drip identity", "${said["user-agent"]} ${said["accept-encoding"]}", "what the server hears of the phone")
        val out = one.getOutputStream()
        fun say(text: String) = out.write(text.toByteArray())
        says(path)?.let { return say("HTTP/1.1 $it\r\nContent-Length: 0\r\n\r\n") }
        val all = try {
            world.runner.context.assets.open("server/$number/$path").use { it.readBytes() }
        } catch (_: FileNotFoundException) {
            return say("HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n")
        }
        val start = if (knowsRange) from else 0
        say(if (start > 0) "HTTP/1.1 206 Part\r\nContent-Range: bytes $start-${all.size - 1}/${all.size}\r\n" else "HTTP/1.1 200 OK\r\n")
        say("Content-Length: ${all.size - start}\r\n\r\n")
        out.write(all, start, if (path.startsWith("files/")) minOf(cut, all.size - start) else all.size - start)
    }

    override fun close() = socket.close()
}

/** What became of the next look. */
private fun World.looks(at: Int): String {
    until("look $at") { DemoActivity.looks.size > at }
    return DemoActivity.looks[at]
}

val updateTests: List<Pair<String, World.() -> Unit>> = listOf(
    "updates: a release runs from the next start on, and a broken one is undone" to {
        good("One 0", 1)
        hits("Tap")
        good("One 1", 1)
        same(false, takes(server(2) { want, bytes -> if (want.path.startsWith("files")) bytes else throw FileNotFoundException() }), "a server without a list")
        brings(2)
        // Looking again while release 2 waits still says ready (without re-downloading).
        same(true, takes(server(2)), "still ready while waiting")
        good("One 1", 1)
        restart()
        good("Two 1", 2)
        same(false, takes(server(2)), "nothing new once running")

        // It ends with a bug. The app begins again by itself, twice, and what it saved is gone.
        brings(3)
        restart()
        good("Two 1", 2)
        val bugs = DemoActivity.troubles.filter { "the app has no screen after a bug Range" in it }
        same(2, bugs.size, "tries of the broken release in ${DemoActivity.troubles}")
        // `drip bug` finds the lines in the file with the name of the release.
        same(2, Heard.all.count { Regex("bug Range( \\d+:\\d+)+ in \"3-\\w+\"").matches(it) }, "bugs of release 3 in ${Heard.all}")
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

    "updates: the app's own code brings one from a server, and doesn't ask too often" to {
        good("One 0", 1)
        Folder(this, 2).use { server ->
            restart()
            same("an update is here for the next start", looks(0))
            same(listOf("list", "file"), server.asked.toList())
            restart()
            good("Two 0", 2)
            for (way in 1..2) main {
                activity.engine.background()
                activity.engine.active()
            }
            Thread.sleep(500)
            same(2, server.asked.size, "requests")
            // Half an hour later.
            server.number = 5
            val note = File(runner.targetContext.noBackupFilesDir, "releases.looked")
            restart { note.writeText("${note.readText().toLong() - 30 * 60_000}") }
            good("Two 0", 2)
            same("an update is here for the next start", looks(1))
            restart()
            good("Five 0", 5)
            // The app ends without a word, so nothing says that all was well.
            restart { check(note.delete()) { "no note" } }
            same("there is no update", looks(2))
        }
    },

    "updates: a download that was cut off goes on where it was" to {
        good("One 0", 1)
        Folder(this, 2).use { server ->
            server.cut = 5000
            restart()
            check(looks(0).startsWith("no update: ")) { looks(0) }
            server.cut = 1000
            restart()
            check(looks(1).startsWith("no update: ")) { looks(1) }
            server.cut = Int.MAX_VALUE
            restart()
            same("an update is here for the next start", looks(2))
            same(listOf("list", "file", "list", "file 5000", "list", "file 6000"), server.asked.toList())
            restart()
            good("Two 0", 2)
            // Another server sends all of it again.
            server.number = 5
            server.cut = 5000
            server.knowsRange = false
            val note = File(runner.targetContext.noBackupFilesDir, "releases.looked")
            restart { note.delete() }
            check(looks(3).startsWith("no update: ")) { looks(3) }
            server.cut = Int.MAX_VALUE
            restart()
            same("an update is here for the next start", looks(4))
            same(listOf("file", "list", "file 5000"), server.asked.takeLast(3))
            restart()
            good("Five 0", 5)
        }
    },

    "updates: a server that says anything else changes nothing" to {
        good("One 0", 1)
        Folder(this, 2).use { server ->
            var at = 0
            for ((said, why) in listOf(
                "404 No" to "there is no update", "500 Broken" to "no update: the server said 500",
                "302 Sign in\r\nLocation: http://127.0.0.1:1/" to "no update: the server said 302",
                "206 Part\r\nContent-Range: bytes 7-9/10" to "no update: the server said 206", "200 OK" to "no update: the signature is wrong",
            )) {
                server.says = { said }
                val note = File(runner.targetContext.noBackupFilesDir, "releases.looked")
                restart { note.delete() }
                same(why, looks(at++))
            }
            // The list is there and its file isn't.
            server.says = { path -> "404 No".takeIf { path.startsWith("files") } }
            restart()
            same("no update: the server said 404", looks(at++))
            good("One 0", 1)
        }
        restart()
        until("a server that is gone") { DemoActivity.looks.size > 6 }
        check("no update: " in DemoActivity.looks[6]) { "${DemoActivity.looks}" }
        good("One 0", 1)
    },

    "updates: a look that failed a moment ago holds up no repair" to {
        val said = LinkedBlockingQueue<String>()
        Folder(this, 2).use { server ->
            server.says = { "500 Broken" }
            val looks = Server(updates(), DemoActivity.server!!, File(activity.cacheDir, "looks"), said::put)
            looks.begins()
            same("no update: the server said 500", said.poll(20, TimeUnit.SECONDS))
            // The app comes back, which is no reason to ask again so soon.
            looks.active()
            same(null, said.poll(1, TimeUnit.SECONDS))
            looks.failed()
            same("no update: the server said 500", said.poll(20, TimeUnit.SECONDS), "after the end of the engine")
        }
    },

    "updates: an engine that can't go on still gets its repair" to {
        good("One 0", 1)
        brings(2)
        restart()
        good("Two 0", 2)
        Folder(this, 5).use { server ->
            server.says = { "404 No" }
            restart()
            same("there is no update", looks(0))
            restart()
            good("Two 0", 2)
            server.says = { null }
            // It just looked, and does it again because of this.
            activity.engine.deliver(ByteBuffer.allocateDirect(2).put(1).put(2).apply { flip() })
            same("an update is here for the next start", looks(1))
            hits("Try again")
            good("Five 0", 5)
        }
    },

    "updates: only a safe address is one" to {
        for (bad in listOf("http://example.com/", "http://127.0.0.1.example.com/", "http://127.0.0.1@example.com/", "ftp://127.0.0.2/")) {
            val said = try {
                "${Updates(runner.targetContext, bad, "updates")}"
            } catch (error: IllegalArgumentException) {
                "${error.message}"
            }
            check("come over https" in said) { "$bad: $said" }
        }
        Updates(runner.targetContext, "https://example.com/updates", "updates")
    },

    "updates: script hears ready with weight and note, restarts on double tap, and keeps cooldown" to {
        good("One 0", 1)
        hits("Tap")
        good("One 1", 1)
        shows("Session 1")
        Folder(this, 2).use { server ->
            restart()
            good("One 1", 1)
            // Native look brings release 2 (Important, "Fixes taps") and updates `Updates.state`.
            same("an update is here for the next start", looks(0))
            shows("Ready important: Fixes taps")
            // Tap Update twice quickly; saved `taps` stays 1, `state session` resets to 0!
            hits("Update")
            try {
                hits("Update")
            } catch (_: Exception) {
                // Already swapped to loading or release 2.
            }
            // The last picture stays until there is another one.
            until("release 2") {
                check(activity.window.decorView.words().isNotEmpty()) { "an empty window" }
                activity.engine.release?.number == 2L
            }
            good("Two 1", 2)
            shows("Session 0")
            // Cooldown survives across `Updates.restart()`: no immediate crash-look on release 2.
            val askedBefore = server.asked.size
            Thread.sleep(600)
            same(askedBefore, server.asked.size, "no crash-look after clean restart")
            // Script `Updates.check()` within 60s cooldown returns cached Nothing without hitting server!
            hits("Check")
            shows("nothing")
            same(askedBefore, server.asked.size, "cooldown preserved after restart")
        }
    },

    "updates: skipped releases take highest weight and broken release rolls back via restart" to {
        good("One 0", 1)
        // Skipping 3 (Urgent) to 5 (Usual, "Release five") gives Urgent + newest note!
        Folder(this, 5).use {
            restart()
            same("an update is here for the next start", looks(0))
            shows("Ready urgent: Release five")
            hits("Update")
            good("Five 0", 5)
        }
    },

    "updates: restart into broken release rolls back, loop rate-limits, and offline tells check only" to {
        good("One 0", 1)
        // Offline server (unreachable port on 127.0.0.1:1): native look stays quiet, script `Check` gets .Offline.
        DemoActivity.server = "http://127.0.0.1:1/updates"
        restart()
        good("One 0", 1)
        check(looks(0).startsWith("no update: ")) { looks(0) }
        Thread.sleep(200)
        // Native failure did not overwrite screen with Failed!
        check(activity.renderer.view.words().none { it.startsWith("Failed") }) { "native look must stay quiet on failure" }
        // Clear cooldown so manual check hits offline port and reports Offline.
        Server.forget()
        hits("Check")
        shows("offline")

        // Script loop calling `Updates.check()` 5 times hits server at most ONCE.
        Server.forget()
        Folder(this, 2).use { server ->
            server.says = { "404 No" }
            val looks = DemoActivity.looks.size
            restart()
            same("there is no update", looks(looks))
            val before = server.asked.size
            Server.forget()
            hits("Loop")
            shows("loop 5")
            same(before + 1, server.asked.size, "loop asked server only once")

            // Now serve broken release 3 and restart via script -> rolls back to release 1!
            server.says = { null }
            server.number = 3
            Server.forget()
            hits("Check")
            shows("Ready urgent: Security fix")
            hits("Update")
            good("One 0", 1)
            val bugs = DemoActivity.troubles.filter { "the app has no screen after a bug Range" in it }
            same(2, bugs.size, "broken release tried twice via restart")
            // Checking again while server still offers the undone release counts as Nothing for script + line in told.
            val looksBefore = DemoActivity.looks.size
            Server.forget()
            hits("Check")
            shows("nothing")
            until("undone told") { DemoActivity.looks.size > looksBefore }
            check("didn't work" in DemoActivity.looks.last()) { "expected undone note in ${DemoActivity.looks}" }
        }
    },

    "updates: a script asks the server once a minute, and holds back no look of native code" to {
        val said = LinkedBlockingQueue<String>()
        val heard = LinkedBlockingQueue<UpdateState>()
        Folder(this, 2).use { server ->
            server.says = { "500 Broken" }
            val looks = Server(updates(), DemoActivity.server!!, File(activity.cacheDir, "looks"), said::put)
            repeat(200) { looks.check(heard::put) }
            repeat(200) { same(UpdateState.Failed(4, "the server said 500"), heard.poll(20, TimeUnit.SECONDS)) }
            looks.check(heard::put)
            same(UpdateState.Failed(4, "the server said 500"), heard.poll(1, TimeUnit.SECONDS))
            same(1, server.asked.size, "what a script asked for")
            same("no update: the server said 500", said.poll(1, TimeUnit.SECONDS))
            looks.begins()
            same("no update: the server said 500", said.poll(20, TimeUnit.SECONDS), "a look of native code")
            same(2, server.asked.size)
        }
    },

    "updates: the first look waits for the first screen, unless a script or a crash is in a hurry" to {
        val said = LinkedBlockingQueue<String>()
        Folder(this, 2).use { server ->
            server.says = { "500 Broken" }
            val note = File(activity.cacheDir, "looks.looked")
            for (hurry in listOf("nothing", "a script", "a crash")) {
                // Only a start that ended well leaves this behind.
                if (hurry == "a crash") note.delete() else note.writeText("1")
                val looks = Server(updates(), DemoActivity.server!!, File(activity.cacheDir, "looks"), said::put)
                looks.begins()
                // The activity often starts after the engine.
                looks.active()
                if (hurry == "a script") looks.setup(0, Long.MAX_VALUE, false)
                if (hurry == "nothing") {
                    same(null, said.poll(1, TimeUnit.SECONDS), hurry)
                    looks.drawn()
                }
                same("no update: the server said 500", said.poll(2, TimeUnit.SECONDS), hurry)
                looks.ends()
            }
            same(3, server.asked.size)
        }
    },

    "updates: an app that stays open looks again, and a script can only make that sooner" to {
        val said = LinkedBlockingQueue<String>()
        Folder(this, 2).use { server ->
            server.says = { "500 Broken" }
            val note = File(activity.cacheDir, "looks.looked")
            for ((every, ago) in listOf(Long.MAX_VALUE to 30 * 60_000L, 0L to 60_000L)) {
                note.writeText("${System.currentTimeMillis() - ago + 3000}")
                val looks = Server(updates(), DemoActivity.server!!, File(activity.cacheDir, "looks"), said::put)
                looks.active()
                looks.begins()
                looks.setup(Long.MAX_VALUE, every, false)
                // Only the first one counts.
                looks.setup(0, 0, true)
                looks.drawn()
                same(null, said.poll(1, TimeUnit.SECONDS), "every $every")
                same("no update: the server said 500", said.poll(10, TimeUnit.SECONDS), "every $every")
                looks.ends()
            }
        }
    },

    "updates: a note comes in the language of the app, or else in its main one" to {
        val languages = Languages(runner.targetContext, true)
        val notes = mapOf("en" to "Fixes sign-in", "hi" to "साइन-इन ठीक किया")
        same("Fixes sign-in", languages.note(notes))
        for ((pick, note) in listOf("hi" to "साइन-इन ठीक किया", "de" to "Fixes sign-in", "en" to "Fixes sign-in")) {
            languages.asked("Phone.language", listOf(pick, listOf("en", "de", "hi")))
            same(note, languages.note(notes), pick)
        }
        same("", languages.note(emptyMap()))
    },

    "updates: on_leave waits for open_settings, never restarts in background, and restarts on idle return" to {
        good("One 0", 1)
        Folder(this, 2).use {
            restart()
            good("One 0", 1)
            same("an update is here for the next start", looks(0))
            shows("Ready important: Fixes taps")
            hits("Leave")
            shows("leave on")
            // Opening Android settings puts the app in background while `Permission.open_settings()` waits.
            // Returning must NOT restart before the answer arrives!
            hits("Settings")
            until("the settings") { runner.uiAutomation.rootInActiveWindow?.packageName == "com.android.settings" }
            runner.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK)
            shows("Session 0 leave on true")
            same(1L, activity.engine.release?.number, "stayed on release 1 while settings answered")
            // Leaving to background without returning must NOT start unseen or burn tries.
            main { activity.engine.background() }
            Thread.sleep(200)
            same(1L, activity.engine.release?.number, "still release 1 while in background")
            // Returning visibly while idle starts release 2!
            main { activity.engine.active() }
            good("Two 0", 2)
        }
    },
)
