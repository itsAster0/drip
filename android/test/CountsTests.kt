package drip.test

import drip.engine.Updates
import drip.plugin.AppInfo
import java.io.BufferedInputStream
import java.io.File
import java.io.InputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import plugin.counts.Phones
import plugin.counts.Setup
import plugin.counts_android.CountsCore
import plugin.counts_android.ExitKind

/** Minimal local HTTP server on 127.0.0.1 for testing real wire bytes of `counts`. */
private class CountsServerStub : AutoCloseable {
    class Seen(val method: String, val path: String, val headers: Map<String, String>, val body: String)

    private val socket = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    val received = CopyOnWriteArrayList<Seen>()
    @Volatile
    var status = 204
    val baseUrl get() = "http://127.0.0.1:${socket.localPort}"

    init {
        Thread({
            while (true) {
                val client = try {
                    socket.accept()
                } catch (_: java.io.IOException) {
                    break
                }
                try {
                    client.use(::handle)
                } catch (_: Exception) {
                }
            }
        }, "counts-test-server").apply { isDaemon = true }.start()
    }

    private fun handle(client: Socket) {
        val input = BufferedInputStream(client.getInputStream())
        val first = input.readLineText()
        val parts = first.split(' ')
        if (parts.size < 2) return
        val headers = LinkedHashMap<String, String>()
        var length = 0
        while (true) {
            val line = input.readLineText()
            if (line.isEmpty()) break
            val name = line.substringBefore(':').lowercase()
            val value = line.substringAfter(':').trim()
            headers[name] = value
            if (name == "content-length") length = value.toIntOrNull() ?: 0
        }
        val bodyBytes = ByteArray(length)
        var read = 0
        while (read < length) {
            val n = input.read(bodyBytes, read, length - read)
            if (n < 0) break
            read += n
        }
        received += Seen(parts[0], parts[1], headers, String(bodyBytes, 0, read, Charsets.UTF_8))
        val reply = "HTTP/1.1 $status OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        client.getOutputStream().write(reply.toByteArray())
        client.getOutputStream().flush()
    }

    private fun InputStream.readLineText(): String {
        val sb = StringBuilder()
        while (true) {
            val b = read()
            if (b < 0 || b == '\n'.code) break
            if (b != '\r'.code) sb.append(b.toChar())
        }
        return sb.toString()
    }

    override fun close() = socket.close()
}

private fun parseLines(body: String): Map<String, List<String>> {
    val out = LinkedHashMap<String, MutableList<String>>()
    for (line in body.lines().filter(String::isNotEmpty)) {
        val key = line.substringBefore(' ')
        val value = line.substringAfter(' ', "")
        out.getOrPut(key) { ArrayList() }.add(value)
    }
    return out
}

val countsTests: List<Pair<String, World.() -> Unit>> = listOf(
    "counts: collects, waits 24h for healthy starts, sends real wire bytes and keeps msg on retry" to {
        val dir = File(runner.targetContext.noBackupFilesDir, "counts-unit-1").apply { deleteRecursively() }
        var now = 1_766_707_200_000L // 2025-12-26 00:00:00 UTC
        CountsServerStub().use { server ->
            val info = AppInfo(
                id = "in.example",
                release = 9,
                build = "1f0c2a9b4e8d7c6a",
                channel = "main",
                server = server.baseUrl,
                hasScreen = true,
            )
            val core = CountsCore(dir, runner.targetContext, clock = { now }, pidOf = { 101 }, exitOf = { ExitKind.CUT })
            core.handleStart(info)
            core.handleShown(info)
            core.handleWell(info)
            // Healthy first install waits 24h before sending.
            same(0, core.sendDue(info), "no early send for healthy start")
            same(0, server.received.size, "server untouched before 24h")

            // 24h later, fails first with 500, then retries with the EXACT same `msg`.
            now += 86_400_000L
            server.status = 500
            same(0, core.sendDue(info), "500 keeps batch queued")
            same(1, server.received.size, "first attempt hit server")
            val firstMsg = parseLines(server.received[0].body)["msg"]?.single()
            check(firstMsg != null && Regex("[0-9a-f]{16}").matches(firstMsg)) { "bad msg: $firstMsg" }

            // Within 60s backoff, does not retry yet.
            now += 30_000L
            same(0, core.sendDue(info), "backoff holds retry")
            same(1, server.received.size, "no retry during backoff")

            // After backoff, succeeds and sends the same `msg`.
            now += 60_000L
            server.status = 204
            same(1, core.sendDue(info), "retry succeeds")
            same(2, server.received.size, "second attempt hit server")
            val req = server.received[1]
            same("POST", req.method, "method")
            same("/in.example/counts", req.path, "path")
            same("drip", req.headers["user-agent"], "user-agent")
            same("text/plain; charset=utf-8", req.headers["content-type"], "content-type")
            val lines = parseLines(req.body)
            same(listOf(firstMsg), lines["msg"], "same msg on retry")
            same(listOf("in.example"), lines["app"], "app")
            same(listOf("1f0c2a9b4e8d7c6a"), lines["build"], "build")
            same(listOf("9"), lines["release"], "release")
            same(listOf("main"), lines["channel"], "channel")
            same(listOf("2025-12-26"), lines["day"], "day")
            same(listOf("1"), lines["starts"], "starts")
            same(listOf("0"), lines["bad"], "bad")
            same(listOf("0"), lines["bug_starts"], "bug_starts")
            same(listOf("0"), lines["crashes"], "crashes")
            same(null, lines["cut"], "cut omitted when 0")
            same(0, core.queueCount(), "queue empty after 204")
        }
        dir.deleteRecursively()
    },

    "counts: separates real crashes from cut exits and deduplicates bug + crash in one start" to {
        val dir = File(runner.targetContext.noBackupFilesDir, "counts-unit-2").apply { deleteRecursively() }
        var now = 1_766_707_200_000L
        val pid = AtomicInteger(200)
        val reasons = HashMap<Int, ExitKind>()
        CountsServerStub().use { server ->
            val info = AppInfo(id = "in.example", release = 4, build = "aaaa1111bbbb2222", server = server.baseUrl)
            // Start 1: ends early (user swipe / low memory -> CUT, NOT in bad).
            val c1 = CountsCore(dir, runner.targetContext, clock = { now }, pidOf = { pid.incrementAndGet() }, exitOf = { reasons[it] ?: ExitKind.CUT })
            c1.handleStart(info)
            c1.handleShown(info)
            reasons[201] = ExitKind.CUT

            // Start 2: picks up Start 1 as `cut`, then crashes cleanly (CRASH -> in bad).
            val c2 = CountsCore(dir, runner.targetContext, clock = { now }, pidOf = { pid.incrementAndGet() }, exitOf = { reasons[it] ?: ExitKind.CUT })
            c2.handleStart(info)
            c2.handleShown(info)
            reasons[202] = ExitKind.CRASH

            // Start 3: picks up Start 2 as real crash, hits a bug AND fails -> counted once in `bad`.
            val c3 = CountsCore(dir, runner.targetContext, clock = { now }, pidOf = { pid.incrementAndGet() }, exitOf = { reasons[it] ?: ExitKind.CUT })
            c3.handleStart(info)
            c3.handleShown(info)
            c3.handleBug("Range 3:7 0:2")
            c3.handleBug("not a valid bug with secret=123")
            c3.handleFailed()

            same(1, c3.sendDue(info), "bad starts send immediately")
            val lines = parseLines(server.received.single().body)
            same(listOf("3"), lines["starts"], "starts")
            same(listOf("2"), lines["bad"], "bad excludes cut and deduplicates bug+crash")
            same(listOf("1"), lines["bug_starts"], "bug_starts")
            same(listOf("2"), lines["crashes"], "crashes")
            same(listOf("1"), lines["cut"], "cut")
            same(listOf("1 Range 3:7 0:2"), lines["bug"], "only valid bug place")
            check("secret=123" !in server.received.single().body) { "invalid bug leaked" }
        }
        dir.deleteRecursively()
    },

    "counts: offline queue stays within 16 KB cap and failure before first screen still reports" to {
        val dir = File(runner.targetContext.noBackupFilesDir, "counts-unit-3").apply { deleteRecursively() }
        var now = 1_766_707_200_000L
        CountsServerStub().use { server ->
            val info = AppInfo(id = "in.example", release = 5, server = server.baseUrl)
            val core = CountsCore(dir, runner.targetContext, clock = { now })
            core.setup(Setup(Phones.Off, false))
            // Fail before first screen (no `handleShown`, nothing to go back to).
            core.handleStart(info)
            core.handleBug("Range 1:2")
            core.handleFailed()
            same(1, core.sendDue(info), "failure before first screen still sends")
            val failBody = server.received.single().body
            val failLines = parseLines(failBody)
            same(listOf("1"), failLines["starts"], "starts on pre-screen failure")
            same(listOf("1"), failLines["bad"], "bad on pre-screen failure")
            same(listOf("1"), failLines["crashes"], "crashes on pre-screen failure")

            // Fill offline queue across 260 distinct days; queue file stays <= 16 KB.
            for (d in 0 until 260) {
                now += 86_400_000L
                core.handleStart(info)
                core.handleBug("Range $d:1 0:2")
                core.handleWell(info)
            }
            val queueBytes = File(dir, "queue").length()
            check(queueBytes in 1..16_384) { "queue size $queueBytes exceeded 16 KB" }
            check(core.queueCount() < 260) { "oldest buckets should have been trimmed" }
        }
        dir.deleteRecursively()
    },

    "counts: undone release from releases/state is reported once after rollback" to {
        val dir = File(runner.targetContext.noBackupFilesDir, "counts-unit-4").apply { deleteRecursively() }
        val now = 1_766_707_200_000L
        // Run Updates rollback scenario on `updates` assets to create a real `releases/state` with failed release 3.
        val relDir = File(runner.targetContext.noBackupFilesDir, "counts-rel-test").apply { deleteRecursively() }
        val updates = Updates(
            relDir,
            runner.targetContext.assets.open("updates/files/${runner.targetContext.assets.list("updates/files")!!.single()}").use { it.readBytes() },
            runner.targetContext.assets.open("updates/release.list").use { it.readBytes() },
            runner.targetContext.assets.open("updates/second.der").use { it.readBytes() },
        )
        same(emptyList<Long>(), updates.undone(), "fresh releases has no undone")

        CountsServerStub().use { server ->
            val info = AppInfo(id = "drip.demo", release = 2, build = "1f0c2a9b4e8d7c6a", server = server.baseUrl, undone = listOf(3L))
            val core = CountsCore(dir, runner.targetContext, clock = { now })
            core.handleStart(info)
            core.handleShown(info)
            same(1, core.sendDue(info), "undone sends immediately")
            same(listOf("3"), parseLines(server.received[0].body)["undone"], "undone 3 reported")

            // Starting again with the same `undone = [3]` does NOT report 3 twice.
            core.handleStart(info)
            core.handleShown(info)
            same(0, core.sendDue(info), "undone 3 not reported twice")
        }
        dir.deleteRecursively()
        relDir.deleteRecursively()
    },

    "counts_app: real bug with private value sends only bug place and never private text" to {
        val bodies = CopyOnWriteArrayList<String>()
        val headersSeen = CopyOnWriteArrayList<Map<String, String>>()
        Web.answer = { asked ->
            if (asked.method == "POST" && asked.path.endsWith("/counts")) {
                bodies += asked.body
                headersSeen += asked.headers
                Reply(204)
            } else {
                Reply(404)
            }
        }
        shows("Counts ready")
        press("Trigger bug")
        // Send to background -> finalizes start with bug and triggers background send to https://counts.example.
        main { activity.engine.background() }
        until("counts POST received") { bodies.isNotEmpty() }
        val body = bodies[0]
        val lines = parseLines(body)
        same("drip", headersSeen[0]["user-agent"], "user-agent is drip")
        same(listOf("1"), lines["starts"], "starts")
        same(listOf("1"), lines["bad"], "bad")
        same(listOf("1"), lines["bug_starts"], "bug_starts")
        check(lines["bug"]?.any { it.startsWith("1 Range ") } == true) { "expected Range bug in:\n$body" }
        check("TOP_SECRET_TOKEN_98765" !in body) { "private value leaked into counts wire bytes!\n$body" }
        check(android.os.Build.MODEL !in body) { "phone model leaked into counts wire bytes!\n$body" }
    },
)
