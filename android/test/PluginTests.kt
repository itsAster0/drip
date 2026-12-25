package drip.test

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.AccessibilityServiceInfo
import android.app.Activity
import android.app.DownloadManager
import android.app.Instrumentation.ActivityResult
import android.app.Notification
import android.app.Notification.EXTRA_TEXT as TEXT
import android.app.Notification.EXTRA_TITLE as TITLE
import android.app.NotificationManager
import android.app.job.JobInfo
import android.app.job.JobScheduler
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Environment
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.view.accessibility.AccessibilityNodeInfo
import drip.demo.DemoActivity
import drip.plugin.App
import drip.plugin.Kind
import drip.plugin.Kinds
import drip.plugin.Outlet
import drip.plugin.Record
import drip.plugin.Tries
import drip.renderer.ImagePart
import java.io.File
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import kotlin.math.roundToInt
import plugin.background_android.Plans
import plugin.downloads.State
import plugin.downloads_android.Loads
import plugin.http.Page
import plugin.http.PageKind
import plugin.http_android.HttpAnswer
import plugin.http_android.PicturesAnswer
import plugin.table.Ask
import plugin.table.Cell
import plugin.table.CellKind
import plugin.table.Column
import plugin.table.Does
import plugin.table.Kind as Holds
import plugin.table.Plan
import plugin.table.Step
import plugin.table_android.Store
import plugin.table_android.TableAnswer

/** Asks a plugin without a script, as the engine does. */
private class Script(world: World) : Outlet {
    val app = App(world.activity.applicationContext).also { it.outlet = this }
    private val answers = LinkedBlockingQueue<String>()
    private var calls = 0L

    override fun answer(call: Long, results: List<Any?>) {
        // Whether it failed, the error in three values, and then the value.
        answers += if (results[0] == true) "failed ${results[1]} ${results[3]}".trim() else results.drop(4).joinToString { if (it is Record) "${it.fields}" else "$it" }
    }

    override fun happened(event: String, inputs: List<Any?>) = Unit
    override fun trouble(why: String) = answers.put("trouble: $why")

    fun <T> begin(kind: Kind<T>, run: (Tries<T>) -> Unit): Long {
        app.begins(++calls)
        run(Tries(calls, app, "test", false, kind))
        return calls
    }

    fun next(milliseconds: Long = 5000) = answers.poll(milliseconds, TimeUnit.MILLISECONDS)

    fun <T> ask(kind: Kind<T>, run: (Tries<T>) -> Unit): String? {
        begin(kind, run)
        return next()
    }
}

private fun World.hills() = activity.assets.open("hills.png").use { it.readBytes() }

/** Presses a button of Android's own question. */
private fun World.system(button: String) {
    val id = "com.android.permissioncontroller:id/$button"
    // Only then Android tells the names of the views.
    runner.uiAutomation.serviceInfo = runner.uiAutomation.serviceInfo.apply { flags = flags or AccessibilityServiceInfo.FLAG_REPORT_VIEW_IDS }
    fun found() = runner.uiAutomation.rootInActiveWindow?.findAccessibilityNodeInfosByViewId(id)?.firstOrNull()
    until("Android's $button") { found() != null }
    check(found()!!.performAction(AccessibilityNodeInfo.ACTION_CLICK)) { "Android doesn't take the press on $button" }
}

private val World.scheduler get() = activity.getSystemService(JobScheduler::class.java)

/** What Android has planned for this job. */
private fun World.planned(name: String) = scheduler.allPendingJobs.filter { it.extras.getString("job") == "wakes.$name" }

/** The bytes of all that the app has saved, for a look without it. */
private fun World.saved() = File(activity.filesDir, "saved").walk().filter { it.isFile }.joinToString { it.readBytes().decodeToString() }

/** Lets Android begin a job now, without waiting for its time or for the network. */
private fun World.begins(job: JobInfo) {
    val said = runner.uiAutomation.executeShellCommand("cmd jobscheduler run -f drip.demo ${job.id}")
    val words = android.os.ParcelFileDescriptor.AutoCloseInputStream(said).use { it.readBytes().decodeToString() }
    check("Running job" in words) { words }
}

private const val NOTIFICATIONS = "android.permission.POST_NOTIFICATIONS"

private val World.notices get() = activity.getSystemService(NotificationManager::class.java)

/** What Android has for this name now, once it's there. */
private fun World.notice(name: String, title: String = ""): Notification {
    fun found() = notices.activeNotifications.firstOrNull { it.tag == name && title in it.notification.extras.getString("drip.title", "") }
    until("the notice $name") { found() != null }
    return found()!!.notification
}

private fun Notification.says(what: String) = extras.getCharSequence(what).toString()

/** A server for Android's downloads, which run outside of this app and so need a real one. It says which part of [file] was asked for. */
private class Shelf(private val file: ByteArray) {
    private val socket = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    val address = "http://127.0.0.1:${socket.localPort}"
    val asked = CopyOnWriteArrayList<String>()

    /** The part that the second question for `/half` should want. */
    val sent = "bytes=${file.size / 2}-"

    init {
        thread(isDaemon = true) { while (true) socket.accept().let { thread(isDaemon = true) { runCatching { serve(it) } } } }
    }

    private fun serve(client: Socket) = client.use {
        val lines = it.getInputStream().bufferedReader().let { from -> generateSequence { from.readLine().ifEmpty { null } }.toList() }
        fun header(name: String) = lines.firstOrNull { line -> line.startsWith("$name:", true) }?.substringAfter(':')?.trim()
        val path = lines[0].split(" ")[1]
        val range = header("range")
        asked += "$path ${header("cookie")} ${range ?: "-"}"
        val from = range?.removePrefix("bytes=")?.substringBefore('-')?.toInt() ?: 0
        val status = if (path == "/none") "404 None" else if (from > 0) "206 Part" else "200 It"
        val body = if (path == "/none") ByteArray(0) else file.copyOfRange(from, file.size)
        val head = "HTTP/1.1 $status\r\nConnection: close\r\nContent-Type: application/pdf\r\nETag: \"one\"\r\nContent-Length: ${body.size}\r\n"
        val part = if (from > 0) "Content-Range: bytes $from-${file.size - 1}/${file.size}\r\n" else ""
        it.getOutputStream().run {
            write("$head$part\r\n".toByteArray())
            write(body, 0, if (from == 0 && path in listOf("/half", "/slow")) body.size / 2 else body.size)
            flush()
        }
        // The other side hangs up when it's cancelled.
        if (path == "/slow") it.getInputStream().read()
    }
}

/** As a browser does it. Android would ask which app to take, because nobody has the server of this address. */
private fun World.follows(link: String) {
    val intent = Intent(Intent.ACTION_VIEW, android.net.Uri.parse(link)).addCategory(Intent.CATEGORY_BROWSABLE).setPackage("drip.demo")
    runner.targetContext.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    runner.waitForIdleSync()
}

private val key = Column("id", Holds.Whole, null)
private val name = Column("name", Holds.Words, null)
private val old = Plan("Course", "id", listOf(key, name))
private val new = Plan("Course", "id", listOf(key, name, Column("credits", Holds.Number, Cell.Number(1.5)), Column("room", Holds.Parts, Cell.Nothing)))
private val all = Ask(listOf("id", "name"), emptyList(), "id", false, 0)

private fun row(id: Long, name: String) = Does.Put(listOf(Cell.Whole(id), Cell.Words(name)))
private fun Store.write(plan: Plan, vararg does: Does) = write(listOf(plan), does.map { Step(0, it) })
private fun Store.names(plan: Plan = old) = read(plan, all).map { (it[1] as Cell.Words).value }

/** An empty folder for the files of a test. */
private fun World.files(name: String) = File(activity.cacheDir, name).apply {
    deleteRecursively()
    mkdirs()
}

/** What a call says that has to go wrong. */
private fun wrong(run: () -> Unit): String = try {
    run()
    "nothing went wrong"
} catch (error: Exception) {
    error.message ?: error.javaClass.simpleName
}

/** The plugins of `samples/phone`. Those with the name of the app run its scripts too. */
val pluginTests: List<Pair<String, World.() -> Unit>> = listOf(
    "table_android gives a table to a new release, and an older one finds what it had" to {
        val file = File(files("tables"), "table.db")
        var store = Store(file)
        fun again() = store.close().also { store = Store(file) }
        store.write(old, row(2, "it's \"b\""), row(1, "a\u0000 👍"))
        same(listOf("a\u0000 👍", "it's \"b\""), store.names())
        again()
        val room = Cell.Parts(listOf(Cell.Whole(Long.MAX_VALUE), Cell.Number(2.0), Cell.Nothing, Cell.Words("\"\n"), Cell.Parts(emptyList())))
        val full = listOf(Cell.Whole(3), Cell.Words(""), Cell.Number(Double.NaN), room)
        store.write(new, Does.Put(full))
        val everything = Ask(new.columns.map { it.name }, emptyList(), "id", false, 0)
        same(listOf(listOf(Cell.Whole(1), Cell.Words("a\u0000 👍"), Cell.Number(1.5), Cell.Nothing), listOf(Cell.Whole(2), Cell.Words("it's \"b\""), Cell.Number(1.5), Cell.Nothing), full), store.read(new, everything))
        // The older release comes back, and changes only what it knows.
        again()
        store.write(old, row(3, "c"))
        again()
        same(listOf(full[0], Cell.Words("c"), full[2], full[3]), store.read(new, everything).last())
        // What can't be done leaves everything as it was, also in the other table.
        val marks = Plan("Mark", "id", listOf(key))
        val worse = Plan("Course", "id", listOf(key, Column("name", Holds.Whole, null)))
        same("`name` of `Course` was something else before. Give the new one another name", wrong { store.write(listOf(marks, worse), listOf(Step(0, Does.Put(listOf(Cell.Whole(1)))))) })
        same("rows of `Course` have no `hall`, so it needs a default", wrong { store.names(Plan("Course", "id", old.columns + Column("hall", Holds.Words, null))) })
        same(emptyList<Any>(), store.read(marks, all.copy(columns = listOf("id"))))
        same(3, store.names().size)
        store.close()
    },

    "table_android, stopped at any point, holds each write or nothing of it" to {
        val folder = files("stops")
        val store = Store(File(folder, "table.db"))
        val log = File(folder, "table.db-wal")
        val marks = Plan("Mark", "id", listOf(key, name))
        // Each writes the same text into two tables. From the fifth on, there are more columns.
        val ends = (1..9).map { at ->
            val course = if (at < 5) row(1, "$at") else Does.Put(listOf(Cell.Whole(1), Cell.Words("$at"), Cell.Number(2.0), Cell.Nothing))
            val more = (10L..10L + 20 * at).map { Step(1, row(it, "x".repeat(50))) }
            store.write(listOf(if (at < 5) old else new, marks), listOf(Step(0, course), Step(1, row(1, "$at"))) + more)
            log.length()
        }
        check(ends.zipWithNext().all { (a, b) -> a < b }) { "SQLite began its file anew: $ends" }
        val data = File(folder, "table.db").readBytes()
        val written = log.readBytes()
        val copy = files("stopped")
        var count = 0
        fun after(data: ByteArray, log: ByteArray): String {
            copy.listFiles()!!.forEach { it.delete() }
            File(copy, "table.db").writeBytes(data)
            File(copy, "table.db-wal").writeBytes(log)
            val stopped = Store(File(copy, "table.db"))
            val course = stopped.names().singleOrNull() ?: "0"
            val mark = stopped.names(marks).firstOrNull() ?: "0"
            stopped.close()
            count++
            same(course, mark, "the two tables")
            return course
        }
        // The phone went off while it wrote, after any number of bytes.
        for (cut in (0..written.size step 1999) + ends.flatMap { listOf(it.toInt() - 1, it.toInt()) }) {
            same("${ends.count { it <= cut }}", after(data, written.copyOf(cut)), "after $cut bytes")
        }
        // Something else stands where the rest should be.
        for (at in listOf(ends[7].toInt() + 40, ends[8].toInt() - 5)) {
            same("8", after(data, written.clone().also { it[at] = (it[at] + 1).toByte() }), "with another byte at $at")
        }
        same("9", after(data, written + ByteArray(5000) { 7 }), "with more behind it")
        // SQLite moves all of it into the first file, and stops on the way.
        store.close()
        val moved = File(folder, "table.db").readBytes()
        for (cut in 0..moved.size step 2999) same("9", after(moved.copyOf(cut) + data.drop(cut), written), "after $cut bytes were moved")
        same("9", after(moved, ByteArray(0)), "after all of it")
        android.util.Log.i("drip", "table_android was stopped $count times")
    },

    "table_android says when there is no space, and keeps a damaged file" to {
        val folder = files("damaged")
        val file = File(folder, "table.db")
        val store = Store(file)
        store.write(old, row(1, "a"))
        val pages = store.database().run {
            beginTransaction()
            try {
                rawQuery("PRAGMA synchronous", null).use { it.moveToFirst(); same(2, it.getInt(0), "FULL") }
                rawQuery("PRAGMA page_count", null).use { it.moveToFirst(); it.getInt(0) }.also { most -> rawQuery("PRAGMA max_page_count = ${most + 2}", null).use { it.moveToFirst() } }
            } finally {
                endTransaction()
            }
        }
        val large = "y".repeat(5000)
        val said = wrong { store.write(old, row(1, "b"), *Array(50) { row(it + 2L, large) }) }
        check("SQLITE_FULL" in said) { "$said after $pages pages" }
        same(listOf("a"), store.names())
        store.close()
        file.writeBytes(ByteArray(20_000) { 5 })
        same("SQLiteDatabaseCorruptException", wrong { store.names() })
        same(emptyList<String>(), store.names())
        check(File(folder, "table.db-damaged").length() == 20_000L) { "the damaged file is gone" }
        store.write(old, row(1, "c"))
        same(listOf("c"), store.names())
        store.close()
    },

    "table_android writes in the order of the calls" to {
        val script = Script(this)
        val table = TableAnswer(script.app)
        val plan = Plan("Order", "id", listOf(key, name))
        repeat(200) { at -> script.begin(Kinds.nil) { table.write(it, listOf(plan), listOf(Step(0, row(1, "$at")))) } }
        repeat(200) { same("", script.next()) }
        same("[[Record(fields=[3, 0, 0.0, 199, []])]]", script.ask(Kinds.list(Kinds.list(CellKind))) { table.read(it, plan, all.copy(columns = listOf("name"))) })
    },

    "http_android asks a server, and says what became of it" to {
        val script = Script(this)
        val http = HttpAnswer(script.app)
        fun get(url: String) = script.ask(PageKind) { http.get(it, url, "") }
        fun post(path: String) = script.ask(PageKind) { http.post(it, "https://a.example.com$path", mapOf("name" to "Zoë & co", "x" to ""), "") }
        Web.asked.clear()
        Web.answer = { asked ->
            when (asked.path) {
                "/old", "/sent" -> Reply(302, headers = listOf("Location: /new"))
                "/same-port" -> Reply(302, headers = listOf("Location: https://a.example.com:443/new"))
                "/other-port" -> Reply(302, "other port".toByteArray(), listOf("Location: https://a.example.com:8443/new"))
                "/slash" -> Reply(302, "slash".toByteArray(), listOf("Location: https://evil.com\\@a.example.com/new"))
                "/slash-post" -> Reply(307, "slash".toByteArray(), listOf("Location: https://evil.com\\@a.example.com/new"))
                "/user" -> Reply(302, "user".toByteArray(), listOf("Location: https://user@a.example.com/new"))
                "/space" -> Reply(302, "space".toByteArray(), listOf("Location: https://a.example.com/new path"))
                "/broken-url" -> Reply(302, "broken".toByteArray(), listOf("Location: http://[bad"))
                "/again" -> Reply(307, headers = listOf("Location: /new"))
                "/away" -> Reply(302, "elsewhere".toByteArray(), listOf("Location: https://b.example.com/new"))
                "/round" -> Reply(302, headers = listOf("Location: /round"))
                "/new" -> Reply(200, "${asked.method} Größe".toByteArray(Charsets.ISO_8859_1), listOf("Content-Type: text/html; charset=\"iso-8859-1\""))
                "/cut" -> Reply(200, ByteArray(1000), cut = true)
                "/long" -> Reply(200, ByteArray(8_000_001))
                else -> Reply(404, "nicht da: Ü".toByteArray())
            }
        }
        same("[GET Größe, 200, ]", get("https://a.example.com/new"))
        same("[nicht da: Ü, 404, ]", get("https://a.example.com/none?a=1"))
        same("[GET Größe, 200, ]", get("https://a.example.com/old"))
        same("[GET Größe, 200, ]", get("https://a.example.com/same-port"))
        same("[other port, 302, ]", get("https://a.example.com/other-port"))
        same("[slash, 302, ]", get("https://a.example.com/slash"))
        same("[user, 302, ]", get("https://a.example.com/user"))
        same("[space, 302, ]", get("https://a.example.com/space"))
        same("[broken, 302, ]", get("https://a.example.com/broken-url"))
        same("[elsewhere, 302, ]", get("https://a.example.com/away"), "the engine hasn't allowed the other server")
        same("failed 4 The server sends this from one address to the next", get("https://a.example.com/round"))
        same("[POST Größe, 200, ]", post("/again"))
        same("[GET Größe, 200, ]", post("/sent"))
        same("failed 4 The connection broke off", get("https://a.example.com/cut"))
        same("failed 4 The answer is too long", get("https://a.example.com/long"))
        same("failed 4 The connection to the server isn't safe", get("https://wrong.example.com/new"))
        Web.online = false
        try {
            same("failed 0", get("https://a.example.com/new"), "offline")
            same("failed 0", post("/again"), "offline")
        } finally {
            Web.online = true
        }
        val form = "name=Zo%C3%AB+%26+co&x="
        same(listOf("POST /again $form", "POST /new $form", "POST /sent $form", "GET /new"), Web.asked.filter { "POST" in it || it == "GET /new" }.dropWhile { "POST" !in it }.take(4))
        same("[slash, 307, ]", post("/slash-post"))
        same(1, Web.asked.count { it == "GET /cut" }, "how often the broken one was asked")
    },

    "http_android gives a script the cookies, and keeps none" to {
        val script = Script(this)
        val http = HttpAnswer(script.app)
        val heard = java.util.concurrent.CopyOnWriteArrayList<String>()
        Web.answer = { asked ->
            heard += "${asked.path}: ${asked.cookies}"
            when (asked.path) {
                "/vtop/login" -> Reply(302, headers = listOf(
                    "Location: /vtop/content", "Set-Cookie: JSESSIONID=\"a=b\"; Path=/vtop; Secure; HttpOnly", "Set-Cookie: SERVER=x1; Domain=.example.com; Path=/; Max-Age=3600",
                    "Set-Cookie: foreign=1; Domain=example.org", "Set-Cookie: all=1; Domain=com", "Set-Cookie: over=1; Expires=Wed, 21 Oct 2015 07:28:00 GMT",
                    "Set-Cookie: here=1", "Set-Cookie: broken",
                ))
                "/vtop/renews" -> Reply(200, headers = listOf("Set-Cookie: JSESSIONID=c; Path=/vtop", "Set-Cookie: SERVER=; Domain=example.com; Path=/; Max-Age=0"))
                "/vtop/short" -> Reply(200, headers = listOf("Set-Cookie: short=1; Max-Age=1; Path=/"))
                "/suffix" -> Reply(200, headers = listOf(
                    "Set-Cookie: bad=1; Domain=ac.in", "Set-Cookie: bad2=1; Domain=co.uk", "Set-Cookie: bad3=1; Domain=github.io",
                    "Set-Cookie: ok=1; Domain=vitap.ac.in",
                ))
                else -> Reply(200)
            }
        }
        /** What the script gets to keep. */
        fun get(url: String, cookies: String): String {
            val page = script.ask(PageKind) { http.get(it, url, cookies) }!!
            check(page.startsWith("[, 200, ")) { page }
            return page.removePrefix("[, 200, ").removeSuffix("]")
        }
        fun hears(url: String, cookies: String): String {
            heard.clear()
            get(url, cookies)
            return heard.single().substringAfter(": ")
        }
        val signedIn = get("https://a.example.com/vtop/login", "")
        same(listOf("/vtop/login: ", "/vtop/content: JSESSIONID=\"a=b\"; here=1; SERVER=x1"), heard.toList(), "also on the way to the next page")
        same("SERVER=x1", hears("https://a.example.com/vtopics", signedIn), "another folder")
        same("SERVER=x1", hears("https://b.example.com/vtop/a", signedIn), "another server of the same owner")
        same("", hears("https://example.org/vtop/a", signedIn), "a server of somebody else")
        same("", hears("https://a.example.com/vtop/a", ""), "the plugin has nobody's")
        val renewed = get("https://a.example.com/vtop/renews", signedIn)
        same("here=1; JSESSIONID=c", hears("https://a.example.com/vtop/a", renewed), "a new one, and one taken back")
        val short = get("https://a.example.com/vtop/short", "")
        Thread.sleep(1100)
        same("", hears("https://a.example.com/", short), "its time is over")
        // Nothing that a script gives can add a line of its own to what is sent.
        fun given(value: String) = hears("https://a.example.com/", "a.example.com\t/\tfalse\tfalse\t0\ta\t$value")
        same("a=b", given("b\rX: y\r\nnonsense"), "the rest isn't from here")
        same("", given("b\u0000X: y"), "what no header can have")
        // Multi-label public suffixes never get wide cookies.
        val vitap = get("https://vtop.vitap.ac.in/suffix", "")
        same("ok=1", hears("https://login.vitap.ac.in/", vitap), "same university")
        same("", hears("https://other.ac.in/", vitap), "not all of ac.in")
        same("", hears("https://other.ac.in/", "ac.in\t/\ttrue\tfalse\t0\tbad\t1"), "stored public suffix")
        same("", hears("https://other.github.io/", get("https://a.github.io/suffix", "")), "not all of github.io")
    },

    "plugins: a script that asks for a thousand things gets no thousand threads" to {
        val script = Script(this)
        fun threads() = Thread.getAllStackTraces().keys.count { it.name == "plugin" }
        val go = CountDownLatch(1)
        repeat(300) { script.begin(Kinds.nil) { call -> call.work { go.await(); call.done(Unit) } } }
        SystemClock.sleep(300)
        val most = threads()
        go.countDown()
        check(most <= 64) { "$most threads" }
        repeat(300) { check(script.next() != null) { "one was forgotten" } }
    },

    "http_android closes the connection of a call that nobody waits for" to {
        val script = Script(this)
        val begun = LinkedBlockingQueue<Unit>()
        Web.left.clear()
        Web.answer = {
            begun.put(Unit)
            // It promises more than it sends, so the other side waits.
            Reply(200, ByteArray(1000), cut = true)
        }
        val call = script.begin(PageKind) { HttpAnswer(script.app).get(it, "https://a.example.com/slow", "") }
        begun.poll(5, TimeUnit.SECONDS)
        check(Web.left.isEmpty()) { "closed too early" }
        script.app.cancelled(call)
        until("the end of the connection") { Web.left.isNotEmpty() }
        same(null, script.next(200), "an answer after the cancel")
    },

    "http_android keeps a picture for a day, and an old one is better than none" to {
        val script = Script(this)
        val folder = File(activity.cacheDir, "pictures").apply { deleteRecursively() }
        val url = "https://a.example.com/photo.png"
        fun load() = script.ask(Kinds.image) { PicturesAnswer(script.app).load(it, url) }!!
        fun ages() = folder.listFiles()!!.forEach { it.setLastModified(System.currentTimeMillis() - 2 * 86_400_000L) }
        Web.asked.clear()
        Web.answer = { Reply(500) }
        same("failed 4 There is no picture here (500)", load())
        Web.answer = { Reply(200, hills()) }
        val first = load()
        check(File(first).readBytes().contentEquals(hills())) { first }
        same(first, load())
        same(2, Web.asked.size, "requests")
        ages()
        Web.online = false
        same(first, try { load() } finally { Web.online = true }, "without a network")
        same(first, load(), "the same picture again")
        same(3, Web.asked.size, "requests")
        ages()
        Web.answer = { Reply(200, byteArrayOf(1, 2, 3)) }
        val second = load()
        check(second != first && File(first).exists()) { "$first and then $second" }
        same(second, load())
        same(emptyList<String>(), folder.listFiles().orEmpty().map { it.name }.filter { it.startsWith("half") }, "no half files left")
        folder.deleteRecursively()
    },

    "http_android makes room for pictures, but keeps those that the app has got" to {
        val script = Script(this)
        val folder = File(activity.cacheDir, "pictures").apply { deleteRecursively() }
        val size = hills().size.toLong()
        fun load(pictures: PicturesAnswer, name: String) = File(script.ask(Kinds.image) { pictures.load(it, "https://a.example.com/$name.png") }!!)
        Web.answer = { Reply(200, hills()) }
        val before = PicturesAnswer(script.app, 2 * size)
        val old = listOf("a", "b").map { load(before, it) }
        old.forEachIndexed { at, file -> file.setLastModified(System.currentTimeMillis() - 10_000 + 1000 * at) }
        // The app begins again. There is room for two, and it shows three new ones.
        val now = PicturesAnswer(script.app, 2 * size)
        val first = load(now, "c")
        same(listOf(false, true, true), (old + first).map { it.exists() }, "the oldest one goes")
        val all = listOf(first, load(now, "d"), load(now, "e"))
        same(listOf(false, false), old.map { it.exists() }, "those of the last run")
        check(all.all { it.exists() }) { "a picture is gone that the app shows" }
        folder.deleteRecursively()
    },

    "phone: a picture from the web, a table of a page, and a text for another app" to {
        // The app has begun already, and its first request may have come before the test. So it's asked again.
        File(activity.cacheDir, "pictures").deleteRecursively()
        Web.answer = { Reply(200, hills()) }
        shows("7 / 10")
        until("the picture") { renderer.view.parts().any { it is ImagePart && it.width > 0 && it.isPictured } }
        val picture = main { renderer.view.parts().first { it is ImagePart } }
        same((96 * activity.resources.displayMetrics.density).roundToInt(), picture.width)
        shot("phone")
        // Stands in for the list of apps.
        val shared = LinkedBlockingQueue<Intent>()
        val monitor = object : android.app.Instrumentation.ActivityMonitor() {
            override fun onStartActivity(intent: Intent): ActivityResult? {
                if (intent.action != Intent.ACTION_CHOOSER) return null
                shared += intent
                return ActivityResult(Activity.RESULT_OK, null)
            }
        }
        runner.addMonitor(monitor)
        try {
            press("Share")
            val chooser = shared.poll(5, TimeUnit.SECONDS) ?: throw Wrong("nothing was shared")
            @Suppress("DEPRECATION")
            val sent = chooser.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)!!
            same("Compilers: 9 / 10", sent.getStringExtra(Intent.EXTRA_TEXT))
        } finally {
            runner.removeMonitor(monitor)
        }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "asks: a no, a last no and then a yes in Android's settings" to {
        val camera = "android.permission.CAMERA"
        check(activity.checkSelfPermission(camera) != PackageManager.PERMISSION_GRANTED) { "the camera is allowed already. tools/android-test takes it back first" }
        fun state(words: String) {
            press("State")
            shows(words)
        }
        shows("nothing yet")
        state("not yet")
        // The app's own no comes before Android's question.
        press("Look")
        shows("To see what is in front of you")
        press("Not now")
        shows("no: true")
        state("not yet")
        repeat(2) { time ->
            press("Look")
            press("Continue")
            system(if (time == 0) "permission_deny_button" else "permission_deny_and_dont_ask_again_button")
            shows("no: true")
            state(if (time == 0) "not yet" else "blocked")
        }
        // The user goes to the settings, which stand above the app, and allows it there.
        press("Look")
        press("Open settings")
        until("the settings") { runner.uiAutomation.rootInActiveWindow?.packageName == "com.android.settings" }
        runner.uiAutomation.grantRuntimePermission("drip.demo", camera)
        runner.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK)
        shows("I can see")
        state("allowed")
        press("Look")
        shows("I can see")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "background_android knows the next time of a day, whatever the clock did" to {
        fun time(text: String) = java.time.ZonedDateTime.parse(text).toInstant().toEpochMilli()
        /** When a job at eight in the morning is next, in the zone of [now]. */
        fun next(ran: String, now: String, at: Long = 8 * 60): String {
            val zone = java.time.ZonedDateTime.parse(now).zone
            return java.time.Instant.ofEpochMilli(Plans.daily(at * 60_000, time(ran), time(now), zone)).atZone(zone).toLocalDateTime().toString()
        }
        val delhi = "+05:30[Asia/Kolkata]"
        val berlin = "+01:00[Europe/Berlin]"
        same("2026-12-25T08:00", next("2026-12-24T08:00:01$delhi", "2026-12-24T08:00:01$delhi"), "it just ran")
        same("2026-12-25T08:00", next("2026-12-24T08:00:01$delhi", "2026-12-25T08:20:00$delhi"), "a late alarm")
        same("2026-12-25T08:00", next("2026-12-20T08:00:01$delhi", "2026-12-25T07:00:00$delhi"), "after days without power")
        same("2026-12-25T08:00", next("2026-12-20T08:00:01$delhi", "2026-12-25T09:00:00$delhi"), "after days without power, an hour late")
        same("2026-12-26T08:00", next("2026-12-20T08:00:01$delhi", "2026-12-25T21:00:00$delhi"), "the next is closer than the one that was missed")
        same("2026-12-25T23:50", next("2026-12-25T00:30:00$delhi", "2026-12-25T00:30:00$delhi", 23 * 60 + 50), "it ran after midnight for the day before")
        // The same moment is half past three in the morning there.
        same("2026-12-25T08:00", next("2026-12-24T08:00:01$delhi", "2026-12-24T03:30:02$berlin"), "a flight to the west")
        same("2026-12-25T08:00", next("2026-12-24T08:00:01$berlin", "2026-12-25T10:00:00$delhi"), "a flight to the east, over the time")
        same("2025-12-25T08:00", next("2026-12-24T08:00:01$delhi", "2025-12-24T09:00:00$delhi"), "a clock that was a year ahead")
        // In the night to the 29th of March, there is no half past two.
        same("2027-03-28T03:30", java.time.Instant.ofEpochMilli(Plans.daily(9_000_000, time("2027-03-27T02:30:01$berlin"), time("2027-03-27T12:00:00$berlin"), java.time.ZoneId.of("Europe/Berlin"))).atZone(java.time.ZoneId.of("Europe/Berlin")).toLocalDateTime().toString())
    },

    "wakes: a job runs at its moment, also while the app is closed" to {
        until("the plan") { planned("Often").size == 1 }
        val often = planned("Often").single()
        same(listOf<Any>(true, 900_000L, true, JobInfo.NETWORK_TYPE_ANY), often.run {
            @Suppress("DEPRECATION")
            listOf<Any>(isPeriodic, intervalMillis, isPersisted, networkType)
        }, "every 15 minutes")
        press("Never")
        press("Later")
        shows("done later")
        restart {
            begins(often)
            until("the job without the app") { "often" in saved() }
        }
        shows("done later often")
        // Opening the app again doesn't begin its time anew.
        same(1, planned("Often").size)
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "wakes: one that fails comes again, and one that runs isn't started twice" to {
        press("Stubborn")
        until("the first try") { planned("Stubborn").singleOrNull()?.let { it.backoffPolicy == JobInfo.BACKOFF_POLICY_EXPONENTIAL } == true }
        // Android would wait for half a minute.
        android.os.SystemClock.sleep(1000)
        begins(planned("Stubborn").single())
        shows("done stubborn")
        until("the end") { planned("Stubborn").isEmpty() }
        press("Slow")
        until("the slow one") { planned("Slow").size == 1 }
        android.os.SystemClock.sleep(500)
        begins(planned("Slow").single())
        shows("done stubborn slow")
        android.os.SystemClock.sleep(4000)
        same(true, main { renderer.view.words() }.contains("done stubborn slow"), "it ran once")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "tells: a notice needs the user's yes, and comes once for the same news" to {
        if (Build.VERSION.SDK_INT >= 33) {
            check(activity.checkSelfPermission(NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) { "tools/android-test takes the permission back first" }
            press("Lesson")
            // The demo has a screen of its own before Android's question.
            press("Continue")
            system("permission_deny_button")
            until("the reason") { renderer.view.words().any { it.startsWith("problem ") && it.length > 10 } }
            runner.uiAutomation.grantRuntimePermission("drip.demo", NOTIFICATIONS)
        }
        press("Lesson")
        val first = notice("lesson")
        same(listOf("Compilers", "In ten minutes", "I'm coming, Not today"), first.run { listOf(says(TITLE), says(TEXT), actions.joinToString { it.title }) })
        val channel = notices.getNotificationChannel("lessons")
        same("Lessons ${NotificationManager.IMPORTANCE_DEFAULT}", "${channel.name} ${channel.importance}")
        press("Moved")
        until("the change") { notices.activeNotifications.any { it.tag == "lesson" && it.notification.says(TEXT) == "In room 12" } }
        check(notice("lesson").flags and Notification.FLAG_ONLY_ALERT_ONCE != 0) { "it would make a sound again" }
        // The user takes it away, and the app begins anew.
        notices.cancel("lesson", 1)
        until("the end") { notices.activeNotifications.isEmpty() }
        restart()
        press("Lesson")
        press("What")
        shows("there ")
        same(0, notices.activeNotifications.size, "it isn't told again")
        press("Next")
        same("Physics", notice("lesson").says(TITLE))
        check(notice("lesson").flags and Notification.FLAG_ONLY_ALERT_ONCE == 0) { "other news makes a sound" }
        press("What")
        shows("there lesson: Physics, ")
        press("Take")
        until("the end") { notices.activeNotifications.isEmpty() }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "tells: a button works while the app is closed" to {
        if (Build.VERSION.SDK_INT >= 33) runner.uiAutomation.grantRuntimePermission("drip.demo", NOTIFICATIONS)
        press("Next")
        press("Lesson")
        val buttons = notice("lesson", "Compilers").actions
        restart {
            buttons[0].actionIntent.send()
            until("the press") { saved().contains("lesson/come") }
            same(0, notices.activeNotifications.size, "it goes when it's pressed")
        }
        shows("pressed lesson/come")
        // Next to an open app too, and any name works.
        buttons[1].actionIntent.send()
        shows("pressed lesson/come lesson/a/b?c")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "tells: nothing private on the lock screen unless the app says so" to {
        if (Build.VERSION.SDK_INT >= 33) runner.uiAutomation.grantRuntimePermission("drip.demo", NOTIFICATIONS)
        press("Secret")
        val secret = notice("secret")
        same(listOf("from Zoë", Notification.VISIBILITY_SECRET), listOf(secret.says(TEXT), secret.visibility))
        press("Public")
        val public = notice("public")
        same(listOf("from Zoë", Notification.VISIBILITY_PRIVATE), listOf(public.says(TEXT), public.visibility))
        same(listOf("A message", ""), public.publicVersion.run { listOf(says(TITLE), says(TEXT)) })
        same(NotificationManager.IMPORTANCE_LOW, notices.getNotificationChannel("messages").importance)
        // The plugin that a test asks has no secret in it either.
        press("What")
        shows("there secret: A message, ; public: A message, ")
    },

    "loads: a download goes on where it stopped, and leaves nothing when it is cancelled" to {
        val file = ByteArray(400_000) { (it * 31 / 7).toByte() }
        val server = Shelf(file)
        val files = Loads(activity.applicationContext)
        files.all().forEach { files.remove(it.name) }
        val folder = activity.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS)!!
        fun one(name: String) = files.all().firstOrNull { it.name == name }
        fun starts(name: String, path: String) = files.start(server.address + path, name, "The $name", true, "who=ada")

        // The first answer breaks off in the middle.
        starts("notes", "/half")
        press("Begin")
        until("the break") { server.asked.size == 1 && one("notes")!!.run { state == State.Waiting && loaded > 0 } }
        // Nobody has the app open when the rest comes, and the app hears of it. Android would try again after half a minute.
        restart {
            val number = activity.getSystemService(DownloadManager::class.java).query(DownloadManager.Query()).use { rows ->
                generateSequence { if (rows.moveToNext()) rows.getLong(rows.getColumnIndexOrThrow(DownloadManager.COLUMN_ID)) else null }.min()
            }
            val job = runner.uiAutomation.executeShellCommand("cmd jobscheduler run -f com.android.providers.downloads $number")
            ParcelFileDescriptor.AutoCloseInputStream(job).use { it.readBytes() }
            until("the end", 60) { "notes true" in saved() }
        }
        same(State.Done, one("notes")!!.state)
        same(listOf("/half who=ada -", "/half who=ada ${server.sent}"), server.asked.toList())
        val (address, type) = files.shared("notes")!!
        check(activity.contentResolver.openInputStream(address)!!.use { it.readBytes() }.contentEquals(file)) { "it's another file" }
        same("application/pdf", type)
        shows("ended notes true")
        shows("files notes 400000, begun 0")
        shows("open true")
        press("Cancel")
        shows("files notes 400000")
        shows("open false")
        press("Open")
        shows("problem This file isn't there any more")
        same(listOf("The notes", 400_000L, 400_000L), one("notes")!!.run { listOf(title, loaded, size) })

        // One that hangs is cancelled, and takes its half file along.
        starts("slow", "/slow")
        until("some of it") { one("slow")!!.loaded > 0 }
        same(2, folder.list()!!.size, "files")
        // The same name again changes nothing about it.
        starts("slow", "/other")
        files.remove("slow")
        until("the end of the half file") { folder.list()!!.size == 1 }
        same(listOf("notes"), files.all().map { it.name })

        starts("none", "/none")
        shows("ended notes true none false")
        same(State.Failed, one("none")!!.state)
        check(server.asked.none { it.startsWith("/other") }) { "it began twice" }
        files.all().forEach { files.remove(it.name) }
        until("the end") { folder.list()!!.isEmpty() }
    },

    "places: a link of the web opens its place, and back goes to where the user was" to {
        follows("https://marks.example.com/open/places.About?part=3&utm_source=mail#top")
        shows("about 3")
        main { renderer.back() }
        shows("start nobody")
        // What anybody could send.
        for (bad in listOf("", "places.About?part=three", "places.Mark?id=%C3", "%00%FF", "../places.About?part=4/", "places.About?part=" + "9".repeat(5000))) {
            follows("https://marks.example.com/open/$bad")
        }
        follows("https://marks.example.com/open/places.About?part=5")
        shows("about 5")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "places: a link for an account waits for it, and says when it's for another" to {
        press("Ada")
        shows("start 23BCE0001")
        press("Write")
        until("the link") { renderer.view.words().any { it.startsWith("written places.Mark?") } }
        val link = renderer.view.words().first { it.startsWith("written ") }.removePrefix("written ")
        check("23BCE" !in link && link.endsWith("&id=a%2Fb%20%C3%BC&tab=Best")) { link }
        restart()
        follows("https://marks.example.com/open/$link")
        shows("said sign in first")
        press("Zoe")
        shows("said for another account")
        press("Ada")
        follows("https://marks.example.com/open/$link")
        shows("mark a/b ü true 23BCE0001")
    },

    "places: a tap on a notice opens its place" to {
        if (Build.VERSION.SDK_INT >= 33) runner.uiAutomation.grantRuntimePermission("drip.demo", NOTIFICATIONS)
        press("Notice")
        notice("mark").contentIntent.send()
        shows("about 7")
        main { renderer.back() }
        shows("start nobody")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "wakes: to the minute only when the user allows it" to {
        fun allow(how: String) = runner.uiAutomation.executeShellCommand("appops set drip.demo SCHEDULE_EXACT_ALARM $how").close()
        val alarms = activity.getSystemService(android.app.AlarmManager::class.java)
        // Android would end the app if a test took it back.
        check(!alarms.canScheduleExactAlarms()) { "tools/android-test takes the permission back first" }
        press("Exactly")
        until("the reason") { renderer.view.words().any { it.startsWith("problem ") && it.length > 10 } }
        allow("allow")
        until("the yes") { alarms.canScheduleExactAlarms() }
        press("Exactly")
        shows("done later")
    },
)
