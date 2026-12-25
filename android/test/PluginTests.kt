package drip.test

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.AccessibilityServiceInfo
import android.app.Activity
import android.app.Instrumentation.ActivityResult
import android.content.Intent
import android.content.pm.PackageManager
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
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlin.math.roundToInt
import plugin.http.Page
import plugin.http.PageKind
import plugin.http_android.HttpAnswer
import plugin.http_android.LinesAnswer
import plugin.http_android.PicturesAnswer
import plugin.lines.Line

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

/** The plugins of `samples/phone`. Those with the name of the app run its scripts too. */
val pluginTests: List<Pair<String, World.() -> Unit>> = listOf(
    "http_android asks a server, and says what became of it" to {
        val script = Script(this)
        val http = HttpAnswer(script.app)
        fun get(url: String) = script.ask(PageKind) { http.get(it, url, "") }
        fun post(path: String) = script.ask(PageKind) { http.post(it, "https://a.example.com$path", mapOf("name" to "Zoë & co", "x" to ""), "") }
        Web.asked.clear()
        Web.answer = { asked ->
            when (asked.path) {
                "/old", "/sent" -> Reply(302, headers = listOf("Location: /new"))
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

    "http_android stays connected, and leaves no message out" to {
        val script = Script(this)
        val lines = LinesAnswer(script.app)
        val sends = LinkedBlockingQueue<String>()
        val stream = listOf("Content-Type: text/event-stream; charset=utf-8")
        val sent = AtomicInteger()
        Web.answer = { asked ->
            when (asked.path) {
                "/page" -> Reply(200, "data: no\n\n".toByteArray())
                "/none" -> Reply(401)
                else -> Reply(200, headers = stream) { out ->
                    // An empty text hangs up.
                    generateSequence { sends.take() }.takeWhile { it.isNotEmpty() }.forEach {
                        out.write(it.toByteArray())
                        out.flush()
                        sent.addAndGet(it.length)
                    }
                }
            }
        }
        fun open(path: String) = script.begin(Kinds.nil) { lines.open(it, "https://a.example.com$path", "") }
        fun next(line: Long) = script.begin(Kinds.list(Kinds.text)) { lines.next(it, Line(line)) }
        open("/page")
        same("failed 4 The server sends no messages here", script.next())
        open("/none")
        same("failed 4 The server doesn't connect (401)", script.next())
        Web.online = false
        try {
            open("/events")
            same("failed 0", script.next(), "offline")
        } finally {
            Web.online = true
        }

        val line = open("/events")
        same("", script.next())
        next(line)
        same(null, script.next(200), "before the first message")
        sends += ": still here\n\ndata: Grö"
        same(null, script.next(200), "half of a message")
        sends += "ße\r\ndata:two\r\nid: 7\r\n\r\n"
        same("[Größe\ntwo]", script.next())
        // Those that come while nobody asks wait, in their order.
        sends += "data: a\n\ndata: b\n\n"
        sends += "data: c\n\n"
        until("the messages") { sends.isEmpty() }
        SystemClock.sleep(200)
        next(line)
        same("[a, b, c]", script.next())

        // Far more than may wait. The server can't go on before the script has asked for some.
        val long = "x".repeat(100_000)
        val before = sent.get()
        repeat(200) { sends += "data: $it $long\n\n" }
        SystemClock.sleep(1500)
        val held = sent.get() - before
        check(held < 10_000_000) { "it took $held" }
        val got = ArrayList<String>()
        while (got.size < 200) {
            next(line)
            got += script.next()!!.removeSurrounding("[", "]").split(", ").map { it.substringBefore(' ') }
        }
        same((0 until 200).map { "$it" }, got)

        // What came before the end is still given.
        sends += "data: last\n\n"
        sends += ""
        SystemClock.sleep(300)
        next(line)
        same("[last]", script.next())
        next(line)
        same("failed 4 The connection broke off", script.next())
        script.app.cancelled(line)

        // One that nobody needs any more hangs up, and the server notices.
        val other = open("/events")
        same("", script.next())
        val waits = next(other)
        script.app.cancelled(waits)
        script.app.cancelled(other)
        val gone = sent.get()
        repeat(100) { sends += "data: late $long\n\n" }
        SystemClock.sleep(500)
        check(sent.get() - gone < 5_000_000) { "the server still sends" }
        same(null, script.next(100), "a message after the end")
        next(other)
        same("failed 0", script.next(), "of one that is closed")
        sends.clear()

        val much = open("/events")
        same("", script.next())
        next(much)
        repeat(11) { sends += (if (it == 0) "data: " else "") + long }
        same("failed 4 A message is too long", script.next())
        script.app.cancelled(much)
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
)
