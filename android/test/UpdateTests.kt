package drip.test

import android.accessibilityservice.AccessibilityService
import android.view.Choreographer
import android.widget.TextView
import drip.demo.DemoActivity
import drip.engine.AirAssets
import drip.engine.Came
import drip.engine.Engine
import drip.engine.From30
import drip.engine.Languages
import drip.engine.Phone
import drip.engine.Server
import drip.engine.UpdateState
import drip.engine.Updates
import drip.engine.Want
import drip.renderer.ImagePart
import drip.renderer.Pictures
import java.io.File
import java.io.FileNotFoundException
import java.math.BigInteger
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.nio.ByteBuffer
import java.security.MessageDigest
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import plugin.counts_android.CountsCore
import plugin.hears.Heard

/** What a server has after so many releases. `tools/apk` made them, and `android/demo/updates` has their sources. */
private fun World.server(number: Int, change: (Want, ByteArray) -> ByteArray = { _, bytes -> bytes }) = { want: Want, piece: (Long, ByteArray, Int) -> Unit ->
    try {
        val raw = runner.context.assets.open("server/$number/${want.path}").use { it.readBytes() }
        val unpacked = if (want.path.endsWith(".gz")) {
            java.util.zip.GZIPInputStream(raw.inputStream()).use { it.readBytes() }
        } else {
            raw
        }
        val all = change(want, unpacked)
        val rest = all.copyOfRange(want.from.toInt(), all.size)
        check(rest.size <= want.most) { "${want.path}: ${rest.size} bytes, and ${want.most} are the most" }
        piece(want.from, rest, rest.size)
        Came(Came.BODY)
    } catch (_: FileNotFoundException) {
        Came(Came.MISSING)
    }
}

private fun World.updates() = Updates(runner.targetContext, assets = "updates")
private fun World.takes(get: (Want, (Long, ByteArray, Int) -> Unit) -> Came) = updates().look(get) != null
private fun World.brings(number: Int) = check(takes(server(number))) { "release $number didn't come" }

private fun World.refuses(why: String, get: (Want, (Long, ByteArray, Int) -> Unit) -> Came) {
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

    /** Each update request, without the names. The demo also uses switches, counted separately in heads. */
    val asked = CopyOnWriteArrayList<String>()

    /** What it answers in place of the file, by the path. */
    var says: (String) -> String? = { null }

    /** For a server with channels: which release each list has, such as `beta.list`. Those that end with `.next` go to [share] of 100 phones matching [rule].
     * Lists that only a server gives have a name instead of a number, from `signed_lists.rs`. */
    var has: Map<String, Any>? = null
    var share = 100
    var rule = ""

    /** Every request, with all that it says. */
    @Volatile var answersLooks = false
    @Volatile var previewOpen = true
    @Volatile var failLook = false
    val joins = AtomicInteger()
    val seen = CopyOnWriteArrayList<Boolean>()
    val heads = CopyOnWriteArrayList<String>()

    /** Plain-text bodies posted to `/counts`. */
    val countsBodies = CopyOnWriteArrayList<String>()

    /** Closes the connection after so many bytes of a file. */
    var cut = Int.MAX_VALUE
    var knowsRange = true

    /** Serves pre-packed `.gz` files from assets without `Content-Encoding: gzip`, as a static bucket does. */
    var servesGz = true
    var servesPatches = false
    var damagePatch = false
    var patchBytes = 0
    var wholeBytes = 0

    /** Sends a whole plain file packed with `Content-Encoding: gzip`, as `drip-server` does for older clients. */
    var isPacking = false

    /** Optional raw bytes to serve for pre-packed `.gz` files (e.g. corrupt bytes or a gzip bomb in hostile tests). */
    var gzOverride: ByteArray? = null

    /** Says how long an answer is. A server that packs on its way, or ends with the connection, doesn't. */
    var tellsLength = true

    /** Status returned for pre-packed `.gz` files when [servesGz] is false (404 on static servers, 403 on buckets). */
    var missingGzStatus = "404 No"

    /** Emits `ETag` and honors `If-None-Match` (`304 Not Modified`) when non-null: `"SHA-256"`, `"MD5"`, or custom literal. */
    var etagMode: String? = null
    val returned304 = AtomicInteger()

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
        val firstLine = lines.readLine() ?: return
        val firstParts = firstLine.split(" ")
        val method = firstParts[0]
        val path = firstParts[1].removePrefix("/updates/")
        val said = generateSequence { lines.readLine().takeIf(String::isNotEmpty) }.associate { it.substringBefore(": ").lowercase() to it.substringAfter(": ") }
        // This server has no WebSocket, as a plain folder or an older one. The app goes on with its timed checks.
        if (path.endsWith("/watch")) return one.getOutputStream().write("HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n".toByteArray())
        if (method == "POST" && path.endsWith("/look")) {
            val request = CharArray(said.getValue("content-length").toInt())
            var at = 0
            while (at < request.size) {
                val count = lines.read(request, at, request.size - at)
                if (count < 0) break
                at += count
            }
            val out = one.getOutputStream()
            val question = String(request)
            if ("\njoin\n" in question) joins.incrementAndGet()
            seen.add("\nseen " in question)
            if (failLook) return out.write("HTTP/1.1 503 Busy\r\nContent-Length: 0\r\n\r\n".toByteArray())
            if (!answersLooks) return out.write("HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n".toByteArray())
            check(question.startsWith("drip look 1\nbuild "))
            val pick = when {
                previewOpen && "channel preview/demo\n" in question -> "allowed"
                "channel beta\n" in question -> "allowed"
                "channel " in question -> "refused"
                else -> "none"
            }
            val channel = if (pick == "allowed") question.substringAfter("channel ").substringBefore('\n') else "main"
            val build = question.substringAfter("build ").substringBefore('\n')
            val list = if (channel == "beta") {
                world.runner.context.assets.open("server/$number/$build/0.list").use { it.readBytes() }
            } else byteArrayOf()
            val body = ("drip look 1\npick $pick\nchannels main beta\nchannel $channel\nsame ${"a".repeat(64)}\n" +
                "list ${list.size}\nnext 0\nown_list 0\nown_next 0\n").toByteArray() + list
            out.write("HTTP/1.1 200 OK\r\nContent-Length: ${body.size}\r\nCache-Control: no-store\r\n\r\n".toByteArray())
            return out.write(body)
        }
        if (method == "POST" && path.startsWith("/ext/counts/")) {
            val length = said["content-length"]?.toIntOrNull() ?: 0
            val chars = CharArray(length)
            var read = 0
            while (read < length) {
                val got = lines.read(chars, read, length - read)
                if (got < 0) break
                read += got
            }
            countsBodies += String(chars, 0, read)
            return one.getOutputStream().write("HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n".toByteArray())
        }
        heads += "$path $said"
        val from = said["range"]?.removePrefix("bytes=")?.removeSuffix("-")?.toInt() ?: 0
        // `<app>/<channel>/<short name>/0.list` or `<app>/preview/<slug>/<short name>/0.list`
        val parts = has?.let { path.split("/") }
        val list = when {
            parts?.size == 4 -> listOf(parts[0], parts[1], parts[2], parts[3])
            parts?.size == 5 && parts[1] == "preview" -> listOf(parts[0], "${parts[1]}/${parts[2]}", parts[3], parts[4])
            else -> null
        }
        list?.let { same("drip.demo", it[0], "the app in $path") }
        val name = list?.let { it[1] + it[3].removePrefix("0") }
        // Pre-packed `.gz` is asked with `identity`; a whole plain file may come gzipped.
        val isGz = path.startsWith("files/") && path.endsWith(".gz")
        val packs = path.startsWith("files/") && !isGz && from == 0
        same("drip ${if (packs) "gzip" else "identity"}", "${said["user-agent"]} ${said["accept-encoding"]}", "what the server hears of the phone")
        val out = one.getOutputStream()
        fun say(text: String) = out.write(text.toByteArray())
        if (path == "ext/switches/drip.demo") return say("HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n")
        if (path.startsWith("patches/")) {
            asked += "patch"
            if (!servesPatches) return say("HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n")
            val assets = world.runner.context.assets
            val patch = try {
                assets.open("server/$number/$path").use { it.readBytes() }
            } catch (_: FileNotFoundException) {
                return say("HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n")
            }
            patchBytes = patch.size
            wholeBytes = assets.open("server/$number/files/${path.substringAfterLast('/')}").use { it.readBytes().size }
            if (damagePatch) patch[patch.size / 2] = patch[patch.size / 2].inc()
            say("HTTP/1.1 200 OK\r\nContent-Length: ${patch.size}\r\n\r\n")
            return out.write(patch)
        }
        asked += (if (isGz) "file.gz" else if (path.startsWith("files/")) "file" else name ?: "list") + (if (from > 0) " $from" else "")
        says(path)?.let { return say("HTTP/1.1 $it\r\nContent-Length: 0\r\n\r\n") }
        if (isGz && !servesGz) return say("HTTP/1.1 $missingGzStatus\r\nContent-Length: 0\r\n\r\n")
        val all = try {
            if (isGz && gzOverride != null) {
                gzOverride!!
            } else {
                val found = if (list == null) "$number/$path" else "${has!![name] ?: throw FileNotFoundException()}/${list[2]}/0.list"
                val bytes = world.runner.context.assets.open("server/$found").use { it.readBytes() }
                if (name?.endsWith(".next") == true) {
                    val ruleBytes = rule.encodeToByteArray()
                    byteArrayOf(share.toByte(), (ruleBytes.size and 0xff).toByte(), (ruleBytes.size shr 8).toByte()) + ruleBytes + bytes
                } else {
                    bytes
                }
            }
        } catch (_: FileNotFoundException) {
            return say("HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n")
        }
        if (packs && isPacking) {
            val packed = java.io.ByteArrayOutputStream().also { to -> java.util.zip.GZIPOutputStream(to).use { it.write(all) } }.toByteArray()
            say("HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: ${packed.size}\r\n\r\n")
            return out.write(packed, 0, minOf(cut, packed.size))
        }
        val start = if (knowsRange) from else 0
        val etag = etagMode?.takeIf { !path.startsWith("files/") }?.let { mode ->
            when (mode) {
                "SHA-256", "MD5" -> {
                    val digest = MessageDigest.getInstance(mode).digest(all)
                    "\"${digest.joinToString("") { "%02x".format(it) }}\""
                }
                else -> mode
            }
        }
        val inm = said["if-none-match"]
        if (etag != null && inm != null && inm.removePrefix("W/") == etag && path.endsWith(".list")) {
            returned304.incrementAndGet()
            return say("HTTP/1.1 304 Not Modified\r\nETag: $etag\r\nCache-Control: no-cache\r\n\r\n")
        }
        say(if (start > 0) "HTTP/1.1 206 Part\r\nContent-Range: bytes $start-${all.size - 1}/${all.size}\r\n" else "HTTP/1.1 200 OK\r\n")
        if (etag != null) say("ETag: $etag\r\n")
        if (tellsLength) say("Content-Length: ${all.size - start}\r\n")
        say("\r\n")
        out.write(all, start, if (path.startsWith("files/")) minOf(cut, all.size - start) else all.size - start)
    }

    override fun close() = socket.close()
}

/** The app starts again and looks at once, as it does 30 minutes after the last look. */
private fun World.restartAndLook() = restart {
    Server.forget()
    File(runner.targetContext.noBackupFilesDir, "releases.looked").delete()
}

/** What became of the next look. */
private fun World.looks(at: Int): String {
    until("look $at") { DemoActivity.looks.size > at }
    return DemoActivity.looks[at]
}

val updateTests: List<Pair<String, World.() -> Unit>> = listOf(
    "updates: a refresh asks for no restart" to {
        good("One 0", 1)
        brings(5)
        restart()
        good("Five 0", 5)
        brings(6)
        restart()
        good("One 0", 6)
        hits("Tap")
        good("One 1", 6)
        val asked = mutableListOf<String>()
        same(false, takes(server(7) { want, bytes -> asked.add(want.path); bytes }), "no update waiting")
        check(asked.single().endsWith(".list")) { "only the list: $asked" }
        shows("Up to date")
        shows("Session 1")
        restart()
        good("One 1", 7)
    },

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
        good("Library x3", 2)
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

        // Its first screen is empty after a bug in the view. That goes back by itself too.
        brings(4)
        restart()
        good("Two 1", 2)
        same(4, DemoActivity.troubles.count { "the app has no screen after a bug Range" in it }, "tries of both in ${DemoActivity.troubles}")

        brings(5)
        restart()
        good("Five 1", 5)
        same(listOf<String>(), DemoActivity.troubles.filter { "bug" !in it }, "troubles")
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
        same(listOf(2L), activity.engine.plugins!!.app.info.undone, "undone from Rust")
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

    "updates: a patch updates in fewer bytes and a damaged one brings the whole module" to {
        good("One 0", 1)
        Folder(this, 2).use { server ->
            server.servesPatches = true
            restart()
            same("an update is here for the next start", looks(0))
            same(listOf("list", "patch"), server.asked.toList())
            check(server.patchBytes in 1 until server.wholeBytes) { "${server.patchBytes} bytes of ${server.wholeBytes}" }
            restart()
            good("Two 0", 2)
            server.asked.clear()
            server.number = 5
            server.damagePatch = true
            server.patchBytes = 0
            restart { File(runner.targetContext.noBackupFilesDir, "releases.looked").delete() }
            same("an update is here for the next start", looks(1))
            check(server.patchBytes > 0)
            same(listOf("list", "patch", "file.gz"), server.asked.toList())
            restart()
            good("Five 0", 5)
        }
    },

    "updates: the app's own code brings one from a server, and doesn't ask too often" to {
        good("One 0", 1)
        Folder(this, 2).use { server ->
            restart()
            same("an update is here for the next start", looks(0))
            until("the switch look") { server.heads.size >= 4 }
            same(listOf("list", "patch", "file.gz"), server.asked.toList(), "paths: ${server.heads.map { it.substringBefore(' ') }}")
            same("ext/switches/drip.demo", server.heads[3].substringBefore(" "))
            restart()
            good("Two 0", 2)
            for (way in 1..2) main {
                activity.engine.background()
                activity.engine.active()
            }
            Thread.sleep(500)
            same(3, server.asked.size, "requests")
            same(4, server.heads.size, "no extra switch look")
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
            server.servesGz = false
            server.cut = 5000
            restart()
            check(looks(0).startsWith("no update: ")) { looks(0) }
            server.cut = 1000
            restart()
            check(looks(1).startsWith("no update: ")) { looks(1) }
            server.cut = Int.MAX_VALUE
            restart()
            same("an update is here for the next start", looks(2))
            same(listOf("list", "patch", "file.gz", "file", "list", "file 5000", "list", "file 6000"), server.asked.toList())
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

    "updates: a file comes packed, and one that was cut off goes on plain" to {
        good("One 0", 1)
        Folder(this, 2).use { server ->
            server.servesGz = false
            // Nobody asked for this kind.
            server.says = { path -> "200 OK\r\nContent-Encoding: br".takeIf { path.startsWith("files/") } }
            restart()
            same("no update: the server packed it as br", looks(0))
            server.says = { null }
            server.isPacking = true
            server.cut = 1500
            restart()
            check(looks(1).startsWith("no update: ")) { looks(1) }
            server.cut = Int.MAX_VALUE
            restart()
            same("an update is here for the next start", looks(2))
            same(listOf("list", "patch", "file.gz", "file", "list", "patch", "file.gz", "file", "list"), server.asked.take(9))
            // More came out of the packed bytes than were sent, and none of it is asked for again.
            val from = server.asked[9].removePrefix("file ").toInt()
            check(from > 1500) { "it goes on at $from" }
            restart()
            good("Two 0", 2)
            // All of it at once
            server.number = 5
            val note = File(runner.targetContext.noBackupFilesDir, "releases.looked")
            restart { note.delete() }
            same("an update is here for the next start", looks(3))
            same(listOf("list", "patch", "file.gz", "file"), server.asked.takeLast(4))
            restart()
            good("Five 0", 5)
        }
    },

    "updates: static bucket serves prepacked gz and resumes plain" to {
        good("One 0", 1)
        Folder(this, 2).use { server ->
            // 1. Cut `.gz` transfer from a static bucket (no Content-Encoding: gzip) resumes plain at > 1500 bytes.
            server.cut = 1500
            restart()
            check(looks(0).startsWith("no update: ")) { looks(0) }
            server.cut = Int.MAX_VALUE
            restart()
            same("an update is here for the next start", looks(1))
            same(listOf("list", "patch", "file.gz", "list"), server.asked.take(4))
            val from = server.asked[4].removePrefix("file ").toInt()
            check(from > 1500) { "expected resumed plain offset > 1500, got $from (${server.asked})" }
            restart()
            good("Two 0", 2)

            // 2. Hostile corrupt `.gz`, double-gzipped `.gz`, gzip bomb, and 403 missing `.gz` each fall back to plain once.
            server.number = 5
            val note = File(runner.targetContext.noBackupFilesDir, "releases.looked")

            // 2a. Gzip bomb (256 KB of zeros compressed to ~300 bytes) stops at signed size and falls back to plain!
            server.gzOverride = java.io.ByteArrayOutputStream().also { to ->
                java.util.zip.GZIPOutputStream(to).use { it.write(ByteArray(256 * 1024)) }
            }.toByteArray()
            server.asked.clear()
            restart { note.delete() }
            same("an update is here for the next start", looks(2))
            same(listOf("list", "patch", "file.gz", "file"), server.asked.toList(), "gzip bomb falls back to plain once")
            restart()
            good("Five 0", 5)

            // 2b. 403 from static bucket on missing `.gz`, corrupt `.gz`, and `Content-Encoding: gzip` on `.gz` each fall back to plain once.
            val releasesDir = File(runner.targetContext.noBackupFilesDir, "releases")
            server.number = 2
            var lookAt = 3

            // 403 Forbidden (S3 bucket without ListBucket)
            server.gzOverride = null
            server.servesGz = false
            server.missingGzStatus = "403 Forbidden"
            server.asked.clear()
            restart {
                releasesDir.deleteRecursively()
                note.delete()
            }
            same("an update is here for the next start", looks(lookAt++))
            same(listOf("list", "patch", "file.gz", "file"), server.asked.toList(), "403 on .gz falls back to plain once")

            // Corrupt `.gz` (not gzip at all)
            server.servesGz = true
            server.gzOverride = "not valid gzip bytes".toByteArray()
            server.asked.clear()
            restart {
                releasesDir.deleteRecursively()
                note.delete()
            }
            same("an update is here for the next start", looks(lookAt++))
            same(listOf("list", "patch", "file.gz", "file"), server.asked.toList(), "corrupt .gz falls back to plain once")

            // One that ends in its head, from a server that doesn't tell the length: nothing came out of it, so nothing would ever change.
            server.gzOverride = byteArrayOf(0x1f, 0x8b.toByte(), 8, 0)
            server.tellsLength = false
            server.asked.clear()
            restart {
                releasesDir.deleteRecursively()
                note.delete()
            }
            same("an update is here for the next start", looks(lookAt++))
            same(listOf("list", "patch", "file.gz", "file"), server.asked.toList(), "a .gz without its end falls back to plain once")
            server.tellsLength = true

            // Hostile `Content-Encoding: gzip` on a `.gz` URL is refused and falls back to plain once
            server.gzOverride = null
            server.says = { path -> "200 OK\r\nContent-Encoding: gzip".takeIf { path.endsWith(".gz") } }
            server.asked.clear()
            restart {
                releasesDir.deleteRecursively()
                note.delete()
            }
            same("an update is here for the next start", looks(lookAt))
            same(listOf("list", "patch", "file.gz", "file"), server.asked.toList(), "double-gzip on .gz falls back to plain once")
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

    "updates: the phone finds out itself whether it's in a share" to {
        good("One 0", 1)
        DemoActivity.channel = "main"
        Folder(this, 5).use { server ->
            server.has = mapOf()
            restart()
            good("One 0", 1)
            same("there is no update", looks(0))
            // One request more than without a channel.
            same(listOf("main.next", "main.list"), server.asked.toList(), "what a look costs")
            // As `is_in` in Rust, for release 5.
            val chance = File(runner.targetContext.noBackupFilesDir, "releases.chance").readBytes()
            val mixed = MessageDigest.getInstance("SHA-256").digest(chance + byteArrayOf(5, 0, 0, 0, 0, 0, 0, 0))
            val lot = BigInteger(1, mixed.copyOf(8).reversedArray()).mod(BigInteger.valueOf(100)).toInt()
            server.has = mapOf("main.next" to 5, "main.list" to 2)
            // It isn't in this one, so it takes what all get, and is in the next one, whatever it has by then.
            for ((share, found) in listOf(0 to 2L, lot to 2L, lot + 1 to 5L)) {
                server.share = share
                server.asked.clear()
                Server.forget()
                hits("Check")
                shows(if (found == 2L) "ready important: Fixes taps" else "ready urgent: Release five")
                same("main.next", server.asked[0], "the first question at $share")
                same(found == 2L, "main.list" in server.asked, "asks for what all get at $share")
            }
            for (heard in server.heads) check(chance.decodeToString() !in heard) { "the server hears the number: $heard" }
            hits("Update")
            good("Five 0", 5)
            same(chance.decodeToString(), File(runner.targetContext.noBackupFilesDir, "releases.chance").readText(), "the number stays")
        }
    },

    "updates: who joins a channel hears of its release at once, and can leave" to {
        good("One 0", 1)
        DemoActivity.channel = "main"
        Folder(this, 5).use { server ->
            server.has = mapOf("beta.list" to 2)
            restart()
            good("One 0", 1)
            same("there is no update", looks(0))
            hits("Join wrong")
            shows("on its own channel")
            same(1, DemoActivity.looks.size, "an invalid name needs no look")
            server.asked.clear()
            // As in a new process, when the one before it has looked a moment ago.
            Server.forget()
            hits("Join beta")
            shows("on beta")
            same("an update is here for the next start", looks(1))
            // Also the app's own, so that no script can keep a phone from it.
            same(listOf("beta.next", "beta.list", "main.next", "main.list", "patch", "file.gz"), server.asked.toList(), "the first look in another channel")
            restart()
            good("Two 0", 2)
            // From the disk.
            hits("Which")
            shows("on beta")
            server.asked.clear()
            hits("Leave beta")
            shows("on its own channel")
            // The one before was only a moment ago.
            Thread.sleep(500)
            same(emptyList<String>(), server.asked.toList(), "a second change within a minute")
            Server.forget()
            hits("Check")
            shows("nothing")
            same(listOf("main.next", "main.list"), server.asked.toList(), "after leaving")
            // It has the higher number until its own channel has passed it.
            server.has = mapOf("main.list" to 5)
            Server.forget()
            hits("Check")
            shows("ready urgent: Release five")
        }
    },

    "updates: the second question of a look goes over the same connection" to {
        val connections = AtomicInteger()
        val asked = CopyOnWriteArrayList<String>()
        ServerSocket(0, 50, InetAddress.getByName("127.0.0.1")).use { socket ->
            Thread {
                try {
                    while (true) {
                        val one = socket.accept()
                        Thread {
                            val lines = one.getInputStream().bufferedReader()
                            var looks = false
                            for (first in generateSequence { lines.readLine() }) {
                                val path = first.substringBeforeLast(" ").substringAfter(" ")
                                // The WebSocket has a connection of its own and isn't a part of the look.
                                if (path == "/drip.demo/look") {
                                    asked += "look"
                                } else if (path != "/drip.demo/watch") {
                                    if (!looks) connections.incrementAndGet()
                                    looks = true
                                    asked += if (path == "/ext/switches/drip.demo") "switches" else path.substringAfterLast(".")
                                }
                                val headers = generateSequence { lines.readLine()?.takeIf(String::isNotEmpty) }
                                val length = headers.mapNotNull {
                                    if (it.startsWith("Content-Length:", ignoreCase = true)) it.substringAfter(':').trim().toInt() else null
                                }.toList().firstOrNull() ?: 0
                                repeat(length) { lines.read() }
                                val page = "<html>There is no such file</html>"
                                one.getOutputStream().write("HTTP/1.1 404 No\r\nContent-Length: ${page.length}\r\n\r\n$page".toByteArray())
                            }
                        }.start()
                    }
                } catch (_: java.io.IOException) {
                    // The test is over.
                }
            }.start()
            DemoActivity.channel = "main"
            DemoActivity.server = "http://127.0.0.1:${socket.localPort}"
            restart()
            good("One 0", 1)
            same("there is no update", looks(0))
            until("the look and its three fallback requests") { asked.size >= 4 }
        }
        same(listOf("look", "next", "list", "switches"), asked.toList())
        same(1, connections.get(), "connections")
    },

    "updates: a script that changes the channel in a loop is asked for once more a minute" to {
        good("One 0", 1)
        DemoActivity.channel = "main"
        Folder(this, 5).use { server ->
            server.has = mapOf()
            restart()
            good("One 0", 1)
            same("there is no update", looks(0))
            hits("Both ways")
            shows("went both ways")
            Thread.sleep(1000)
            same(2, DemoActivity.looks.size, "looks: ${DemoActivity.looks} for ${server.asked}")
        }
    },

    "updates: what a broken release joined is gone with it" to {
        good("One 0", 1)
        DemoActivity.channel = "main"
        Folder(this, 5).use { server ->
            server.has = mapOf("main.list" to 4)
            restart()
            good("One 0", 1)
            same("an update is here for the next start", looks(0))
            restart()
            good("One 0", 1)
            hits("Which")
            shows("on its own channel")
            same(false, File(runner.targetContext.noBackupFilesDir, "releases.channel").exists(), "a channel on the disk")
        }
    },

    "updates: a channel that the server refuses keeps nobody from the app's own" to {
        good("One 0", 1)
        DemoActivity.channel = "main"
        Folder(this, 5).use { server ->
            server.has = mapOf("main.list" to 5)
            // A bucket says so when it hasn't a file, and a broken server may say anything.
            server.says = { path -> if ("/beta/" in path) "403 No" else if (path.endsWith(".next")) "500 Broken" else null }
            restart()
            good("One 0", 1)
            hits("Join beta")
            until("an update") { DemoActivity.looks.lastOrNull() == "an update is here for the next start" }
            restart()
            good("Five 0", 5)
        }
    },

    "updates: only a safe address is one" to {
        for (bad in listOf("http://example.com/", "http://127.0.0.1.example.com/", "http://127.0.0.1@example.com/", "ftp://127.0.0.2/")) {
            val said = try {
                "${Updates(runner.targetContext, bad, assets = "updates")}"
            } catch (error: IllegalArgumentException) {
                "${error.message}"
            }
            check("come over https" in said) { "$bad: $said" }
        }
        Updates(runner.targetContext, "https://example.com/updates", assets = "updates")
        for (bad in listOf("", "Main", "-a", "a/b", "..", "a".repeat(31))) {
            val said = try {
                "${Updates(runner.targetContext, "https://example.com", bad, "updates")}"
            } catch (error: IllegalArgumentException) {
                "${error.message}"
            }
            check("name of a channel" in said) { "$bad: $said" }
        }
    },

    "updates: script hears ready with weight and data, restarts on double tap, and keeps cooldown" to {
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
            hits("Read data")
            shows("Running Fixes taps")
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
        // Skipping 3 (Urgent) to 5 (Usual, "Release five") gives Urgent + newest data!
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

            // A look of native code failed a moment ago, so the script gets that answer, and the state says it too.
            server.says = { "500 Broken" }
            restart { File(runner.targetContext.noBackupFilesDir, "releases.looked").delete() }
            until("the look that fails") { "said 500" in DemoActivity.looks.last() }
            check(activity.renderer.view.words().none { it.startsWith("Failed") }) { "nobody asked yet" }
            val failed = server.asked.size
            hits("Check")
            shows("failed: the server said 500")
            shows("Failed the server said 500")
            same(failed, server.asked.size, "it wasn't asked again")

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

    "updates: repeated joins reuse the answer and ten questions exhaust the minute across engines" to {
        good("One 0", 1)
        Folder(this, 2).use { server ->
            server.answersLooks = true
            fun engine() = Updates(runner.targetContext, DemoActivity.server, "main", assets = "updates").server!!
            val first = engine()
            first.settles()
            val replies = LinkedBlockingQueue<List<Any?>>()
            fun ask(service: Server, data: String): Long {
                service.join("other", data) { replies.put(it) }
                return replies.poll(10, TimeUnit.SECONDS)!![0] as Long
            }
            same(1L, ask(first, "a"))
            val second = engine()
            same(1L, ask(second, "a"))
            same(1, server.joins.get())
            repeat(9) { same(1L, ask(second, "$it")) }
            same(1L, ask(first, "8"))
            same(2L, ask(first, "one too many"))
            same(10, server.joins.get())
        }
    },

    "updates: a new language needs the lists again and only a refusal ends a preview" to {
        good("One 0", 1)
        Folder(this, 2).use { server ->
            server.answersLooks = true
            server.has = emptyMap()
            val app = Updates(runner.targetContext, DemoActivity.server, "main", assets = "updates")
            app.language = "en"
            val service = app.server!!
            service.settles()
            val replies = LinkedBlockingQueue<List<Any?>>()
            service.join("preview/demo", "key") { replies.put(it) }
            same(0L, replies.poll(10, TimeUnit.SECONDS)!![0])
            val choices = app.channels!!
            fun look() {
                Server.forget()
                val states = LinkedBlockingQueue<UpdateState>()
                service.check { states.put(it) }
                check(states.poll(10, TimeUnit.SECONDS) != null)
            }
            look()
            same(true, server.seen.last())
            app.language = "hi"
            look()
            same(false, server.seen.last())
            server.failLook = true
            look()
            same("preview/demo", choices.asks)
            same("preview/demo", choices.joined)
            same(listOf("main.next", "main.list"), server.asked.toList())
            server.failLook = false
            server.previewOpen = false
            look()
            same("main", choices.asks)
            same(null, choices.joined)
            check(choices.choice.data == "key")
        }
    },

    "updates: a server accepts a pick and refuses another without replacing its data" to {
        good("One 0", 1)
        DemoActivity.channel = "main"
        Folder(this, 2).use { server ->
            server.answersLooks = true
            restart()
            good("One 0", 1)
            val updates = Updates(runner.targetContext, DemoActivity.server, "main", assets = "updates")
            val service = updates.server!!
            val choices = updates.channels!!
            service.settles()
            val replies = LinkedBlockingQueue<List<Any?>>()
            fun join(name: String?, data: String?): Long {
                service.join(name, data) { replies.put(it) }
                return replies.poll(10, TimeUnit.SECONDS)!![0] as Long
            }
            same(0L, join("beta", "test value"))
            until("the signed list in the look gives a ready release") { service.waits != null }
            check(server.asked.none { it.endsWith(".next") || it.endsWith(".list") || it == "list" })
            same(1L, join("other", "discard"))
            same("beta", choices.asks)
            check(choices.choice.data == "test value")
            same(listOf("main", "beta"), choices.choice.allowed)
            same(0L, join(null, null))
            check(choices.choice.data.isEmpty())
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

    "updates: on_leave waits for open_settings, never restarts in background, and restarts on idle return" to {
        good("One 0", 1)
        Folder(this, 2).use {
            restart()
            good("One 0", 1)
            same("an update is here for the next start", looks(0))
            shows("Ready important: Fixes taps")
            // Opening Android settings puts the app in background while `Permission.open_settings()` waits.
            // Returning must NOT restart before the answer arrives!
            hits("Settings")
            until("the settings") { runner.uiAutomation.rootInActiveWindow?.packageName == "com.android.settings" }
            runner.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK)
            shows("Session 0  true")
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

    "updates: clean kill before paint keeps release, native crash rolls back" to {
        good("One 0", 1)
        val runFile = File(runner.targetContext.noBackupFilesDir, "releases/run")

        // Starts a real engine with [pid] and [exitCode], stops before first paint, and clears `clean_end`
        // to simulate an OS kill (swipe/force-stop or native SIGSEGV) before the first frame.
        fun killedBeforePaint(pid: Int, exitCode: Int): Long {
            val engine = Engine(runner.targetContext)
            val done = CountDownLatch(1)
            val updates = Updates(runner.targetContext, assets = "updates").apply {
                pidOf = { pid }
                exitOf = { _, _ -> exitCode }
            }
            engine.start(
                updates,
                object : Phone {
                    override fun present(changes: ByteBuffer) {
                        engine.close()
                    }
                    override fun measure(questions: ByteBuffer): ByteBuffer {
                        val count = questions.order(java.nio.ByteOrder.LITTLE_ENDIAN).getInt(0)
                        return ByteBuffer.allocateDirect(count * 12)
                    }
                    override fun trouble(what: String) = Unit
                    override fun ended() = done.countDown()
                    override fun failed(why: Throwable) = done.countDown()
                },
            )
            // Send a window size event so the engine reaches `present` and closes before `News::Drawn`.
            val window = ByteBuffer.allocateDirect(1 + 10 * 4 + 3).order(java.nio.ByteOrder.LITTLE_ENDIAN)
                .put(9).putInt(400).putInt(800).putFloat(1f).putFloat(1f)
                .putInt(0).putInt(0).putInt(0).putInt(0).putInt(0)
                .put(0).put(0).put(0).putInt(400)
                .apply { flip() }
            engine.deliver(window)
            check(done.await(20, TimeUnit.SECONDS)) { "engine did not stop for pid $pid" }
            val number = engine.release?.number ?: 0L
            check(engine.release?.isNew == true) { "release $number should still be new on pid $pid" }
            val bytes = runFile.readBytes()
            same(52, bytes.size, "releases/run length")
            same("DRUN", String(bytes, 0, 4), "releases/run magic")
            same(0, bytes[49].toInt(), "phase is Trying before paint")
            // Simulate abrupt OS process kill where neither `ended()` nor `failed()` ran.
            bytes[50] = 0
            bytes[51] = 0
            runFile.writeBytes(bytes)
            return number
        }

        // 1. Three clean kills before first paint must NOT throw away release 2 (past TRIES = 2).
        brings(2)
        restart {
            for (pid in 401..403) {
                same(2L, killedBeforePaint(pid, 1), "clean kill $pid still tries release 2")
            }
            DemoActivity.onUpdates = { updates ->
                updates.pidOf = { 404 }
                updates.exitOf = { _, _ -> 1 }
            }
        }
        good("Two 0", 2)
        DemoActivity.onUpdates = null

        // 2. Two native crashes before first paint roll release 5 back to release 2.
        brings(5)
        restart {
            for (pid in 501..502) {
                same(5L, killedBeforePaint(pid, 2), "native crash $pid tries release 5")
            }
            DemoActivity.onUpdates = { updates ->
                updates.pidOf = { 503 }
                updates.exitOf = { _, _ -> 2 }
            }
        }
        good("Two 0", 2)
        DemoActivity.onUpdates = null
        refuses("didn't work", server(5))

        // 3. Reused PID / future start timestamp returns Unknown (0) on API 30+.
        if (android.os.Build.VERSION.SDK_INT >= 30) {
            same(0, From30.exitReason(runner.targetContext, 999_999, Long.MAX_VALUE), "unknown pid")
        }
    },

    "updates: five late crashes roll back and tell counts" to {
        good("One 0", 1)
        val runFile = File(runner.targetContext.noBackupFilesDir, "releases/run")
        Folder(this, 2).use { server ->
            restart()
            same("an update is here for the next start", looks(0))
            restart()
            good("Two 0", 2)

            var ended: Any? = null
            repeat(5) { round ->
                if (round % 2 == 0) {
                    good("Two 0", 2)
                    main { activity.engine.background() }
                } else {
                    // Leaves in the frame that shows the page, before the engine hears that it was drawn.
                    val left = CountDownLatch(1)
                    main {
                        Choreographer.getInstance().postFrameCallback(object : Choreographer.FrameCallback {
                            override fun doFrame(time: Long) {
                                val here = activity.engine !== ended && activity.renderer.view.isAttachedToWindow
                                if (!here || "Two 0" !in activity.renderer.view.words()) return Choreographer.getInstance().postFrameCallback(this)
                                activity.engine.background()
                                left.countDown()
                            }
                        })
                    }
                    check(left.await(20, TimeUnit.SECONDS)) { "the page didn't come in round $round" }
                    good("Two 0", 2)
                }
                until("run file settled in round $round") {
                    runFile.isFile && runFile.length() == 52L && runFile.readBytes()[49].toInt() == 2
                }
                CountsCore.of(activity.engine.plugins!!.app).drain()
                // Fatal engine failure AFTER settling counts as a late crash, not an early crash.
                ended = activity.engine
                activity.engine.deliver(ByteBuffer.allocateDirect(2).put(1).put(2).apply { flip() })
                until("the page in round $round") {
                    activity.window.decorView.parts().any { it is TextView && it.text.toString() == "Try again" }
                }
                hits("Try again")
            }

            good("One 0", 1)
            same(listOf(2L), activity.engine.plugins!!.app.info.undone, "undone from Rust after 5 late crashes")
            refuses("didn't work", server(2))

            // Flush any queued counts batches to the local server and check `late_crashes` and `bad <= starts`.
            val app = activity.engine.plugins!!.app
            CountsCore.of(app).run {
                drain()
                sendDue(app.info, force = true)
            }
            until("counts late_crashes received") { server.countsBodies.any { "late_crashes " in it } }
            var totalLate = 0
            var sawUndone = false
            for (body in server.countsBodies) {
                val map = body.lines().filter(String::isNotEmpty).associate {
                    it.substringBefore(' ') to it.substringAfter(' ', "")
                }
                val starts = map["starts"]?.toInt() ?: 0
                val bad = map["bad"]?.toInt() ?: 0
                check(bad <= starts) { "bad ($bad) > starts ($starts) in:\n$body" }
                if (map["release"] == "2") {
                    totalLate += map["late_crashes"]?.toInt() ?: 0
                    same("0", map["crashes"], "early crashes in\n$body")
                }
                if (body.lines().any { it == "undone 2" }) sawUndone = true
            }
            check(totalLate >= 5) { "expected at least 5 late_crashes for release 2, got $totalLate in ${server.countsBodies}" }
            check(sawUndone) { "expected undone 2 in ${server.countsBodies}" }
        }
    },

    "updates: rollback to app runs apk module without file download" to {
        good("One 0", 1)
        brings(2)
        restart()
        good("Two 0", 2)
        hits("Tap")
        good("Two 1", 2)

        // Release 6 is `drip rollback --to-app`: tiny signed list, zero module downloads.
        Folder(this, 6).use { server ->
            restart()
            same("an update is here for the next start", looks(0))
            same(listOf("list"), server.asked.toList(), "to-app must download no files")
            restart()
            good("One 1", 6)
            same(6L, activity.engine.plugins!!.app.info.release, "counts sees release 6")
            // Older releases 2 and 5 are refused because `least` is now 6.
            same(false, takes(server(2)), "release 2 stays refused after to-app")
            same(false, takes(server(5)), "release 5 stays refused after to-app")
            same(false, takes(server(6)), "release 6 is already running")
        }
    },

    "updates: 304 skips the signature check" to {
        good("One 0", 1)
        val note = File(runner.targetContext.noBackupFilesDir, "releases.looked")
        Folder(this, 2).use { server ->
            server.etagMode = "SHA-256"
            restart()
            good("One 0", 1)
            same("an update is here for the next start", looks(0))
            restart()
            good("Two 0", 2)

            val updatesObj = updates()
            val said = LinkedBlockingQueue<String>()
            fun lookOnce(): String {
                val one = Server(updatesObj, DemoActivity.server!!, File(runner.targetContext.noBackupFilesDir, "releases"), said::put)
                note.delete()
                one.begins()
                val line = said.poll(20, TimeUnit.SECONDS)!!
                one.ends()
                return line
            }

            // 1. First look on running release 2 gets 200 (`Here`) and caches the SHA-256 ETag.
            val verifiesBefore200 = Updates.verifyCalls.get()
            same("there is no update", lookOnce())
            same(0, server.returned304.get(), "first look on release 2 gets 200")
            val verifiesAfter200 = Updates.verifyCalls.get()
            check(verifiesAfter200 > verifiesBefore200) { "expected ECDSA verify on 200 ($verifiesBefore200 -> $verifiesAfter200)" }

            // 2. Second look sends `If-None-Match`, gets 304, and skips ECDSA verification completely!
            same("there is no update", lookOnce())
            same(1, server.returned304.get(), "second look got 304")
            same(verifiesAfter200, Updates.verifyCalls.get(), "304 must skip ECDSA verify")

            // 3. Hostile cookie ETag is NEVER stored or sent back.
            server.etagMode = "\"phone-cookie-999\""
            server.number = 5
            same("an update is here for the next start", lookOnce())
            restart()
            good("Five 0", 5)

            server.heads.clear()
            same("there is no update", lookOnce())
            same("there is no update", lookOnce())
            check(server.heads.none { "if-none-match" in it || "phone-cookie-999" in it }) {
                "hostile cookie ETag leaked: ${server.heads}"
            }

            // 4. Unsolicited 304 (when phone sent no `If-None-Match`) counts as a failed request, not unchanged!
            server.says = { "304 Not Modified" }
            same("no update: the server said 304", lookOnce())

            // 5. MD5 ETag (S3/R2 style) is accepted and also skips verify on 304.
            server.says = { null }
            server.etagMode = "MD5"
            server.returned304.set(0)
            same("there is no update", lookOnce())
            val verifiesBeforeMd5 = Updates.verifyCalls.get()
            same("there is no update", lookOnce())
            same(1, server.returned304.get(), "MD5 ETag got 304")
            same(verifiesBeforeMd5, Updates.verifyCalls.get(), "MD5 304 skips ECDSA verify")
        }
    },

    "updates: expired preview channel returns phone to main" to {
        good("One 0", 1)
        // `Updates` constructor refuses `preview/*` as the app build's own channel.
        val refusedOwn = try {
            Updates(runner.targetContext, server = "https://releases.example.com", channel = "preview/login-fix", assets = "updates")
            false
        } catch (_: IllegalArgumentException) {
            true
        }
        check(refusedOwn) { "Updates constructor must refuse preview/* as own channel" }

        DemoActivity.channel = "main"
        val channelFile = File(runner.targetContext.noBackupFilesDir, "releases.channel")
        Folder(this, 5).use { server ->
            server.etagMode = "SHA-256"
            server.has = mapOf("preview/login-fix.list" to "preview-2", "main.list" to 1)
            restart()
            good("One 0", 1)
            same("there is no update", looks(0))

            // Every bad preview name (empty slug, double slash, .., extra slash, uppercase, 31 chars, %) is refused.
            hits("Bad preview")
            shows("on its own channel")
            same(false, channelFile.exists(), "bad preview must not write releases.channel")

            // Join `preview/login-fix` -> fetches release 2 and persists `releases.channel`.
            Server.forget()
            server.asked.clear()
            hits("Join preview")
            shows("on preview/login-fix")
            until("preview release 2 downloaded") { DemoActivity.looks.lastOrNull() == "an update is here for the next start" }
            same("preview/login-fix", channelFile.readLines().first())
            restart()
            good("Two 0", 2)
            hits("Which")
            shows("on preview/login-fix")

            // 0. Active preview `.list` supports `ETag` / `304 Not Modified` and skips ECDSA verify
            // (`server/1` has no list on disk so `main.list` is 404).
            server.returned304.set(0)
            Server.forget()
            hits("Check")
            shows("nothing")
            val verifiesBefore304 = Updates.verifyCalls.get()
            Server.forget()
            hits("Check")
            // The screen says "nothing" since the check before, so the answer itself is what to wait for.
            until("active preview .list got 304") { server.returned304.get() == 1 }
            shows("nothing")
            same(0, Updates.verifyCalls.get() - verifiesBefore304, "304 on preview .list skips ECDSA verify")

            // 1. HTTP 404 on a preview `.list` does NOT leave the preview (could mean nothing for this build yet).
            server.has = mapOf("main.list" to 1)
            server.says = { null }
            Server.forget()
            hits("Check")
            shows("nothing")
            hits("Which")
            shows("on preview/login-fix")
            same("preview/login-fix", channelFile.readLines().first())

            // 2. HTTP 410 on `own` channel does NOT leave the joined channel.
            server.says = { path -> "410 Gone".takeIf { "/main/" in path && path.endsWith(".list") } }
            Server.forget()
            hits("Check")
            hits("Which")
            shows("on preview/login-fix")
            same("preview/login-fix", channelFile.readLines().first())

            // 3. HTTP 410 on a non-preview joined channel (`beta`) does NOT leave `beta`.
            hits("Join beta")
            shows("on beta")
            same("beta", channelFile.readLines().first())
            server.says = { path -> "410 Gone".takeIf { "/beta/" in path && path.endsWith(".list") } }
            Server.forget()
            hits("Check")
            shows("nothing")
            hits("Which")
            shows("on beta")
            same("beta", channelFile.readLines().first())

            // 4. Rejoin `preview/login-fix` via disk, cache its ETag, then HTTP 410 on `preview/login-fix`'s `.list`
            // (even with `If-None-Match` sent) leaves it and deletes `releases.channel`!
            server.has = mapOf("preview/login-fix.list" to "preview-2", "main.list" to 1)
            server.says = { null }
            channelFile.writeText("preview/login-fix\npreview/login-fix\n\n")
            restart { File(runner.targetContext.noBackupFilesDir, "releases.looked").delete() }
            good("Two 0", 2)
            until("preview etag warmed") { DemoActivity.looks.isNotEmpty() }
            server.heads.clear()
            server.says = { path -> "410 Gone".takeIf { "/preview/login-fix/" in path && path.endsWith(".list") } }
            Server.forget()
            hits("Check")
            shows("nothing")
            check(server.heads.any { "preview/login-fix/" in it && "if-none-match" in it }) {
                "expected If-None-Match before 410 Gone: ${server.heads}"
            }
            hits("Which")
            shows("on its own channel")
            same(false, channelFile.exists(), "410 on preview must delete releases.channel")

            // 5. Phone keeps preview release 2 until `main` has a higher release (5), then takes 5 without asking preview again.
            server.says = { null }
            server.has = mapOf("main.list" to 5)
            server.asked.clear()
            Server.forget()
            hits("Check")
            shows("ready urgent: Release five")
            check(server.asked.none { "preview/" in it }) { "must not poll expired preview again: ${server.asked}" }
            hits("Update")
            good("Five 0", 5)
        }
    },

    "updates: a release is taken back by the server without a key" to {
        good("One 0", 1)
        brings(2)
        restart()
        good("Two 0", 2)
        hits("Tap")
        good("Two 1", 2)
        DemoActivity.channel = "main"
        Folder(this, 5).use { server ->
            server.has = mapOf("main.list" to 5)
            restart()
            same("an update is here for the next start", looks(0))
            restart()
            good("Five 1", 5)

            // The server takes release 5 back. The phone has the code of release 2 already, and what was saved stays.
            server.has = mapOf("main.next" to "back-5-2", "main.list" to 2)
            server.asked.clear()
            restartAndLook()
            same("an update is here for the next start", looks(1))
            check(server.asked.none { it.startsWith("file") }) { "it needs no download: ${server.asked}" }
            restart()
            good("Two 1", 2)
            same(2L, activity.engine.plugins!!.app.info.release, "counts don't see release 5 any more")

            // Neither the way back nor release 5 itself comes again.
            Server.forget()
            hits("Check")
            shows("nothing")
            server.has = mapOf("main.list" to 5)
            Server.forget()
            hits("Check")
            until("release 5 is refused") { server.asked.last() == "main.list" }
            restart()
            good("Two 1", 2)
        }
    },

    "updates: a way back to the app needs no module" to {
        good("One 0", 1)
        brings(2)
        restart()
        good("Two 0", 2)
        DemoActivity.channel = "main"
        Folder(this, 2).use { server ->
            server.has = mapOf("main.next" to "back-2-app")
            restart()
            same("an update is here for the next start", looks(0))
            check(server.asked.none { it.startsWith("file") }) { "it needs no download: ${server.asked}" }
            restart()
            good("One 0", 1)
            // A new phone, or one that is back already, has nothing to do.
            restartAndLook()
            good("One 0", 1)
            same("there is no update", looks(1))
        }
    },

    "updates: a repair puts back what a bad release saved" to {
        good("One 0", 1)
        hits("Tap")
        good("One 1", 1)
        brings(2)
        restart()
        good("Two 1", 2)
        hits("Tap")
        hits("Tap")
        good("Two 3", 2)
        DemoActivity.channel = "main"
        Folder(this, 5).use { server ->
            // It's release 5 with a line that says release 2 got `taps` wrong.
            server.has = mapOf("main.list" to "repair-5")
            restart()
            same("an update is here for the next start", looks(0))
            restart()
            good("Five 1", 5)
            shows("Kept 2")
            hits("Tap")
            good("Five 2", 5)
            // It happens once.
            restart()
            good("Five 2", 5)
            shows("Kept 3")
        }
    },

    "updates: a preview that ended brings its phones back" to {
        good("One 0", 1)
        DemoActivity.channel = "main"
        val channelFile = File(runner.targetContext.noBackupFilesDir, "releases.channel")
        Folder(this, 2).use { server ->
            // Only its own channel can give a preview.
            server.has = mapOf("main.list" to "preview-2")
            restart()
            good("One 0", 1)
            looks(0)
            restart()
            good("One 0", 1)

            server.has = mapOf("preview/login-fix.list" to "preview-2")
            channelFile.writeText("preview/login-fix\npreview/login-fix\n\n")
            restartAndLook()
            until("the preview is here") { DemoActivity.looks.lastOrNull() == "an update is here for the next start" }
            restart()
            good("Two 0", 2)

            // It has ended: first the way back, and then the phone hears that it's over.
            server.has = mapOf("preview/login-fix.next" to "back-preview-2-app")
            server.says = { path -> "410 Gone".takeIf { "/preview/login-fix/" in path && path.endsWith(".list") } }
            val before = DemoActivity.looks.size
            restartAndLook()
            same("an update is here for the next start", looks(before))
            same(true, channelFile.exists(), "the way back comes first")
            restart()
            good("One 0", 1)
            restartAndLook()
            until("the phone left the preview") { !channelFile.exists() }
            good("One 0", 1)
        }
    },

    "updates: air asset downloads on demand, verifies on first decode, and redownloads if damaged on disk" to {
        val hillsBytes = runner.targetContext.assets.open("hills.png").use { it.readBytes() }
        val bellBytes = runner.targetContext.assets.open("icons/bell.png").use { it.readBytes() }
        val heroHash = AirAssets.sha256Hex(hillsBytes)
        val bellHash = AirAssets.sha256Hex(bellBytes)
        val airDir = File(runner.targetContext.noBackupFilesDir, "air_assets")

        // Block hero.png initially so we can prove the layout box is reserved BEFORE the picture arrives (no jump!).
        AirServer(this, 1).use { server ->
            val heroAsked = CountDownLatch(1)
            val heroRelease = CountDownLatch(1)
            server.onRequest = { path ->
                if (path == "files/$heroHash") {
                    heroAsked.countDown()
                    heroRelease.await(15, TimeUnit.SECONDS)
                }
            }
            // Keep metered during on-demand test so background prefetch does not race with hero.png.
            AirAssets.unmeteredOf = { false }
            restart("air_app") {
                for (name in listOf("releases", "releases.looked", "air_assets")) {
                    File(runner.targetContext.noBackupFilesDir, name).deleteRecursively()
                }
                Server.forget()
                AirAssets.forget()
                AirAssets.unmeteredOf = { false }
            }
            good("Air One", 1)
            check(heroAsked.await(15, TimeUnit.SECONDS)) { "hero.png was not asked on demand" }

            // Layout box is ALREADY non-zero before hero.png arrives, and isPictured is still false!
            val beforeRect = main {
                val part = activity.renderer.view.parts().filterIsInstance<ImagePart>().single { it.contentDescription == "Hero" }
                check(!part.isPictured) { "hero should still be waiting" }
                check(part.width > 0 && part.height > 0) { "hero box was ${part.width}x${part.height} before arrival" }
                intArrayOf(part.left, part.top, part.width, part.height)
            }
            heroRelease.countDown()

            // Once hero.png arrives, it draws with the EXACT same layout box (zero jump!).
            until("hero pictured") {
                activity.renderer.view.parts().filterIsInstance<ImagePart>()
                    .any { it.contentDescription == "Hero" && it.isPictured }
            }
            val afterRect = main {
                val part = activity.renderer.view.parts().filterIsInstance<ImagePart>().single { it.contentDescription == "Hero" }
                intArrayOf(part.left, part.top, part.width, part.height)
            }
            check(beforeRect.contentEquals(afterRect)) {
                "hero jumped from ${beforeRect.toList()} to ${afterRect.toList()}"
            }

            // Network rules: User-Agent: drip, Accept-Encoding: identity, no `.gz` ever asked for hero!
            val heroHeads = server.heads.filter { it.startsWith("files/$heroHash ") }
            check(heroHeads.size == 1) { "expected 1 hero request, got $heroHeads" }
            check("user-agent=drip" in heroHeads[0] && "accept-encoding=identity" in heroHeads[0]) {
                "wrong headers: ${heroHeads[0]}"
            }
            check(server.asked.none { it.endsWith("$heroHash.gz") }) { "asked .gz for picture: ${server.asked}" }

            // Two paths sharing the same file (`extra.png` and `shared.png` both hash to bellHash) download ONLY ONCE!
            hits("Show Extra")
            until("extra and shared pictured") {
                val parts = activity.renderer.view.parts().filterIsInstance<ImagePart>()
                parts.any { it.contentDescription == "Extra" && it.isPictured } &&
                    parts.any { it.contentDescription == "Shared" && it.isPictured }
            }
            same(1, server.asked.count { it == "files/$bellHash" }, "shared picture downloaded once")
            check(server.maxConcurrent.get() <= 1) { "concurrent picture downloads: ${server.maxConcurrent.get()}" }

            // Damage hero.png on disk between two starts (simulating a new process by clearing `AirAssets.verified`).
            // On the next start, SHA-256 detects the damage BEFORE decoding, deletes it, and re-downloads cleanly!
            val cachedHero = File(airDir, heroHash)
            check(cachedHero.isFile) { "cached hero missing" }
            val corrupted = hillsBytes.copyOf().also { it[it.size / 2] = (it[it.size / 2].toInt() xor 0xff).toByte() }
            server.asked.clear()
            server.onRequest = {}
            restart("air_app") {
                cachedHero.writeBytes(corrupted)
                AirAssets.verified.clear()
                AirAssets.unmeteredOf = { false }
            }
            good("Air One", 1)
            until("re-downloaded hero pictured") {
                activity.renderer.view.parts().filterIsInstance<ImagePart>()
                    .any { it.contentDescription == "Hero" && it.isPictured }
            }
            same(1, server.asked.count { it == "files/$heroHash" }, "damaged file was re-downloaded")
            check(cachedHero.readBytes().contentEquals(hillsBytes)) { "re-downloaded bytes did not restore hero" }
        }
    },

    "updates: air asset refuses bad hash, wrong length, resumes cut, and survives full disk" to {
        val hillsBytes = runner.targetContext.assets.open("hills.png").use { it.readBytes() }
        val heroHash = AirAssets.sha256Hex(hillsBytes)
        val airDir = File(runner.targetContext.noBackupFilesDir, "air_assets")

        // Too-many-pixels check in `Pictures` (5000x5000 = 25 MP > 16 MP cap, and side > 16384).
        same(false, Pictures.fitsPixels(5000, 5000), "25 MP rejected")
        same(false, Pictures.fitsPixels(16_385, 1), "side > 16384 rejected")
        val giantPng = byteArrayOf(
            0x89.toByte(), 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a,
            0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
            0x00, 0x00, 0x13, 0x88.toByte(), 0x00, 0x00, 0x13, 0x88.toByte(),
            0x08, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        )
        same(null, Pictures.decode(giantPng, 100, soft = false), "giant picture refused")

        AirServer(this, 1).use { server ->
            // 1. Hostile wrong hash on arrival: refused, stays blank, nothing written to `<heroHash>`.
            val wrongBytes = hillsBytes.copyOf().also { it[0] = (it[0].toInt() xor 0xff).toByte() }
            server.overrideBytes = { if (it == "files/$heroHash") wrongBytes else null }
            restart("air_app") {
                for (name in listOf("releases", "releases.looked", "air_assets")) {
                    File(runner.targetContext.noBackupFilesDir, name).deleteRecursively()
                }
                Server.forget()
                AirAssets.forget()
                AirAssets.unmeteredOf = { false }
            }
            good("Air One", 1)
            until("wrong hash requested") { server.asked.contains("files/$heroHash") }
            android.os.SystemClock.sleep(300)
            check(!File(airDir, heroHash).exists()) { "wrong-hash file must not be saved" }
            check(main { activity.renderer.view.parts().filterIsInstance<ImagePart>().single { it.contentDescription == "Hero" }.isPictured }.not())

            // 2. Hostile too-long response (signed size + 32 bytes): refused.
            server.asked.clear()
            server.overrideBytes = { if (it == "files/$heroHash") hillsBytes + ByteArray(32) { 7 } else null }
            main { activity.engine.online() }
            until("too-long requested") { server.asked.contains("files/$heroHash") }
            android.os.SystemClock.sleep(300)
            check(!File(airDir, heroHash).exists()) { "too-long file must not be saved" }

            // 3. Hostile too-short response: refused.
            server.asked.clear()
            server.overrideBytes = { if (it == "files/$heroHash") hillsBytes.copyOf(hillsBytes.size / 2) else null }
            main { activity.engine.online() }
            until("too-short requested") { server.asked.contains("files/$heroHash") }
            android.os.SystemClock.sleep(300)
            check(!File(airDir, heroHash).exists()) { "too-short file must not be saved" }

            // 4. Cut and resumed via `Range` (also covers power-loss after writing `.part` and stale `.new`!):
            // First write a stale `.new` file (power loss before rename) and cut the download at 512 bytes.
            airDir.mkdirs()
            File(airDir, "$heroHash.part").delete()
            val staleNew = File(airDir, "$heroHash.new").apply { writeBytes(byteArrayOf(1, 2, 3)) }
            server.asked.clear()
            server.heads.clear()
            server.overrideBytes = { null }
            server.cutAt = { if (it == "files/$heroHash") 512 else Int.MAX_VALUE }
            main { activity.engine.online() }
            until("cut download attempted") { server.asked.contains("files/$heroHash") }
            until("partial file on disk") { File(airDir, "$heroHash.part").let { it.isFile && it.length() == 512L } }
            check(!File(airDir, heroHash).exists()) { "incomplete file must not be committed" }

            // Second try resumes from byte 512 with `Range: bytes=512-` and draws!
            server.cutAt = { Int.MAX_VALUE }
            main { activity.engine.online() }
            until("resumed hero pictured") {
                activity.renderer.view.parts().filterIsInstance<ImagePart>()
                    .any { it.contentDescription == "Hero" && it.isPictured }
            }
            check(server.heads.any { it.startsWith("files/$heroHash ") && "range=bytes=512-" in it }) {
                "expected Range resume from 512, heads=${server.heads}"
            }
            check(!File(airDir, "$heroHash.part").exists()) { ".part should be deleted after commit" }

            // 5. Power loss leaving a corrupted `.part` recovers cleanly on the next start; stale `.new` is evicted.
            restart("air_app") {
                File(airDir, heroHash).delete()
                File(airDir, "$heroHash.part").writeBytes(ByteArray(200) { 0x55 })
                staleNew.writeBytes(byteArrayOf(9, 9, 9))
                AirAssets.verified.clear()
                AirAssets.unmeteredOf = { false }
            }
            good("Air One", 1)
            until("stale .new evicted on shown") { !staleNew.exists() }
            // Corrupted `.part` fails SHA-256 and gets deleted on first try, then succeeds cleanly on retry.
            until("corrupt .part deleted") { !File(airDir, "$heroHash.part").exists() }
            main { activity.engine.online() }
            until("recovered hero pictured") {
                activity.renderer.view.parts().filterIsInstance<ImagePart>()
                    .any { it.contentDescription == "Hero" && it.isPictured }
            }

            // 6. Full / unwritable disk (`air_assets` path blocked by a regular file): picture stays empty, app runs fine!
            restart("air_app") {
                airDir.deleteRecursively()
                airDir.writeText("not a directory")
                AirAssets.verified.clear()
                AirAssets.unmeteredOf = { false }
            }
            good("Air One", 1)
            android.os.SystemClock.sleep(300)
            check(DemoActivity.troubles.isEmpty()) { "full disk caused trouble: ${DemoActivity.troubles}" }
            airDir.delete()
        }
    },

    "updates: air asset prefetches unmetered after shown, asks 404 once, and cancels on undo" to {
        val hillsBytes = runner.targetContext.assets.open("hills.png").use { it.readBytes() }
        val bellBytes = runner.targetContext.assets.open("icons/bell.png").use { it.readBytes() }
        val heroHash = AirAssets.sha256Hex(hillsBytes)
        val bellHash = AirAssets.sha256Hex(bellBytes)
        val slowHash = AirAssets.sha256Hex(makeAirTestBmp(0x80))
        val airDir = File(runner.targetContext.noBackupFilesDir, "air_assets")

        // 1. First start offline (no server): picture stays blank with reserved box and zero crash!
        DemoActivity.server = null
        restart("air_app") {
            for (name in listOf("releases", "releases.looked", "air_assets")) {
                File(runner.targetContext.noBackupFilesDir, name).deleteRecursively()
            }
            Server.forget()
            AirAssets.forget()
        }
        good("Air One", 1)
        main {
            val part = activity.renderer.view.parts().filterIsInstance<ImagePart>().single { it.contentDescription == "Hero" }
            check(!part.isPictured && part.width > 0 && part.height > 0) { "offline hero box wrong" }
        }

        // 2. Server returns 404 for hero: asked AT MOST ONCE per process, then retried once on `online()`!
        AirServer(this, 1).use { server ->
            server.statusOf = { if (it == "files/$heroHash") "404 No" else null }
            AirAssets.unmeteredOf = { false }
            restart("air_app") {
                for (name in listOf("releases", "releases.looked", "air_assets")) {
                    File(runner.targetContext.noBackupFilesDir, name).deleteRecursively()
                }
                Server.forget()
                AirAssets.forget()
                AirAssets.unmeteredOf = { false }
            }
            good("Air One", 1)
            until("first 404") { server.asked.count { it == "files/$heroHash" } == 1 }
            // Restarting the activity in the same process does NOT ask the server again for the 404 file!
            restart("air_app") { AirAssets.unmeteredOf = { false } }
            good("Air One", 1)
            android.os.SystemClock.sleep(300)
            same(1, server.asked.count { it == "files/$heroHash" }, "404 asked at most once in process")

            // Once the server has it AND `online()` fires, it retries and draws!
            server.statusOf = { null }
            main { activity.engine.online() }
            until("hero pictured after online") {
                activity.renderer.view.parts().filterIsInstance<ImagePart>()
                    .any { it.contentDescription == "Hero" && it.isPictured }
            }

            // 3. Metered network does NOT prefetch off-screen `extra.png` (`bellHash`); unmetered DOES after `shown()`!
            android.os.SystemClock.sleep(300)
            check(!File(airDir, bellHash).exists()) { "metered network must not prefetch off-screen picture" }
            AirAssets.unmeteredOf = { true }
            main { activity.engine.online() }
            until("unmetered prefetched bell") { File(airDir, bellHash).isFile }
            check(server.maxConcurrent.get() <= 1) { "concurrent downloads during prefetch" }

            // 4. Release 3 is undone while its picture (`slow.bmp`) is on its way:
            // Download is cancelled cleanly, phone rolls back to release 1, and release 3's `.part`/files are evicted!
            server.number = 3
            DemoActivity.looks = CopyOnWriteArrayList()
            restart("air_app") {
                File(runner.targetContext.noBackupFilesDir, "releases.looked").delete()
                Server.forget()
            }
            until("release 3 downloaded") { DemoActivity.looks.any { "an update is here" in it } }

            val slowStarted = CountDownLatch(1)
            val slowUnblock = CountDownLatch(1)
            server.onRequest = { path ->
                if (path == "files/$slowHash") {
                    slowStarted.countDown()
                    slowUnblock.await(15, TimeUnit.SECONDS)
                }
            }
            // Start release 3 once: two crashes before `Updates.ready()` while `slow.bmp` is in flight undo it!
            // `DemoActivity.failed` sees `engine.goesBack` and automatically starts the next try, then rolls back.
            restart("air_app") { AirAssets.unmeteredOf = { false } }
            repeat(2) { round ->
                until("Air Three shown round $round") {
                    activity.engine.release?.number == 3L && "Air Three" in activity.renderer.view.words()
                }
                check(slowStarted.await(10, TimeUnit.SECONDS)) { "slow.bmp did not start downloading" }
                val previousEngine = activity.engine
                hits("Crash")
                until("engine restarted after crash round $round") { activity.engine !== previousEngine }
            }
            slowUnblock.countDown()
            good("Air One", 1)
            // After fallback release 1 calls `shown()`, release 3's `slowHash` is evicted while release 1's `heroHash` stays!
            until("slow evicted") {
                !File(airDir, slowHash).exists() && !File(airDir, "$slowHash.part").exists()
            }
            check(File(airDir, heroHash).isFile) { "release 1 hero must stay after rollback eviction" }
        }
    },
)

/** Matches the 4x4 24-bit BMP written by `tools/apk` for `air_app` test releases. */
private fun makeAirTestBmp(fill: Int): ByteArray {
    val header = byteArrayOf(
        'B'.code.toByte(), 'M'.code.toByte(), 102, 0, 0, 0, 0, 0, 0, 0, 54, 0, 0, 0,
        40, 0, 0, 0, 4, 0, 0, 0, 4, 0, 0, 0, 1, 0, 24, 0,
        0, 0, 0, 0, 48, 0, 0, 0, 0x13, 0x0b, 0, 0, 0x13, 0x0b, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0,
    )
    return header + ByteArray(48) { fill.toByte() }
}

/** Local HTTP server serving `air_server/<number>` with per-request hooks for hostile `air_assets` tests. */
private class AirServer(private val world: World, @Volatile var number: Int) : AutoCloseable {
    private val socket = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    val asked = CopyOnWriteArrayList<String>()
    @Volatile var answersLooks = false
    @Volatile var previewOpen = true
    @Volatile var failLook = false
    val joins = AtomicInteger()
    val seen = CopyOnWriteArrayList<Boolean>()
    val heads = CopyOnWriteArrayList<String>()
    private val inFlight = AtomicInteger()
    val maxConcurrent = AtomicInteger()

    @Volatile var statusOf: (String) -> String? = { null }
    @Volatile var overrideBytes: (String) -> ByteArray? = { null }
    @Volatile var cutAt: (String) -> Int = { Int.MAX_VALUE }
    @Volatile var onRequest: (String) -> Unit = {}

    init {
        Thread {
            while (true) {
                val client = try {
                    socket.accept()
                } catch (_: java.io.IOException) {
                    break
                }
                Thread {
                    try {
                        client.use(::serve)
                    } catch (_: java.io.IOException) {
                    }
                }.apply { isDaemon = true }.start()
            }
        }.apply { isDaemon = true }.start()
        DemoActivity.server = "http://127.0.0.1:${socket.localPort}/air"
    }

    private fun serve(client: Socket) {
        val reader = client.getInputStream().bufferedReader()
        val first = reader.readLine() ?: return
        val path = first.split(" ").getOrNull(1)?.removePrefix("/air/") ?: return
        val headers = generateSequence { reader.readLine().takeIf(String::isNotEmpty) }
            .associate { it.substringBefore(": ").lowercase() to it.substringAfter(": ") }
        heads += "$path $headers"
        asked += path
        val isPicture = path.startsWith("files/") && !path.endsWith(".gz")
        if (isPicture) {
            val now = inFlight.incrementAndGet()
            while (true) {
                val prev = maxConcurrent.get()
                if (now <= prev || maxConcurrent.compareAndSet(prev, now)) break
            }
        }
        try {
            onRequest(path)
            val out = client.getOutputStream()
            statusOf(path)?.let { code ->
                out.write("HTTP/1.1 $code\r\nContent-Length: 0\r\n\r\n".toByteArray())
                return
            }
            val bytes = overrideBytes(path) ?: try {
                world.runner.context.assets.open("air_server/$number/$path").use { it.readBytes() }
            } catch (_: FileNotFoundException) {
                out.write("HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n".toByteArray())
                return
            }
            val from = headers["range"]?.removePrefix("bytes=")?.removeSuffix("-")?.toIntOrNull() ?: 0
            val start = if (from in 0 until bytes.size) from else 0
            val limit = cutAt(path)
            val toSend = minOf(limit, bytes.size - start)
            val head = StringBuilder()
            if (start > 0) {
                head.append("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes $start-${bytes.size - 1}/${bytes.size}\r\n")
            } else {
                head.append("HTTP/1.1 200 OK\r\n")
            }
            // Announce full remaining length so a cut connection behaves like a real mid-stream drop.
            head.append("Content-Length: ${bytes.size - start}\r\n\r\n")
            out.write(head.toString().toByteArray())
            out.write(bytes, start, toSend)
            out.flush()
        } finally {
            if (isPicture) inFlight.decrementAndGet()
        }
    }

    override fun close() = socket.close()
}
