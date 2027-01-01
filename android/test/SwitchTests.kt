package drip.test

import drip.plugin.App
import drip.plugin.AppInfo
import drip.plugin.Outlet
import plugin.counts.Phones
import plugin.counts_android.CountsCore
import plugin.switches.Value
import plugin.switches_android.SwitchesAnswer
import plugin.switches_android.readSwitches
import java.io.ByteArrayOutputStream
import java.io.File
import java.math.BigInteger
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.MessageDigest
import kotlin.random.Random

private fun le(bits: Long) = ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN).putLong(bits).array()
private fun name(text: String) = byteArrayOf(text.length.toByte()) + text.encodeToByteArray()

private fun entry(key: String, kind: Int, data: ByteArray, share: Int = 100, rule: String = ""): ByteArray {
    val bytes = rule.encodeToByteArray()
    return name(key) + share.toByte() + le(bytes.size.toLong()).copyOf(2) + bytes +
        kind.toByte() + le(data.size.toLong()).copyOf(2) + data
}

private fun fileOf(vararg items: ByteArray) = ByteArrayOutputStream().apply {
    write("DSW1".encodeToByteArray())
    write(items.size)
    write(0)
    for (item in items) write(item)
}.toByteArray()

/** Nobody listens to what the plugin tells. */
private object Silent : Outlet {
    override fun answer(call: Long, results: List<Any?>) = Unit
    override fun happened(event: String, inputs: List<Any?>) = Unit
    override fun trouble(why: String) = Unit
}

val switchTests: List<Pair<String, World.() -> Unit>> = listOf(
    "switch_app: a signed release asks after a real update look" to {
        val paths = java.util.concurrent.CopyOnWriteArrayList<String>()
        Web.answer = { request ->
            paths += request.path
            if (request.path.startsWith("/ext/switches/")) Reply(200, fileOf(entry("paused", 1, byteArrayOf(1))))
            else Reply(404)
        }
        restart { drip.demo.DemoActivity.server = "https://in.example/" }
        until("switches after the update look") { "Orders paused" in activity.renderer.view.words() }
        same("/ext/switches/drip.demo", paths.last())
        check(paths.first().endsWith(".list")) { "look order: $paths" }
        same(1L, activity.engine.release?.number)
    },
    "switch_app: a new release leaves a missing server and its values behind" to {
        val info = AppInfo("in.example", server = "https://in.example")
        Web.answer = { Reply(200, fileOf(
            entry("heading", 4, "Harbour".encodeToByteArray()),
            entry("paused", 1, byteArrayOf(1))
        )) }
        activity.engine.plugins!!.app.syncNow(info)
        until("override") { "Orders paused" in activity.renderer.view.words() }
        Web.answer = { Reply(404) }
        activity.engine.plugins!!.app.syncNow(info)
        val updates = drip.engine.Updates(runner.targetContext, assets = "switch_app")
        val next = updates.look({ want, piece ->
            val bytes = runner.context.assets.open("switch_server/${want.path}").use { it.readBytes() }
            val rest = bytes.copyOfRange(want.from.toInt(), bytes.size)
            piece(want.from, rest, rest.size)
            drip.engine.Came(drip.engine.Came.BODY)
        })
        check(next != null) { "no second release" }
        restart()
        until("a fresh name and a changed type") {
            val words = activity.renderer.view.words()
            activity.engine.release?.number == 2L && "Stops" in words && "Open" in words
        }
    },
    "switch_app: a look, rotation, resume, restart and an empty answer" to {
        fun shows(first: String, live: String) = until("$first and $live") {
            val words = activity.renderer.view.words()
            first in words && live in words
        }
        val info = AppInfo("in.example", server = "https://in.example/root/")
        fun look() = activity.engine.plugins!!.app.syncNow(info)
        val good = fileOf(
            entry("heading", 4, "Harbour".encodeToByteArray()),
            entry("paused", 1, byteArrayOf(1), rule = "android 8..")
        )
        val app = drip.demo.DemoActivity.engine(runner.targetContext, "switch_app")
        fun runJob() {
            val end = java.util.concurrent.LinkedBlockingQueue<String>()
            app.job("main.Read", 20_000) { end += it ?: "done" }
            same("done", end.poll(20, java.util.concurrent.TimeUnit.SECONDS))
        }
        shows("Stops", "Open")
        // A switch uses the release chance and sends no count, even before consent.
        val counts = CountsCore.of(activity.engine.plugins!!.app)
        counts.begin(Phones.Month, true, 86_400_000, 60_000, 3_600_000, 10_000)
        same(false, counts.isAllowed())
        val requests = java.util.concurrent.CopyOnWriteArrayList<Asked>()
        Web.answer = { requests += it; Reply(200, good) }
        look()
        shows("Stops", "Orders paused")
        runJob()
        shows("Job Stops", "Orders paused")
        val only = requests.single()
        same("GET", only.method)
        same("/root/ext/switches/in.example", only.path)
        same("", only.body)
        same("", only.cookies)
        same("drip", only.headers["user-agent"])
        same("identity", only.headers["accept-encoding"])
        same(null, only.headers["authorization"])
        turn(true)
        shows("Stops", "Orders paused")
        main { activity.engine.background(); activity.engine.active() }
        recreate()
        shows("Stops", "Orders paused")
        for (reply in listOf(
            Reply(404), Reply(302, headers = listOf("Location: https://wrong.example")),
            Reply(200, good, cut = true), Reply(200, fileOf() + ByteArray(65536)),
            Reply(200, fileOf(), more = { it.write(ByteArray(65536)) })
        )) {
            Web.answer = { reply }
            look()
        }
        Web.online = false
        try {
            look()
            restart { runJob() }
            shows("Job Harbour", "Orders paused")
            shows("Harbour", "Orders paused")
        } finally {
            Web.online = true
        }
        Web.answer = { Reply(200, fileOf(entry("paused", 1, byteArrayOf(1), rule = "android ..7"))) }
        look()
        shows("Harbour", "Open")
        Web.answer = { Reply(200, good) }
        look()
        shows("Harbour", "Orders paused")
        Web.answer = { Reply(200, fileOf()) }
        look()
        shows("Harbour", "Open")
        restart()
        shows("Stops", "Open")
    },
    "demo: plugins use the release chance even without a channel" to {
        val app = activity.engine.plugins!!.app
        val key = "switch\u0000new_list".encodeToByteArray()
        same(true, app.fits(key, 100, "android 8..".encodeToByteArray()))
        same(false, app.fits(key, 100, "android ..7".encodeToByteArray()))
        same(false, app.fits(key, 100, "unknown term".encodeToByteArray()))
        val chance = File(activity.noBackupFilesDir, "releases.chance").readBytes()
        val digest = MessageDigest.getInstance("SHA-256").digest(chance + key)
        val bucket = BigInteger(1, digest.copyOf(8).reversedArray()).mod(BigInteger.valueOf(100)).toInt()
        for (share in 0..100) same(bucket < share, app.fits(key, share))
    },
    "switches: an app says how long it waits before it asks again" to {
        val asked = java.util.concurrent.atomic.AtomicInteger()
        val info = AppInfo("in.example", server = "https://in.example", hasScreen = true)
        for ((every, status, looks) in listOf(Triple(0L, 200, 3), Triple(3_600_000L, 200, 1), Triple(3_600_000L, 404, 3))) {
            asked.set(0)
            Web.answer = { asked.incrementAndGet(); Reply(status, fileOf()) }
            val answer = SwitchesAnswer(App(activity.applicationContext).also { it.outlet = Silent })
            answer.begin(every, 10_000)
            answer.onShown(info)
            repeat(3) { answer.onSync(info) }
            same(looks, asked.get(), "every $every ms, status $status")
            answer.onSync(AppInfo(info.id, server = info.server, published = true))
            same(looks + 1, asked.get(), "a publication bypasses the interval")
        }
    },
    "switches: all kinds, limits, random and cut bytes" to {
        fun read(bytes: ByteArray) = readSwitches(bytes) { _, _, _ -> true }
        val valid = entry("new_list", 1, byteArrayOf(1), 10)
        same(22, fileOf(valid).size)
        val body = fileOf(
            entry("a", 1, byteArrayOf(0)), entry("b", 2, le(Long.MIN_VALUE)), entry("c", 3, le(1.25.toBits())),
            entry("d", 4, "🌊".encodeToByteArray()), entry("e", 5, name("main.Order") + name("Recent")), valid
        )
        same(mapOf("a" to Value.Flag(false), "b" to Value.Whole(Long.MIN_VALUE), "c" to Value.Number(1.25),
            "d" to Value.Words("🌊"), "e" to Value.Choice("main.Order", "Recent"), "new_list" to Value.Flag(true)), read(body))
        same(emptyMap<String, Value>(), read(fileOf()))
        for (end in body.indices) same(null, read(body.copyOf(end)))
        same(null, read(body + 0.toByte()))
        same(null, read(fileOf(valid, valid)))
        same(null, read(fileOf(valid, entry("a", 1, byteArrayOf(0)))))
        same(null, read(fileOf(*Array(129) { entry("x" + it.toString().padStart(3, '0'), 4, byteArrayOf()) })))
        same(null, read(fileOf(*Array(70) { entry("x" + it.toString().padStart(3, '0'), 4, ByteArray(1024)) })))
        for (bad in listOf(
            entry("a", 1, byteArrayOf(2)), entry("a", 2, ByteArray(9)), entry("a", 3, le(Double.NaN.toBits())),
            entry("a", 4, byteArrayOf(-1)), entry("a", 4, ByteArray(1025)), entry("a", 5, name("main.Order")),
            entry("a", 90, byteArrayOf()), entry("a", 1, byteArrayOf(1), 101), entry("a", 1, byteArrayOf(1), 1, "x".repeat(1025))
        )) same(mapOf("new_list" to Value.Flag(true)), read(fileOf(bad, valid)))
        val rng = Random(42)
        repeat(5000) {
            read(rng.nextBytes(rng.nextInt(512)))
            read(body.clone().apply { set(rng.nextInt(size), rng.nextInt().toByte()) })
        }
    },
)
