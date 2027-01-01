package drip.test

import android.os.Looper
import android.util.Log
import drip.plugin.AppInfo
import drip.plugin.AppObserver
import java.io.BufferedInputStream
import java.io.File
import java.io.InputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.security.KeyStore
import java.security.ProviderException
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import plugin.counts.Phones
import plugin.counts_android.CountsCore
import plugin.counts_android.ExitKind
import plugin.counts_android.PhoneId

/** Minimal local HTTP server on 127.0.0.1 for testing real wire bytes of `counts`. */
private class CountsServerStub : AutoCloseable {
    class Seen(val method: String, val path: String, val headers: Map<String, String>, val body: String)

    private val socket = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    val received = CopyOnWriteArrayList<Seen>()
    @Volatile
    var status = 204
    @Volatile
    var statusFor: ((Seen) -> Int)? = null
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
        val seen = Seen(parts[0], parts[1], headers, String(bodyBytes, 0, read, Charsets.UTF_8))
        received += seen
        val code = statusFor?.invoke(seen) ?: status
        val reply = "HTTP/1.1 $code OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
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
    "counts-loopback: the release server accepts a memory failure without a phone id" to {
        val dir = File(runner.targetContext.noBackupFilesDir, "counts-loopback").apply { deleteRecursively() }
        CountsServerStub().use { stub ->
            val url = runner.countsPort?.let { "http://127.0.0.1:$it" } ?: stub.baseUrl
            val info = AppInfo(id = "in.example", release = 1, server = url)
            val core = CountsCore(dir, runner.targetContext)
            core.begin(Phones.Off, false, 86_400_000, 60_000, 3_600_000, 10_000)
            core.onStart(info)
            core.onShown(info)
            core.onMemory(2, warned = true, lowered = true)
            core.onBug("Memory 3:7" + " 12345:12345".repeat(31), "1")
            core.onWell(info)
            core.drain()
            same(1, core.sendDue(info), "accepted")
            if (runner.countsPort == null) {
                val lines = parseLines(stub.received.single().body)
                same(listOf("96 1"), lines["mem_peak"])
                same(null, lines["id"])
            }
        }
        dir.deleteRecursively()
    },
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
            val core = CountsCore(dir, runner.targetContext, clock = { now }, pidOf = { 101 }, exitOf = { _, _ -> ExitKind.CUT })
            core.begin(Phones.Month, false, 86_400_000, 60_000, 3_600_000, 10_000)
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
            same("/ext/counts/in.example", req.path, "path")
            same("drip", req.headers["user-agent"], "user-agent")
            same("text/plain; charset=utf-8", req.headers["content-type"], "content-type")
            val lines = parseLines(req.body)
            same(listOf(firstMsg), lines["msg"], "same msg on retry")
            same(listOf("in.example"), lines["app"], "app")
            same(listOf("1f0c2a9b4e8d7c6a"), lines["build"], "build")
            same(listOf("9"), lines["release"], "release")
            same(listOf("main"), lines["channel"], "channel")
            same(listOf("2025-12-26"), lines["day"], "day")
            val id = lines["id"]?.single()
            check(id != null && Regex("[0-9a-f]{32}").matches(id)) { "bad default id: $id" }
            same(listOf("keystore"), lines["id_source"], "default id_source is keystore")
            same(parseLines(server.received[0].body)["id"], lines["id"], "same id on retry")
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
            val c1 = CountsCore(dir, runner.targetContext, clock = { now }, pidOf = { pid.incrementAndGet() }, exitOf = { pidSeen, _ -> reasons[pidSeen] ?: ExitKind.CUT })
            c1.begin(Phones.Month, false, 86_400_000, 60_000, 3_600_000, 10_000)
            c1.handleStart(info)
            c1.handleShown(info)
            c1.onMemory(1, warned = true, lowered = true)
            c1.onMemory(3, warned = true, lowered = true)
            c1.drain()
            reasons[201] = ExitKind.CUT

            // Start 2: picks up Start 1 as `cut`, then crashes cleanly (CRASH -> in bad).
            val c2 = CountsCore(dir, runner.targetContext, clock = { now }, pidOf = { pid.incrementAndGet() }, exitOf = { pidSeen, _ -> reasons[pidSeen] ?: ExitKind.CUT })
            c2.begin(Phones.Month, false, 86_400_000, 60_000, 3_600_000, 10_000)
            c2.handleStart(info)
            c2.handleShown(info)
            reasons[202] = ExitKind.CRASH

            // Start 3: picks up Start 2 as real crash, hits a bug AND fails -> counted once in `bad`.
            val c3 = CountsCore(dir, runner.targetContext, clock = { now }, pidOf = { pid.incrementAndGet() }, exitOf = { pidSeen, _ -> reasons[pidSeen] ?: ExitKind.CUT })
            c3.begin(Phones.Month, false, 86_400_000, 60_000, 3_600_000, 10_000)
            c3.handleStart(info)
            c3.handleShown(info)
            c3.handleBug("Memory 2:5")
            c3.handleBug("Memory 2:5")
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
            same(listOf("1 Memory 2:5", "1 Range 3:7 0:2"), lines["bug"], "only valid bug places")
            same(listOf("1"), lines["mem_warn"], "one warning per start through a cut")
            same(listOf("1"), lines["mem_over"], "one hard failure per start")
            same(listOf("1"), lines["mem_lower"], "lowered")
            same(listOf("128 1"), lines["mem_peak"], "the highest sample survives restart")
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
            core.begin(Phones.Off, false, 86_400_000, 60_000, 3_600_000, 10_000)
            // Fail before first screen (no `handleShown`, nothing to go back to).
            core.handleStart(info)
            core.handleBug("Range 1:2")
            core.handleFailed()
            same(1, core.sendDue(info), "failure before first screen still sends")
            val failBody = server.received.single().body
            val failLines = parseLines(failBody)
            same(null, failLines["id"], "phones.Off omits id")
            same(null, failLines["id_source"], "phones.Off omits id_source")
            same(false, File(dir, "salt").exists(), "phones.Off creates no salt")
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
        CountsServerStub().use { server ->
            val info = AppInfo(id = "drip.demo", release = 2, build = "1f0c2a9b4e8d7c6a", server = server.baseUrl, undone = listOf(3L))
            val core = CountsCore(dir, runner.targetContext, clock = { now })
            core.begin(Phones.Month, false, 86_400_000, 60_000, 3_600_000, 10_000)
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
    },

    "counts_app: real bug with private value sends only bug place and never private text" to {
        val bodies = CopyOnWriteArrayList<String>()
        val headersSeen = CopyOnWriteArrayList<Map<String, String>>()
        Web.answer = { asked ->
            if (asked.method == "POST" && asked.path.startsWith("/ext/counts/")) {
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
        same(listOf("32 1"), lines["mem_peak"], "real start reports the smallest band")
        same("drip", headersSeen[0]["user-agent"], "user-agent is drip")
        same(listOf("1"), lines["starts"], "starts")
        same(listOf("1"), lines["bad"], "bad")
        same(listOf("1"), lines["bug_starts"], "bug_starts")
        val firstId = lines["id"]?.single()
        check(firstId != null && Regex("[0-9a-f]{32}").matches(firstId)) { "missing id in:\n$body" }
        same(listOf("keystore"), lines["id_source"], "keystore id_source")
        check(lines["bug"]?.any { it.startsWith("1 Range ") } == true) { "expected Range bug in:\n$body" }
        check("TOP_SECRET_TOKEN_98765" !in body) { "private value leaked into counts wire bytes!\n$body" }
        check(android.os.Build.MODEL !in body) { "phone model leaked into counts wire bytes!\n$body" }
    },

    "counts: phones Off, Month (month boundary, offline days, wrong clock) and Always" to {
        val dir = File(runner.targetContext.noBackupFilesDir, "counts-id-modes").apply { deleteRecursively() }
        val alias = "drip-counts-test-modes"
        val phoneId = PhoneId(dir, alias)
        phoneId.delete()
        val dec15 = 1_765_756_800_000L // 2025-12-15 00:00:00 UTC
        val dec31 = 1_767_222_000_000L // 2025-12-31 23:00:00 UTC
        val jan03 = 1_767_441_600_000L // 2026-01-03 12:00:00 UTC
        val y1970 = 86_400_000L        // 1970-01-02 00:00:00 UTC (wrong clock in past)
        val y2099 = 4_085_164_800_000L // 2099-06-15 00:00:00 UTC (wrong clock in future)
        var now = dec31
        CountsServerStub().use { server ->
            val info = AppInfo(id = "in.example", release = 1, server = server.baseUrl)
            val core = CountsCore(dir, runner.targetContext, clock = { now }, phoneId = phoneId)

            // 1. Phones.Off: no id, no id_source, no salt, no Keystore key.
            core.begin(Phones.Off, false, 86_400_000, 60_000, 3_600_000, 10_000)
            core.handleStart(info)
            core.handleShown(info)
            core.handleBug("Range 1:1")
            core.handleWell(info)
            same(1, core.sendDue(info, force = true), "Off sends")
            val offLines = parseLines(server.received.last().body)
            same(null, offLines["id"], "Off omits id")
            same(null, offLines["id_source"], "Off omits id_source")
            same(false, phoneId.hasSalt(), "Off creates no salt")
            same(false, phoneId.hasKeystoreKey(), "Off creates no Keystore key")

            // 2. Phones.Month: Dec 31 collected offline + Jan 3 collected, BOTH sent on Jan 3.
            core.begin(Phones.Month, false, 86_400_000, 60_000, 3_600_000, 10_000)
            now = dec31
            core.handleStart(info)
            core.handleShown(info)
            core.handleBug("Range 2:1")
            core.handleWell(info)
            now = jan03
            core.handleStart(info)
            core.handleShown(info)
            core.handleBug("Range 3:1")
            core.handleWell(info)
            now = dec15
            core.handleStart(info)
            core.handleShown(info)
            core.handleBug("Range 4:1")
            core.handleWell(info)
            // Send all three while current clock is Jan 3!
            now = jan03
            same(3, core.sendDue(info, force = true), "all three month buckets sent on Jan 3")
            val bDec31 = parseLines(server.received[1].body)
            val bJan03 = parseLines(server.received[2].body)
            val bDec15 = parseLines(server.received[3].body)
            same(listOf("2025-12-31"), bDec31["day"], "dec31 day")
            same(listOf("2026-01-03"), bJan03["day"], "jan03 day")
            same(listOf("2025-12-15"), bDec15["day"], "dec15 day")
            val idDec31 = bDec31["id"]?.single()!!
            val idJan03 = bJan03["id"]?.single()!!
            val idDec15 = bDec15["id"]?.single()!!
            same(listOf("keystore"), bDec31["id_source"], "dec31 keystore")
            same(listOf("keystore"), bJan03["id_source"], "jan03 keystore")
            same(idDec31, idDec15, "Dec 31 and Dec 15 share December's id even when sent on Jan 3")
            check(idDec31 != idJan03) { "Dec 31 ($idDec31) must differ from Jan 3 ($idJan03)" }
            same(true, phoneId.hasSalt(), "salt exists")
            same(true, phoneId.hasKeystoreKey(), "Keystore key exists")

            // 3. Wrong clock (1970 and 2099): uses bucket's day period cleanly.
            now = y1970
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 5:1"); core.handleWell(info)
            now = y2099
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 6:1"); core.handleWell(info)
            now = jan03
            same(2, core.sendDue(info, force = true), "wrong-clock buckets sent")
            val id1970 = parseLines(server.received[4].body)["id"]?.single()!!
            val id2099 = parseLines(server.received[5].body)["id"]?.single()!!
            check(Regex("[0-9a-f]{32}").matches(id1970)) { "bad 1970 id: $id1970" }
            check(Regex("[0-9a-f]{32}").matches(id2099)) { "bad 2099 id: $id2099" }
            check(id1970 != idDec31 && id1970 != idJan03 && id1970 != id2099) { "wrong-clock periods must differ" }

            // 4. Phones.Always: Dec 31 and Jan 3 share the exact same id.
            core.begin(Phones.Always, false, 86_400_000, 60_000, 3_600_000, 10_000)
            now = dec31
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 7:1"); core.handleWell(info)
            now = jan03
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 8:1"); core.handleWell(info)
            same(2, core.sendDue(info, force = true), "Always buckets sent")
            val always1 = parseLines(server.received[6].body)["id"]?.single()!!
            val always2 = parseLines(server.received[7].body)["id"]?.single()!!
            same(always1, always2, "Always keeps same id across months")
            check(always1 != idDec31 && always1 != idJan03) { "Always period differs from Month" }

            // 5. Switching to Phones.Off deletes salt and Keystore key immediately.
            core.begin(Phones.Off, false, 86_400_000, 60_000, 3_600_000, 10_000)
            same(false, phoneId.hasSalt(), "Phones.Off deletes salt")
            same(false, phoneId.hasKeystoreKey(), "Phones.Off deletes Keystore key")
        }
        phoneId.delete()
        dir.deleteRecursively()
    },

    "counts: falls back to random hmac when Android Keystore fails" to {
        val dir = File(runner.targetContext.noBackupFilesDir, "counts-id-fallback").apply { deleteRecursively() }
        val phoneId = PhoneId(dir, "drip-counts-test-fb", keystoreMac = { throw ProviderException("keystore unavailable") })
        val dec31 = 1_767_222_000_000L
        val jan03 = 1_767_441_600_000L
        var now = dec31
        CountsServerStub().use { server ->
            val info = AppInfo(id = "in.example", release = 2, server = server.baseUrl)
            val core = CountsCore(dir, runner.targetContext, clock = { now }, phoneId = phoneId)
            core.begin(Phones.Month, false, 86_400_000, 60_000, 3_600_000, 10_000)
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 1:1"); core.handleWell(info)
            now = jan03
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 2:1"); core.handleWell(info)
            same(2, core.sendDue(info, force = true), "fallback sends both months")
            val r1 = parseLines(server.received[0].body)
            val r2 = parseLines(server.received[1].body)
            same(listOf("random"), r1["id_source"], "fallback id_source is random")
            same(listOf("random"), r2["id_source"], "fallback id_source is random for jan")
            val id1 = r1["id"]?.single()!!
            val id2 = r2["id"]?.single()!!
            check(Regex("[0-9a-f]{32}").matches(id1)) { "bad fallback id1: $id1" }
            check(Regex("[0-9a-f]{32}").matches(id2)) { "bad fallback id2: $id2" }
            check(id1 != id2) { "fallback monthly id must rotate across months" }

            // Same month before opt-out reproduces exact same fallback id.
            now = dec31
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 3:1"); core.handleWell(info)
            same(1, core.sendDue(info, force = true), "repeat month sent")
            same(id1, parseLines(server.received[2].body)["id"]?.single(), "same fallback id within month")

            // Opt-out deletes salt so re-enabling generates a fresh fallback id.
            core.allow(false)
            same(false, phoneId.hasSalt(), "allow(false) deletes fallback salt")
            core.allow(true)
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 4:1"); core.handleWell(info)
            same(1, core.sendDue(info, force = true), "post opt-in sent")
            val idAfter = parseLines(server.received[3].body)["id"]?.single()!!
            check(idAfter != id1) { "re-enabling after allow(false) must generate a new id" }
        }
        phoneId.delete()
        dir.deleteRecursively()
    },

    "counts: ask true records, creates and sends nothing until allow(true), and allow(false) wipes everything" to {
        val dir = File(runner.targetContext.noBackupFilesDir, "counts-ask-gate").apply { deleteRecursively() }
        val alias = "drip-counts-test-ask"
        val phoneId = PhoneId(dir, alias)
        phoneId.delete()
        val now = 1_767_222_000_000L
        CountsServerStub().use { server ->
            val info = AppInfo(id = "in.example", release = 3, server = server.baseUrl)
            // 1. Cold install crash before settings/onShown: nothing written or sent.
            val cold = CountsCore(dir, runner.targetContext, clock = { now }, phoneId = phoneId)
            cold.handleStart(info)
            cold.handleFailed()
            same(0, cold.sendDue(info, force = true), "cold crash before settings sends nothing")
            same(false, File(dir, "open").exists(), "no open file on cold crash")
            same(false, File(dir, "queue").exists(), "no queue file on cold crash")
            same(false, phoneId.hasSalt(), "no salt on cold crash")
            same(false, phoneId.hasKeystoreKey(), "no Keystore key on cold crash")

            // 2. ask = true: starts, bugs, failures all ignored until allow(true).
            val core = CountsCore(dir, runner.targetContext, clock = { now }, phoneId = phoneId)
            core.begin(Phones.Month, true, 86_400_000, 60_000, 3_600_000, 10_000)
            same(false, core.isAllowed(), "allowed is false before consent")
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 1:1"); core.handleWell(info)
            core.handleStart(info); core.handleFailed()
            same(0, core.sendDue(info, force = true), "nothing sent before allow(true)")
            same(0, server.received.size, "server received nothing before allow(true)")
            same(false, File(dir, "open").exists(), "no open file before allow(true)")
            same(false, File(dir, "queue").exists(), "no queue file before allow(true)")
            same(false, phoneId.hasSalt(), "no salt before allow(true)")
            same(false, phoneId.hasKeystoreKey(), "no Keystore key before allow(true)")

            // 3. allow(true): now records, creates id, and sends.
            core.allow(true)
            same(true, core.isAllowed(), "allowed is true after allow(true)")
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 2:1"); core.handleWell(info)
            same(1, core.sendDue(info, force = true), "sends after allow(true)")
            val id1 = parseLines(server.received.single().body)["id"]?.single()!!
            same(true, phoneId.hasSalt(), "salt exists after send")
            same(true, phoneId.hasKeystoreKey(), "Keystore key exists after send")

            // Queue another batch without sending yet, then opt out with allow(false).
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 3:1"); core.handleWell(info)
            same(1, core.queueCount(), "queued before allow(false)")
            core.allow(false)
            same(false, core.isAllowed(), "allowed is false after allow(false)")
            same(0, core.queueCount(), "queue cleared on allow(false)")
            same(false, File(dir, "open").exists(), "open deleted on allow(false)")
            same(false, File(dir, "alive").exists(), "alive deleted on allow(false)")
            same(false, File(dir, "queue").exists(), "queue file deleted on allow(false)")
            same(false, phoneId.hasSalt(), "salt deleted on allow(false)")
            same(false, phoneId.hasKeystoreKey(), "Keystore key deleted on allow(false)")
            same(0, core.sendDue(info, force = true), "nothing sent after allow(false)")

            // 4. Re-enabling generates a brand-new id.
            core.allow(true)
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 4:1"); core.handleWell(info)
            same(1, core.sendDue(info, force = true), "sends after re-enabling")
            val id2 = parseLines(server.received[1].body)["id"]?.single()!!
            check(id1 != id2) { "expected fresh id after wipe, got $id1 again" }
        }
        phoneId.delete()
        dir.deleteRecursively()
    },

    "counts: measures real Android Keystore keygen and HMAC timing" to {
        val dir = File(runner.targetContext.noBackupFilesDir, "counts-ks-bench").apply { deleteRecursively() }
        val phoneId = PhoneId(dir, "drip-counts-bench-key")
        val coldMs = LongArray(5)
        val warmUs = LongArray(25)
        var w = 0
        for (round in 0 until 5) {
            phoneId.delete()
            val t0 = System.nanoTime()
            val v0 = phoneId.idFor(Phones.Month, "in.example", "2026-12-26")
            coldMs[round] = (System.nanoTime() - t0) / 1_000_000L
            check(v0 != null && v0.source == "keystore") { "expected keystore in bench, got ${v0?.source}" }
            for (i in 0 until 5) {
                val tw = System.nanoTime()
                val vw = phoneId.idFor(Phones.Month, "in.example", "2026-12-26")
                warmUs[w++] = (System.nanoTime() - tw) / 1_000L
                same(v0!!.hex, vw?.hex, "warm id matches cold")
            }
        }
        coldMs.sort()
        warmUs.sort()
        val msg = "keystore cold_ms(min=${coldMs.first()}, med=${coldMs[2]}, max=${coldMs.last()}) " +
            "warm_us(min=${warmUs.first()}, med=${warmUs[12]}, max=${warmUs.last()})"
        Log.i("drip-counts-bench", msg)
        phoneId.delete()
        dir.deleteRecursively()
    },

    "counts_app: allow(false) wipes keystore key and salt, allow(true) rotates id" to {
        val bodies = CopyOnWriteArrayList<String>()
        Web.answer = { asked ->
            if (asked.method == "POST" && asked.path.startsWith("/ext/counts/")) {
                bodies += asked.body
                Reply(204)
            } else {
                Reply(404)
            }
        }
        shows("Counts ready")
        press("Trigger bug")
        main { activity.engine.background() }
        until("first counts POST received") { bodies.size >= 1 }
        val id1 = parseLines(bodies[0])["id"]?.single()
        check(id1 != null && Regex("[0-9a-f]{32}").matches(id1)) { "missing id1 in:\n${bodies[0]}" }

        // Opt out from Drip script: Keystore alias and salt are removed immediately.
        press("Allow off")
        shows("Counts denied")
        val saltFile = File(runner.targetContext.noBackupFilesDir, "counts/salt")
        same(false, saltFile.exists(), "salt removed after Allow off")
        val hasKey = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }.containsAlias(PhoneId.ALIAS)
        same(false, hasKey, "Keystore key removed after Allow off")

        // Opt back in from Drip script and force-send next bug batch -> fresh id != id1.
        press("Allow on")
        shows("Counts allowed")
        val core = CountsCore.of(activity.engine.plugins!!.app)
        core.drain()
        core.handleStart(activity.engine.plugins!!.app.info)
        core.handleShown(activity.engine.plugins!!.app.info)
        core.handleBug("Range 9:1")
        core.handleWell(activity.engine.plugins!!.app.info)
        same(1, core.sendDue(activity.engine.plugins!!.app.info, force = true), "second POST sent")
        until("second counts POST received") { bodies.size >= 2 }
        val id2 = parseLines(bodies[1])["id"]?.single()
        check(id2 != null && Regex("[0-9a-f]{32}").matches(id2)) { "missing id2 in:\n${bodies[1]}" }
        check(id1 != id2) { "expected rotated id after Allow off/on, got $id1 twice" }
    },

    "counts_app: AppObserver onBug runs off main thread, carries no private or text values and guards exceptions" to {
        val bugs = CopyOnWriteArrayList<String>()
        val offMain = AtomicBoolean(false)
        val app = activity.engine.plugins!!.app
        same("drip.demo", app.info.id, "app.info.id built lazily")
        same(true, app.info.hasScreen, "app.info.hasScreen is true")
        // First observer throws to prove exceptions are guarded and never block other observers or the app.
        app.observe(object : AppObserver {
            override fun onBug(bug: String, release: String) {
                throw IllegalStateException("observer boom")
            }
        })
        app.observe(object : AppObserver {
            override fun onBug(bug: String, release: String) {
                offMain.set(Looper.myLooper() != Looper.getMainLooper())
                bugs += bug
            }
        })
        shows("Counts ready")
        press("Trigger bug")
        until("observer heard bug") { bugs.isNotEmpty() }
        val seen = bugs.single()
        same(true, offMain.get(), "onBug must run off the main thread")
        check(Regex("[A-Za-z][A-Za-z0-9]*( [0-9]+:[0-9]+){0,32}").matches(seen)) { "unexpected bug text: $seen" }
        check("TOP_SECRET_TOKEN_98765" !in seen) { "private value reached AppObserver.onBug: $seen" }
        check("ready" !in seen) { "script text reached AppObserver.onBug: $seen" }
        // Verify stable R8-safe failure kinds (never obfuscated class names or exception messages).
        same("Engine", activity.engine.failureKind(IllegalStateException("secret")), "IllegalStateException -> Engine")
        same("OutOfMemory", activity.engine.failureKind(OutOfMemoryError("secret")), "OOM -> OutOfMemory")
        same("StackOverflow", activity.engine.failureKind(StackOverflowError()), "SOE -> StackOverflow")
        same("UnsatisfiedLink", activity.engine.failureKind(UnsatisfiedLinkError("lib")), "ULE -> UnsatisfiedLink")
        same("Security", activity.engine.failureKind(SecurityException("denied")), "SE -> Security")
        same("Error", activity.engine.failureKind(AssertionError("boom")), "Error -> Error")
        same("Runtime", activity.engine.failureKind(RuntimeException("secret")), "other -> Runtime")
    },

    "counts: worker catches Throwable, drops 400/413/422, keeps 401/403/404/429/500, sticky keystore, late ask and shared folder" to {
        val dir = File(runner.targetContext.noBackupFilesDir, "counts-review-fixes").apply { deleteRecursively() }
        var now = 1_767_222_000_000L

        // 1. Worker queue catches Throwable (RuntimeException, SecurityException, AssertionError) and keeps running.
        val qCore = CountsCore(dir, runner.targetContext, clock = { now })
        val ranAfter = AtomicBoolean(false)
        qCore.enqueue { throw SecurityException("boom 1") }
        qCore.enqueue { throw AssertionError("boom 2") }
        qCore.enqueue { ranAfter.set(true) }
        qCore.drain()
        same(true, ranAfter.get(), "worker kept running after SecurityException and AssertionError")

        // 2. Sticky keystore source: once a phone uses Keystore, a later Keystore failure sends no id instead of switching to random.
        val ksDir = File(dir, "sticky").apply { deleteRecursively() }
        var ksWorks = true
        val stickyId = PhoneId(ksDir, "drip-counts-sticky", keystoreMac = { input ->
            if (!ksWorks) throw ProviderException("transient keystore outage")
            java.security.MessageDigest.getInstance("SHA-256").digest(input)
        })
        CountsServerStub().use { server ->
            val info = AppInfo(id = "in.example", release = 1, server = server.baseUrl)
            val core = CountsCore(ksDir, runner.targetContext, clock = { now }, phoneId = stickyId)
            core.begin(Phones.Month, false, 86_400_000, 60_000, 3_600_000, 10_000)
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 1:1"); core.handleWell(info)
            same(1, core.sendDue(info, force = true), "initial keystore batch sent")
            val r0 = parseLines(server.received[0].body)
            val ksHex = r0["id"]?.single()!!
            same(listOf("keystore"), r0["id_source"], "initial source is keystore")

            // Transient Keystore failure -> batch sent WITHOUT id or id_source (never random).
            ksWorks = false
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 2:1"); core.handleWell(info)
            same(1, core.sendDue(info, force = true), "batch without id still sent")
            val r1 = parseLines(server.received[1].body)
            same(null, r1["id"], "keystore outage omits id")
            same(null, r1["id_source"], "keystore outage omits id_source")

            // Keystore recovers -> exact same keystore id resumes.
            ksWorks = true
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 3:1"); core.handleWell(info)
            same(1, core.sendDue(info, force = true), "recovered keystore batch sent")
            val r2 = parseLines(server.received[2].body)
            same(listOf(ksHex), r2["id"], "recovered keystore id matches original")
            same(listOf("keystore"), r2["id_source"], "recovered source is keystore")
        }

        // 3. Drop permanent rejections (400, 413, 422) so batch behind sends; keep on 401, 403, 404, 429, 500.
        for (dropCode in intArrayOf(400, 413, 422)) {
            val dDir = File(dir, "drop-$dropCode").apply { deleteRecursively() }
            CountsServerStub().use { server ->
                var attempt = 0
                server.statusFor = { if (++attempt == 1) dropCode else 204 }
                val info = AppInfo(id = "in.example", release = 1, server = server.baseUrl)
                val core = CountsCore(dDir, runner.targetContext, clock = { now })
                core.begin(Phones.Off, false, 86_400_000, 60_000, 3_600_000, 10_000)
                core.handleStart(info); core.handleShown(info); core.handleBug("Range 1:1"); core.handleWell(info)
                now += 86_400_000L
                core.handleStart(info); core.handleShown(info); core.handleBug("Range 2:1"); core.handleWell(info)
                same(2, core.queueCount(), "two batches queued before $dropCode")
                same(1, core.sendDue(info, force = true), "batch behind $dropCode succeeded")
                same(2, server.received.size, "both batches attempted for $dropCode")
                same(0, core.queueCount(), "dropped $dropCode and sent next -> queue empty")
            }
        }
        for (keepCode in intArrayOf(401, 403, 404, 429, 500)) {
            val kDir = File(dir, "keep-$keepCode").apply { deleteRecursively() }
            CountsServerStub().use { server ->
                server.status = keepCode
                val info = AppInfo(id = "in.example", release = 1, server = server.baseUrl)
                val core = CountsCore(kDir, runner.targetContext, clock = { now })
                core.begin(Phones.Off, false, 86_400_000, 60_000, 3_600_000, 10_000)
                core.handleStart(info); core.handleShown(info); core.handleBug("Range 1:1"); core.handleWell(info)
                same(0, core.sendDue(info, force = true), "$keepCode does not count as sent")
                same(1, core.queueCount(), "$keepCode keeps batch queued")
            }
        }

        // 4a. Late settings(ask = true) after first screen wipes previously recorded queue, open and id.
        val lateDir = File(dir, "late-ask").apply { deleteRecursively() }
        val lateId = PhoneId(lateDir, "drip-counts-late-ask").apply { delete() }
        CountsServerStub().use { server ->
            val info = AppInfo(id = "in.example", release = 1, server = server.baseUrl)
            val core = CountsCore(lateDir, runner.targetContext, clock = { now }, phoneId = lateId)
            core.begin(Phones.Month, false, 86_400_000, 60_000, 3_600_000, 10_000)
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 1:1"); core.handleWell(info)
            same(1, core.queueCount(), "recorded before late settings")
            core.awaitSettings()
            core.onSync(info)
            same(0, server.received.size, "a new module never inherits permission to send")
            core.begin(Phones.Month, true, 86_400_000, 60_000, 3_600_000, 10_000)
            same(false, core.isAllowed(), "disallowed after late ask=true")
            same(0, core.queueCount(), "late ask=true cleared queue")
            same(false, File(lateDir, "open").exists(), "late ask=true deleted open")
            same(false, File(lateDir, "queue").exists(), "late ask=true deleted queue")
            same(false, lateId.hasSalt(), "late ask=true deleted salt")
            same(0, core.sendDue(info, force = true), "late ask=true sends nothing")
        }

        // 4b. Unreadable/corrupt meta is treated as not allowed; allow(false) survives meta write failure via empty denied marker.
        val badMetaDir = File(dir, "bad-meta").apply { deleteRecursively(); mkdirs() }
        File(badMetaDir, "meta").writeText("corrupt-garbage-without-keys")
        val badMetaCore = CountsCore(badMetaDir, runner.targetContext, clock = { now })
        same(false, badMetaCore.isAllowed(), "corrupt meta must not fall back to allowed")

        val unreadableDir = File(dir, "unreadable-meta").apply { deleteRecursively(); mkdirs() }
        File(unreadableDir, "meta").mkdirs()
        val unreadableCore = CountsCore(unreadableDir, runner.targetContext, clock = { now })
        same(false, unreadableCore.isAllowed(), "unreadable meta must not fall back to allowed")

        val fullDiskDir = File(dir, "full-disk").apply { deleteRecursively(); mkdirs() }
        val fdCore = CountsCore(fullDiskDir, runner.targetContext, clock = { now })
        fdCore.begin(Phones.Off, false, 86_400_000, 60_000, 3_600_000, 10_000)
        same(true, fdCore.isAllowed(), "allowed before full-disk opt-out")
        // Block meta.new write by placing a directory there so saveMetaLocked() fails as on a full disk.
        File(fullDiskDir, "meta.new").mkdirs()
        fdCore.allow(false)
        same(true, File(fullDiskDir, "denied").exists(), "empty denied marker created on allow(false)")
        val reloaded = CountsCore(fullDiskDir, runner.targetContext, clock = { now })
        same(false, reloaded.isAllowed(), "opt-out survives via denied marker even when meta write fails")

        // 5. CountsCore.of shares one instance per folder across separate App/Engine instances.
        val appA = drip.plugin.App(runner.targetContext)
        val appB = drip.plugin.App(runner.targetContext)
        check(CountsCore.of(appA) === CountsCore.of(appB)) { "CountsCore.of must share one instance per folder" }

        lateId.delete()
        dir.deleteRecursively()
    },

    "counts: late crash after onWell sends late_crashes without breaking bad <= starts" to {
        val dir = File(runner.targetContext.noBackupFilesDir, "counts-late-crash").apply { deleteRecursively() }
        var now = 1_767_222_000_000L
        val pid = AtomicInteger(300)
        val reasons = HashMap<Int, Pair<Long, ExitKind>>()
        val exitOf: (Int, Long) -> ExitKind = { oldPid, startedAt ->
            val record = reasons[oldPid]
            if (record != null && record.first >= startedAt) record.second else ExitKind.CUT
        }
        CountsServerStub().use { server ->
            val info = AppInfo(id = "in.example", release = 6, build = "1f0c2a9b4e8d7c6a", channel = "main", server = server.baseUrl)
            // Start 1 settles (`onWell`), sends healthy batch, then crashes later in the process.
            val first = CountsCore(dir, runner.targetContext, clock = { now }, pidOf = { pid.incrementAndGet() }, exitOf = exitOf)
            first.begin(Phones.Off, false, 86_400_000, 60_000, 3_600_000, 10_000)
            first.handleStart(info)
            first.handleShown(info)
            first.handleWell(info)
            same(true, File(dir, "alive").exists(), "alive marker written at onWell")
            same(1, first.sendDue(info, force = true), "healthy start sent first")
            reasons[301] = (now + 15_000L) to ExitKind.CRASH

            // Start 2 sees `alive` from pid 301 with crash after start time -> sends late_crashes 1 with starts 0
            // without waiting for the 24h healthy interval (past the 60s min-gap cooldown).
            now += 65_000L
            val second = CountsCore(dir, runner.targetContext, clock = { now }, pidOf = { pid.incrementAndGet() }, exitOf = exitOf)
            second.begin(Phones.Off, false, 86_400_000, 60_000, 3_600_000, 10_000)
            second.handleStart(info)
            second.handleShown(info)
            same(1, second.sendDue(info), "late crash sends immediately")
            val lateLines = parseLines(server.received[1].body)
            same(listOf("0"), lateLines["starts"], "late crash batch has starts 0")
            same(listOf("0"), lateLines["bad"], "late crash batch keeps bad <= starts")
            same(listOf("0"), lateLines["crashes"], "late crash batch keeps crashes 0")
            same(listOf("1"), lateLines["late_crashes"], "late_crashes reported")

            // Start 2 settles, then an older exit timestamp for its reused pid must NOT count as a crash.
            second.handleWell(info)
            reasons[302] = (now - 1_000L) to ExitKind.CRASH
            now += 65_000L
            val third = CountsCore(dir, runner.targetContext, clock = { now }, pidOf = { pid.incrementAndGet() }, exitOf = exitOf)
            third.begin(Phones.Off, false, 86_400_000, 60_000, 3_600_000, 10_000)
            third.handleStart(info)
            third.handleShown(info)
            same(0, third.sendDue(info), "stale timestamp before start is ignored")

            // In-process fatal failure after onWell also records a late crash.
            third.handleWell(info)
            third.handleFailed()
            same(1, third.sendDue(info, force = true), "in-process failure after onWell sends late_crashes")
            val inProcessLines = parseLines(server.received[2].body)
            same(listOf("1"), inProcessLines["late_crashes"], "in-process late crash reported")
        }
        dir.deleteRecursively()
    },

    "counts: own id waits for allow, is sent as id_source own, nil returns to random and allow(false) deletes it" to {
        val dir = File(runner.targetContext.noBackupFilesDir, "counts-own-id").apply { deleteRecursively() }
        val alias = "drip-counts-test-own-id"
        val phoneId = PhoneId(dir, alias, keystoreMac = { input ->
            java.security.MessageDigest.getInstance("SHA-256").digest(input)
        })
        phoneId.delete()
        val now = 1_767_222_000_000L
        CountsServerStub().use { server ->
            val info = AppInfo(id = "in.example", release = 3, server = server.baseUrl)
            val core = CountsCore(dir, runner.targetContext, clock = { now }, phoneId = phoneId)
            core.begin(Phones.Month, true, 86_400_000, 60_000, 3_600_000, 10_000)
            core.setId("shop-42")
            same(false, File(dir, "own_id").exists(), "own id is not written before allow")
            core.allow(true)
            same(true, File(dir, "own_id").exists(), "own id saved after allow")
            same(false, phoneId.hasSalt(), "own id is never mixed with the random salt")
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 1:1"); core.handleWell(info)
            same(1, core.sendDue(info, force = true), "own id batch sent")
            val first = parseLines(server.received[0].body)
            same(listOf("shop-42"), first["id"], "own id on the wire")
            same(listOf("own"), first["id_source"], "id_source own")
            same(false, phoneId.hasSalt(), "sending own id creates no random salt")

            // Invalid ids are ignored: over 64 characters and control characters.
            core.setId("x".repeat(65))
            core.setId("bad\nid")
            core.setId("")
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 2:1"); core.handleWell(info)
            same(1, core.sendDue(info, force = true), "still own id after invalid set_id")
            same(listOf("shop-42"), parseLines(server.received[1].body)["id"], "invalid ids kept the old own id")

            // The longest allowed own id is used unchanged.
            val longest = "a".repeat(64)
            core.setId(longest)
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 3:1"); core.handleWell(info)
            same(1, core.sendDue(info, force = true), "64 character own id sent")
            same(listOf(longest), parseLines(server.received[2].body)["id"], "64 characters fit")

            // nil goes back to the phone's random id.
            core.setId(null)
            same(false, File(dir, "own_id").exists(), "nil deletes the own id")
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 4:1"); core.handleWell(info)
            same(1, core.sendDue(info, force = true), "random id batch sent")
            val back = parseLines(server.received[3].body)
            check(Regex("[0-9a-f]{32}").matches(back["id"]?.single() ?: "")) { "expected random id, got ${back["id"]}" }
            same(listOf("keystore"), back["id_source"], "back to random/keystore id")

            // allow(false) deletes the own id, and re-enabling does not bring it back.
            core.setId("shown-name")
            same(true, File(dir, "own_id").exists(), "own id exists before opt-out")
            core.allow(false)
            same(false, File(dir, "own_id").exists(), "allow(false) deletes own id")
            core.allow(true)
            same(false, File(dir, "own_id").exists(), "allow(true) does not restore deleted own id")
            core.handleStart(info); core.handleShown(info); core.handleBug("Range 5:1"); core.handleWell(info)
            same(1, core.sendDue(info, force = true), "random id after opt-out")
            same(listOf("keystore"), parseLines(server.received[4].body)["id_source"], "random id after opt-out")
            // No backup, log or queue file holds the own id.
            for (name in listOf("meta", "queue", "open", "alive")) {
                val file = File(dir, name)
                if (file.isFile) check("shop-42" !in file.readText()) { "$name leaked the own id" }
            }
        }
        phoneId.delete()
        dir.deleteRecursively()
    },
)
