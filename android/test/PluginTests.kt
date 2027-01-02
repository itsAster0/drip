package drip.test

import android.content.Context
import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.AccessibilityServiceInfo
import android.app.Activity
import android.app.Instrumentation.ActivityResult
import android.app.Notification
import android.app.Notification.EXTRA_TEXT as TEXT
import android.app.Notification.EXTRA_TITLE as TITLE
import android.app.NotificationManager
import android.app.job.JobInfo
import android.app.job.JobScheduler
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Intent
import android.net.Uri
import android.content.pm.PackageManager
import android.os.Build
import android.os.Environment
import android.os.SystemClock
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import drip.demo.DemoActivity
import drip.plugin.App
import drip.plugin.Kind
import drip.plugin.Kinds
import drip.plugin.Outlet
import drip.plugin.Record
import drip.plugin.Tries
import drip.plugin.isOn
import drip.plugin.openHttp
import drip.plugin.sameServer
import drip.plugin.sentTo
import drip.renderer.CanvasPart
import drip.renderer.ImagePart
import drip.renderer.ScrollPart
import java.io.File
import java.net.URL
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread
import kotlin.math.roundToInt
import plugin.background_android.Plans
import plugin.downloads.Place
import plugin.downloads.Limits as LoadLimits
import plugin.pick.Limits as PickLimits
import plugin.downloads.State
import plugin.downloads.Why
import plugin.downloads_android.DownloadsAnswer
import plugin.downloads_android.Load
import plugin.downloads_android.Loads
import plugin.downloads_android.LoadsForegroundService
import plugin.downloads_android.MAX_RETRY_AFTER_MS
import plugin.downloads_android.News
import plugin.downloads_android.Secrets
import plugin.downloads_android.fileName
import plugin.downloads_android.finishedDownload
import plugin.downloads_android.parseRetryAfterMs
import plugin.pick.ChosenKind
import plugin.pick_android.Copy as PickCopy
import plugin.pick_android.Shelf as PickShelf
import plugin.pick_android.PickAnswer
import plugin.pick_android.displayName
import plugin.pick_android.resolveMime
import plugin.share_android.ShareAnswer
import plugin.share_android.SharedFiles
import plugin.share_android.ReceivedShelf
import plugin.share_android.SharedShelf
import plugin.place.PlaceKind
import plugin.place_android.LocationAnswer
import plugin.http.Page
import plugin.http.PageKind
import plugin.http.Part
import plugin.http.PrivatePage
import plugin.http.PrivatePageKind
import plugin.http.Send
import plugin.http_android.HttpAnswer
import plugin.http_android.LinesAnswer
import plugin.http_android.PicturesBase64Answer
import plugin.http_android.PicturesAnswer
import plugin.lines.Line
import plugin.sockets.EventKind as SocketEventKind
import plugin.sockets.Socket
import plugin.sockets_android.DeflateConfig
import plugin.sockets_android.FrameDecoder
import plugin.sockets_android.FrameEvent
import plugin.sockets_android.SocketsAnswer
import plugin.sockets_android.TlsConfig
import plugin.sockets_android.parseDeflateResponse
import plugin.stand_in.Vtop
import plugin.table.Ask
import plugin.table.Cell
import plugin.table.CellKind
import plugin.table.Column
import plugin.table.Does
import plugin.table.Kind as Holds
import plugin.os.Rooms
import plugin.table.Plan
import plugin.table.Step
import plugin.table_android.Store
import plugin.table_android.TableAnswer

/** Asks a plugin without a script, as the engine does. */
private class Script(world: World, private val effect: String = "test") : Outlet {
    val app = App(world.activity.applicationContext).also { it.outlet = this }
    private val answers = LinkedBlockingQueue<String>()
    private var calls = 0L

    override fun answer(call: Long, results: List<Any?>) {
        // Whether it failed, the error in three values, and then the value.
        answers += if (results[0] == true) "failed ${results[1]} ${results[3]}".trim() else results.drop(4).joinToString { if (it is Record) "${it.fields}" else "$it" }
    }

    val changes = LinkedBlockingQueue<List<Any?>>()
    override fun happened(event: String, inputs: List<Any?>) {
        if (event == "network.Network.changed") changes.add((inputs.single() as Record).fields)
    }
    override fun trouble(why: String) = answers.put("trouble: $why")

    /** With [stays] it is an effect with a block: what it opened stays open after the answer, until it's cancelled. */
    fun <T> begin(kind: Kind<T>, stays: Boolean = false, run: (Tries<T>) -> Unit): Long {
        app.begins(++calls)
        run(Tries(calls, app, effect, stays, kind))
        return calls
    }

    fun next(milliseconds: Long = 5000) = answers.poll(milliseconds, TimeUnit.MILLISECONDS)

    fun <T> ask(kind: Kind<T>, run: (Tries<T>) -> Unit): String? {
        begin(kind, run = run)
        return next()
    }
}

private fun World.hills() = activity.assets.open("hills.png").use { it.readBytes() }

/** Presses a button of Android's own question. */
internal fun World.system(vararg buttons: String) {
    val packages = listOf("com.android.permissioncontroller", "com.google.android.permissioncontroller", "com.android.packageinstaller")
    // Only then Android tells the names of the views.
    runner.uiAutomation.serviceInfo = runner.uiAutomation.serviceInfo.apply { flags = flags or AccessibilityServiceInfo.FLAG_REPORT_VIEW_IDS }
    fun found() = buttons.firstNotNullOfOrNull { button ->
        packages.firstNotNullOfOrNull { pkg ->
            runner.uiAutomation.rootInActiveWindow?.findAccessibilityNodeInfosByViewId("$pkg:id/$button")?.firstOrNull()
        }
    }
    val names = buttons.joinToString("/")
    until("Android's $names") { found() != null }
    check(found()!!.performAction(AccessibilityNodeInfo.ACTION_CLICK)) { "Android doesn't take the press on $names" }
    // While Android's question still leaves, it takes the taps that are for the app below it.
    runner.uiAutomation.waitForIdle(500, 10_000)
}

internal val World.scheduler get() = activity.getSystemService(JobScheduler::class.java)

/** What Android has planned for this job. */
internal fun World.planned(name: String, app: String = "wakes") = scheduler.allPendingJobs.filter { it.extras.getString("job") == "$app.$name" }

/** The bytes of all that the app has saved, for a look without it. */
internal fun World.saved() = File(activity.filesDir, "saved").walk().filter { it.isFile }.joinToString { it.readBytes().decodeToString() }

/** Lets Android begin a job now, without waiting for its time or for the network. */
internal fun World.begins(job: JobInfo) {
    val said = runner.uiAutomation.executeShellCommand("cmd jobscheduler run -f drip.demo ${job.id}")
    val words = android.os.ParcelFileDescriptor.AutoCloseInputStream(said).use { it.readBytes().decodeToString() }
    check("Running job" in words) { words }
}

internal const val NOTIFICATIONS = "android.permission.POST_NOTIFICATIONS"

internal val World.notices get() = activity.getSystemService(NotificationManager::class.java)

/** What Android has for this name now, once it's there. */
internal fun World.notice(name: String, title: String = ""): Notification {
    fun found() = notices.activeNotifications.firstOrNull { it.tag == name && title in it.notification.extras.getString("drip.title", "") }
    until("the notice $name") { found() != null }
    return found()!!.notification
}

private fun Notification.says(what: String) = extras.getCharSequence(what).toString()

/** Asks for downloads as a script that `needs Downloads("a.example.com", "*.files.example.com")`, from the server of [Web]. */
/** One cookie for the server of these tests, as `Http` gives them to a script. */
private fun jar(name: String, value: String) = "a.example.com\t/\tfalse\ttrue\t0\t$name\t$value"

private class Loading(world: World) {
    val context = world.activity.applicationContext!!
    val script = Script(world, "test *.files.example.com a.example.com")
    val loads = Loads.of(context)
    val private = File(context.noBackupFilesDir, "downloads")
    private val downloads = DownloadsAnswer(script.app)

    /** What the server heard, with everything that could be private. */
    val asked = CopyOnWriteArrayList<String>()

    init {
        for (load in loads.all()) loads.remove(load.name)
    }

    /** Remembers each question before the [answer]. */
    fun serve(answer: (Asked) -> Reply) {
        asked.clear()
        Web.answer = {
            asked += listOfNotNull(it.method, it.path, it.body.ifEmpty { null }, it.headers["authorization"], it.cookies.ifEmpty { null }, it.headers["x-plain"]).joinToString(" ")
            answer(it)
        }
    }

    /** Gives why it can't begin, or "". */
    fun start(
        path: String, title: String = "A file", to: Place = Place.App, public: Boolean = false, fileName: String? = null,
        headers: Map<String, String> = emptyMap(), secret: Map<String, String> = emptyMap(), cookies: String = "", form: Map<String, String>? = null,
        onMobile: Boolean = true, roaming: Boolean = false, charging: Boolean = false, done: Boolean = false, query: Map<String, String> = emptyMap(), types: List<String> = emptyList(),
        redirects: Long = 5, tries: Long = 10, retry: Long = 1000, httpEngine: Boolean = false, foreground: Boolean = false, baseUrl: String = "https://a.example.com",
    ) = script.ask(Kinds.nil) {
        val url = "$baseUrl$path"
        val limits = loadLimits.copy(redirects = redirects, tries = tries, retry = retry, http_engine = httpEngine, foreground = foreground)
        if (public) {
            downloads.start_public(it, url, path, title, fileName, headers, secret, cookies, form, onMobile, roaming, charging, done, query, types, limits)
        } else {
            downloads.start(it, url, path, title, to, fileName, headers, secret, cookies, form, onMobile, roaming, charging, done, query, types, limits)
        }
    }

    fun one(path: String) = loads.all().firstOrNull { it.name == path }

    fun ends(world: World, path: String): State {
        world.until("the end of $path", 30) { one(path)!!.state.let { it == State.Done || it == State.Failed } }
        return one(path)!!.state
    }

    /** As another app reads it. */
    fun read(path: String) = context.contentResolver.openInputStream(loads.places.address(loads.find(path)!!))!!.use { it.readBytes() }

    fun nameOf(path: String) = context.contentResolver.query(loads.places.address(loads.find(path)!!), null, null, null, null)!!.use {
        it.moveToFirst()
        it.getString(it.getColumnIndexOrThrow(OpenableColumns.DISPLAY_NAME))!!
    }
}

/** What a yes to an old phone's question about the phone's Downloads gives. Android gives both for one yes. A test that waits for the question comes before the first with this. */
private fun World.mayWrite() {
    if (Build.VERSION.SDK_INT >= 29) return
    for (what in listOf("READ", "WRITE")) {
        val permission = "android.permission.${what}_EXTERNAL_STORAGE"
        if (Build.VERSION.SDK_INT >= 28) {
            runner.uiAutomation.grantRuntimePermission("drip.demo", permission)
        } else {
            runner.uiAutomation.executeShellCommand("pm grant drip.demo $permission").close()
            until(permission) { activity.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED }
        }
    }
}

/** Half of the file at first, and later the rest when it's asked for that, as servers with an `ETag` do. */
private fun part(asked: Asked, file: ByteArray, tag: String = "\"one\"", cut: Boolean = false): Reply {
    val from = asked.headers["range"]?.takeIf { asked.headers["if-range"] == tag }?.removePrefix("bytes=")?.substringBefore('-')?.toInt()
    val headers = listOf("ETag: $tag", "Content-Type: application/pdf")
    if (from == null) return Reply(200, file, headers, cut)
    return Reply(206, file.copyOfRange(from, file.size), headers + "Content-Range: bytes $from-${file.size - 1}/${file.size}", cut)
}

/** As a browser does it. Android would ask which app to take, because nobody has the server of this address. */
private fun World.follows(link: String, wait: Boolean = true, more: Intent.() -> Unit = {}) {
    val intent = Intent(Intent.ACTION_VIEW, android.net.Uri.parse(link)).addCategory(Intent.CATEGORY_BROWSABLE).setPackage("drip.demo").apply(more)
    runner.targetContext.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    if (wait) runner.waitForIdleSync()
}

/** Another app sends a share to the demo's receiving activity. */
private fun World.shares(intent: Intent, wait: Boolean = true) {
    val send = Intent(intent).setComponent(android.content.ComponentName("drip.demo", "plugin.share_android.Receive"))
    runner.targetContext.startActivity(send.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    if (wait) runner.waitForIdleSync()
}

private fun World.canvasCharts(shotName: String, dark: Boolean, mirrored: Boolean, checkList: Boolean = false) {
    shows("Charts")
    press("Charts")
    shows("Marks over the term")
    until("canvases painted") {
        renderer.view.parts().filterIsInstance<CanvasPart>().count { it.width > 0 && it.shapes.isNotEmpty() } == 4
    }
    settle()

    // TalkBack: named canvases appear as ImageView with their `about`; the decorative canvas with empty `about` is skipped.
    val lines = said(shotName)
    for (label in listOf("Marks chart", "75% done", "Wave path")) {
        check("ImageView \"$label\"" in lines) { "missing ImageView \"$label\" in:\n${lines.joinToString("\n")}" }
    }
    same(3, lines.count { it.startsWith("ImageView ") }, "decorative canvas must be skipped by TalkBack:\n${lines.joinToString("\n")}")

    // Check actual rendered pixels on Android's Canvas.
    val bmp = pixels()
    fun rectOf(label: String): IntArray = main {
        val view = renderer.view.parts().filterIsInstance<CanvasPart>().first { it.contentDescription == label }
        val at = IntArray(2).also(view::getLocationInWindow)
        intArrayOf(at[0], at[1], view.width, view.height)
    }

    // Progress ring (from -90 deg by 270 deg): center is background, 12 o'clock is accent,
    // 1:30 (top-right) is accent in LTR & track in RTL, 10:30 (top-left) is track in LTR & accent in RTL.
    val ring = rectOf("75% done")
    val cx = ring[0] + ring[2] / 2
    val cy = ring[1] + ring[3] / 2
    val rPx = (48 * activity.resources.displayMetrics.density).roundToInt()
    val diag = (rPx * 0.7071).roundToInt()
    val bgPx = bmp.getPixel(cx, cy)
    val topPx = bmp.getPixel(cx, cy - rPx)
    val topRightPx = bmp.getPixel(cx + diag, cy - diag)
    val topLeftPx = bmp.getPixel(cx - diag, cy - diag)
    val lum = (android.graphics.Color.red(bgPx) + android.graphics.Color.green(bgPx) + android.graphics.Color.blue(bgPx)) / 3
    if (dark) check(lum < 80) { "expected dark background, got lum=$lum" } else check(lum > 180) { "expected light background, got lum=$lum" }
    check(topPx != bgPx) { "ring top arc not drawn: top=$topPx bg=$bgPx" }
    if (!mirrored) {
        same(topPx, topRightPx, "LTR ring 1:30 should be accent")
        check(topLeftPx != topPx && topLeftPx != bgPx) { "LTR ring 10:30 should be track, not accent or bg" }
    } else {
        same(topPx, topLeftPx, "RTL ring 10:30 should be accent")
        check(topRightPx != topPx && topRightPx != bgPx) { "RTL ring 1:30 should be track, not accent or bg" }
    }

    // Line chart: accent pixels are drawn inside its bounds.
    val chart = rectOf("Marks chart")
    var accentInChart = 0
    for (y in chart[1] until chart[1] + chart[3] step 2) {
        for (x in chart[0] until chart[0] + chart[2] step 2) {
            if (bmp.getPixel(x, y) == topPx) accentInChart++
        }
    }
    check(accentInChart >= 40) { "too few accent pixels in line chart: $accentInChart" }

    // Curved path: interior of filled cubic wave has accent color on the active side (right in LTR, left in RTL).
    val wave = rectOf("Wave path")
    val wx = wave[0] + if (!mirrored) wave[2] * 3 / 4 else wave[2] / 4
    val wy = wave[1] + wave[3] * 2 / 3
    same(topPx, bmp.getPixel(wx, wy), "curved path interior should be filled with accent")

    shot(shotName)

    if (checkList) {
        press("Rows")
        shows("Chart row 0")
        until("list charts painted") {
            renderer.view.parts().filterIsInstance<CanvasPart>().count { it.width > 0 && it.shapes.isNotEmpty() } >= 5
        }
        val scroll = main { renderer.view.parts().filterIsInstance<ScrollPart>().first() }
        val (sx, sy) = main {
            val at = IntArray(2).also(scroll::getLocationInWindow)
            at[0] + scroll.width / 2 to at[1] + scroll.height * 3 / 4
        }
        down(sx, sy)
        move(sx, sy, sx, sy - 600, 8, rest = false)
        up(sx, sy - 600)
        until("list scrolled") { scroll.scrollY > 300 }
        settle()
        // No visible chart in the list may be empty after a fling.
        val emptyVisible = main {
            val winH = renderer.view.height
            renderer.view.parts().filterIsInstance<CanvasPart>().filter { v ->
                val at = IntArray(2).also(v::getLocationInWindow)
                v.isShown && at[1] < winH && at[1] + v.height > 0 && v.shapes.isEmpty()
            }.size
        }
        same(0, emptyVisible, "visible charts in list must not be empty after fling")
    }
    same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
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

// World.until runs its check on the main thread, where these answers need to run.
private fun awaitReading(what: String, ready: () -> Boolean) {
    val end = SystemClock.uptimeMillis() + 30_000
    while (!ready()) {
        check(SystemClock.uptimeMillis() < end) { "waited too long for $what" }
        SystemClock.sleep(100)
    }
}

/** What `nets.drip` shows after this word. */
private fun World.shown(what: String) = renderer.view.words().first { it.startsWith("$what ") }.removePrefix("$what ")

private fun World.setWifi(enabled: Boolean) {
    if (Build.VERSION.SDK_INT >= 29) {
        shell("svc wifi ${if (enabled) "enable" else "disable"}")
    } else {
        // On Android 8, shell (UID 2000) lacks CHANGE_WIFI_STATE for `svc wifi`, so use WifiManager directly.
        @Suppress("DEPRECATION")
        activity.applicationContext.getSystemService(android.net.wifi.WifiManager::class.java).isWifiEnabled = enabled
    }
}

private fun World.online() {
    setWifi(true)
    shell("svc data enable")
    awaitReading("validated Wi-Fi") {
        press("Read")
        SystemClock.sleep(200)
        shown("read") == "online"
    }
    until("the app to know") { shown("seen").endsWith("online") }
}

private fun World.followsNetworks() {
    val data = shell("settings get global mobile_data").trim()
    val wifi = shell("settings get global wifi_on").trim()
    try {
        online()
        press("Forget")
        setWifi(false)
        until("mobile data", 30) { shown("seen") == "online metered" }
        val down = SystemClock.elapsedRealtime()
        shell("svc data disable")
        until("no network", 30) { shown("seen") == "online metered, none" }
        val gone = SystemClock.elapsedRealtime() - down
        press("Read")
        until("a reading") { shown("read") == "none" }
        val up = SystemClock.elapsedRealtime()
        setWifi(true)
        // Wi-Fi is often there before Android has looked whether it leads anywhere.
        until("Wi-Fi", 30) { shown("seen") in listOf("online metered, none, online", "online metered, none, limited, online") }
        android.util.Log.i("DripNetwork", "none after $gone ms, online after ${SystemClock.elapsedRealtime() - up} ms")
        val all = shown("seen")
        SystemClock.sleep(1500)
        same(all, shown("seen"), "and nothing after it")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    } finally {
        setWifi(wifi != "0")
        shell("svc data " + if (data == "0") "disable" else "enable")
    }
}

/** The plugins of `samples/phone`. Those with the name of the app run its scripts too. */
// As the settings have them.
private val limits = PickLimits(bytes = 20L shl 20, reserve = 2L shl 20, cache = 200L shl 20, parallel = 3, timeout = 30_000, photos = 10)
private val loadLimits = LoadLimits(
    connect = 15_000, wait = 30_000, redirects = 5, tries = 10, quick = 1, retry = 1000, save = 5000, progress = 1000, notice = 120_000, http_engine = false, foreground = false,
)

val pluginTests: List<Pair<String, World.() -> Unit>> = listOf(
    "server hints count HTTP errors as replies and skip cancellation" to {
        val script = Script(this)
        val answers = LinkedBlockingQueue<Boolean>()
        val stop = main { script.app.hearServers { answers.add(it) } }
        val http = HttpAnswer(script.app)
        fun get() = script.begin(PageKind) { http.get(it, "https://in.example/status", "", 2000, 2000, 0, 1024, emptyMap(), emptyMap(), false) }
        val release = CountDownLatch(1)
        try {
            for (status in listOf(404, 500)) {
                Web.answer = { Reply(status) }
                get()
                script.next()
                same(true, answers.poll(5, TimeUnit.SECONDS))
            }
            Web.online = false
            get()
            script.next()
            same(false, answers.poll(5, TimeUnit.SECONDS))
            Web.online = true
            val entered = CountDownLatch(1)
            Web.answer = { entered.countDown(); release.await(5, TimeUnit.SECONDS); Reply(200) }
            val call = get()
            check(entered.await(5, TimeUnit.SECONDS))
            script.app.cancelled(call)
            release.countDown()
            same(null, answers.poll(300, TimeUnit.MILLISECONDS))
        } finally {
            release.countDown()
            Web.online = true
            main(stop)
        }
    },

    "small: battery reads without a screen, skips duplicates and catches up once" to {
        val app = activity.engine.plugins!!.app
        val blocks = AtomicInteger()
        DemoActivity.watch = { what, _ -> if (what == "block") blocks.incrementAndGet() }
        try {
            shell("dumpsys battery set level 70")
            until("initial 70 percent") { renderer.view.words().any { it.startsWith("bat 70 ") } }
            main { app.activity = null }
            try {
                press("Bat read")
                until("read 70 without a screen") { renderer.view.words().any { it.startsWith("bat read 70 ") } }
            } finally {
                main { app.activity = activity }
            }
            shell("dumpsys battery set level 10")
            until("10 percent live") { renderer.view.words().any { it.startsWith("bat 10 ") } }
            settle()
            val before = blocks.get()
            shell("dumpsys battery set level 10")
            SystemClock.sleep(500)
            same(before, blocks.get(), "equal battery value must not trigger redraw or change")

            main { activity.engine.background() }
            SystemClock.sleep(300)
            shell("dumpsys battery set level 60")
            SystemClock.sleep(500)
            // Unregistered in background: latest stays 10, while Battery.read() reads 60 fresh.
            check(renderer.view.words().any { it.startsWith("bat 10 ") }) { "updated while in background: ${renderer.view.words()}" }
            press("Bat read")
            until("read 60 in background") { renderer.view.words().any { it.startsWith("bat read 60 ") } }

            main { activity.engine.active() }
            until("catches up to 60 on return") { renderer.view.words().any { it.startsWith("bat 60 ") } }

            main { activity.engine.background() }
            SystemClock.sleep(300)
            shell("dumpsys battery set level 40")
            SystemClock.sleep(500)
            check(renderer.view.words().any { it.startsWith("bat 60 ") }) { "updated after second background: ${renderer.view.words()}" }
            same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
        } finally {
            DemoActivity.watch = null
            main { app.activity = activity }
            shell("dumpsys battery reset")
        }
    },

    "nets: network follows Wi-Fi and data off and on without a false handover" to { followsNetworks() },
    "nets: network follows them also when it asks a server" to {
        press("Accurate")
        until("a question") { shown("asked") != "0" }
        followsNetworks()
    },

    "nets: network asks one server, and recovers on another reply" to {
        online()
        val app = activity.engine.plugins!!.app
        press("Forget")
        press("Accurate")
        until("a question") { shown("asked") == "1" }
        // Only so often, whoever wants to know.
        repeat(2) {
            press("Check")
            until("the check") { shown("read") == "checked online" }
        }
        same("1", shown("asked"))
        Vtop.online = false
        val began = SystemClock.elapsedRealtime()
        app.serverAnswered(false)
        until("the server to be gone", 12) { shown("seen") == "limited" }
        android.util.Log.i("DripNetwork", "server down after ${SystemClock.elapsedRealtime() - began} ms")
        press("Check")
        until("the check") { shown("read") == "checked limited" }
        val asked = shown("asked")
        // What failed is no reason to ask again at once.
        app.serverAnswered(false)
        SystemClock.sleep(1500)
        same(asked, shown("asked"))
        Vtop.online = true
        app.serverAnswered(true)
        until("the way back") { shown("seen") == "limited, online" }
        // Nobody asks or hears while the app is away, and the first reading comes again.
        main { activity.engine.background() }
        SystemClock.sleep(500)
        app.serverAnswered(false)
        SystemClock.sleep(6000)
        same("limited, online", shown("seen"))
        main { activity.engine.active() }
        until("the first reading") { shown("seen") == "limited, online, online" }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "listen: outside plugin gets listening 0->1, 1->0 and Battery/Network initial events" to {
        // Test initial events through the real app Engine (Battery & Network migrated to listening).
        shell("dumpsys battery set level 55")
        try {
            until("initial battery and network") {
                val words = renderer.view.words().joinToString(" ")
                "bat 55" in words && "net Online" in words
            }
        } finally {
            shell("dumpsys battery reset")
        }
        // Test an outside Kotlin plugin directly on an Engine: first/last, redraw, cover, background, active, shutdown.
        val app = App(runner.targetContext)
        val events = LinkedBlockingQueue<Pair<String, Boolean>>()
        val outside = object : drip.plugin.Plugins(app) {
            override val made = drip.app.Plugins(app).made
            override val views = emptyMap<String, (App, drip.plugin.Caller) -> drip.plugin.Shown>()
            override fun asked(call: Long, effect: String, inputs: drip.plugin.Slots) =
                effect == "os.Os.tell" || effect == "os.Os.in_front" || effect == "os.Os.run"
            override fun listening(event: String, yes: Boolean) {
                events.add(event to yes)
            }
        }
        val folder = files("listen-outside")
        val engine = drip.engine.Engine(folder, folder, folder, outside)
        val window = java.nio.ByteBuffer.allocateDirect(48).order(java.nio.ByteOrder.LITTLE_ENDIAN)
            .put(9).putInt(1000).putInt(2000).putFloat(2f).putFloat(1f).putInt(40, 1000).apply { position(44); flip() }
        val blocks = LinkedBlockingQueue<ByteArray>()
        val phone = object : drip.engine.Phone {
            override fun present(changes: java.nio.ByteBuffer) {
                val copy = ByteArray(changes.remaining())
                changes.duplicate().get(copy)
                blocks.add(copy)
            }
            override fun measure(questions: java.nio.ByteBuffer): java.nio.ByteBuffer {
                val count = questions.order(java.nio.ByteOrder.LITTLE_ENDIAN).getInt()
                return java.nio.ByteBuffer.allocateDirect(16 * count).order(java.nio.ByteOrder.LITTLE_ENDIAN).apply {
                    repeat(count) { putInt(10).putInt(10).putInt(10).putInt(1) }
                    flip()
                }
            }
            override fun trouble(what: String) {}
            override fun ended() {}
            override fun failed(why: Throwable) {}
        }
        try {
            engine.start(activity.assets.open("listen").use { it.readBytes() }, phone)
            engine.deliver(window)
            check(blocks.poll(5, TimeUnit.SECONDS) != null)
            same(null, events.poll(200, TimeUnit.MILLISECONDS), "before active")
            main { engine.active() }
            val names = setOf("os.Os.heard", "os.Os.reached", "network.Network.changed")
            fun told() = List(names.size) { events.poll(5, TimeUnit.SECONDS) }.toSet()
            same(names.map { it to true }.toSet(), told())
            same(null, events.poll(200, TimeUnit.MILLISECONDS), "no view listener yet")
            main { engine.background() }
            same(names.map { it to false }.toSet(), told())
            main { engine.active() }
            same(names.map { it to true }.toSet(), told())
            engine.close()
            same(names.map { it to false }.toSet(), told())
        } finally {
            engine.close()
        }
    },

    "a plugin listens only in front and stops once even on engine exit" to {
        val app = Script(this).app
        var starts = 0
        var stops = 0
        fun listen() = app.whileVisible {
            starts++
            val stop = { stops++; Unit }
            stop
        }
        main {
            listen()
            app.visibility(true)
            listen()
            app.visibility(false)
            listen()
            same(1, starts)
            same(1, stops)
            app.visibility(true)
            listen()
        }
        app.ended()
        main {
            listen()
            same(2, starts)
            same(2, stops)
        }
    },

    "nets: unlock says when the phone has no lock, and wants a reason" to {
        val secure = activity.getSystemService(android.app.KeyguardManager::class.java).isDeviceSecure
        press("Ready")
        until("ready") { shown("locks") == "ready $secure" }
        press("Forget")
        press("Bad reasons")
        until("three refusals") { shown("locks") == List(3) { "bad Give a short reason on one line" }.joinToString(", ") }
        if (secure) return@to
        press("Forget")
        press("Unlock")
        until("no lock") { shown("locks") == "unlock no lock" }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "nets: unlock only accepts a fresh answer from the phone" to {
        val guard = activity.getSystemService(android.app.KeyguardManager::class.java)
        // Only on an emulator without a lock of its own, which gets one for this test.
        check(!guard.isDeviceSecure) { "the emulator has a lock already" }
        shell("locksettings set-pin 2580")
        try {
            until("the lock") { guard.isDeviceSecure }
            fun asks(button: String = "Unlock") {
                press("Forget")
                press(button)
                until("Android's question") { !activity.hasWindowFocus() }
                runner.uiAutomation.waitForIdle(500, 10_000)
            }
            /** The first back can be for the keyboard only. */
            fun leaves() {
                for (time in 1..3) {
                    if (main { activity.hasWindowFocus() }) return
                    runner.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK)
                    val end = SystemClock.uptimeMillis() + 2000
                    while (!main { activity.hasWindowFocus() } && SystemClock.uptimeMillis() < end) SystemClock.sleep(16)
                }
            }
            fun back() = until("back in the app") { activity.hasWindowFocus() }
            asks()
            shell("input text 2580")
            shell("input keyevent 66")
            until("a yes") { shown("locks") == "unlock true" }
            back()
            asks()
            leaves()
            until("a no") { shown("locks") == "unlock false" }
            back()
            // Nobody answers for as long as the app has said, and Android's window goes away (on Android 8 the PIN activity stays until dismissed).
            asks("Unlock soon")
            until("the end of the time") { shown("locks") == "soon false" }
            if (Build.VERSION.SDK_INT < 28) leaves()
            back()
            // A second question while one is open. The buttons of the app are behind Android's window, so this one is pressed without a finger.
            asks()
            main { generateSequence(showing("Unlock again")!!) { it.parent as? View }.first { it.isClickable }.performClick() }
            until("the second") { shown("locks") == "again false" }
            leaves()
            until("the first") { shown("locks") == "again false, unlock false" }
            back()
            // Another activity is another screen (on Android 8 the PIN activity stops this one until dismissed).
            asks()
            if (Build.VERSION.SDK_INT >= 28) {
                recreate()
            } else {
                val old = activity
                recreate {
                    for (time in 1..3) {
                        if (drip.demo.DemoActivity.opened !== old) break
                        runner.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK)
                        val end = SystemClock.uptimeMillis() + 2000
                        while (drip.demo.DemoActivity.opened === old && SystemClock.uptimeMillis() < end) SystemClock.sleep(16)
                    }
                }
            }
            until("a no after the change") { shown("locks") == "unlock false" }
            back()
            // It works again after all of that, and nothing is left of it.
            asks()
            shell("input text 2580")
            shell("input keyevent 66")
            until("a yes at the end") { shown("locks") == "unlock true" }
            back()
            until("nothing that is kept") { Rooms.of(activity.engine.plugins!!.app).names.keys.none { it.startsWith("unlock") } }
            same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
        } finally {
            shell("locksettings clear --old 2580")
        }
    },

    "small: share opens chooser, checks length and requires a screen" to {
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
            press("Share plain")
            shows("share plain ok")
            val first = shared.poll(5, TimeUnit.SECONDS) ?: throw Wrong("nothing was shared")
            same(null, first.getCharSequenceExtra(Intent.EXTRA_TITLE))
            @Suppress("DEPRECATION")
            val sent = first.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)!!
            same(Intent.ACTION_SEND, sent.action)
            same("text/plain", sent.type)
            same("Hello world", sent.getStringExtra(Intent.EXTRA_TEXT))

            press("Share titled")
            shows("share titled ok")
            val second = shared.poll(5, TimeUnit.SECONDS) ?: throw Wrong("nothing was shared with title")
            same("Pick app", second.getCharSequenceExtra(Intent.EXTRA_TITLE)?.toString())
            @Suppress("DEPRECATION")
            val sent2 = second.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)!!
            same("Hello title", sent2.getStringExtra(Intent.EXTRA_TEXT))

            press("Share long")
            shows("share long failed:This is too long to share")
            press("Share emoji")
            shows("share emoji failed:This is too long to share")
            same(null, shared.poll(200, TimeUnit.MILLISECONDS))
            same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")

            val app = activity.engine.plugins!!.app
            main { app.activity = null }
            try {
                press("Share plain")
                shows("share plain denied")
            } finally {
                main { app.activity = activity }
            }
        } finally {
            runner.removeMonitor(monitor)
        }
    },

    "small: share files through a read-only provider and forget old ones" to {
        val script = Script(this)
        script.app.activity = activity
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
            val share = ShareAnswer(script.app)
            val text = "drip replay 1\n" + "x".repeat(2 * 1024 * 1024)
            same("", script.ask(Kinds.nil) { share.send_file(it, "report.txt", "text/plain", text, "", 4L * 1024 * 1024) })
            val chooser = shared.poll(5, TimeUnit.SECONDS) ?: throw Wrong("nothing was shared")
            @Suppress("DEPRECATION")
            val sent = chooser.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)!!
            same(Intent.ACTION_SEND, sent.action)
            same("text/plain", sent.type)
            check(sent.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0) { "no read grant" }
            @Suppress("DEPRECATION")
            val uri = sent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)!!
            same(listOf("content", "drip.demo.drip.share.files", 1), listOf(uri.scheme, uri.authority, uri.pathSegments.size))
            val token = uri.pathSegments.single()
            check(token.length >= 32 && token.all { it in '0'..'9' || it in 'a'..'f' } && "report" !in token) { "token $token" }
            check(sent.clipData?.getItemAt(0)?.uri == uri) { "no clip data for the grant" }
            same(text, activity.contentResolver.openInputStream(uri)!!.use { it.readBytes().decodeToString() })
            same("text/plain", activity.contentResolver.getType(uri))
            activity.contentResolver.query(uri, null, null, null, null)!!.use { cursor ->
                check(cursor.moveToFirst())
                same("report.txt", cursor.getString(cursor.getColumnIndexOrThrow(OpenableColumns.DISPLAY_NAME)))
                same(text.toByteArray().size.toLong(), cursor.getLong(cursor.getColumnIndexOrThrow(OpenableColumns.SIZE)))
            }
            check(runCatching { activity.contentResolver.openOutputStream(uri, "w") }.isFailure) { "the provider can be written" }
            check(runCatching { activity.contentResolver.openInputStream(uri.buildUpon().path("/../$token").build()) }.isFailure) { "a path reaches another file" }
            val info = activity.packageManager.getProviderInfo(android.content.ComponentName(activity, SharedFiles::class.java), 0)
            same(false, info.exported)
            val folder = File(activity.cacheDir, "shared")
            val firstFile = folder.listFiles()!!.single()
            same(token, firstFile.name, "the token names the folder")
            val image = File(activity.cacheDir, "share-image.png").apply { writeBytes(byteArrayOf(1, 2, 3, 4)) }
            same("", script.ask(Kinds.nil) { share.send_image(it, "shot.png", "image/png", drip.plugin.Image(image.path), "", 100) })
            val second = shared.poll(5, TimeUnit.SECONDS) ?: throw Wrong("nothing was shared as an image")
            @Suppress("DEPRECATION")
            val sentImage = second.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)!!
            @Suppress("DEPRECATION")
            val imageUri = sentImage.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)!!
            check(!firstFile.exists() && folder.listFiles()!!.size == 1) { "the old file stays" }
            same("image/png", sentImage.type)
            same("shot.png", activity.contentResolver.query(imageUri, null, null, null, null)!!.use {
                it.moveToFirst()
                it.getString(it.getColumnIndexOrThrow(OpenableColumns.DISPLAY_NAME))
            })
            check(activity.contentResolver.openInputStream(imageUri)!!.use { it.readBytes().contentEquals(byteArrayOf(1, 2, 3, 4)) })
            same("failed 4 Give the type as `text/plain`", script.ask(Kinds.nil) { share.send_file(it, "a.txt", "bad", "x", "", 100) })
            same("failed 4 This file is too large to share", script.ask(Kinds.nil) { share.send_file(it, "a.txt", "text/plain", "abcdef", "", 3) })
            same("failed 4 This file is too large to share", script.ask(Kinds.nil) { share.send_image(it, "a.png", "image/png", drip.plugin.Image(image.path), "", 3) })
            check(runCatching { activity.contentResolver.openInputStream(uri) }.isFailure) { "the old address still works" }
            // After a day the file is gone too.
            val old = System.currentTimeMillis() - 2 * 24 * 60 * 60 * 1000L
            folder.listFiles()!!.single().let { it.setLastModified(old) }
            File(folder, "${folder.listFiles()!!.single().name}/file").setLastModified(old)
            check(runCatching { activity.contentResolver.openInputStream(imageUri) }.isFailure) { "an old file still works" }
            same(0, folder.listFiles()!!.size, "old files")
            main { script.app.activity = null }
            same("failed 2", script.ask(Kinds.nil) { share.send_file(it, "a.txt", "text/plain", "a", "", 10) })
            same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
        } finally {
            main { script.app.activity = activity }
            runner.removeMonitor(monitor)
        }
    },

    "small: apps builds only the requested actions and reports a missing app" to {
        val app = activity.engine.plugins!!.app
        main { app.activity = null }
        try {
            press("Apps map")
            shows("apps map denied")
        } finally {
            main { app.activity = activity }
        }
        val sent = mutableListOf<Intent>()
        val fake = main {
            object : Activity() {
                override fun startActivity(intent: Intent) {
                    if (sent.size == 4) throw ActivityNotFoundException()
                    sent += intent
                }
            }
        }
        main { app.activity = fake }
        try {
            press("Apps bad")
            val expected = listOf(
                "failed:Check the web address",
                "failed:Check the web address",
                "failed:Check the web address",
                "failed:Check the web address",
                "failed:Check the web address",
                "failed:Check the web address",
                "failed:Check the mail address",
                "failed:Check the mail subject",
                "failed:Check the mail body",
                "failed:Check the phone number",
                "failed:Check the place",
                "failed:Check the place",
            ).joinToString("|")
            shows("apps bad:$expected")
            check(sent.isEmpty())
            press("Apps good")
            shows("apps good ok")
            same(listOf(Intent.ACTION_VIEW, Intent.ACTION_SENDTO, Intent.ACTION_DIAL, Intent.ACTION_VIEW), sent.map { it.action })
            val selector = sent.first().selector!!
            same(Intent.ACTION_VIEW, selector.action)
            check(selector.hasCategory(Intent.CATEGORY_BROWSABLE))
            same("https:", selector.dataString)
            same(null, selector.data!!.host)
            same("https://in.example/", sent[0].dataString)
            same("mailto:a@in.example?subject=Hi%26bcc%3Dx&body=a%20%2B%20b", sent[1].dataString)
            same("tel", sent[2].scheme)
            same("+123", sent[2].data!!.schemeSpecificPart)
            same("geo:0,0?q=Park%20%26%20Lake", sent[3].dataString)
            press("Apps map")
            shows("apps map failed:No app on this phone can do that")
        } finally {
            main { app.activity = activity }
        }
    },
    "small: clipboard reads only text with a focused screen and hides a secret preview" to {
        val manager = main { activity.getSystemService(ClipboardManager::class.java) }
        val app = activity.engine.plugins!!.app
        until("focus") { activity.hasWindowFocus() }
        main { app.activity = null }
        try {
            press("Clip read")
            shows("clip read denied")
        } finally {
            main { app.activity = activity }
        }
        // Unfocused screen is also denied without reading the clipboard.
        val unfocused = main {
            object : Activity() {
                override fun hasWindowFocus() = false
            }
        }
        main { app.activity = unfocused }
        try {
            press("Clip read")
            shows("clip read denied")
        } finally {
            main { app.activity = activity }
        }
        if (Build.VERSION.SDK_INT >= 28) {
            manager.clearPrimaryClip()
            press("Clip read")
            shows("clip read:nil")
        }
        manager.setPrimaryClip(ClipData.newRawUri("", Uri.parse("content://in.example/file")))
        press("Clip read")
        shows("clip read:nil")
        press("Clip copy long")
        shows("clip copy long failed:Too much text to copy")
        press("Clip copy secret")
        shows("clip copy secret:${Build.VERSION.SDK_INT < 33}")
        press("Clip read")
        shows("clip read:hi 🌙")
        if (Build.VERSION.SDK_INT >= 33) check(manager.primaryClipDescription!!.extras!!.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE))
        press("Clip copy plain")
        shows("clip copy plain:${Build.VERSION.SDK_INT < 33}")
        press("Clip read")
        shows("clip read:plain text")
        if (Build.VERSION.SDK_INT >= 33) check(manager.primaryClipDescription?.extras?.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE) != true)
        // Spans are dropped and invalid UTF-16 surrogates are refused.
        val spanned = android.text.SpannableString("bold").apply {
            setSpan(android.text.style.StyleSpan(android.graphics.Typeface.BOLD), 0, 4, 0)
        }
        manager.setPrimaryClip(ClipData.newPlainText("", spanned))
        press("Clip read")
        shows("clip read:bold")
        manager.setPrimaryClip(ClipData.newPlainText("", "bad\uD800"))
        press("Clip read")
        shows("clip read failed:Invalid clipboard text")
        manager.setPrimaryClip(ClipData.newPlainText("", "x".repeat(51)))
        press("Clip read")
        shows("clip read failed:Too much text to paste")
        if (Build.VERSION.SDK_INT >= 28) manager.clearPrimaryClip()
    },
    "pick_android previews a JPEG with an EXIF quarter turn" to {
        val photo = File(activity.cacheDir, "quarter-turn.jpg")
        try {
            // Android 8's ExifInterface.getMimeType reads a 5000-byte signature header, so draw a patterned image > 5 KB.
            val bitmap = android.graphics.Bitmap.createBitmap(240, 120, android.graphics.Bitmap.Config.ARGB_8888)
            for (y in 0 until 120) for (x in 0 until 240) {
                bitmap.setPixel(x, y, android.graphics.Color.rgb((x * 13 + y * 7) and 0xFF, (x * 5 xor y * 11) and 0xFF, (x * 17 + y * 3) and 0xFF))
            }
            photo.outputStream().use { check(bitmap.compress(android.graphics.Bitmap.CompressFormat.JPEG, 95, it)) }
            android.media.ExifInterface(photo.path).apply {
                setAttribute(android.media.ExifInterface.TAG_ORIENTATION, android.media.ExifInterface.ORIENTATION_ROTATE_90.toString())
                saveAttributes()
            }
            val bytes = photo.readBytes()
            val old = android.graphics.BitmapFactory.decodeByteArray(bytes, 0, bytes.size)
            same(240 to 120, old.width to old.height)
            if (Build.VERSION.SDK_INT >= 28) {
                val preview = drip.renderer.From28.decode(bytes, false) { _, _ -> 1 }!!.bitmap
                same(120 to 240, preview.width to preview.height)
            }
        } finally {
            photo.delete()
        }
    },
    "pick_android keeps current choices until the oldest no longer fits" to {
        val cache = File(activity.cacheDir, "test-pick")
        val shelf = PickShelf()
        fun put() = shelf.begin(cache, 4096, 0, 3).also { shelf.end(it, 4096, 4 * 4096L) }
        val first = put()
        val second = put()
        repeat(2) { put() }
        check(first.exists())
        put()
        check(!first.exists() && second.exists())
        val next = PickShelf()
        next.end(next.begin(cache, 4096, 0, 3), null, 4096)
        check(!second.exists())
    },
    "pick_android checks replies and keeps only whole, bounded copies" to {
        val hindi = "हिन्दी, तस्वीर.pdf"
        same(hindi, displayName(hindi))
        same("a'b", displayName("a/\\'\u202eb\u0000\ud800"))
        same("a".repeat(119), displayName("a".repeat(119) + "😃"))
        same("file", displayName("../.."))
        same("file", displayName(""))
        same(120, displayName("a".repeat(1000)).length)
        val script = Script(this)
        val pick = PickAnswer(script.app)
        val one = Kinds.maybe(ChosenKind)
        val many = Kinds.list(ChosenKind)
        fun photo(maxSide: Long = 0, maxSize: Long = 0) = script.ask(one) { pick.photo(it, maxSide, maxSize, limits) }
        fun photos(limit: Long, maxSide: Long = 0, maxSize: Long = 0) = script.ask(many) { pick.photos(it, limit, maxSide, maxSize, limits) }
        check(photo()!!.startsWith("failed"))
        script.app.activity = activity
        check(script.ask(many) { pick.photos(it, 3, 0, 0, limits.copy(bytes = 4096, reserve = 0, cache = 8192, parallel = 1, timeout = 1000, photos = 2)) }!!.contains("2 photos"))
        check(photos(11)!!.contains("10 photos"))
        check(photo(maxSide = 32)!!.contains("64 and 16384"))
        check(photo(maxSize = 100)!!.contains("4 KB and 20 MB"))
        check(script.ask(one) { pick.file(it, listOf("bad"), limits) }!!.contains("MIME"))
        var reply = ActivityResult(Activity.RESULT_CANCELED, null)
        val requests = LinkedBlockingQueue<Intent>()
        val monitor = object : android.app.Instrumentation.ActivityMonitor() {
            override fun onStartActivity(intent: Intent): ActivityResult {
                requests += intent
                return reply
            }
        }
        runner.addMonitor(monitor)
        try {
            same("null", photo())
            val photoIntent = requests.remove()
            same(if (Build.VERSION.SDK_INT >= 33) MediaStore.ACTION_PICK_IMAGES else Intent.ACTION_OPEN_DOCUMENT, photoIntent.action)
            same("image/*", photoIntent.type)
            same("[]", photos(2))
            val multi = requests.remove()
            if (Build.VERSION.SDK_INT >= 33) same(2, multi.getIntExtra(MediaStore.EXTRA_PICK_IMAGES_MAX, 0))
            else check(multi.getBooleanExtra(Intent.EXTRA_ALLOW_MULTIPLE, false))
            reply = ActivityResult(Activity.RESULT_OK, Intent().setData(android.net.Uri.parse("file:///bad")))
            check(script.ask(one) { pick.file(it, listOf("image/png"), limits) }!!.contains("Invalid file"))
            same(Intent.ACTION_OPEN_DOCUMENT, requests.remove().action)
            if (Build.VERSION.SDK_INT >= 29) {
                val resolver = activity.contentResolver
                val uri = resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, ContentValues().apply {
                    put(MediaStore.MediaColumns.DISPLAY_NAME, "drip-test.png")
                    put(MediaStore.MediaColumns.MIME_TYPE, "image/png")
                    put(MediaStore.MediaColumns.IS_PENDING, 1)
                })!!
                try {
                    val bytes = hills()
                    resolver.openOutputStream(uri)!!.use { it.write(bytes) }
                    reply = ActivityResult(Activity.RESULT_OK, Intent().setData(uri))
                    val answer = photo()!!
                    check("image/png" in answer && bytes.size.toString() in answer) { answer }
                    val root = File(activity.cacheDir, "picked")
                    check(root.walk().any { it.isFile && it.readBytes().contentEquals(bytes) })
                    check(script.ask(one) { pick.file(it, listOf("text/plain"), limits) }!!.contains("wrong type"))
                    val clip = ClipData.newRawUri("a", uri).apply { addItem(ClipData.Item(uri)) }
                    reply = ActivityResult(Activity.RESULT_OK, Intent().apply { clipData = clip })
                    check(photo()!!.contains("at most 1"))
                    repeat(3) {
                        check("image/png" in photos(2)!!)
                    }
                    same(4, root.listFiles()!!.size)
                    resolver.openOutputStream(uri, "wt")!!.use { out ->
                        val block = ByteArray(1024 * 1024)
                        repeat(21) { out.write(block) }
                    }
                    reply = ActivityResult(Activity.RESULT_OK, Intent().setData(uri))
                    check(photo()!!.contains("20971520 bytes"))
                    check(root.walk().filter { it.isFile }.all { it.length() == bytes.size.toLong() })

                    // MIME parameter stripping and null-getType extension fallback over a real ContentProvider (Shelf).
                    same("text/plain", resolveMime("text/plain; charset=utf-8", "note.bin"))
                    same("application/pdf", resolveMime(null, "report.pdf"))
                    val loads = Loads.of(activity.applicationContext)
                    loads.remove("/pick-null-mime")
                    loads.start("/pick-null-mime", Secrets(emptyMap(), "", null)) { num ->
                        Load(num, "/pick-null-mime", "report.pdf", "App", "report.pdf", "https://a.example.com/r", emptyList(), emptyMap(), false, true, false, false, false, loadLimits)
                            // At its end from the start, or Android loads it at the same time.
                            .apply { state = State.Done; told = true }
                    }
                    val fakeLoad = loads.find("/pick-null-mime")!!
                    try {
                        loads.places.begin(fakeLoad, null)
                        loads.places.file(fakeLoad)!!.writeBytes("%PDF-1.4\n".toByteArray())
                        fakeLoad.type = null
                        val shelfUri = loads.places.address(fakeLoad)
                        same(null, resolver.getType(shelfUri))
                        val picked = PickCopy(activity.applicationContext, limits).read(listOf(shelfUri), listOf("application/pdf")).single()
                        same("application/pdf", picked.mime)
                        same("report.pdf", picked.name)
                    } finally {
                        loads.remove("/pick-null-mime")
                    }
                } finally {
                    resolver.delete(uri, null, null)
                }
            }
        } finally {
            runner.removeMonitor(monitor)
        }
    },
    "phone: recreating an activity ends its unanswered request once" to {
        val script = Script(this)
        script.begin(Kinds.text) { call ->
            main {
                val pending = drip.plugin.ActivityReply()
                pending.receive = { _, _ -> call.done("late") }
                pending.lost = { call.fail(drip.plugin.Error.Failed("closed")) }
                @Suppress("DEPRECATION")
                activity.fragmentManager.beginTransaction().add(pending, null).commitNow()
            }
        }
        recreate()
        check(script.next()!!.contains("closed"))
        same(null, script.next(100))
    },
    "plugins: simultaneous activities answer their own caller and skip cancelled calls" to {
        val script = Script(this)
        script.app.activity = activity
        val monitor = object : android.app.Instrumentation.ActivityMonitor() {
            override fun onStartActivity(intent: Intent) = ActivityResult(Activity.RESULT_OK, Intent(intent.action))
        }
        runner.addMonitor(monitor)
        try {
            main {
                for (name in listOf("first", "second", "gone")) {
                    val id = script.begin(Kinds.text) { call ->
                        call.launch(Intent(name)) { _, reply -> call.done("$name ${reply?.action}") }
                    }
                    if (name == "gone") script.app.cancelled(id)
                }
            }
            same(setOf("first first", "second second"), setOf(script.next(), script.next()))
            same(null, script.next(100))
        } finally {
            runner.removeMonitor(monitor)
        }
    },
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
        // Android 8 reports "(code 13)" without the "SQLITE_FULL" name.
        check("SQLITE_FULL" in said || "code 13" in said) { "$said after $pages pages" }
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

    "a plugin seals what it keeps, and nobody else can open it" to {
        val home = java.io.File(activity.noBackupFilesDir, "sealed-test").apply { deleteRecursively(); mkdirs() }
        val secret = "sealMarker77".toByteArray()
        val sealed = drip.plugin.Sealed(java.io.File(home, "key"))
        val closed = sealed.seal(secret)
        check("sealMarker77" !in String(closed, Charsets.ISO_8859_1)) { "it can be read" }
        check(!closed.contentEquals(sealed.seal(secret))) { "the same twice" }
        // After a restart, with the key from the file.
        check(drip.plugin.Sealed(java.io.File(home, "key")).open(closed).contentEquals(secret))
        check(sealed.open(sealed.seal(ByteArray(0))).isEmpty())
        val broken = closed.clone().also { it[it.size - 1] = (it[it.size - 1] + 1).toByte() }
        for (wrong in listOf(broken, ByteArray(0), secret)) {
            check(runCatching { sealed.open(wrong) }.exceptionOrNull() is IllegalStateException) { "opened ${wrong.size} bytes" }
        }
        check(runCatching { drip.plugin.Sealed(java.io.File(home, "other")).open(closed) }.exceptionOrNull() is IllegalStateException)
        home.deleteRecursively()
    },

    "http_android private query stays on the first request" to {
        val script = Script(this)
        val http = HttpAnswer(script.app)
        val token = "queryMarker77"
        fun get(path: String) = script.ask(PageKind) {
            http.get(it, "https://a.example.com$path", "", 15000, 30000, 5, 1024, emptyMap(), mapOf("a b" to "$token&é+"), false)
        }!!
        Web.asked.clear()
        Web.answer = { if (it.path.startsWith("/go")) Reply(302, headers = listOf("Location: /end?x=y")) else Reply(200) }
        val page = get("/file?k=v#here")
        check(token !in page && "/file?k=v#here" in page)
        check("/end?x=y" in get("/go"))
        same("failed 4 The address already has a query named `a b`", get("/bad?a%20b=old"))
        val encoded = "a%20b=$token%26%C3%A9%2B"
        same(listOf("GET /file?k=v&$encoded", "GET /go?$encoded", "GET /end?x=y"), Web.asked.toList())
    },

    "http_android asks a server, and says what became of it" to {
        val script = Script(this)
        val http = HttpAnswer(script.app)
        // The address has a test of its own.
        fun String?.short() = this?.let { if (it.startsWith("[")) it.substringBeforeLast(", ") + "]" else it }
        fun get(url: String) = script.ask(PageKind) { http.get(it, url, "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), emptyMap(), false) }.short()
        fun post(path: String) = script.ask(PageKind) {
            http.post(it, "https://a.example.com$path", mapOf("name" to "Zoë & co", "x" to ""), "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), Send.Plain, emptyMap(), false)
        }.short()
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
                "/long" -> Reply(200, ByteArray((8 shl 20) + 1))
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

    "http_android says where an answer came from, and sends headers and a form in parts" to {
        val script = Script(this)
        val http = HttpAnswer(script.app)
        val heard = java.util.concurrent.CopyOnWriteArrayList<Asked>()
        Web.answer = { asked ->
            heard += asked
            if (asked.path == "/login") Reply(302, headers = listOf("Location: /login/error?why=1")) else Reply(200)
        }
        fun get(headers: Map<String, String>) = script.ask(PageKind) { http.get(it, "https://a.example.com/login", "", 15_000, 30_000, 5, 8L shl 20, headers, emptyMap(), false) }
        same("[, 200, , https://a.example.com/login/error?why=1]", get(mapOf("User-Agent" to "Mozilla/5.0 (X11)", "x-key" to "a: b")))
        same(listOf("/login", "/login/error?why=1"), heard.map { it.path })
        for (one in heard) same("Mozilla/5.0 (X11) a: b", "${one.headers["user-agent"]} ${one.headers["x-key"]}", "also where the server sends it on")
        heard.clear()
        val wrong = listOf(
            "Host" to "b.example.com", "cookie" to "a=b", "Content-Length" to "3", "Transfer-Encoding" to "chunked", "" to "a", "A B" to "a", "A:" to "b",
            "A" to "b\r\nX: y", "A" to "b\nX: y", "A\nX" to "b", "A" to "ü",
        )
        for (one in wrong) same("failed 4 The question has a header that can't be sent", get(mapOf("Good" to "1", one)), "$one")
        same(0, heard.size, "nothing of these was sent")

        val form = linkedMapOf("code" to "123456", "a \"b\"\r\n" to "Zoë\r\n--x\r\n", "none" to "")
        same("[, 200, , https://a.example.com/code]", script.ask(PageKind) {
            http.post(it, "https://a.example.com/code", form, "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), Send.Parts, emptyMap(), false)
        })
        val sent = heard.single()
        val between = sent.headers["content-type"]!!.removePrefix("multipart/form-data; boundary=")
        check(between.length in 20..70 && between.all { it.isLetterOrDigit() || it == '-' }) { between }
        fun part(name: String, value: String) = "--$between\r\nContent-Disposition: form-data; name=\"$name\"\r\n\r\n$value\r\n"
        same(part("code", "123456") + part("a %22b%22%0D%0A", "Zoë\r\n--x\r\n") + part("none", "") + "--$between--\r\n", sent.body)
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
            val page = script.ask(PageKind) { http.get(it, url, cookies, 15_000, 30_000, 5, 8L shl 20, emptyMap(), emptyMap(), false) }!!
            check(page.startsWith("[, 200, ")) { page }
            return page.removePrefix("[, 200, ").substringBeforeLast(", ")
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
        val call = script.begin(PageKind) { HttpAnswer(script.app).get(it, "https://a.example.com/slow", "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), emptyMap(), false) }
        begun.poll(5, TimeUnit.SECONDS)
        check(Web.left.isEmpty()) { "closed too early" }
        script.app.cancelled(call)
        until("the end of the connection") { Web.left.isNotEmpty() }
        same(null, script.next(200), "an answer after the cancel")
    },

    "http_android uploads multipart files and raw PUT bodies with exact bytes and headers" to {
        val script = Script(this)
        val http = HttpAnswer(script.app)
        val dir = File(activity.cacheDir, "test-uploads").apply { deleteRecursively(); mkdirs() }
        val received = java.util.concurrent.CopyOnWriteArrayList<Triple<String, Map<String, String>, ByteArray>>()
        fun writeReply(out: java.io.OutputStream, status: Int, text: String, extra: List<String> = emptyList()) {
            val bytes = text.toByteArray()
            val head = (listOf("HTTP/1.1 $status OK", "Connection: close", "Content-Length: ${bytes.size}") + extra).joinToString("\r\n") + "\r\n\r\n"
            out.write(head.toByteArray())
            out.write(bytes)
            out.flush()
        }
        fun readExact(from: java.io.InputStream, len: Int): ByteArray {
            val out = ByteArray(len)
            var got = 0
            while (got < len) {
                val n = from.read(out, got, len - got)
                if (n < 0) break
                got += n
            }
            return out.copyOf(got)
        }
        try {
            val photoFile = File(dir, "photo.jpg").apply { writeBytes(ByteArray(4096) { (it * 31 + 7).toByte() }) }
            val pdfFile = File(dir, "doc.pdf").apply { writeBytes("%PDF-1.4\n\u0000binary\r\n--fake--\r\n".toByteArray(Charsets.ISO_8859_1)) }
            Web.raw = { method, path, headers, body, out, _ ->
                val len = headers["content-length"]?.toInt() ?: 0
                val rawBytes = readExact(body, len)
                received += Triple("$method $path", headers, rawBytes)
                when (path) {
                    "/away" -> writeReply(out, 307, "elsewhere", listOf("Location: https://b.example.com/target"))
                    "/again" -> writeReply(out, 307, "", listOf("Location: /final"))
                    "/see" -> writeReply(out, 303, "", listOf("Location: /done"))
                    else -> writeReply(out, 200, "ok ${rawBytes.size}")
                }
                true
            }
            val trickyName = "हिन्दी \"quote\"\\bad/\r\n\u0000name.jpg"
            val parts = listOf(
                Part("photo \"1\"\r\n\\", trickyName, "image/jpeg", drip.plugin.Image(photoFile)),
                Part("document", "Größe.pdf", "application/pdf", drip.plugin.Image(pdfFile)),
            )
            val form = linkedMapOf("note" to "Lunch", "empty" to "")
            val res = script.ask(PageKind) {
                http.upload(it, "https://a.example.com/receipts", parts, form, "", 15_000, 120_000, 5, 8L shl 20, mapOf("X-Req" to "7"), 20L shl 20, emptyMap(), 10, false)
            }!!
            check(res.startsWith("[ok ")) { res }
            val (reqLine, headers, wire) = received.single()
            same("POST /receipts", reqLine)
            same("7", headers["x-req"])
            val boundary = headers["content-type"]!!.removePrefix("multipart/form-data; boundary=")
            check(boundary.length in 40..70 && boundary.all { it.isLetterOrDigit() || it == '-' }) { boundary }
            same(wire.size.toString(), headers["content-length"])
            val expected = java.io.ByteArrayOutputStream().apply {
                fun put(s: String) = write(s.toByteArray(Charsets.UTF_8))
                put("--$boundary\r\nContent-Disposition: form-data; name=\"note\"\r\n\r\nLunch\r\n")
                put("--$boundary\r\nContent-Disposition: form-data; name=\"empty\"\r\n\r\n\r\n")
                put("--$boundary\r\nContent-Disposition: form-data; name=\"photo %221%22%0D%0A%5C\"; filename=\"हिन्दी %22quote%22%5Cbad_%0D%0A%00name.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n")
                write(photoFile.readBytes())
                put("\r\n")
                put("--$boundary\r\nContent-Disposition: form-data; name=\"document\"; filename=\"Größe.pdf\"\r\nContent-Type: application/pdf\r\n\r\n")
                write(pdfFile.readBytes())
                put("\r\n")
                put("--$boundary--\r\n")
            }.toByteArray()
            check(wire.contentEquals(expected)) { "multipart bytes differed: ${wire.size} vs ${expected.size}" }

            // Random filenames never inject header lines or unescaped quotes.
            val rng = java.util.Random(42)
            val alphabet = "abc\"\\\r\n/\u0000\u0007\u001f;='हिन्दी🎉"
            repeat(5) { round ->
                received.clear()
                val randomName = buildString { repeat(32) { append(alphabet[rng.nextInt(alphabet.length)]) } }
                val r = script.ask(PageKind) {
                    http.upload(it, "https://a.example.com/rand/$round", listOf(Part("f", randomName, "application/pdf", drip.plugin.Image(pdfFile))), emptyMap(), "", 15_000, 120_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), 10, false)
                }!!
                check(r.startsWith("[ok ")) { r }
                val bodyText = String(received.single().third, Charsets.UTF_8)
                val dispLine = bodyText.lineSequence().first { it.startsWith("Content-Disposition:") }
                check(dispLine.count { it == '"' } == 4 && '\r' !in dispLine && '\n' !in dispLine) { dispLine }
            }

            // Raw PUT single file.
            received.clear()
            val putRes = script.ask(PageKind) {
                http.put(it, "https://a.example.com/signed/1", drip.plugin.Image(pdfFile), "application/pdf", "", 15_000, 120_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), false)
            }!!
            check(putRes.startsWith("[ok ")) { putRes }
            val (putLine, putHeaders, putWire) = received.single()
            same("PUT /signed/1", putLine)
            same("application/pdf", putHeaders["content-type"])
            check(putWire.contentEquals(pdfFile.readBytes()))

            // Redirect rules: cross-host never sends file; same-host 307 rewinds and sends again; same-host 303 follows with GET.
            received.clear()
            same("[elsewhere, 307, , https://a.example.com/away]", script.ask(PageKind) {
                http.put(it, "https://a.example.com/away", drip.plugin.Image(pdfFile), "application/pdf", "", 15_000, 120_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), false)
            })
            same(listOf("PUT /away"), received.map { it.first })

            received.clear()
            check(script.ask(PageKind) {
                http.put(it, "https://a.example.com/again", drip.plugin.Image(pdfFile), "application/pdf", "", 15_000, 120_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), false)
            }!!.endsWith(", https://a.example.com/final]"))
            same(listOf("PUT /again", "PUT /final"), received.map { it.first })
            check(received[1].third.contentEquals(pdfFile.readBytes()))

            received.clear()
            check(script.ask(PageKind) {
                http.put(it, "https://a.example.com/see", drip.plugin.Image(pdfFile), "application/pdf", "", 15_000, 120_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), false)
            }!!.endsWith(", https://a.example.com/done]"))
            same(listOf("PUT /see", "GET /done"), received.map { it.first })

            // Pre-flight failures send zero requests: missing cache file, over limit, count 0 or 11, bad MIME, empty field.
            received.clear()
            val gone = File(dir, "evicted.jpg")
            check(script.ask(PageKind) {
                http.upload(it, "https://a.example.com/x", listOf(Part("f", "a.jpg", "image/jpeg", drip.plugin.Image(gone))), emptyMap(), "", 15_000, 120_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), 10, false)
            }!!.contains("no longer available"))
            check(script.ask(PageKind) {
                http.put(it, "https://a.example.com/x", drip.plugin.Image(gone), "image/jpeg", "", 15_000, 120_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), false)
            }!!.contains("no longer available"))
            check(script.ask(PageKind) {
                http.upload(it, "https://a.example.com/x", listOf(Part("f", "a.jpg", "image/jpeg", drip.plugin.Image(photoFile))), emptyMap(), "", 15_000, 120_000, 5, 8L shl 20, emptyMap(), 1024L, emptyMap(), 10, false)
            }!!.contains("too large"))
            check(script.ask(PageKind) {
                http.upload(it, "https://a.example.com/x", emptyList(), emptyMap(), "", 15_000, 120_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), 10, false)
            }!!.contains("1 and 10"))
            val eleven = List(11) { Part("f", "a.jpg", "image/jpeg", drip.plugin.Image(photoFile)) }
            check(script.ask(PageKind) {
                http.upload(it, "https://a.example.com/x", eleven, emptyMap(), "", 15_000, 120_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), 10, false)
            }!!.contains("at most 10"))
            check(script.ask(PageKind) {
                http.upload(it, "https://a.example.com/x", listOf(Part("f", "a.jpg", "image/jpeg\r\nX: 1", drip.plugin.Image(photoFile))), emptyMap(), "", 15_000, 120_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), 10, false)
            }!!.contains("type isn't valid"))
            check(script.ask(PageKind) {
                http.upload(it, "https://a.example.com/x", listOf(Part("", "a.jpg", "image/jpeg", drip.plugin.Image(photoFile))), emptyMap(), "", 15_000, 120_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), 10, false)
            }!!.contains("field name"))
            same(0, received.size, "pre-flight failures must not connect")
        } finally {
            Web.raw = null
            dir.deleteRecursively()
        }
    },

    "http_android streams 20 MB with small heap growth, handles cut, early 413, slow timeout and cancel" to {
        val script = Script(this)
        val http = HttpAnswer(script.app)
        val dir = File(activity.cacheDir, "test-stream-upload").apply { deleteRecursively(); mkdirs() }
        try {
            // 1. 20 MB file streamed with small JVM heap growth and exact SHA-256 match.
            val big = File(dir, "big.bin")
            val total = 20L * 1024 * 1024
            val expectedDigest = java.security.MessageDigest.getInstance("SHA-256")
            big.outputStream().use { out ->
                val block = ByteArray(65_536) { (it * 13 + 5).toByte() }
                var written = 0L
                while (written < total) {
                    val step = minOf(block.size.toLong(), total - written).toInt()
                    out.write(block, 0, step)
                    expectedDigest.update(block, 0, step)
                    written += step
                }
            }
            val expectedHex = expectedDigest.digest().joinToString("") { "%02x".format(it) }
            var serverBytes = 0L
            var serverHex = ""
            val rt = Runtime.getRuntime()
            fun usedHeap(): Long {
                System.gc()
                Thread.sleep(50)
                return rt.totalMemory() - rt.freeMemory()
            }
            val beforeHeap = usedHeap()
            var peakHeap = beforeHeap
            Web.raw = { _, _, headers, body, out, _ ->
                val want = headers["content-length"]!!.toLong()
                val md = java.security.MessageDigest.getInstance("SHA-256")
                val buf = ByteArray(65_536)
                var got = 0L
                while (got < want) {
                    val n = body.read(buf, 0, minOf(buf.size.toLong(), want - got).toInt())
                    if (n < 0) break
                    md.update(buf, 0, n)
                    got += n
                    if (got % (4L * 1024 * 1024) < buf.size) {
                        val cur = rt.totalMemory() - rt.freeMemory()
                        if (cur > peakHeap) peakHeap = cur
                    }
                }
                serverBytes = got
                serverHex = md.digest().joinToString("") { "%02x".format(it) }
                out.write("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\nok".toByteArray())
                out.flush()
                true
            }
            val putRes = script.ask(PageKind) {
                http.put(it, "https://a.example.com/big", drip.plugin.Image(big), "application/octet-stream", "", 15_000, 120_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), false)
            }!!
            val afterHeap = usedHeap()
            same("[ok, 200, , https://a.example.com/big]", putRes)
            same(total, serverBytes)
            same(expectedHex, serverHex)
            check(peakHeap - beforeHeap < 10L * 1024 * 1024 && afterHeap - beforeHeap < 8L * 1024 * 1024) {
                "heap grew peak=${(peakHeap - beforeHeap) / (1024 * 1024)} MB after=${(afterHeap - beforeHeap) / (1024 * 1024)} MB"
            }

            // 2. Server cuts the connection mid-upload -> Failed("The connection broke off"), never Offline.
            val medium = File(dir, "medium.bin").apply { writeBytes(ByteArray(2 * 1024 * 1024) { it.toByte() }) }
            Web.raw = { _, _, _, body, _, socket ->
                val buf = ByteArray(16_384)
                var got = 0
                while (got < 65_536) {
                    val n = body.read(buf)
                    if (n < 0) break
                    got += n
                }
                socket.close()
                true
            }
            same("failed 4 The connection broke off", script.ask(PageKind) {
                http.put(it, "https://a.example.com/cut", drip.plugin.Image(medium), "application/octet-stream", "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), false)
            })

            // 3a. Server answers 413 immediately without reading the body (fits in socket buffer) -> returns 413 Page cleanly.
            val mediumSmall = File(dir, "medium-small.bin").apply { writeBytes(ByteArray(16 * 1024) { it.toByte() }) }
            val earlyAttempts = AtomicInteger(0)
            Web.raw = { _, _, _, _, out, socket ->
                earlyAttempts.incrementAndGet()
                val msg = "Too large"
                out.write("HTTP/1.1 413 Payload Too Large\r\nConnection: close\r\nContent-Length: ${msg.length}\r\n\r\n$msg".toByteArray())
                out.flush()
                socket.close()
                true
            }
            same("[Too large, 413, , https://a.example.com/early413]", script.ask(PageKind) {
                http.put(it, "https://a.example.com/early413", drip.plugin.Image(mediumSmall), "application/octet-stream", "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), false)
            })
            same(1, earlyAttempts.get(), "413 must not retry")

            // 3b. Server answers 413 and closes while streaming 2 MB (> socket buffer) -> fails fast without hanging or retrying.
            earlyAttempts.set(0)
            val earlyLargeRes = script.ask(PageKind) {
                http.put(it, "https://a.example.com/early413-big", drip.plugin.Image(medium), "application/octet-stream", "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), false)
            }!!
            check(earlyLargeRes == "[Too large, 413, , https://a.example.com/early413-big]" || earlyLargeRes == "failed 4 The connection broke off") { earlyLargeRes }
            same(1, earlyAttempts.get(), "early 413 on large body must not retry")

            // 4. Slow server reply triggers TimedOut.
            val small = File(dir, "small.bin").apply { writeBytes(ByteArray(1024) { 1 }) }
            val releaseSlow = CountDownLatch(1)
            Web.raw = { _, _, headers, body, _, _ ->
                val want = headers["content-length"]!!.toInt()
                val buf = ByteArray(1024)
                var got = 0
                while (got < want) {
                    val n = body.read(buf)
                    if (n < 0) break
                    got += n
                }
                releaseSlow.await(5, TimeUnit.SECONDS)
                true
            }
            same("failed 1", script.ask(PageKind) {
                http.put(it, "https://a.example.com/slow-reply", drip.plugin.Image(small), "application/octet-stream", "", 15_000, 300, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), false)
            })
            releaseSlow.countDown()

            // 4b. Server reads 64 KB of a 20 MB upload and stops reading -> TimedOut soon after wait (1 s).
            val releaseStall = CountDownLatch(1)
            Web.raw = { _, _, _, body, _, _ ->
                val buf = ByteArray(16_384)
                var got = 0
                while (got < 65_536) {
                    val n = body.read(buf, 0, minOf(buf.size, 65_536 - got))
                    if (n < 0) break
                    got += n
                }
                releaseStall.await(15, TimeUnit.SECONDS)
                true
            }
            val stallStart = SystemClock.uptimeMillis()
            same("failed 1", script.ask(PageKind) {
                http.put(it, "https://a.example.com/stall-write", drip.plugin.Image(big), "application/octet-stream", "", 15_000, 1000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), false)
            })
            val stallElapsed = SystemClock.uptimeMillis() - stallStart
            releaseStall.countDown()
            check(stallElapsed in 800L..6000L) { "write stall took $stallElapsed ms" }

            // 4c. Slow server that keeps reading past wait (total > 1 s) succeeds because each chunk resets the watch.
            val moving = File(dir, "moving.bin").apply { writeBytes(ByteArray(8 * 1024 * 1024) { (it * 7).toByte() }) }
            Web.raw = { _, _, headers, body, out, _ ->
                val want = headers["content-length"]!!.toInt()
                val buf = ByteArray(65_536)
                var got = 0
                while (got < want) {
                    val stepEnd = minOf(want, got + 262_144)
                    while (got < stepEnd) {
                        val n = body.read(buf, 0, minOf(buf.size, stepEnd - got))
                        if (n < 0) break
                        got += n
                    }
                    if (got < want) Thread.sleep(60)
                }
                out.write("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\nok".toByteArray())
                out.flush()
                true
            }
            val movingStart = SystemClock.uptimeMillis()
            same("[ok, 200, , https://a.example.com/slow-moving]", script.ask(PageKind) {
                http.put(it, "https://a.example.com/slow-moving", drip.plugin.Image(moving), "application/octet-stream", "", 15_000, 1000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), false)
            })
            val movingElapsed = SystemClock.uptimeMillis() - movingStart
            check(movingElapsed >= 1200L) { "slow-moving finished too fast ($movingElapsed ms) to exceed wait=1000" }

            // 5. Cancelling mid-upload closes the connection promptly and sends no answer.
            val started = CountDownLatch(1)
            val closed = CountDownLatch(1)
            Web.raw = { _, _, _, body, _, _ ->
                val buf = ByteArray(8192)
                body.read(buf)
                started.countDown()
                try {
                    while (body.read(buf) >= 0) {
                        Thread.sleep(50)
                    }
                } catch (_: Exception) {
                } finally {
                    closed.countDown()
                }
                true
            }
            val call = script.begin(PageKind) {
                http.put(it, "https://a.example.com/slow-upload", drip.plugin.Image(big), "application/octet-stream", "", 15_000, 120_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), false)
            }
            check(started.await(5, TimeUnit.SECONDS)) { "upload didn't start" }
            script.app.cancelled(call)
            check(closed.await(5, TimeUnit.SECONDS)) { "upload socket didn't close on cancel" }
            same(null, script.next(200), "an answer after cancel")
        } finally {
            Web.raw = null
            dir.deleteRecursively()
        }
    },

    "pick_android strips EXIF GPS and resizes, then http_android uploads the picked photo and PDF" to {
        if (Build.VERSION.SDK_INT >= 29) {
            val script = Script(this)
            val pick = PickAnswer(script.app)
            val http = HttpAnswer(script.app)
            script.app.activity = activity
            val resolver = activity.contentResolver
            val photoUri = resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, "receipt.jpg")
                put(MediaStore.MediaColumns.MIME_TYPE, "image/jpeg")
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            })!!
            val pdfUri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, "application.pdf")
                put(MediaStore.MediaColumns.MIME_TYPE, "application/pdf")
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            })!!
            val tempPhoto = File(activity.cacheDir, "gps-source.jpg")
            var reply = ActivityResult(Activity.RESULT_CANCELED, null)
            val monitor = object : android.app.Instrumentation.ActivityMonitor() {
                override fun onStartActivity(intent: Intent): ActivityResult = reply
            }
            runner.addMonitor(monitor)
            try {
                val bmp = android.graphics.Bitmap.createBitmap(600, 300, android.graphics.Bitmap.Config.ARGB_8888)
                android.graphics.Canvas(bmp).drawColor(android.graphics.Color.BLUE)
                tempPhoto.outputStream().use { check(bmp.compress(android.graphics.Bitmap.CompressFormat.JPEG, 95, it)) }
                bmp.recycle()
                android.media.ExifInterface(tempPhoto.path).apply {
                    setAttribute(android.media.ExifInterface.TAG_ORIENTATION, android.media.ExifInterface.ORIENTATION_ROTATE_90.toString())
                    setAttribute(android.media.ExifInterface.TAG_GPS_LATITUDE, "16/1,30/1,0/1")
                    setAttribute(android.media.ExifInterface.TAG_GPS_LATITUDE_REF, "N")
                    setAttribute(android.media.ExifInterface.TAG_GPS_LONGITUDE, "80/1,30/1,0/1")
                    setAttribute(android.media.ExifInterface.TAG_GPS_LONGITUDE_REF, "E")
                    saveAttributes()
                }
                resolver.openOutputStream(photoUri)!!.use { it.write(tempPhoto.readBytes()) }
                val pdfBytes = "%PDF-1.7\nhello world\n".toByteArray()
                resolver.openOutputStream(pdfUri)!!.use { it.write(pdfBytes) }

                // Pick with max_side=200 and max_size=20_000 -> upright 100x200 JPEG with NO EXIF GPS.
                reply = ActivityResult(Activity.RESULT_OK, Intent().setData(photoUri))
                val pickedPhoto = script.ask(Kinds.maybe(ChosenKind)) { pick.photo(it, 200, 20_000, limits) }!!
                check("image/jpeg" in pickedPhoto) { pickedPhoto }
                val photoPath = pickedPhoto.substringAfterLast(", ").removeSuffix("]")
                val resizedFile = File(photoPath)
                check(resizedFile.isFile && resizedFile.length() in 1..20_000) { "path=$photoPath size=${resizedFile.length()}" }
                val decoded = android.graphics.BitmapFactory.decodeFile(resizedFile.path)!!
                same(100 to 200, decoded.width to decoded.height, "rotated and scaled to max_side=200")
                decoded.recycle()
                val exif = android.media.ExifInterface(resizedFile.path)
                same(null, exif.getAttribute(android.media.ExifInterface.TAG_GPS_LATITUDE), "GPS latitude stripped")
                same(null, exif.getAttribute(android.media.ExifInterface.TAG_GPS_LONGITUDE), "GPS longitude stripped")

                // Pick PDF via Pick.file.
                reply = ActivityResult(Activity.RESULT_OK, Intent().setData(pdfUri))
                val pickedPdf = script.ask(Kinds.maybe(ChosenKind)) { pick.file(it, listOf("application/pdf"), limits) }!!
                check("application/pdf" in pickedPdf) { pickedPdf }
                val pdfPath = pickedPdf.substringAfterLast(", ").removeSuffix("]")

                // Upload both picked files together in one multipart request.
                var uploaded = ByteArray(0)
                Web.raw = { _, _, headers, body, out, _ ->
                    val len = headers["content-length"]!!.toInt()
                    val buf = ByteArray(len)
                    var got = 0
                    while (got < len) {
                        val n = body.read(buf, got, len - got)
                        if (n < 0) break
                        got += n
                    }
                    uploaded = buf.copyOf(got)
                    out.write("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 4\r\n\r\ndone".toByteArray())
                    out.flush()
                    true
                }
                val parts = listOf(
                    Part("receipt", "receipt.jpg", "image/jpeg", drip.plugin.Image(resizedFile)),
                    Part("doc", "application.pdf", "application/pdf", drip.plugin.Image(File(pdfPath))),
                )
                same("[done, 200, , https://a.example.com/submit]", script.ask(PageKind) {
                    http.upload(it, "https://a.example.com/submit", parts, mapOf("kind" to "expense"), "", 15_000, 120_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), 10, false)
                })
                val asText = String(uploaded, Charsets.ISO_8859_1)
                check("Content-Type: image/jpeg" in asText && "Content-Type: application/pdf" in asText && "%PDF-1.7\nhello world\n" in asText) { "missing parts" }
            } finally {
                Web.raw = null
                runner.removeMonitor(monitor)
                tempPhoto.delete()
                resolver.delete(photoUri, null, null)
                resolver.delete(pdfUri, null, null)
            }
        }
    },

    "Photos.sampleSize bounds 12/48/108/200 MP and panoramas, and shrink handles a real 48 MP JPEG" to {
        // Pure sampling checks: every decoded size stays <= 16 MP (16_000_000 pixels).
        val cases = listOf(
            // 12 MP (4000x3000)
            Triple(4000, 3000, 4096) to 1,
            Triple(4000, 3000, 1600) to 2,
            // 48 MP (8000x6000)
            Triple(8000, 6000, 4096) to 2,
            Triple(8000, 6000, 5000) to 2,
            Triple(8000, 6000, 1600) to 4,
            // 108 MP (12000x9000)
            Triple(12000, 9000, 4096) to 4,
            Triple(12000, 9000, 16384) to 4,
            // 200 MP (16384x12288)
            Triple(16384, 12288, 16384) to 4,
            Triple(16384, 12288, 4096) to 4,
            // Long panoramas (48 MP and 30 MP)
            Triple(24000, 2000, 16384) to 2,
            Triple(24000, 2000, 4096) to 4,
            Triple(30000, 1000, 16384) to 2,
        )
        for ((input, expected) in cases) {
            val (w, h, cap) = input
            val s = drip.plugin.Photos.sampleSize(w, h, cap)
            same(expected, s, "${w}x${h} cap=$cap")
            val pixels = ((w.toLong() + s - 1) / s) * ((h.toLong() + s - 1) / s)
            check(pixels <= drip.plugin.Photos.MAX_DECODE_PIXELS) { "${w}x${h} sample=$s pixels=$pixels" }
        }

        // Real 48 MP (8000x6000) grayscale baseline JPEG generated directly without allocating a 48 MP bitmap.
        val raw48 = File(activity.cacheDir, "test-48mp-raw.jpg")
        val out48 = File(activity.cacheDir, "test-48mp-out.jpg")
        try {
            raw48.outputStream().buffered().use { out ->
                fun bytes(vararg values: Int) = values.forEach { out.write(it) }
                // SOI
                bytes(0xFF, 0xD8)
                // DQT (table 0, 8-bit, uniform 16)
                bytes(0xFF, 0xDB, 0x00, 0x43, 0x00)
                repeat(64) { out.write(16) }
                // SOF0: 8-bit, height=6000 (0x1770), width=8000 (0x1F40), 1 component (grayscale)
                bytes(0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x17, 0x70, 0x1F, 0x40, 0x01, 0x01, 0x11, 0x00)
                // DHT DC table 0: single 1-bit code 0 -> 0x00 (no all-ones code per ITU-T T.81)
                bytes(0xFF, 0xC4, 0x00, 0x14, 0x00, 1)
                repeat(15) { out.write(0) }
                bytes(0x00)
                // DHT AC table 0: single 1-bit code 0 -> 0x00 (EOB)
                bytes(0xFF, 0xC4, 0x00, 0x14, 0x10, 1)
                repeat(15) { out.write(0) }
                bytes(0x00)
                // SOS: 1 component, DC/AC table 0
                bytes(0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00)
                // 1000 x 750 = 750,000 8x8 blocks * 2 zero bits = 187,500 zero bytes
                out.write(ByteArray(187_500))
                // EOI
                bytes(0xFF, 0xD9)
            }
            android.media.ExifInterface(raw48.path).apply {
                setAttribute(android.media.ExifInterface.TAG_ORIENTATION, android.media.ExifInterface.ORIENTATION_ROTATE_90.toString())
                setAttribute(android.media.ExifInterface.TAG_GPS_LATITUDE, "16/1,30/1,0/1")
                setAttribute(android.media.ExifInterface.TAG_GPS_LATITUDE_REF, "N")
                setAttribute(android.media.ExifInterface.TAG_GPS_LONGITUDE, "80/1,30/1,0/1")
                setAttribute(android.media.ExifInterface.TAG_GPS_LONGITUDE_REF, "E")
                saveAttributes()
            }
            val rawBounds = android.graphics.BitmapFactory.Options().apply { inJustDecodeBounds = true }
            android.graphics.BitmapFactory.decodeFile(raw48.path, rawBounds)
            same(8000 to 6000, rawBounds.outWidth to rawBounds.outHeight, "generated 48 MP JPEG")

            // Shrink with maxSide=5000 (which alone would decode 48 MP) -> 16 MP cap samples by 2 -> 4000x3000 -> rotated 3000x4000.
            same(null, drip.plugin.Photos.shrink(raw48, out48, maxSide = 5000, maxSize = 500_000L))
            check(out48.isFile && out48.length() in 1..500_000L) { "size=${out48.length()}" }
            val outBounds = android.graphics.BitmapFactory.Options().apply { inJustDecodeBounds = true }
            android.graphics.BitmapFactory.decodeFile(out48.path, outBounds)
            same(3000 to 4000, outBounds.outWidth to outBounds.outHeight, "48 MP sampled to <= 16 MP and rotated")
            val outExif = android.media.ExifInterface(out48.path)
            same(null, outExif.getAttribute(android.media.ExifInterface.TAG_GPS_LATITUDE), "GPS latitude stripped")
            same(null, outExif.getAttribute(android.media.ExifInterface.TAG_GPS_LONGITUDE), "GPS longitude stripped")
        } finally {
            raw48.delete()
            out48.delete()
        }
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
        fun open(path: String) = script.begin(Kinds.nil, stays = true) { lines.open(it, "https://a.example.com$path", "", 60_000, 1L shl 20, 15_000) }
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
        sends += "data\n\ndata: c\n\n"
        until("the messages") { sends.isEmpty() }
        SystemClock.sleep(200)
        next(line)
        same("[a, b, , c]", script.next())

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

        // Empty messages take room as well.
        val empty = open("/events")
        same("", script.next())
        val start = sent.get()
        val many = "data\n\n".repeat(20_000)
        repeat(170) { sends += many }
        // Until the server waits, or has sent all of it.
        var took = -1
        while (sent.get() - start != took) {
            took = sent.get() - start
            SystemClock.sleep(1000)
        }
        check(took < 10_000_000) { "it took $took of empty messages" }
        script.app.cancelled(empty)
        sends.clear()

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
        fun load() = script.ask(Kinds.image) { PicturesAnswer(script.app).load(it, url, 20L shl 20, 64L shl 20, 15000, 30000, 5, 86400000) }!!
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

    "http_android reads a base64 picture and refuses what isn't one" to {
        val script = Script(this)
        val folder = File(activity.cacheDir, "pictures").apply { deleteRecursively() }
        val png = hills()
        val text = android.util.Base64.encodeToString(png, android.util.Base64.NO_WRAP)
        fun decode(what: String, each: Long = 20L shl 20) = script.ask(Kinds.image) {
            PicturesBase64Answer(script.app).from_base64(it, what, each, 64L shl 20)
        }!!
        val path = decode(text)
        check(File(path).readBytes().contentEquals(png)) { path }
        same("failed 4 This isn't a picture", decode("not a picture"))
        same(
            "failed 4 This isn't a picture",
            decode(android.util.Base64.encodeToString(byteArrayOf(1, 2, 3, 4), android.util.Base64.NO_WRAP)),
        )
        same("failed 4 This picture is too large", decode(text, each = 10))
        val giant = byteArrayOf(
            0x89.toByte(), 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d,
            0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x40, 0x01, 0x00, 0x00, 0x00, 0x01,
            0x08, 0x06, 0x00, 0x00, 0x00, 0xc9.toByte(), 0x5d, 0xdd.toByte(), 0x66, 0x00, 0x00, 0x00,
            0x56, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda.toByte(), 0xed.toByte(), 0xc1.toByte(), 0x31, 0x01, 0x00,
            0x00, 0x00, 0xc2.toByte(), 0xa0.toByte(), 0xf5.toByte(), 0x4f, 0xed.toByte(), 0x63, 0x0c, 0xa0.toByte(), 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0xe0.toByte(), 0x06, 0x00, 0x14, 0x00, 0x01, 0x62, 0x42, 0xa9.toByte(), 0xc4.toByte(), 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae.toByte(), 0x42, 0x60, 0x82.toByte(),
        )
        same(
            "failed 4 This picture is too large",
            decode(android.util.Base64.encodeToString(giant, android.util.Base64.NO_WRAP)),
        )
        folder.deleteRecursively()
    },

    "http_android makes room for pictures, but keeps those that the app has got" to {
        val script = Script(this)
        val folder = File(activity.cacheDir, "pictures").apply { deleteRecursively() }
        val size = hills().size.toLong()
        fun load(pictures: PicturesAnswer, name: String) = File(script.ask(Kinds.image) { pictures.load(it, "https://a.example.com/$name.png", size, 2 * size, 15000, 30000, 5, 86400000) }!!)
        Web.answer = { Reply(200, hills()) }
        val before = PicturesAnswer(script.app)
        val old = listOf("a", "b").map { load(before, it) }
        old.forEachIndexed { at, file -> file.setLastModified(System.currentTimeMillis() - 10_000 + 1000 * at) }
        // The app begins again. There is room for two, and it shows three new ones.
        val now = PicturesAnswer(script.app)
        val first = load(now, "c")
        same(listOf(false, true, true), (old + first).map { it.exists() }, "the oldest one goes")
        val all = listOf(first, load(now, "d"), load(now, "e"))
        same(listOf(false, false), old.map { it.exists() }, "those of the last run")
        check(all.all { it.exists() }) { "a picture is gone that the app shows" }
        folder.deleteRecursively()
    },

    "http_android handles uppercase charset, SSE cleanup and missing picture cache" to {
        val script = Script(this)
        val http = HttpAnswer(script.app)
        Web.answer = { asked ->
            when (asked.path) {
                "/upper" -> Reply(200, "Größe".toByteArray(Charsets.ISO_8859_1), listOf("Content-Type: text/plain; CHARSET=ISO-8859-1"))
                "/fake-sse" -> Reply(200, "data: hi\n\n".toByteArray(), listOf("Content-Type: text/event-stream-other"))
                else -> Reply(200, hills())
            }
        }
        // 1) Uppercase CHARSET= parameter must be honored.
        val page = script.ask(PageKind) { http.get(it, "https://a.example.com/upper", "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), emptyMap(), false) }!!
        check("Größe" in page) { "expected ISO-8859-1 decoded body, got $page" }

        // 2) SSE rejects non-exact media types and cleans up failed entries from `all`.
        val lines = LinesAnswer(script.app)
        val badSse = script.ask(Kinds.nil) { lines.open(it, "https://a.example.com/fake-sse", "", 5_000, 1L shl 20, 5_000) }
        same("failed 4 The server sends no messages here", badSse)
        val allField = LinesAnswer::class.java.getDeclaredField("all").apply { isAccessible = true }
        same(0, (allField.get(lines) as Map<*, *>).size, "failed SSE open leaked map entry")

        // 3) Pictures survives Android deleting the cached file while a refresh is in flight.
        val folder = File(activity.cacheDir, "pictures").apply { deleteRecursively() }
        val pictures = PicturesAnswer(script.app)
        val url = "https://a.example.com/vanish.png"
        val first = File(script.ask(Kinds.image) { pictures.load(it, url, 20L shl 20, 64L shl 20, 15_000, 30_000, 5, 86_400_000) }!!)
        first.setLastModified(System.currentTimeMillis() - 2 * 86_400_000L)
        Web.answer = {
            // Simulate Android's cache cleaner deleting `old` right as the server answers.
            first.delete()
            Reply(200, byteArrayOf(9, 8, 7, 6))
        }
        val refreshed = File(script.ask(Kinds.image) { pictures.load(it, url, 20L shl 20, 64L shl 20, 15_000, 30_000, 5, 86_400_000) }!!)
        check(refreshed.exists() && refreshed.readBytes().contentEquals(byteArrayOf(9, 8, 7, 6))) { "refresh failed after old deleted: $refreshed" }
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

    "phone: canvas draws a line chart, a ring, a path and a list" to {
        canvasCharts("gviews-light", dark = false, mirrored = false, checkList = true)
    },

    "phone, dark: canvas draws in dark mode" to {
        canvasCharts("gviews-dark", dark = true, mirrored = false)
    },

    "phone, mirrored: canvas mirrors from right to left" to {
        canvasCharts("gviews-rtl", dark = false, mirrored = true)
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
            if (time == 0) {
                system("permission_deny_button")
            } else if (android.os.Build.VERSION.SDK_INT < 29) {
                system("do_not_ask_checkbox")
                system("permission_deny_button")
            } else {
                system("permission_deny_and_dont_ask_again_button", "permission_deny_button")
            }
            shows("no: true")
            state(if (time == 0) "not yet" else "blocked")
        }
        // The user goes to the settings, which stand above the app, and allows it there.
        press("Look")
        press("Open settings")
        until("the settings") { runner.uiAutomation.rootInActiveWindow?.packageName == "com.android.settings" }
        if (android.os.Build.VERSION.SDK_INT >= 28) {
            runner.uiAutomation.grantRuntimePermission("drip.demo", camera)
        } else {
            runner.uiAutomation.executeShellCommand("pm grant drip.demo $camera").close()
            until("the camera") { activity.checkSelfPermission(camera) == PackageManager.PERMISSION_GRANTED }
        }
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

    "background_android is late by a few minutes at most, whenever Android comes" to {
        val minute = 60_000L
        for (far in listOf(1L, 5, 9, 10, 60, 24 * 60, 30 * 24 * 60)) for (late in 0..4) {
            var now = 0L
            var steps = 0
            while (now < far * minute) {
                val asked = Plans.step(far * minute, now)
                check(asked in now + 1..far * minute) { "$far minutes: $asked at $now" }
                // Android comes when it wants to, from the moment itself to three quarters of the time until then later.
                now = asked + (asked - now) * 3 / 4 * late / 4
                steps += 1
            }
            check(now <= (far + 4) * minute) { "$far minutes: late by ${now - far * minute} ms" }
            check(steps <= 12) { "$far minutes: the phone wakes up $steps times" }
            if (late == 4) same(1, steps, "$far minutes, when the phone sleeps")
        }
    },

    "background_android leaves alarms for the moment itself, when Android gives two in an hour" to {
        val minute = 60_000L
        val random = kotlin.random.Random(1)
        for (far in 1L..400) for (late in 0..8) {
            val came = ArrayList<Long>()
            var now = 0L
            while (now < far * minute) {
                val asked = Plans.step(far * minute, now, Plans.TWO_AN_HOUR)
                val part = if (late < 5) late / 4.0 else random.nextDouble()
                // The third waits until an hour after the first. Android adds an hour at most by itself.
                val free = came.filter { it > asked - 60 * minute }.let { if (it.size < 2) asked else it[it.size - 2] + 60 * minute }
                now = maxOf(free, asked + (minOf((asked - now) * 3 / 4, 60 * minute) * part).toLong())
                came += now
            }
            check(now <= (far + 27) * minute) { "$far minutes: late by ${now - far * minute} ms, after $came" }
        }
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

    "notes: one written without a signal arrives while the app is closed" to {
        Vtop.online = false
        write("Read chapter 3", "A note")
        press("Save")
        shows("1 not sent yet")
        until("the first try") { Vtop.tried.size == 1 }
        until("the next one") { planned("SendNotes", "notes").isNotEmpty() }
        // The job that failed has ended before Android begins it again.
        android.os.SystemClock.sleep(1000)
        restart {
            Vtop.online = true
            begins(planned("SendNotes", "notes").first())
            until("the note") { Vtop.notes.toList() == listOf("Read chapter 3") }
        }
        until("nothing to send") { renderer.view.words().none { "not sent yet" in it } }
        // The next one goes at once.
        write("Bring a lens", "A note")
        press("Save")
        until("the second note") { Vtop.notes.toList() == listOf("Read chapter 3", "Bring a lens") }
        until("nothing to send") { renderer.view.words().none { "not sent yet" in it } }
        val tried = Vtop.tried.toList()
        same(true, tried.size >= 3 && tried.dropLast(1).distinct().size == 1 && tried.distinct().size == 2, "the same id at each try: $tried")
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
        // Android loses it in a restart, without a delete intent, and the app begins anew.
        notices.cancel("lesson", 1)
        until("the end") { notices.activeNotifications.isEmpty() }
        restart()
        press("Lesson")
        val back = notice("lesson")
        same("Compilers", back.says(TITLE))
        check(back.flags and Notification.FLAG_ONLY_ALERT_ONCE != 0) { "it would make a sound again" }
        // The user wipes it, and Android sends its delete intent.
        val wipe = back.deleteIntent
        check(wipe != null) { "a notice has a delete intent" }
        notices.cancel("lesson", 1)
        wipe!!.send()
        shows("woke plugin.notices.wiped")
        press("Lesson")
        press("What")
        shows("there ")
        same(0, notices.activeNotifications.size, "it isn't told again after a wipe")
        press("Next")
        same("Physics", notice("lesson").says(TITLE))
        check(notice("lesson").flags and Notification.FLAG_ONLY_ALERT_ONCE == 0) { "other news makes a sound" }
        press("What")
        shows("there lesson: Physics, ")
        press("Take")
        until("the end") { notices.activeNotifications.isEmpty() }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "tells: a notice has a bar, a timer, a word, an end, stays and a chip" to {
        if (Build.VERSION.SDK_INT >= 33) runner.uiAutomation.grantRuntimePermission("drip.demo", NOTIFICATIONS)
        press("Full")
        val full = notice("full", "Upload")
        same(1000, full.extras.getInt(Notification.EXTRA_PROGRESS_MAX))
        same(500, full.extras.getInt(Notification.EXTRA_PROGRESS))
        same(false, full.extras.getBoolean(Notification.EXTRA_PROGRESS_INDETERMINATE))
        same("Room 1", full.extras.getCharSequence(Notification.EXTRA_SUB_TEXT)?.toString())
        same(true, full.extras.getBoolean(Notification.EXTRA_SHOW_CHRONOMETER))
        same(true, full.extras.getBoolean(Notification.EXTRA_CHRONOMETER_COUNT_DOWN))
        same("2m", full.extras.getString("android.shortCriticalText"))
        same(true, full.extras.getBoolean("android.requestPromotedOngoing"))
        check(full.flags and Notification.FLAG_ONGOING_EVENT != 0) { "it stays" }
        check(full.`when` > System.currentTimeMillis()) { "it counts down to a moment that comes" }
        val info = activity.packageManager.getPackageInfo("drip.demo", PackageManager.GET_PERMISSIONS)
        check(info.requestedPermissions?.contains("android.permission.POST_PROMOTED_NOTIFICATIONS") == true) { "the permission is in the manifest" }
        press("Endless")
        val endless = notice("endless", "Waiting")
        same(true, endless.extras.getBoolean(Notification.EXTRA_PROGRESS_INDETERMINATE))
        same(true, endless.extras.getBoolean(Notification.EXTRA_SHOW_CHRONOMETER))
        same(false, endless.extras.getBoolean(Notification.EXTRA_CHRONOMETER_COUNT_DOWN))
        check(endless.`when` < System.currentTimeMillis()) { "it counts up from a moment that was" }
        // A notice with an end goes by itself, its delete intent isn't a wipe, and it comes back in silence.
        press("Brief")
        val brief = notice("brief")
        until("its end", 10) { notices.activeNotifications.none { it.tag == "brief" } }
        shows("woke plugin.notices.wiped")
        SystemClock.sleep(300)
        press("Brief")
        val again = notice("brief")
        check(again.flags and Notification.FLAG_ONLY_ALERT_ONCE != 0) { "it comes back without a sound" }
        notices.cancelAll()
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "tells: silent is on the lock screen without sound or vibration" to {
        if (Build.VERSION.SDK_INT >= 33) runner.uiAutomation.grantRuntimePermission("drip.demo", NOTIFICATIONS)
        press("Sound")
        notice("sound")
        val sound = notices.getNotificationChannel("silent")
        same(NotificationManager.IMPORTANCE_DEFAULT, sound.importance)
        check(sound.sound != null) { "a normal channel has a sound" }
        press("Hushed")
        val hushed = notice("hushed")
        same("silent.silent", hushed.channelId)
        val silent = notices.getNotificationChannel("silent.silent")
        same("Hush", silent.name.toString())
        same(NotificationManager.IMPORTANCE_DEFAULT, silent.importance)
        same(null, silent.sound)
        same(false, silent.shouldVibrate())
        notices.cancelAll()
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "tells: clear all wipes each notice" to {
        if (Build.VERSION.SDK_INT >= 33) runner.uiAutomation.grantRuntimePermission("drip.demo", NOTIFICATIONS)
        press("Lesson")
        press("Secret")
        val lesson = notice("lesson", "Compilers")
        val secret = notice("secret", "A message")
        for ((name, it) in listOf("lesson" to lesson, "secret" to secret)) {
            notices.cancel(name, 1)
            it.deleteIntent.send()
        }
        until("clear all") { notices.activeNotifications.isEmpty() }
        shows("wokes 2")
        press("Lesson")
        press("What")
        shows("there ")
        same(0, notices.activeNotifications.size, "a wiped notice stays away")
        notices.cancelAll()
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

    "loads: only an old phone asks before a file goes into the phone's Downloads" to {
        val it = Loading(this)
        it.serve { Reply(200, "file".toByteArray(), listOf("Content-Type: text/plain")) }
        if (Build.VERSION.SDK_INT < 29) {
            check(activity.checkSelfPermission("android.permission.WRITE_EXTERNAL_STORAGE") != PackageManager.PERMISSION_GRANTED) { "it's allowed already" }
            press("Public")
            // The app's own screen says why first.
            press("Continue")
            system("permission_deny_button")
            shows("problem denied")
            same(emptyList<Any>(), it.loads.all())
            // No tap counts while that screen still leaves.
            until("the end of the reason") { "Continue" !in renderer.view.words() }
            settle()
            press("Public")
            press("Continue")
            system("permission_allow_button")
        } else {
            press("Public")
        }
        until("the beginning") { it.one("public") != null }
        same(State.Done, it.ends(this, "public"))
        same("Everybody.txt", it.nameOf("public"))
        it.loads.remove("public")
    },

    "loads: a download goes on where it stopped, and leaves nothing when it is cancelled" to {
        val file = ByteArray(400_000) { (it * 31 / 7).toByte() }
        val it = Loading(this)
        val folder = File(activity.getExternalFilesDir(null), "downloads")
        val ranges = CopyOnWriteArrayList<String>()
        var open = false
        it.serve { asked ->
            if (asked.path == "/none") return@serve Reply(404)
            ranges += asked.headers["range"] ?: "-"
            // The first answer breaks off in the middle, and then the server has too much to do.
            if (ranges.size > 1 && !open) Reply(503) else part(asked, file, cut = ranges.size == 1)
        }
        same("", it.start("/notes", "The notes", cookies = jar("who", "ada")))
        // The app itself begins one too, with what a script says.
        press("Begin")
        until("the break") { ranges.size >= 3 && it.one("/notes")!!.run { state == State.Waiting && loaded == 200_000L } }
        // Nobody has the app open when the rest comes, and the app hears of it.
        restart {
            open = true
            begins(scheduler.allPendingJobs.single { job -> job.id == Loads.FIRST + it.loads.find("/notes")!!.number })
            until("the end", 60) { "/notes true" in saved() }
        }
        same(listOf("-", "bytes=200000-"), ranges.distinct())
        check(it.read("/notes").contentEquals(file)) { "it's another file" }
        same("The notes.pdf", it.nameOf("/notes"))
        same(listOf("The notes", 400_000L, 400_000L), it.one("/notes")!!.run { listOf(title, loaded, size) })
        shows("files /notes 400000, begun 0")
        press("Cancel")
        shows("files /notes 400000")
        press("Open")
        shows("problem This file isn't there any more")

        // One that hangs is cancelled, and takes its half file along.
        it.serve { asked -> part(asked, file, cut = true) }
        it.start("/slow")
        until("some of it") { it.one("/slow")!!.loaded > 0 }
        shows("open true")
        val files = folder.walk().count { it.isFile }
        // The same name again changes nothing about it.
        it.start("/slow")
        it.loads.remove("/slow")
        until("the end of the half file") { folder.walk().count { it.isFile } == files - 1 }
        until("the end of the connection") { "/slow" in Web.left }
        same(listOf("GET /slow"), it.asked)
        shows("open false")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
        for (load in it.loads.all()) it.loads.remove(load.name)
        same(0, folder.walk().count { it.isFile }, "files")
    },

    "loads: Android can stop it in the middle, and it goes on from there" to {
        val it = Loading(this)
        val file = ByteArray(300_000) { (it * 7 / 3).toByte() }
        val ranges = CopyOnWriteArrayList<String>()
        it.serve { asked ->
            ranges += asked.headers["range"] ?: "-"
            part(asked, file, cut = ranges.size == 1)
        }
        it.start("/slow")
        until("the middle") { it.one("/slow")!!.loaded == 150_000L }
        val job = Loads.FIRST + it.loads.find("/slow")!!.number
        val said = runner.uiAutomation.executeShellCommand("cmd jobscheduler timeout drip.demo $job")
        android.os.ParcelFileDescriptor.AutoCloseInputStream(said).use { it.readBytes().let {} }
        until("the stop") { it.one("/slow")!!.state == State.Waiting }
        same(150_000L, it.one("/slow")!!.loaded)
        begins(scheduler.allPendingJobs.single { it.id == job })
        same(State.Done, it.ends(this, "/slow"))
        same(listOf("-", "bytes=150000-"), ranges)
        check(it.read("/slow").contentEquals(file)) { "it's another file" }
        it.loads.remove("/slow")
    },

    "loads: another version of the file never meets the half one" to {
        val it = Loading(this)
        val old = ByteArray(300_000) { 1 }
        val new = ByteArray(250_000) { 2 }
        for (path in listOf("/changed", "/weak", "/wrong", "/liar")) {
            var count = 0
            it.serve { asked ->
                count += 1
                when {
                    count == 1 -> part(asked, old, if (path == "/weak") "W/\"one\"" else "\"one\"", cut = true)
                    // It sends a part of another file, or another part. Both are as long as what is missing.
                    path == "/wrong" && count == 2 -> Reply(206, ByteArray(150_000), listOf("ETag: \"two\"", "Content-Range: bytes 150000-299999/300000"))
                    path == "/liar" && count == 2 -> Reply(206, ByteArray(150_000), listOf("ETag: \"one\"", "Content-Range: bytes 10-150009/300000"))
                    else -> part(asked, new, "\"two\"")
                }
            }
            it.start(path)
            same(State.Done, it.ends(this, path), path)
            check(it.read(path).contentEquals(new)) { "$path has two halves" }
        }
        // One that says how long it is and sends less is never done.
        it.serve { asked -> part(asked, old, cut = asked.path == "/short") }
        it.start("/short")
        until("two halves") { it.asked.size >= 2 && it.one("/short")!!.loaded > 0 }
        check(it.one("/short")!!.state != State.Done) { "half a file is done" }
        it.loads.remove("/short")
    },

    "loads: what Http gave as cookies signs a download in" to {
        val files = Loading(this)
        val seen = ArrayList<String>()
        val redirect = "Location: /file"
        files.serve { asked ->
            seen += "${asked.path} ${asked.headers["cookie"] ?: "-"}"
            when (asked.path) {
                "/login" -> Reply(200, headers = listOf("Set-Cookie: who=ada; Secure", "Set-Cookie: deep=1; Path=/files", "Set-Cookie: gone=1; Max-Age=0"))
                "/go" -> Reply(302, headers = listOf(redirect, "Set-Cookie: step=2", "Set-Cookie: who=eve"))
                else -> Reply(200, byteArrayOf(1))
            }
        }
        val script = Script(this)
        script.ask(PageKind) { HttpAnswer(script.app).get(it, "https://a.example.com/login", "", 15000, 30000, 5, 1024, emptyMap(), emptyMap(), false) }!!
        fun line(host: String, path: String, wide: Boolean, until: Long, name: String) = "$host\t$path\t$wide\ttrue\t$until\t$name\t1"
        val both = listOf(
            jar("who", "ada"), line("a.example.com", "/files", false, 0, "deep"), line("example.com", "/", true, 0, "all"),
            line("b.example.com", "/", false, 0, "other"), line("a.example.com", "/", false, 1000, "old"),
        ).joinToString("\n")
        for (path in listOf("/files/x", "/file", "/go")) {
            same("", files.start(path, cookies = both))
            same(State.Done, files.ends(this, path))
            files.loads.remove(path)
        }
        same(listOf("/login -", "/files/x deep=1; who=ada; all=1", "/file who=ada; all=1", "/go who=ada; all=1", "/file all=1; step=2; who=eve"), seen)
        same("failed 4 `cookies` isn't what `Http` gave as `page.cookies`", files.start("/plain", cookies = "who=ada"))
    },

    "loads: a sign-in page cannot replace a PDF, even on resume" to {
        mayWrite()
        val files = Loading(this)
        val pdf = listOf("APPLICATION/Pdf")
        for (path in listOf("/login", "/missing", "/resume")) {
            files.serve { asked ->
                when {
                    path == "/missing" -> Reply(200, "unknown".toByteArray())
                    path != "/resume" -> Reply(200, "sign in".toByteArray(), listOf("Content-Type: text/html"))
                    "range" !in asked.headers -> part(asked, ByteArray(100000), cut = true)
                    else -> Reply(206, ByteArray(50000), listOf("Content-Type: text/html", "Content-Range: bytes 50000-99999/100000"))
                }
            }
            same("", files.start(path, types = pdf))
            same(State.Failed, files.ends(this, path))
            same(Why.WrongType, files.one(path)!!.why)
            same(if (path == "/resume") 2 else 1, files.asked.size)
            same(0L, files.one(path)!!.loaded)
            check(files.loads.places.isGone(files.loads.find(path)!!))
        }
        // Many servers say the same of every file. Then the end of the name that they propose counts, and not the name.
        val some = "Content-Type: application/octet-stream"
        val names = listOf("attachment; filename=\"../a b.PDF\"", "attachment; filename*=UTF-8''r%C3%A9sum%C3%A9.pdf", "attachment; filename=x; filename*=UTF-8''x.pdf")
        for ((at, name) in names.withIndex()) {
            files.serve { Reply(200, byteArrayOf(1), listOf(some, "Content-Disposition: $name")) }
            same("", files.start("/some$at", title = "Notes", types = pdf))
            same(State.Done, files.ends(this, "/some$at"))
            same("application/pdf", files.loads.find("/some$at")!!.type)
            files.loads.remove("/some$at")
        }
        for ((at, name) in listOf("Content-Disposition: attachment; filename=login.html", "Content-Disposition: inline", "X-None: 1").withIndex()) {
            files.serve { Reply(200, byteArrayOf(1), listOf(some, name)) }
            same("", files.start("/other$at", types = pdf))
            same(State.Failed, files.ends(this, "/other$at"))
            same(Why.WrongType, files.one("/other$at")!!.why)
        }
        files.serve { Reply(200, byteArrayOf(1), listOf("Content-Type: Image/PNG; charset=UTF-8")) }
        same("", files.start("/image", public = true, types = listOf("image/*")))
        same(State.Done, files.ends(this, "/image"))
        files.loads.remove("/image")
    },

    "loads: each download has its own redirect and retry limits" to {
        val files = Loading(this)
        files.serve { Reply(302, headers = listOf("Location: /end")) }
        same("", files.start("/go", redirects = 0))
        same(State.Failed, files.ends(this, "/go"))
        same(listOf("GET /go"), files.asked.toList())
        files.serve { Reply(503) }
        same("", files.start("/busy", tries = 1))
        same(State.Failed, files.ends(this, "/busy"))
        same(listOf("GET /busy"), files.asked.toList())
    },

    "loads: what an older app has loaded stays when the app is new" to {
        val files = Loading(this)
        files.serve { Reply(200, byteArrayOf(1, 2, 3)) }
        same("", files.start("/kept"))
        same(State.Done, files.ends(this, "/kept"))
        // A list from the time before each download had limits of its own.
        val file = File(files.private, "list")
        val list = org.json.JSONObject(file.readText())
        list.getJSONArray("all").getJSONObject(0).remove("limits")!!
        file.writeText(list.toString())
        val again = Loads::class.java.getDeclaredConstructor(Context::class.java).apply { isAccessible = true }.newInstance(files.context)
        val kept = again.find("/kept")!!
        same(State.Done, kept.state)
        same(10L, kept.limits.tries)
        same(listOf<Byte>(1, 2, 3), again.places.file(kept)!!.readBytes().toList())
        files.loads.remove("/kept")
    },

    "loads: a failed status survives on disk until the same name starts again" to {
        val files = Loading(this)
        files.serve { Reply(403) }
        same("", files.start("/report"))
        same(State.Failed, files.ends(this, "/report"))
        same(Why.Status(403), files.one("/report")!!.why)
        until("Files.ended with the status") { "/report false status 403" in saved() }
        val list = org.json.JSONObject(File(files.private, "list").readText()).getJSONArray("all")
        same(403, list.getJSONObject(0).getInt("status"))
        files.serve { Reply(200, byteArrayOf(1)) }
        same("", files.start("/report"))
        same(State.Done, files.ends(this, "/report"))
        same(null, files.one("/report")!!.why)
        files.loads.remove("/report")
    },

    "loads: a private query never follows a redirect or appears in public" to {
        mayWrite()
        val files = Loading(this)
        val token = "queryMarker77"
        val query = mapOf("ticket" to token)
        files.serve { if (it.path.startsWith("/go")) Reply(302, headers = listOf("Location: https://x.files.example.com/end")) else Reply(200) }
        same("failed 4 The address already has a query named `ticket`", files.start("/bad?ticket=x", query = query))
        same("", files.start("/go", public = true, query = query))
        same(State.Done, files.ends(this, "/go"))
        same(listOf("GET /go?ticket=$token", "GET /end"), files.asked.toList())
        check(token !in files.loads.all().toString()) { "query in Files.all" }
        val load = files.loads.find("/go")!!
        val extras = News(files.context, load).loading().extras
        check(token !in extras.getString(TITLE).orEmpty() && token !in extras.getString(TEXT).orEmpty()) { "query in notification" }
        files.context.contentResolver.query(files.loads.places.address(load), null, null, null, null)!!.use { row ->
            check(row.moveToFirst())
            for (column in 0 until row.columnCount) if (row.getType(column) == android.database.Cursor.FIELD_TYPE_STRING) {
                check(token !in row.getString(column))
            }
        }
        check(token !in File(files.private, "list").readText())
        files.loads.remove("/go")
    },

    "loads: what is private goes to the first server and to no other" to {
        val it = Loading(this)
        val to = mapOf(
            "/same" to "/file", "/other" to "https://x.files.example.com/file", "/port" to "https://a.example.com:8443/file",
            "/plain" to "http://a.example.com/file", "/evil" to "https://evil.com/file", "/near" to "https://files.example.com/file",
            "/user" to "https://a.example.com@evil.com/file", "/slash" to "https://evil.com\\@a.example.com/file", "/round" to "/round",
            "/out" to "https://x.files.example.com/back", "/back" to "https://a.example.com/file",
        )
        fun asks(path: String, status: Int = 302, form: Map<String, String>? = null): Pair<State, List<String>> {
            it.serve { asked -> to[asked.path]?.let { Reply(status, headers = listOf("Location: $it")) } ?: Reply(200, "file".toByteArray()) }
            same("", it.start(path, headers = mapOf("X-Plain" to "open"), secret = mapOf("Authorization" to "Bearer 7"), cookies = jar("who", "ada"), form = form))
            return (it.ends(this, path) to it.asked.toList()).also { _ -> it.loads.remove(path) }
        }
        val all = "Bearer 7 who=ada open"
        same(State.Done to listOf("GET /same $all", "GET /file $all"), asks("/same"))
        same(State.Done to listOf("GET /other $all", "GET /file open"), asks("/other"))
        // Whoever has the other server could have picked where it goes back to.
        same(State.Done to listOf("GET /out $all", "GET /back open", "GET /file open"), asks("/out"))
        // `needs` doesn't name them, or nobody could be sure who listens.
        for (path in listOf("/port", "/plain", "/evil", "/near", "/user", "/slash")) same(State.Failed to listOf("GET $path $all"), asks(path), path)
        same(State.Failed to List(6) { "GET /round $all" }, asks("/round"))
        val form = mapOf("a" to "ü&", "b" to "")
        val sent = "a=%C3%BC%26&b="
        same(State.Done to listOf("POST /same $sent $all", "POST /file $sent $all"), asks("/same", 307, form))
        same(State.Done to listOf("POST /same $sent $all", "GET /file $all"), asks("/same", 303, form))
        same(State.Failed to listOf("POST /other $sent $all"), asks("/other", 308, form))
        same(State.Done to listOf("POST /other $sent $all", "GET /file open"), asks("/other", 302, form))
    },

    "web: a plugin reads an address as the engine does" to {
        val hosts = listOf("a.com", "*.b.com", "c.com:8443")
        val from = URL("https://a.com/x/y?z")
        fun reach(location: String) = sentTo(from, location)?.takeIf { it.isOn(hosts) }?.toString()
        // The same ones as in crates/drip-code/src/needs.rs, and what only a server can say.
        val good = mapOf(
            "https://a.com" to "https://a.com", "https://a.com:443/X" to "https://a.com:443/X", "https://x.y.b.com/" to "https://x.y.b.com/",
            "HTTPS://A.com/" to "https://A.com/", "https://c.com:8443/" to "https://c.com:8443/", "/w" to "https://a.com/w", "w" to "https://a.com/x/w",
            "//x.b.com/w" to "https://x.b.com/w",
        )
        for ((location, to) in good) same(to, reach(location), location)
        val bad = listOf(
            "", "http://a.com/", "https:/a.com", "https:a.com", "https://", "https:///a.com", "https://evil.com/a.com", "https://a.com.evil.com/", "https://evila.com/",
            "https://a.com@evil.com/", "https://a.com:x@evil.com/", "https://evil.com\\a.com/", "https://evil.com\\@a.com/", "https://a.com./", "https://a.com:80/",
            "https://b.com/", "https://evilb.com/", "https://*.b.com/", "https://c.com/", "https://a.com\n.b.com/", "https://\u0430.b.com/", " https://a.com/", "//evil.com/w",
            "file:///data/x", "javascript:x", "https://[::1]/",
        )
        for (location in bad) same(null, reach(location), location)
        check(sameServer(from, URL("https://A.com:443/")) && !sameServer(from, URL("https://a.com:444/"))) { "another port is another server" }
    },

    "loads: a form is sent once, and nothing private stays on the phone" to {
        val it = Loading(this)
        val secret = "s3cr3t"
        fun kept() = it.private.walk().filter { it.isFile }.map { it.readBytes().decodeToString() }.joinToString("\n")
        it.serve { asked -> part(asked, ByteArray(100_000), cut = true) }
        fun start(path: String) = it.start(path, "Marks", secret = mapOf("X-Key" to secret), cookies = jar("who", secret), form = mapOf("pin" to secret), query = mapOf("ticket" to secret))
        start("/broken")
        same(State.Failed, it.ends(this, "/broken"))
        same(1, it.asked.size, "how often the server got the form")
        check(secret !in kept()) { "something private stays" }
        // While it waits it has to be somewhere: in the one folder that no backup and no other app has.
        it.serve { asked -> part(asked, ByteArray(100_000), cut = true) }
        start("/slow")
        until("the server") { it.asked.isNotEmpty() }
        check(secret !in kept()) { "the secrets are readable" }
        val saved = it.loads.secrets(it.loads.find("/slow")!!)
        same(jar("who", secret), saved.cookies)
        same(secret, saved.query["ticket"])
        same(secret, saved.headers["X-Key"])
        same(secret, saved.form?.get("pin"))
        check(secret !in File(it.private, "list").readText()) { "it's in the list" }
        it.loads.remove("/slow")
        check(secret !in kept()) { "something private stays" }
        // The phone ended the app after it had sent the form.
        it.asked.clear()
        it.loads.start("/sent", Secrets(emptyMap(), "", mapOf("pin" to secret))) { number ->
            Load(number, "/sent", "Marks", "App", "Marks", "https://a.example.com/sent", emptyList(), emptyMap(), true, true, false, false, false, loadLimits).apply { sent = true }
        }
        same(State.Failed, it.ends(this, "/sent"))
        same(emptyList<String>(), it.asked.toList(), "what the server got")
        // The address of one that is over could be good for others too.
        it.serve { Reply(200, "file".toByteArray()) }
        it.start("/file?key=$secret", "Marks", headers = mapOf("X-Plain" to secret))
        it.ends(this, "/file?key=$secret")
        same(1, File(it.private, "list").readText().split(secret).size - 1, "only its name")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "loads: a header that would say something else is an error without its value" to {
        val it = Loading(this)
        it.serve { Reply(200) }
        fun plain(name: String, value: String = "s3cr3t") = it.start("/file", headers = mapOf(name to value))
        same("failed 4 The header `authorization` is private, so it belongs in `secret_headers`", plain("authorization"))
        same("failed 4 The header `Proxy-Authorization` is private, so it belongs in `secret_headers`", plain("Proxy-Authorization"))
        same("failed 4 The header `Cookie` is private, so it belongs in `cookies`", plain("Cookie"))
        for (name in listOf("Host", "content-length", "Transfer-Encoding", "Connection", "Range")) same("failed 4 The header `$name` can't be set", plain(name))
        for (name in listOf("", "X Y", "X:", "X\r\nY", "Ü", "X\u0000")) same("failed 4 This isn't the name of a header", plain(name), name)
        for (value in listOf("s3cr3t\r\nHost: evil.com", "s3cr3t\n", "s3cr3t\u0000", "s3cr3t ü")) {
            same("failed 4 The header `X-Key` has a character that no header can have", plain("X-Key", value))
            same("failed 4 The header `X-Key` has a character that no header can have", it.start("/file", secret = mapOf("X-Key" to value)))
            same("failed 4 `cookies` isn't what `Http` gave as `page.cookies`", it.start("/file", cookies = value))
        }
        same("failed 4 The header `x-key` is there twice", it.start("/file", headers = mapOf("X-Key" to "1"), secret = mapOf("x-key" to "2")))
        same(emptyList<String>(), it.asked.toList(), "what the server heard")
        same(emptyList<Any>(), it.loads.all())
    },

    "loads: a file has a name that is safe and says what it is" to {
        val names = mapOf(
            "Notes" to "Notes.pdf", "Notes.pdf" to "Notes.pdf", "Notes for week 3.5" to "Notes for week 3.5.pdf", "a/b\\c" to "a_b_c.pdf",
            "../../databases/x" to "_._databases_x.pdf", "..hidden.txt" to "hidden.txt", "" to "file.pdf", " . / . " to "_.pdf", "...." to "file.pdf",
            "a\r\nb\u0000c.txt" to "abc.txt", "invoice\u202Efdp.apk" to "invoicefdp.apk", "Zoë 🙂 நிலை.txt" to "Zoë 🙂 நிலை.txt", ".pdf" to "pdf.pdf",
        )
        same(names.values.toList(), names.keys.map { fileName(it, "application/pdf") })
        same(listOf("Notes", "a.zip"), listOf(fileName("Notes", null), fileName("a.zip", "text/plain")))
        // A family is one character of 25 bytes. No name ends inside of it, and its end stays.
        val family = "👨‍👩‍👧‍👦"
        val long = fileName(family.repeat(40) + ".tar.gz", null)
        check(long.toByteArray().size in 150..180 && long.endsWith(".gz")) { "${long.toByteArray().size} bytes" }
        same("", long.removeSuffix(".gz").replace(family, ""))
    },

    "loads: a file is where the script wants it, and two with one name are two" to {
        mayWrite()
        val it = Loading(this)
        it.serve { asked -> Reply(200, asked.path.toByteArray(), listOf("Content-Type: text/plain")) }
        @Suppress("DEPRECATION")
        val public = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), "Drip demo")
        // What a run that failed left behind.
        public.listFiles().orEmpty().forEach { it.delete() }
        val ways = listOf<(String) -> String?>(
            { path -> it.start(path, "Week 1") },
            { path -> it.start(path, "Week 1", to = Place.Private) },
            { path -> it.start(path, "Week 1", public = true) },
            { path -> it.start(path, "Any", public = true, fileName = "My/list.csv") },
        )
        val paths = ways.indices.flatMap { at -> listOf("/$at/one", "/$at/two").onEach { path -> same("", ways[at](path)) } }
        for (path in paths) same(State.Done, it.ends(this, path), path)
        for (path in paths) same(path, it.read(path).decodeToString())
        same(listOf("Week 1.txt", "Week 1.txt", "Week 1.txt", "Week 1.txt"), paths.take(4).map(it::nameOf))
        // Android may leave out the space.
        fun two(names: List<String>) = names.map { name -> name.replace(" (1)", "(1)") }.sorted()
        same(listOf("Week 1(1).txt", "Week 1.txt"), two(paths.subList(4, 6).map(it::nameOf)))
        same(listOf("My_list(1).csv", "My_list.csv"), two(paths.subList(6, 8).map(it::nameOf)))
        same(4, public.list()!!.size, "files that everybody can find")
        check(File(it.private, "files").walk().count { it.isFile } == 2) { "the private ones" }

        // Another app may read the one that was opened, and nothing else.
        val address = it.loads.places.address(it.loads.find("/1/one")!!)
        check(runCatching { it.context.contentResolver.openOutputStream(address, "rw") }.isFailure) { "another app can write into it" }
        val beside = address.buildUpon().path("/../list").build()
        check(runCatching { it.context.contentResolver.openInputStream(beside) }.isFailure) { "another app can read more" }

        // The user takes some away, in another app.
        File(public, "Week 1.txt").delete()
        File(it.private, "files").listFiles()!!.first().deleteRecursively()
        until("the look") { it.loads.look().size == 6 }
        for (load in it.loads.all()) it.loads.remove(load.name)
        same(0, public.list().orEmpty().size, "files in the end")
    },

    "loads: many with one name begin at once, and each has its own file" to {
        mayWrite()
        val it = Loading(this)
        it.serve { asked -> Reply(200, asked.path.toByteArray(), listOf("Content-Type: text/plain")) }
        val paths = List(8) { "/$it" }
        for (path in paths) same("", it.start(path, "Same", public = true))
        for (path in paths) same(State.Done, it.ends(this, path), path)
        same(paths, paths.map { path -> it.read(path).decodeToString() })
        same(8, paths.map(it::nameOf).toSet().size, "names")
        for (path in paths) it.loads.remove(path)
    },

    // Android throws a half one out of the phone's Downloads when it waited for a week, and a user can clear the app's folder.
    "loads: one begins anew when somebody has deleted its half file" to {
        mayWrite()
        val it = Loading(this)
        val file = ByteArray(300_000) { (it * 7 / 3).toByte() }
        for (public in listOf(false, true)) {
            var count = 0
            it.serve { asked ->
                count += 1
                if (count in 2..3) Reply(503) else part(asked, file, cut = count == 1)
            }
            val path = "/gone/$public"
            same("", it.start(path, public = public))
            until("the wait") { count == 3 && it.one(path)!!.state == State.Waiting }
            same(150_000L, it.one(path)!!.loaded)
            val load = it.loads.find(path)!!
            val half = it.loads.places.file(load)
            check(half?.delete() ?: (it.context.contentResolver.delete(android.net.Uri.parse(load.public), null, null) == 1)) { "it can't be deleted" }
            until("the job") { scheduler.allPendingJobs.any { it.id == Loads.FIRST + load.number } }
            // Wait for LoadsService's main.post { jobFinished(params, true) } to finish rescheduling before forcing the retry.
            main {}
            SystemClock.sleep(300)
            begins(scheduler.allPendingJobs.single { it.id == Loads.FIRST + load.number })
            same(State.Done, it.ends(this, path), path)
            check(it.read(path).contentEquals(file)) { "$path is another file" }
            it.loads.remove(path)
        }
    },

    "loads: it waits for the network and the charger that the script wants" to {
        val it = Loading(this)
        it.serve { asked -> part(asked, ByteArray(100_000), cut = true) }
        fun job(path: String) = scheduler.allPendingJobs.single { job -> job.id == Loads.FIRST + it.loads.find(path)!!.number }
        @Suppress("DEPRECATION")
        fun kind(path: String) = job(path).networkType to job(path).isRequireCharging
        it.start("/slow?1")
        it.start("/slow?2", onMobile = false)
        it.start("/slow?3", roaming = true)
        it.start("/slow?4", charging = true)
        same(
            listOf(JobInfo.NETWORK_TYPE_NOT_ROAMING to false, JobInfo.NETWORK_TYPE_UNMETERED to false, JobInfo.NETWORK_TYPE_ANY to false, JobInfo.NETWORK_TYPE_NOT_ROAMING to true),
            (1..4).map { kind("/slow?$it") },
        )
        if (Build.VERSION.SDK_INT >= 34) same(listOf(true, false), listOf(job("/slow?1"), job("/slow?4")).map { it.isUserInitiated })
        check((1..4).all { number -> job("/slow?$number").isPersisted }) { "a restart of the phone would end it" }
        for (load in it.loads.all()) it.loads.remove(load.name)
        same(emptyList<Int>(), scheduler.allPendingJobs.map { it.id }.filter { it in Loads.FIRST..Loads.FIRST + 100_000 }, "jobs in the end")
    },

    "loads: the user sees it, can stop it, and can open it when it is done" to {
        if (Build.VERSION.SDK_INT >= 33) runner.uiAutomation.grantRuntimePermission("drip.demo", NOTIFICATIONS)
        val it = Loading(this)
        fun shown(title: String) = notices.activeNotifications.firstOrNull { it.notification.extras.getString(TITLE) == title }?.notification
        it.serve { asked -> if (asked.path == "/slow") part(asked, ByteArray(100_000), cut = true) else Reply(200, "file".toByteArray(), listOf("Content-Type: text/plain")) }
        it.start("/slow", "The slow one", cookies = jar("who", "s3cr3t"))
        until("the notification") { shown("The slow one") != null }
        check("s3cr3t" !in "${shown("The slow one")!!.extras}") { "it says something private" }
        shown("The slow one")!!.actions.single().actionIntent.send()
        until("the end") { it.one("/slow") == null && shown("The slow one") == null }
        it.start("/quiet", "The quiet one")
        it.start("/loud", "The loud one", done = true)
        until("the other notification") { shown("The loud one")?.smallIcon?.resId == android.R.drawable.stat_sys_download_done }
        same(State.Done, it.ends(this, "/quiet"))
        until("the end of the quiet one") { shown("The quiet one") == null }
        it.loads.remove("/loud")
        until("the end of the loud one") { shown("The loud one") == null }
        it.loads.remove("/quiet")
    },

    "loads: truncated 206, fast cancel in retry, corrupt entry and deleted public file" to {
        val it = Loading(this)
        val full = ByteArray(300_000) { (it * 13 / 5).toByte() }
        // 1) Unknown size on first response (chunked cut), then server sends a truncated 206 range.
        // Without end-of-range validation, this was marked Done with only 150 KB instead of 300 KB.
        var step = 0
        Web.raw = { _, path, headers, _, out, _ ->
            if (path != "/chunked-resume") false else {
                step++
                when (step) {
                    1 -> {
                        out.write("HTTP/1.1 200 OK\r\nETag: \"v1\"\r\nTransfer-Encoding: chunked\r\n\r\n".toByteArray())
                        val half = 100_000
                        out.write("${half.toString(16)}\r\n".toByteArray())
                        out.write(full, 0, half)
                        out.write("\r\n".toByteArray())
                        out.flush()
                        // Cut without terminating 0-chunk.
                        true
                    }
                    2 -> {
                        val range = headers["range"] ?: ""
                        check(range == "bytes=100000-") { "expected resume at 100000, got $range" }
                        // Truncated 206: claims total 300000 but only returns bytes 100000-149999.
                        val body = full.copyOfRange(100_000, 150_000)
                        out.write("HTTP/1.1 206 Partial Content\r\nETag: \"v1\"\r\nContent-Range: bytes 100000-149999/300000\r\nContent-Length: ${body.size}\r\n\r\n".toByteArray())
                        out.write(body)
                        out.flush()
                        true
                    }
                    else -> {
                        out.write("HTTP/1.1 200 OK\r\nETag: \"v1\"\r\nContent-Length: ${full.size}\r\n\r\n".toByteArray())
                        out.write(full)
                        out.flush()
                        true
                    }
                }
            }
        }
        try {
            same("", it.start("/chunked-resume", retry = 100))
            same(State.Done, it.ends(this, "/chunked-resume"))
            check(it.read("/chunked-resume").contentEquals(full)) { "truncated 206 corrupted the file" }
            it.loads.remove("/chunked-resume")
        } finally {
            Web.raw = null
        }

        // 2) Cancel during retry backoff wakes immediately instead of sleeping for limits.retry (30s).
        val first503 = java.util.concurrent.CountDownLatch(1)
        it.serve {
            first503.countDown()
            Reply(503)
        }
        same("", it.start("/backoff", retry = 30_000))
        check(first503.await(15, java.util.concurrent.TimeUnit.SECONDS)) { "never asked" }
        SystemClock.sleep(200)
        val startCancel = SystemClock.elapsedRealtime()
        it.loads.remove("/backoff")
        // Starting a fresh download with the same name must not be stalled by the old sleeping Run.
        it.serve { Reply(200, byteArrayOf(7, 8, 9)) }
        same("", it.start("/backoff", retry = 100))
        same(State.Done, it.ends(this, "/backoff"))
        val elapsed = SystemClock.elapsedRealtime() - startCancel
        check(elapsed < 10_000) { "cancel took $elapsed ms during 30s retry sleep" }
        it.loads.remove("/backoff")

        // 3) One corrupt entry in the saved list does not break reading valid entries.
        it.serve { Reply(200, byteArrayOf(4, 5, 6)) }
        same("", it.start("/survivor"))
        same(State.Done, it.ends(this, "/survivor"))
        val listFile = File(it.private, "list")
        val json = org.json.JSONObject(listFile.readText())
        json.getJSONArray("all").put(org.json.JSONObject().put("number", 999))
        listFile.writeText(json.toString())
        val reloaded = Loads::class.java.getDeclaredConstructor(Context::class.java).apply { isAccessible = true }.newInstance(it.context)
        same(State.Done, reloaded.find("/survivor")!!.state)
        same(null, reloaded.find(999))
        it.loads.remove("/survivor")

        // 4) Public download with missing/deleted MediaStore URI does not crash isGone or remove.
        if (Build.VERSION.SDK_INT >= 29) {
            it.serve { Reply(200, byteArrayOf(1, 2)) }
            same("", it.start("/pubgone", public = true))
            same(State.Done, it.ends(this, "/pubgone"))
            val load = it.loads.find("/pubgone")!!
            it.context.contentResolver.delete(android.net.Uri.parse(load.public!!), null, null)
            same(true, it.loads.places.isGone(load))
            load.public = null
            same(true, it.loads.places.isGone(load))
            it.loads.remove("/pubgone")
        }
    },

    "loads: another plugin reads a finished download with the same checks" to {
        val it = Loading(this)
        it.serve { Reply(200, "hello".toByteArray(), listOf("Content-Type: text/plain")) }
        same("", it.start("/readable"))
        same(null, finishedDownload(it.context, "/readable"), "unfinished")
        same(State.Done, it.ends(this, "/readable"))
        val finished = finishedDownload(it.context, "/readable")!!
        same(listOf("/readable", "text/plain", 5L), listOf(finished.name, finished.type, finished.size), "the finished download")
        same("hello", finished.open().use { it.readBytes().decodeToString() })
        same("hello", finished.open().use { it.readBytes().decodeToString() }, "a second read")
        same(null, finishedDownload(it.context, "/missing"), "missing")
        it.loads.places.file(it.loads.find("/readable")!!)!!.delete()
        same(null, finishedDownload(it.context, "/readable"), "the file is gone")
        it.loads.remove("/readable")
        if (Build.VERSION.SDK_INT >= 29) {
            same("", it.start("/public-readable", public = true))
            same(State.Done, it.ends(this, "/public-readable"))
            val pub = finishedDownload(it.context, "/public-readable")!!
            same("hello", pub.open().use { it.readBytes().decodeToString() })
            it.loads.remove("/public-readable")
        }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "loads: If-Range with Last-Modified resumes unchanged files and restarts modified ones" to {
        val it = Loading(this)
        val old = ByteArray(300_000) { (it * 19 / 5).toByte() }
        val updated = ByteArray(250_000) { (it * 11 / 3 + 7).toByte() }
        val mtime1 = "Wed, 21 Oct 2026 07:28:00 GMT"
        val mtime2 = "Thu, 22 Oct 2026 09:00:00 GMT"

        // 1) Unchanged file without ETag resumes with If-Range: <Last-Modified> and 206.
        val seenIfRange = CopyOnWriteArrayList<String>()
        var step = 0
        it.serve { asked ->
            step += 1
            asked.headers["if-range"]?.let { seenIfRange += it }
            val from = asked.headers["range"]?.takeIf { asked.headers["if-range"] == mtime1 }
                ?.removePrefix("bytes=")?.substringBefore('-')?.toInt()
            val hdrs = listOf("Last-Modified: $mtime1", "Content-Type: application/pdf")
            if (from == null) Reply(200, old, hdrs, cut = step == 1)
            else Reply(206, old.copyOfRange(from, old.size), hdrs + "Content-Range: bytes $from-${old.size - 1}/${old.size}")
        }
        same("", it.start("/lm-resume", retry = 50))
        same(State.Done, it.ends(this, "/lm-resume"))
        same(listOf(mtime1), seenIfRange.toList())
        same(2, it.asked.size)
        check(it.read("/lm-resume").contentEquals(old)) { "Last-Modified resume corrupted bytes" }
        // Persisted last_modified survives reload cleanly.
        val reloaded = Loads::class.java.getDeclaredConstructor(Context::class.java).apply { isAccessible = true }.newInstance(it.context)
        same(mtime1, reloaded.find("/lm-resume")!!.lastModified)
        it.loads.remove("/lm-resume")

        // 2) Modified file with Last-Modified: server sees stale If-Range and replies 200 with the new file.
        step = 0
        seenIfRange.clear()
        it.serve { asked ->
            step += 1
            asked.headers["if-range"]?.let { seenIfRange += it }
            if (step == 1) Reply(200, old, listOf("Last-Modified: $mtime1", "Content-Type: application/pdf"), cut = true)
            else Reply(200, updated, listOf("Last-Modified: $mtime2", "Content-Type: application/pdf"))
        }
        same("", it.start("/lm-changed", retry = 50))
        same(State.Done, it.ends(this, "/lm-changed"))
        same(listOf(mtime1), seenIfRange.toList())
        check(it.read("/lm-changed").contentEquals(updated)) { "modified Last-Modified mixed halves" }
        it.loads.remove("/lm-changed")

        // 3) Misbehaving server sends 206 with mismatched Last-Modified: client discards half and restarts cleanly.
        step = 0
        it.serve {
            step += 1
            when (step) {
                1 -> Reply(200, old, listOf("Last-Modified: $mtime1", "Content-Type: application/pdf"), cut = true)
                2 -> Reply(206, ByteArray(150_000), listOf("Last-Modified: $mtime2", "Content-Range: bytes 150000-299999/300000"))
                else -> Reply(200, updated, listOf("Last-Modified: $mtime2", "Content-Type: application/pdf"))
            }
        }
        same("", it.start("/lm-liar", retry = 50))
        same(State.Done, it.ends(this, "/lm-liar"))
        check(it.read("/lm-liar").contentEquals(updated)) { "mismatched Last-Modified 206 corrupted file" }
        it.loads.remove("/lm-liar")
    },

    "loads: Retry-After delays retries and foreground service promotes active downloads" to {
        // 1) Unit checks on parseRetryAfterMs (delta-seconds, HTTP-dates, clamping, invalid inputs).
        val base = 1_760_000_000_000L
        same(0L, parseRetryAfterMs("0", base))
        same(5_000L, parseRetryAfterMs("5", base))
        same(MAX_RETRY_AFTER_MS, parseRetryAfterMs("7200", base))
        same(MAX_RETRY_AFTER_MS, parseRetryAfterMs("9999999999999999999999", base))
        val fmt = java.text.SimpleDateFormat("EEE, dd MMM yyyy HH:mm:ss 'GMT'", java.util.Locale.US).apply {
            timeZone = java.util.TimeZone.getTimeZone("GMT")
        }
        same(30_000L, parseRetryAfterMs(fmt.format(java.util.Date(base + 30_000L)), base))
        same(MAX_RETRY_AFTER_MS, parseRetryAfterMs(fmt.format(java.util.Date(base + 5 * 3_600_000L)), base))
        same(0L, parseRetryAfterMs(fmt.format(java.util.Date(base - 10_000L)), base))
        same(null, parseRetryAfterMs("", base))
        same(null, parseRetryAfterMs("-5", base))
        same(null, parseRetryAfterMs("soon", base))
        same(null, parseRetryAfterMs(null, base))

        val it = Loading(this)
        // 2) Live 429 with Retry-After delta-seconds (1s) overrides tiny limits.retry (50ms).
        val times = CopyOnWriteArrayList<Long>()
        it.serve {
            times += SystemClock.elapsedRealtime()
            if (times.size == 1) Reply(429, headers = listOf("Retry-After: 1"))
            else Reply(200, "ok-429".toByteArray(), listOf("Content-Type: text/plain"))
        }
        same("", it.start("/retry-delta", retry = 50))
        same(State.Done, it.ends(this, "/retry-delta"))
        check(times.size == 2 && times[1] - times[0] >= 800L) { "Retry-After delta not honored: $times" }
        same("ok-429", it.read("/retry-delta").decodeToString())
        it.loads.remove("/retry-delta")

        // 3) Live 503 with Retry-After HTTP-date (~2s in the future) waits before retrying.
        times.clear()
        it.serve {
            times += SystemClock.elapsedRealtime()
            if (times.size == 1) {
                val targetDate = fmt.format(java.util.Date(System.currentTimeMillis() + 2_000L))
                Reply(503, headers = listOf("Retry-After: $targetDate"))
            } else {
                Reply(200, "ok-503".toByteArray(), listOf("Content-Type: text/plain"))
            }
        }
        same("", it.start("/retry-date", retry = 50))
        same(State.Done, it.ends(this, "/retry-date"))
        check(times.size == 2 && times[1] - times[0] >= 800L) { "Retry-After HTTP-date not honored: $times" }
        same("ok-503", it.read("/retry-date").decodeToString())
        it.loads.remove("/retry-date")

        // 4) Hostile 429 Retry-After (24h) is clamped to <= 1h and hands back to JobScheduler with bounded minLatencyMillis.
        val sawHostile = CountDownLatch(1)
        it.serve {
            sawHostile.countDown()
            Reply(429, headers = listOf("Retry-After: 86400"))
        }
        same("", it.start("/retry-huge", retry = 50))
        check(sawHostile.await(15, TimeUnit.SECONDS)) { "never asked hostile server" }
        val hugeNum = it.loads.find("/retry-huge")!!.number
        until("delayed job scheduled", 15) {
            it.one("/retry-huge")?.state == State.Waiting &&
                scheduler.allPendingJobs.any { job -> job.id == Loads.FIRST + hugeNum && job.minLatencyMillis > 0L }
        }
        val delayedJob = scheduler.allPendingJobs.single { job -> job.id == Loads.FIRST + hugeNum }
        check(delayedJob.minLatencyMillis in 3_500_000L..MAX_RETRY_AFTER_MS) {
            "expected clamped minLatencyMillis near 1h, got ${delayedJob.minLatencyMillis}"
        }
        it.loads.remove("/retry-huge")

        // 5) Optional foreground service promotion runs when foreground = true and stays off by default.
        val holdFg = CountDownLatch(1)
        val startedFg = CountDownLatch(1)
        it.serve {
            startedFg.countDown()
            holdFg.await(10, TimeUnit.SECONDS)
            Reply(200, "fg-ok".toByteArray(), listOf("Content-Type: text/plain"))
        }
        same(false, LoadsForegroundService.isPromoted)
        same("", it.start("/fg-dl", foreground = true))
        check(startedFg.await(15, TimeUnit.SECONDS)) { "foreground download did not start" }
        until("foreground service promoted", 10) { LoadsForegroundService.isPromoted }
        holdFg.countDown()
        same(State.Done, it.ends(this, "/fg-dl"))
        until("foreground service stopped", 10) { !LoadsForegroundService.isPromoted }
        same("fg-ok", it.read("/fg-dl").decodeToString())
        it.loads.remove("/fg-dl")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "sharing: what another app shares comes once, and strangers are refused" to {
        val folder = File(activity.cacheDir, "received").apply { deleteRecursively() }
        ReceivedShelf.forgetForTest()
        shows("heard 0 none")
        val resolve = { type: String ->
            activity.packageManager.queryIntentActivities(
                Intent(Intent.ACTION_SEND).setType(type).setPackage("drip.demo"), 0,
            ).any { it.activityInfo.name == "plugin.share_android.Receive" }
        }
        check(resolve("text/plain") && resolve("image/png") && resolve("application/pdf")) { "the activity lacks an asked type" }
        check(!resolve("application/x-msdownload") && !resolve("video/mp4")) { "the activity takes a type nobody asked for" }

        shares(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, "https://in.example/a?b=1"))
        shows("heard 1 https://in.example/a?b=1||ok")
        // Turning the phone doesn't take it again.
        turn(true)
        turn(false)
        android.os.SystemClock.sleep(400)
        shows("heard 1 https://in.example/a?b=1||ok")

        val multi = Intent(Intent.ACTION_SEND_MULTIPLE).setType("*/*").putParcelableArrayListExtra(
            Intent.EXTRA_STREAM,
            arrayListOf(Uri.parse("content://drip.test.feed/image"), Uri.parse("content://drip.test.feed/good")),
        )
        shares(multi)
        shows("heard 2 |photo.png:image/png:69, feed.pdf:application/pdf:10|ok")
        until("the shared picture") { renderer.view.parts().any { it is ImagePart && it.isPictured } }
        until("two copied files") { folder.listFiles()?.count { it.isFile } == 2 }
        val copied = folder.listFiles()!!.filter { it.isFile }
        check(copied.none { "photo" in it.name || "feed" in it.name || '.' in it.name }) { "a shown name became a file name: ${copied.map { it.name }}" }
        check(copied.any { it.length() == 69L && it.readBytes().decodeToString(1, 4) == "PNG" }) { "the image bytes" }
        check(copied.any { it.readText() == "hello file" }) { "the PDF bytes" }
        turn(true)
        turn(false)
        shows("heard 2 |photo.png")

        shares(Intent(Intent.ACTION_SEND).setType("application/x-msdownload").putExtra(Intent.EXTRA_TEXT, "bad"))
        shows("heard 3 ||This type isn't taken")
        shares(
            Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, "file")
                .putExtra(Intent.EXTRA_STREAM, Uri.fromFile(File(activity.filesDir, "secret"))),
        )
        shows("heard 4 file||This file address isn't allowed")
        shares(
            Intent(Intent.ACTION_SEND).setType("application/pdf")
                .putExtra(Intent.EXTRA_STREAM, Uri.parse("content://drip.demo.drip.share.files/abc")),
        )
        shows("heard 5 ||This file address isn't allowed")
        shares(
            Intent(Intent.ACTION_SEND).setType("application/pdf")
                .putExtra(Intent.EXTRA_STREAM, Uri.parse("content://drip.test.feed/big")),
        )
        shows("heard 6 ||This file is too large to share")
        shares(
            Intent(Intent.ACTION_SEND).setType("application/pdf")
                .putExtra(Intent.EXTRA_STREAM, Uri.parse("content://drip.test.feed/broken")),
        )
        shows("heard 7 ||This file can't be read")
        shares(
            Intent(Intent.ACTION_SEND).setType("application/pdf")
                .putExtra(Intent.EXTRA_STREAM, Uri.parse("content://drip.test.feed/endless")),
        )
        until("the endless share", 30) { renderer.view.words().any { "heard 8 " in it } }
        shows("heard 8 ||This file is too large to share")
        same(2, folder.listFiles()?.count { it.isFile }, "no broken or too large file stays")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "sharing: addresses of our own app and with a user in front are refused" to {
        File(activity.cacheDir, "received").apply { deleteRecursively() }
        fun bad(uri: String) = shares(
            Intent(Intent.ACTION_SEND).setType("application/pdf")
                .putExtra(Intent.EXTRA_STREAM, Uri.parse(uri)),
        )
        bad("content://0@drip.demo.drip.share.files/../x")
        shows("heard 1 ||This file address isn't allowed")
        bad("content://own.feed.example/x")
        shows("heard 2 ||This file address isn't allowed")
        bad("content://0@drip.test.feed/image")
        shows("heard 3 ||This file address isn't allowed")
        // An authority that isn't visible is not ours, so only opening it fails.
        bad("content://unknown.example/x")
        shows("heard 4 ||This file can't be read")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "sharing: more than 100 files in a share is refused" to {
        val folder = File(activity.cacheDir, "received").apply { deleteRecursively() }
        ReceivedShelf.forgetForTest()
        val all = ArrayList<Uri>(101)
        for (at in 0 until 101) all.add(Uri.parse("content://drip.test.feed/good?n=$at"))
        shares(Intent(Intent.ACTION_SEND_MULTIPLE).setType("application/pdf").putParcelableArrayListExtra(Intent.EXTRA_STREAM, all))
        shows("heard 1 ||At most 100 files can be shared at once")
        check(folder.listFiles().orEmpty().isEmpty()) { "something was copied" }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "sharing: received files leave with the cache and after a crash" to {
        val folder = File(activity.cacheDir, "received").apply { deleteRecursively() }
        ReceivedShelf.forgetForTest()
        fun three(n: Int) = shares(
            Intent(Intent.ACTION_SEND).setType("application/pdf")
                .putExtra(Intent.EXTRA_STREAM, Uri.parse("content://drip.test.feed/three?n=$n")),
        )
        three(1)
        shows("heard 1 |three.pdf:application/pdf:3000|ok")
        val first = folder.listFiles()!!.single()
        three(2)
        shows("heard 2 |three.pdf:application/pdf:3000|ok")
        check(first.exists() && folder.listFiles()!!.size == 2) { "two files should fit in the cache" }
        three(3)
        shows("heard 3 |three.pdf:application/pdf:3000|ok")
        check(!first.exists() && folder.listFiles()!!.size == 2) { "the oldest file didn't leave the cache" }
        val kept = folder.listFiles()!!.toList()
        val partial = File(folder, "part-half").apply { writeBytes(byteArrayOf(1, 2, 3)) }
        ReceivedShelf.forgetForTest()
        three(4)
        shows("heard 4 |three.pdf:application/pdf:3000|ok")
        check(!partial.exists() && kept.none { it.exists() }) { "a new process didn't clear old and half files" }
        check(folder.listFiles()!!.size == 1 && folder.listFiles()!!.single().length() == 3000L) { "the new file" }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "sharing: a share opens a closed app" to {
        File(activity.cacheDir, "received").apply { deleteRecursively() }
        restartBy {
            shares(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, "closed"), wait = false)
        }
        shows("heard 1 closed||ok")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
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

    "places: several links at once open the last one in order" to {
        for (part in 1..6) follows("https://marks.example.com/open/places.About?part=$part", wait = false)
        shows("about 6")
        for (part in 5 downTo 1) {
            main { renderer.back() }
            shows("about $part")
        }
        main { renderer.back() }
        shows("start nobody")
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

    "places: a button on a notice opens its page, and goes away" to {
        if (Build.VERSION.SDK_INT >= 33) runner.uiAutomation.grantRuntimePermission("drip.demo", NOTIFICATIONS)
        press("LinkButton")
        val actions = notice("mark-button", "A new mark").actions
        same(listOf("Open", "Plain"), actions.map { it.title.toString() })
        actions[0].actionIntent.send()
        shows("about 9")
        until("the end of the notice") { notices.activeNotifications.none { it.tag == "mark-button" } }
        main { renderer.back() }
        shows("start nobody")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "places: a link of the web can't take a notice away or press its button" to {
        if (Build.VERSION.SDK_INT >= 33) runner.uiAutomation.grantRuntimePermission("drip.demo", NOTIFICATIONS)
        press("LinkButton")
        notice("mark-button", "A new mark")
        follows("https://marks.example.com/open/places.About?part=8") {
            putExtra("wake", "plugin.notices.pressed").putExtra("takes", "mark-button").putExtra("notice", "mark-button").putExtra("button", "plain")
        }
        shows("about 8")
        Thread.sleep(1000)
        check(notices.activeNotifications.any { it.tag == "mark-button" }) { "the notice is gone" }
        main { renderer.back() }
        shows("start nobody")
        notices.cancelAll()
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "wakes: to the minute only when the user allows it" to {
        fun allow(how: String) = runner.uiAutomation.executeShellCommand("appops set drip.demo SCHEDULE_EXACT_ALARM $how").close()
        if (Build.VERSION.SDK_INT >= 31) {
            val alarms = activity.getSystemService(android.app.AlarmManager::class.java)
            // Android would end the app if a test took it back.
            check(!alarms.canScheduleExactAlarms()) { "tools/android-test takes the permission back first" }
            press("Exactly")
            until("the reason") { renderer.view.words().any { it.startsWith("problem ") && it.length > 10 } }
            allow("allow")
            until("the yes") { alarms.canScheduleExactAlarms() }
        }
        press("Exactly")
        shows("done later")
    },

    "sockets_android exchanges text, fragments, pings, cookies, headers and closes cleanly" to {
        val seenHeaders = CopyOnWriteArrayList<Map<String, String>>()
        val seenClientFrames = LinkedBlockingQueue<WsServer.Companion.ClientFrame>()
        val server = WsServer { req ->
            seenHeaders += req.headers
            WsServer.sendUpgrade(req.output, req.key)
            // Pipelined right after 101:
            WsServer.sendServerFrame(req.output, 0x1, "first".toByteArray())
            // Fragmented UTF-8 with 4-byte emoji split across fragments and an interleaved Ping:
            val moon = "🌙".toByteArray(Charsets.UTF_8)
            WsServer.sendServerFrame(req.output, 0x1, "hi ".toByteArray() + moon.copyOfRange(0, 2), fin = false)
            WsServer.sendServerFrame(req.output, 0x9, "abc".toByteArray(), fin = true)
            WsServer.sendServerFrame(req.output, 0x0, moon.copyOfRange(2, 4), fin = true)
            while (true) {
                val frame = WsServer.readClientFrame(req.input) ?: break
                seenClientFrames += frame
                when (frame.opcode) {
                    0x1 -> WsServer.sendServerFrame(req.output, 0x1, "echo:${String(frame.payload)}".toByteArray())
                    0x8 -> {
                        WsServer.sendServerClose(req.output, 1000, "")
                        break
                    }
                }
            }
        }
        server.use {
            val script = Script(this)
            val sockets = SocketsAnswer(script.app, server.tlsConfig())
            fun wsThreads() = Thread.getAllStackTraces().keys.count { it.name == "websocket" }
            until("no websocket threads") { wsThreads() == 0 }

            // Non-wss and forbidden headers are rejected without touching the server.
            same("failed 2", script.ask(Kinds.nil) { sockets.open(it, "ws://chat.example.com/room", "", emptyMap(), 5_000, 10_000, 0, 1L shl 20, 2000, 16384, 8192, true) })
            same("failed 2", script.ask(Kinds.nil) { sockets.open(it, "https://chat.example.com/room", "", emptyMap(), 5_000, 10_000, 0, 1L shl 20, 2000, 16384, 8192, true) })
            for (bad in listOf("Host" to "b.example.com", "Sec-WebSocket-Key" to "x", "A" to "b\r\nC: d")) {
                same("failed 4 The connection has a header that can't be sent", script.ask(Kinds.nil) {
                    sockets.open(it, "wss://chat.example.com/room", "", mapOf(bad), 5_000, 10_000, 0, 1L shl 20, 2000, 16384, 8192, true)
                })
            }
            same(0, server.accepted.get())

            // Certificate for another hostname fails during TLS handshake before any HTTP bytes or cookies are sent.
            same("failed 4 The connection to the server isn't safe", script.ask(Kinds.nil) {
                sockets.open(it, "wss://wrong.example.com/room", "wrong.example.com\t/\tfalse\ttrue\t0\tsecret\t1", emptyMap(), 5_000, 10_000, 0, 1L shl 20, 2000, 16384, 8192, true)
            })
            same(0, server.accepted.get(), "wrong hostname must fail before HTTP upgrade")

            // Offline server returns Error.Offline (0).
            val offlineSockets = SocketsAnswer(script.app, server.tlsConfig(offline = true))
            same("failed 0", script.ask(Kinds.nil) {
                offlineSockets.open(it, "wss://chat.example.com/room", "", emptyMap(), 5_000, 10_000, 0, 1L shl 20, 2000, 16384, 8192, true)
            })

            // Without a network a name has no address, and that is the same error.
            same("failed 0", script.ask(Kinds.nil) {
                SocketsAnswer(script.app).open(it, "wss://nowhere.invalid/room", "", emptyMap(), 5_000, 10_000, 0, 1L shl 20, 2000, 16384, 8192, true)
            })

            // Real connection with matching and non-matching cookies plus custom header.
            val jar = listOf(
                "chat.example.com\t/room\tfalse\ttrue\t0\tsid\tok",
                "other.example.com\t/\tfalse\ttrue\t0\tforeign\tno",
            ).joinToString("\n")
            val id = script.begin(Kinds.nil, stays = true) {
                sockets.open(it, "wss://chat.example.com/room?id=7", jar, mapOf("X-Room" to "7"), 5_000, 10_000, 0, 1L shl 20, 2000, 16384, 8192, true)
            }
            same("", script.next())
            same(1, wsThreads())
            val reqHeaders = seenHeaders.single()
            same("sid=ok", reqHeaders["cookie"])
            same("7", reqHeaders["x-room"])
            same("websocket", reqHeaders["upgrade"]?.lowercase())
            same("13", reqHeaders["sec-websocket-version"])

            // Client answered the interleaved Ping with a masked Pong with matching payload.
            val pong = seenClientFrames.poll(5, TimeUnit.SECONDS)!!
            same(0xA, pong.opcode)
            check(pong.masked) { "client pong must be masked" }
            same("abc", String(pong.payload))

            // Receive both pipelined and fragmented text messages.
            val got = ArrayList<String>()
            while (got.size < 2) {
                val batch = script.ask(Kinds.list(Kinds.text)) { sockets.next(it, Socket(id)) }!!
                got += batch.removeSurrounding("[", "]").split(", ")
            }
            same(listOf("first", "hi 🌙"), got)

            // Send UTF-8 text and verify masking + echo.
            same("", script.ask(Kinds.nil) { sockets.send(it, Socket(id), "from phone ☀️") })
            val sent = seenClientFrames.poll(5, TimeUnit.SECONDS)!!
            same(0x1, sent.opcode)
            check(sent.masked) { "client text frame must be masked" }
            same("from phone ☀️", String(sent.payload))
            same("[echo:from phone ☀️]", script.ask(Kinds.list(Kinds.text)) { sockets.next(it, Socket(id)) })

            // Clean close with code and reason.
            same("", script.ask(Kinds.nil) { sockets.close(it, Socket(id), 1000, "bye") })
            val closeFrame = seenClientFrames.poll(5, TimeUnit.SECONDS)!!
            same(0x8, closeFrame.opcode)
            check(closeFrame.masked)
            val closeCode = ((closeFrame.payload[0].toInt() and 0xFF) shl 8) or (closeFrame.payload[1].toInt() and 0xFF)
            same(1000, closeCode)
            same("bye", String(closeFrame.payload, 2, closeFrame.payload.size - 2))
            script.app.cancelled(id)
            until("websocket thread exited") { wsThreads() == 0 }
        }
    },

    "sockets_android refuses bad handshakes, redirects, bad frames and binary data" to {
        val clientCloseCodes = LinkedBlockingQueue<Int>()
        val server = WsServer { req ->
            when (req.path) {
                "/bad-key" -> WsServer.sendUpgrade(req.output, req.key, acceptOverride = "AAAAAAAAAAAAAAAAAAAAAAAAAAA=")
                "/redirect" -> {
                    req.output.write("HTTP/1.1 302 Found\r\nLocation: https://other.example.com/ws\r\nContent-Length: 0\r\n\r\n".toByteArray())
                    req.output.flush()
                }
                "/cut" -> {
                    WsServer.sendUpgrade(req.output, req.key)
                    // Header promises 20 bytes, only 4 sent before EOF.
                    req.output.write(byteArrayOf(0x81.toByte(), 20, 'a'.code.toByte(), 'b'.code.toByte(), 'c'.code.toByte(), 'd'.code.toByte()))
                    req.output.flush()
                }
                "/binary" -> {
                    WsServer.sendUpgrade(req.output, req.key)
                    WsServer.sendServerFrame(req.output, 0x2, byteArrayOf(1, 2, 3))
                    WsServer.readClientFrame(req.input)?.takeIf { it.opcode == 0x8 && it.payload.size >= 2 }?.let {
                        clientCloseCodes += ((it.payload[0].toInt() and 0xFF) shl 8) or (it.payload[1].toInt() and 0xFF)
                    }
                }
                "/frag-ping" -> {
                    WsServer.sendUpgrade(req.output, req.key)
                    WsServer.sendServerFrame(req.output, 0x9, byteArrayOf(1), fin = false)
                }
                "/big-ping" -> {
                    WsServer.sendUpgrade(req.output, req.key)
                    WsServer.sendServerFrame(req.output, 0x9, ByteArray(126))
                }
                "/rsv" -> {
                    WsServer.sendUpgrade(req.output, req.key)
                    WsServer.sendServerFrame(req.output, 0x1, "hi".toByteArray(), rsv = 1)
                }
                "/masked" -> {
                    WsServer.sendUpgrade(req.output, req.key)
                    WsServer.sendServerFrame(req.output, 0x1, "hi".toByteArray(), masked = true)
                }
                "/huge-len" -> {
                    WsServer.sendUpgrade(req.output, req.key)
                    // 64-bit length = 100 MB (far above 4 KB limit), 0 payload bytes sent.
                    val hdr = byteArrayOf(0x81.toByte(), 127, 0, 0, 0, 0, 0x06, 0x40, 0, 0)
                    req.output.write(hdr)
                    req.output.flush()
                }
                "/msb-len" -> {
                    WsServer.sendUpgrade(req.output, req.key)
                    val hdr = byteArrayOf(0x81.toByte(), 127, 0x80.toByte(), 0, 0, 0, 0, 1, 0, 0)
                    req.output.write(hdr)
                    req.output.flush()
                }
                "/non-minimal" -> {
                    WsServer.sendUpgrade(req.output, req.key)
                    val hdr = byteArrayOf(0x81.toByte(), 126, 0, 10) + ByteArray(10) { 'a'.code.toByte() }
                    req.output.write(hdr)
                    req.output.flush()
                }
                "/bad-utf8" -> {
                    WsServer.sendUpgrade(req.output, req.key)
                    WsServer.sendServerFrame(req.output, 0x1, byteArrayOf(0xFF.toByte(), 0xFE.toByte()))
                }
                "/bad-close" -> {
                    WsServer.sendUpgrade(req.output, req.key)
                    WsServer.sendServerClose(req.output, 1005, "")
                }
                "/frag-too-big" -> {
                    WsServer.sendUpgrade(req.output, req.key)
                    WsServer.sendServerFrame(req.output, 0x1, ByteArray(3000) { 'a'.code.toByte() }, fin = false)
                    WsServer.sendServerFrame(req.output, 0x0, ByteArray(3000) { 'b'.code.toByte() }, fin = true)
                }
            }
        }
        server.use {
            val script = Script(this)
            val sockets = SocketsAnswer(script.app, server.tlsConfig())
            fun openAndRead(path: String, maxMsg: Long = 4096L): String {
                val id = script.begin(Kinds.nil, stays = true) {
                    sockets.open(it, "wss://chat.example.com$path", "", emptyMap(), 5_000, 5_000, 0, maxMsg, 2000, 16384, 8192, true)
                }
                val opened = script.next()!!
                if (opened.isNotEmpty()) return opened
                val res = script.ask(Kinds.list(Kinds.text)) { sockets.next(it, Socket(id)) }!!
                script.app.cancelled(id)
                return res
            }
            same("failed 4 The server broke the web socket rules", openAndRead("/bad-key"))
            same("failed 4 The server doesn't connect (302)", openAndRead("/redirect"))
            same("failed 4 The connection broke off", openAndRead("/cut"))
            same("failed 4 The server sent binary data", openAndRead("/binary"))
            same(1003, clientCloseCodes.poll(5, TimeUnit.SECONDS))
            same("failed 4 The server broke the web socket rules", openAndRead("/frag-ping"))
            same("failed 4 The server broke the web socket rules", openAndRead("/big-ping"))
            same("failed 4 The server broke the web socket rules", openAndRead("/rsv"))
            same("failed 4 The server broke the web socket rules", openAndRead("/masked"))
            same("failed 4 A message is too long", openAndRead("/huge-len"))
            same("failed 4 The server broke the web socket rules", openAndRead("/msb-len"))
            same("failed 4 The server broke the web socket rules", openAndRead("/non-minimal"))
            same("failed 4 The server sent invalid text", openAndRead("/bad-utf8"))
            same("failed 4 The server broke the web socket rules", openAndRead("/bad-close"))
            same("failed 4 A message is too long", openAndRead("/frag-too-big"))
        }
    },

    "sockets_android handles silence, ping keepalive, slow reader backpressure and send limit" to {
        val sentBytes = AtomicInteger(0)
        val stallRelease = CountDownLatch(1)
        val server = WsServer { req ->
            WsServer.sendUpgrade(req.output, req.key)
            when (req.path) {
                "/silent" -> {
                    // Stay silent until client drops us.
                    while (req.input.read() >= 0) {}
                }
                "/keepalive" -> {
                    var pongs = 0
                    while (pongs < 3) {
                        val frame = WsServer.readClientFrame(req.input) ?: break
                        if (frame.opcode == 0x9) {
                            WsServer.sendServerFrame(req.output, 0xA, frame.payload)
                            pongs++
                        }
                    }
                    WsServer.sendServerFrame(req.output, 0x1, "still-here".toByteArray())
                    while (req.input.read() >= 0) {}
                }
                "/flood" -> {
                    val body = "x".repeat(60_000)
                    for (i in 0 until 80) {
                        val msg = "$i $body".toByteArray()
                        WsServer.sendServerFrame(req.output, 0x1, msg)
                        sentBytes.addAndGet(msg.size)
                    }
                    WsServer.sendServerClose(req.output, 1000, "")
                }
                "/stall-read" -> {
                    // Never read from client so client TCP send buffer fills and hits outbound queue cap.
                    stallRelease.await(15, TimeUnit.SECONDS)
                }
            }
        }
        server.use {
            val script = Script(this)
            val sockets = SocketsAnswer(script.app, server.tlsConfig())
            fun wsThreads() = Thread.getAllStackTraces().keys.count { it.name == "websocket" }

            // Silence longer than quiet -> Error.TimedOut (1).
            val silentId = script.begin(Kinds.nil, stays = true) {
                sockets.open(it, "wss://chat.example.com/silent", "", emptyMap(), 5_000, 350, 0, 1L shl 20, 2000, 16384, 8192, true)
            }
            same("", script.next())
            same("failed 1", script.ask(Kinds.list(Kinds.text)) { sockets.next(it, Socket(silentId)) })
            script.app.cancelled(silentId)

            // Ping keepalive keeps connection alive past quiet (quiet=400ms, ping=120ms).
            val aliveId = script.begin(Kinds.nil, stays = true) {
                sockets.open(it, "wss://chat.example.com/keepalive", "", emptyMap(), 5_000, 400, 120, 1L shl 20, 2000, 16384, 8192, true)
            }
            same("", script.next())
            same("[still-here]", script.ask(Kinds.list(Kinds.text)) { sockets.next(it, Socket(aliveId)) })
            script.app.cancelled(aliveId)

            // Slow reader backpressure: server cannot push all 4.8 MB while unread cap is 256 KB.
            sentBytes.set(0)
            val floodId = script.begin(Kinds.nil, stays = true) {
                sockets.open(it, "wss://chat.example.com/flood", "", emptyMap(), 5_000, 10_000, 0, 256 * 1024L, 2000, 16384, 8192, true)
            }
            same("", script.next())
            SystemClock.sleep(1000)
            val held = sentBytes.get()
            check(held < 3_000_000) { "server pushed $held bytes without client reading" }
            val got = ArrayList<String>()
            while (got.size < 80) {
                val batch = script.ask(Kinds.list(Kinds.text)) { sockets.next(it, Socket(floodId)) }!!
                got += batch.removeSurrounding("[", "]").split(", ").map { it.substringBefore(' ') }
            }
            same((0 until 80).map { "$it" }, got)
            script.app.cancelled(floodId)

            // Send size limit and outbound .Full backpressure.
            val stallId = script.begin(Kinds.nil, stays = true) {
                sockets.open(it, "wss://chat.example.com/stall-read", "", emptyMap(), 5_000, 10_000, 0, 8192L, 2000, 16384, 8192, true)
            }
            same("", script.next())
            same("failed 4 The message is too long", script.ask(Kinds.nil) { sockets.send(it, Socket(stallId), "x".repeat(8193)) })
            // Burst concurrent sends against a stalled peer until outbound queue hits limit (.Full == failed 3).
            val payload = "y".repeat(6000)
            repeat(60) { script.begin(Kinds.nil) { sockets.send(it, Socket(stallId), payload) } }
            var sawFull = false
            repeat(60) {
                val r = script.next(200)
                if (r == "failed 3") sawFull = true
            }
            check(sawFull) { "expected Error.Full when flooding a stalled socket" }
            stallRelease.countDown()
            script.app.ended()
            until("all websocket threads stopped") { wsThreads() == 0 }
        }
    },

    "sockets_android rejects invalid DNS labels, maps SecurityException and pauses pings under backpressure" to {
        val pingsWhilePaused = AtomicInteger(0)
        val server = WsServer { req ->
            WsServer.sendUpgrade(req.output, req.key)
            // Fill client inbox (cap 4 KB) immediately, then count any client pings received while paused.
            repeat(4) { WsServer.sendServerFrame(req.output, 0x1, "x".repeat(2048).toByteArray()) }
            while (true) {
                val f = try {
                    WsServer.readClientFrame(req.input)
                } catch (_: java.io.IOException) {
                    null
                } ?: break
                if (f.opcode == 0x9) pingsWhilePaused.incrementAndGet()
            }
        }
        server.use {
            val script = Script(this)
            val sockets = SocketsAnswer(script.app, server.tlsConfig())
            // 1) Invalid DNS labels (trailing dot, empty label, leading hyphen) fail cleanly with Denied instead of SNIHostName crash.
            for (bad in listOf("wss://chat.example.com./x", "wss://a..b.com/x", "wss://-bad.example.com/x", "wss://bad-.example.com/x")) {
                same("failed 2", script.ask(Kinds.nil) { sockets.open(it, bad, "", emptyMap(), 5_000, 5_000, 0, 4096, 2000, 16384, 8192, true) }, bad)
            }

            // 2) SecurityException from DNS resolver maps to Error.Denied (failed 2).
            val deniedSockets = SocketsAnswer(
                script.app,
                TlsConfig(resolve = { _, _ -> throw SecurityException("blocked") }, useProxy = false),
            )
            same("failed 2", script.ask(Kinds.nil) { deniedSockets.open(it, "wss://chat.example.com/x", "", emptyMap(), 5_000, 5_000, 0, 4096, 2000, 16384, 8192, true) })

            // 3) While backpressured (inbox full), client does not flood the peer with pings every 50 ms.
            val id = script.begin(Kinds.nil, stays = true) {
                sockets.open(it, "wss://chat.example.com/bp", "", emptyMap(), 5_000, 10_000, 50, 4096, 2000, 16384, 8192, true)
            }
            same("", script.next())
            SystemClock.sleep(500)
            check(pingsWhilePaused.get() <= 1) { "expected <=1 ping while paused, saw ${pingsWhilePaused.get()}" }
            script.app.cancelled(id)
        }
    },

    "place_android respects permission, uses GPS fallback and cancels active requests" to {
        val perm = android.Manifest.permission.ACCESS_COARSE_LOCATION
        fun shell(cmd: String) =
            android.os.ParcelFileDescriptor.AutoCloseInputStream(runner.uiAutomation.executeShellCommand(cmd)).use { it.readBytes().decodeToString() }

        val script = Script(this)
        val location = LocationAnswer(script.app)
        val manager = activity.getSystemService(android.location.LocationManager::class.java)
        if (Build.VERSION.SDK_INT >= 30) {
            shell("cmd location set-location-enabled true")
        } else {
            // On Android 8, ACCESS_COARSE_LOCATION only allows the network provider (gps requires ACCESS_FINE_LOCATION).
            // `location_providers_allowed` only accepts one `+provider` token per write.
            shell("settings put secure location_providers_allowed +gps")
            shell("settings put secure location_providers_allowed +network")
        }
        try {
            // 1) Without ACCESS_COARSE_LOCATION (revoked by tools/android-test), fails with Error.Denied (failed 2).
            if (activity.checkSelfPermission(perm) != PackageManager.PERMISSION_GRANTED) {
                same("failed 2", script.ask(PlaceKind) { location.here(it, 60_000, 3_000, 2) })
                if (Build.VERSION.SDK_INT >= 28) {
                    runner.uiAutomation.grantRuntimePermission("drip.demo", perm)
                } else {
                    shell("pm grant drip.demo $perm")
                    until(perm) { activity.checkSelfPermission(perm) == PackageManager.PERMISSION_GRANTED }
                }
            }

            // 2) Test immediate cancellation (listener removed long before 30s wait).
            val id = script.begin(PlaceKind) { location.here(it, 0, 30_000, 2) }
            SystemClock.sleep(300)
            val beforeCancel = SystemClock.elapsedRealtime()
            script.app.cancelled(id)
            until("location listener removed promptly", seconds = 5) {
                val listeners = shell("dumpsys location")
                    .substringAfter("Location Listeners:", "")
                    .substringBefore("Active Records by Provider:")
                    .substringBefore("Historical Locations:")
                "drip.demo" !in listeners
            }
            check(SystemClock.elapsedRealtime() - beforeCancel < 5_000) { "cancel did not release listener quickly" }

            // 3) Inject a location via test provider and verify rounded coordinates come back.
            // `cmd location providers` and coarse GPS access were added in Android 12 (API 31).
            if (Build.VERSION.SDK_INT >= 31) {
                shell("appops set com.android.shell android:mock_location allow")
                shell("cmd location providers add-test-provider gps --requiresSatellite")
                shell("cmd location providers set-test-provider-enabled gps true")
                shell("cmd location providers set-test-provider-location gps --location 41.1579,-8.6291")
            } else {
                shell("appops set drip.demo android:mock_location allow")
                main {
                    runCatching { manager.removeTestProvider("network") }.let {}
                    @Suppress("DEPRECATION")
                    manager.addTestProvider("network", true, false, false, false, false, false, false, 1, 2)
                    manager.setTestProviderEnabled("network", true)
                    // Before API 29, LocationManagerService only delivers network locations to COARSE callers when `noGPSLocation` is present.
                    val base = android.location.Location("network").apply {
                        latitude = 41.1579
                        longitude = -8.6291
                        accuracy = 10f
                        time = System.currentTimeMillis()
                        elapsedRealtimeNanos = SystemClock.elapsedRealtimeNanos()
                    }
                    val mock = android.location.Location(base).apply {
                        extras = android.os.Bundle().apply { putParcelable("noGPSLocation", base) }
                    }
                    manager.setTestProviderLocation("network", mock)
                }
                until("mock location cached") {
                    runCatching { manager.getLastKnownLocation("network") }.getOrNull() != null
                }
            }
            val got = script.ask(PlaceKind) { location.here(it, 60_000, 2_000, 2) }!!
            val parts = got.removeSurrounding("[", "]").split(", ")
            check(parts.size >= 3) { "unexpected place: $got" }
            val lat = parts[1].toDouble()
            val lon = parts[2].toDouble()
            check(lat in 41.0..41.3 && lon in -8.8..-8.4) { "unexpected place: $got" }
        } finally {
            if (Build.VERSION.SDK_INT >= 31) {
                runCatching { shell("cmd location providers remove-test-provider gps") }.let {}
            } else {
                runCatching { main { manager.removeTestProvider("network") } }.let {}
            }
        }
    },

    "sockets_android negotiates permessage-deflate, stops zip bombs and exchanges binary frames" to {
        // 1) Unit checks on Sec-WebSocket-Extensions negotiation parser.
        same(true to null, parseDeflateResponse(emptyList(), offered = true))
        same(false to null, parseDeflateResponse(listOf("permessage-deflate"), offered = false))
        same(
            true to DeflateConfig(serverNoContextTakeover = true, clientNoContextTakeover = true),
            parseDeflateResponse(listOf("permessage-deflate; client_no_context_takeover; server_no_context_takeover"), offered = true),
        )
        same(
            true to DeflateConfig(serverNoContextTakeover = false, clientNoContextTakeover = false),
            parseDeflateResponse(listOf("permessage-deflate; server_max_window_bits=\"12\""), offered = true),
        )
        for (bad in listOf(
            listOf("unknown-ext"),
            listOf("permessage-deflate, other"),
            listOf("permessage-deflate; client_max_window_bits=12"),
            listOf("permessage-deflate; server_max_window_bits=7"),
            listOf("permessage-deflate; server_max_window_bits=16"),
            listOf("permessage-deflate; server_no_context_takeover=1"),
            listOf("permessage-deflate; server_no_context_takeover; server_no_context_takeover"),
        )) {
            same(false to null, parseDeflateResponse(bad, offered = true), bad.toString())
        }

        val seenExt = CopyOnWriteArrayList<String>()
        val clientFrames = LinkedBlockingQueue<WsServer.Companion.ClientFrame>()
        val closeCodes = LinkedBlockingQueue<Int>()
        val longText = "drip-deflate-payload-".repeat(80)
        val rawBinary = ByteArray(256) { (it * 37 and 0xFF).toByte() }
        val compressibleBinary = ByteArray(512) { (it % 7).toByte() }
        val server = WsServer { req ->
            seenExt += req.headers["sec-websocket-extensions"] ?: "-"
            when (req.path) {
                "/no-deflate" -> {
                    WsServer.sendUpgrade(req.output, req.key)
                    WsServer.sendServerFrame(req.output, 0x1, "plain".toByteArray())
                }
                "/deflate" -> {
                    WsServer.sendUpgrade(
                        req.output,
                        req.key,
                        listOf("Sec-WebSocket-Extensions: permessage-deflate; client_no_context_takeover; server_no_context_takeover"),
                    )
                    // Fragmented compressed UTF-8 text with interleaved Ping.
                    val cText = WsServer.deflatePayload(longText.toByteArray(Charsets.UTF_8))
                    val split = cText.size / 2
                    WsServer.sendServerFrame(req.output, 0x1, cText.copyOfRange(0, split), fin = false, rsv = 4)
                    WsServer.sendServerFrame(req.output, 0x9, "p".toByteArray(), fin = true, rsv = 0)
                    WsServer.sendServerFrame(req.output, 0x0, cText.copyOfRange(split, cText.size), fin = true, rsv = 0)
                    // Compressed binary frame.
                    val cBin = WsServer.deflatePayload(compressibleBinary)
                    WsServer.sendServerFrame(req.output, 0x2, cBin, fin = true, rsv = 4)
                    // Uncompressed fragmented binary frame.
                    WsServer.sendServerFrame(req.output, 0x2, rawBinary.copyOfRange(0, 100), fin = false, rsv = 0)
                    WsServer.sendServerFrame(req.output, 0x0, rawBinary.copyOfRange(100, rawBinary.size), fin = true, rsv = 0)
                    while (true) {
                        val f = WsServer.readClientFrame(req.input) ?: break
                        if (f.opcode == 0xA) continue // skip Pong
                        clientFrames += f
                        when (f.opcode) {
                            0x1 -> {
                                val decoded = if ((f.rsv and 4) != 0) WsServer.inflatePayload(f.payload) else f.payload
                                WsServer.sendServerFrame(req.output, 0x1, WsServer.deflatePayload("ok:${String(decoded)}".toByteArray()), rsv = 4)
                            }
                            0x2 -> {
                                val decoded = if ((f.rsv and 4) != 0) WsServer.inflatePayload(f.payload) else f.payload
                                WsServer.sendServerFrame(req.output, 0x2, decoded)
                            }
                            0x8 -> {
                                WsServer.sendServerClose(req.output, 1000, "")
                                break
                            }
                        }
                    }
                }
                "/context-takeover" -> {
                    // Server omits server_no_context_takeover and reuses one Deflater sliding window across messages.
                    WsServer.sendUpgrade(req.output, req.key, listOf("Sec-WebSocket-Extensions: permessage-deflate"))
                    val deflater = java.util.zip.Deflater(java.util.zip.Deflater.DEFAULT_COMPRESSION, true)
                    try {
                        val m1 = "shared-dictionary-prefix-".repeat(20) + "one"
                        val m2 = "shared-dictionary-prefix-".repeat(20) + "two"
                        WsServer.sendServerFrame(req.output, 0x1, WsServer.deflatePayload(m1.toByteArray(), deflater), rsv = 4)
                        WsServer.sendServerFrame(req.output, 0x1, WsServer.deflatePayload(m2.toByteArray(), deflater), rsv = 4)
                    } finally {
                        deflater.end()
                    }
                }
                "/zip-bomb" -> {
                    WsServer.sendUpgrade(
                        req.output,
                        req.key,
                        listOf("Sec-WebSocket-Extensions: permessage-deflate; server_no_context_takeover"),
                    )
                    // 100 KB of zeros compresses to ~100 bytes; must be rejected at 4 KB message limit with Close 1009!
                    val bomb = WsServer.deflatePayload(ByteArray(100_000))
                    check(bomb.size < 512) { "expected tiny zip bomb, got ${bomb.size}" }
                    WsServer.sendServerFrame(req.output, 0x1, bomb, rsv = 4)
                    WsServer.readClientFrame(req.input)?.takeIf { it.opcode == 0x8 && it.payload.size >= 2 }?.let {
                        closeCodes += ((it.payload[0].toInt() and 0xFF) shl 8) or (it.payload[1].toInt() and 0xFF)
                    }
                }
                "/bad-deflate" -> {
                    WsServer.sendUpgrade(
                        req.output,
                        req.key,
                        listOf("Sec-WebSocket-Extensions: permessage-deflate; server_no_context_takeover"),
                    )
                    WsServer.sendServerFrame(req.output, 0x1, byteArrayOf(0xFF.toByte(), 0xFE.toByte(), 0xFD.toByte()), rsv = 4)
                    WsServer.readClientFrame(req.input)?.takeIf { it.opcode == 0x8 && it.payload.size >= 2 }?.let {
                        closeCodes += ((it.payload[0].toInt() and 0xFF) shl 8) or (it.payload[1].toInt() and 0xFF)
                    }
                }
                "/rsv1-cont" -> {
                    WsServer.sendUpgrade(
                        req.output,
                        req.key,
                        listOf("Sec-WebSocket-Extensions: permessage-deflate; server_no_context_takeover"),
                    )
                    WsServer.sendServerFrame(req.output, 0x1, "a".toByteArray(), fin = false, rsv = 0)
                    WsServer.sendServerFrame(req.output, 0x0, "b".toByteArray(), fin = true, rsv = 4)
                }
                "/rsv1-ping" -> {
                    WsServer.sendUpgrade(
                        req.output,
                        req.key,
                        listOf("Sec-WebSocket-Extensions: permessage-deflate; server_no_context_takeover"),
                    )
                    WsServer.sendServerFrame(req.output, 0x9, "p".toByteArray(), fin = true, rsv = 4)
                }
            }
        }
        server.use {
            val script = Script(this)
            val sockets = SocketsAnswer(script.app, server.tlsConfig())
            val b64 = java.util.Base64.getEncoder()

            // 2) deflate = false does not send Sec-WebSocket-Extensions.
            val noId = script.begin(Kinds.nil, stays = true) {
                sockets.open(it, "wss://chat.example.com/no-deflate", "", emptyMap(), 5_000, 5_000, 0, 1L shl 20, 2000, 16384, 8192, false)
            }
            same("", script.next())
            same("[plain]", script.ask(Kinds.list(Kinds.text)) { sockets.next(it, Socket(noId)) })
            script.app.cancelled(noId)
            same("-", seenExt.removeAt(0))

            // 3) Full permessage-deflate + binary frame round-trip.
            val id = script.begin(Kinds.nil, stays = true) {
                sockets.open(it, "wss://chat.example.com/deflate", "", emptyMap(), 5_000, 10_000, 0, 1L shl 20, 2000, 16384, 8192, true)
            }
            same("", script.next())
            same("permessage-deflate; client_no_context_takeover", seenExt.removeAt(0))

            val received = ArrayList<String>()
            val eventRegex = Regex("""Record\(fields=\[(\d), ([^\]]*)\]\)""")
            while (received.size < 3) {
                val batch = script.ask(Kinds.list(SocketEventKind)) { sockets.next_event(it, Socket(id)) }!!
                for (m in eventRegex.findAll(batch)) received += "${m.groupValues[1]}:${m.groupValues[2]}"
            }
            same("0:$longText", received[0])
            same("1:${b64.encodeToString(compressibleBinary)}", received[1])
            same("1:${b64.encodeToString(rawBinary)}", received[2])

            // Outbound large text is compressed (RSV1=1) and echoes cleanly.
            same("", script.ask(Kinds.nil) { sockets.send(it, Socket(id), longText) })
            val sentBigText = clientFrames.poll(5, TimeUnit.SECONDS)!!
            same(0x1, sentBigText.opcode)
            same(4, sentBigText.rsv)
            same(longText, String(WsServer.inflatePayload(sentBigText.payload), Charsets.UTF_8))
            same("[Record(fields=[0, ok:$longText])]", script.ask(Kinds.list(SocketEventKind)) { sockets.next_event(it, Socket(id)) })

            // Outbound tiny text stays uncompressed (RSV1=0).
            same("", script.ask(Kinds.nil) { sockets.send(it, Socket(id), "tiny") })
            val sentTiny = clientFrames.poll(5, TimeUnit.SECONDS)!!
            same(0x1, sentTiny.opcode)
            same(0, sentTiny.rsv)
            same("tiny", String(sentTiny.payload, Charsets.UTF_8))
            same("[Record(fields=[0, ok:tiny])]", script.ask(Kinds.list(SocketEventKind)) { sockets.next_event(it, Socket(id)) })

            // Outbound binary (empty, small, and compressible) round-trips cleanly.
            same("", script.ask(Kinds.nil) { sockets.send_binary(it, Socket(id), "") })
            val sentEmptyBin = clientFrames.poll(5, TimeUnit.SECONDS)!!
            same(0x2, sentEmptyBin.opcode)
            same(0, sentEmptyBin.payload.size)
            same("[Record(fields=[1, ])]", script.ask(Kinds.list(SocketEventKind)) { sockets.next_event(it, Socket(id)) })

            val compB64 = b64.encodeToString(compressibleBinary)
            same("", script.ask(Kinds.nil) { sockets.send_binary(it, Socket(id), compB64) })
            val sentCompBin = clientFrames.poll(5, TimeUnit.SECONDS)!!
            same(0x2, sentCompBin.opcode)
            same(4, sentCompBin.rsv)
            check(WsServer.inflatePayload(sentCompBin.payload).contentEquals(compressibleBinary))
            same("[Record(fields=[1, $compB64])]", script.ask(Kinds.list(SocketEventKind)) { sockets.next_event(it, Socket(id)) })

            // Invalid base64 fails cleanly without tearing down the socket.
            for (bad in listOf("not!valid", "AA", "====", "A===")) {
                same("failed 4 Invalid base64 data", script.ask(Kinds.nil) { sockets.send_binary(it, Socket(id), bad) }, bad)
            }
            same("", script.ask(Kinds.nil) { sockets.send_binary(it, Socket(id), b64.encodeToString(byteArrayOf(9, 8, 7))) })
            clientFrames.poll(5, TimeUnit.SECONDS)!!
            same("[Record(fields=[1, ${b64.encodeToString(byteArrayOf(9, 8, 7))}])]", script.ask(Kinds.list(SocketEventKind)) { sockets.next_event(it, Socket(id)) })
            script.app.cancelled(id)

            // 4) Context takeover across multiple server messages works cleanly.
            val ctId = script.begin(Kinds.nil, stays = true) {
                sockets.open(it, "wss://chat.example.com/context-takeover", "", emptyMap(), 5_000, 5_000, 0, 1L shl 20, 2000, 16384, 8192, true)
            }
            same("", script.next())
            val ctGot = ArrayList<String>()
            while (ctGot.size < 2) {
                val batch = script.ask(Kinds.list(Kinds.text)) { sockets.next(it, Socket(ctId)) }!!
                ctGot += batch.removeSurrounding("[", "]").split(", ")
            }
            same(
                listOf("shared-dictionary-prefix-".repeat(20) + "one", "shared-dictionary-prefix-".repeat(20) + "two"),
                ctGot,
            )
            script.app.cancelled(ctId)

            // 5) Zip bomb (100 KB inflated from ~100 bytes against 4 KB limit) rejected with Close 1009!
            fun openAndReadLimit(path: String): String {
                val cid = script.begin(Kinds.nil, stays = true) {
                    sockets.open(it, "wss://chat.example.com$path", "", emptyMap(), 5_000, 5_000, 0, 4096L, 2000, 16384, 8192, true)
                }
                val opened = script.next()!!
                if (opened.isNotEmpty()) return opened
                val res = script.ask(Kinds.list(SocketEventKind)) { sockets.next_event(it, Socket(cid)) }!!
                script.app.cancelled(cid)
                return res
            }
            same("failed 4 A message is too long", openAndReadLimit("/zip-bomb"))
            same(1009, closeCodes.poll(5, TimeUnit.SECONDS))
            same("failed 4 The server broke the web socket rules", openAndReadLimit("/bad-deflate"))
            same(1002, closeCodes.poll(5, TimeUnit.SECONDS))
            same("failed 4 The server broke the web socket rules", openAndReadLimit("/rsv1-cont"))
            same("failed 4 The server broke the web socket rules", openAndReadLimit("/rsv1-ping"))
        }
    },

    "sockets_android frame decoder never crashes or exceeds limit on random bytes" to {
        val rng = java.util.Random(42)
        val limit = 4096
        repeat(500) {
            val cfg = if (it % 3 == 0) DeflateConfig(serverNoContextTakeover = true) else null
            FrameDecoder(limit, cfg).use { decoder ->
                val total = 1 + rng.nextInt(4096)
                val bytes = ByteArray(total).also(rng::nextBytes)
                // Half the runs also exercise realistic header starts with random lengths/flags.
                if (it % 2 == 0 && total >= 2) {
                    bytes[0] = (rng.nextInt(256)).toByte()
                    bytes[1] = (rng.nextInt(128)).toByte() // unmasked server frame
                }
                var off = 0
                while (off < bytes.size) {
                    val step = minOf(1 + rng.nextInt(19), bytes.size - off)
                    val ok = decoder.feed(bytes, off, step) { ev ->
                        when (ev) {
                            is FrameEvent.Text -> check(ev.utf8Bytes <= limit) { "emitted ${ev.utf8Bytes} > $limit" }
                            is FrameEvent.Binary -> check(ev.bytes.size <= limit) { "emitted binary ${ev.bytes.size} > $limit" }
                            else -> Unit
                        }
                    }
                    if (!ok) break
                    off += step
                }
            }
        }
    },

    "sockets_android works inside connected source and closes in background and at engine end" to {
        val joins = LinkedBlockingQueue<String>()
        val pushes = LinkedBlockingQueue<String>()
        val closed = CountDownLatch(1)
        val server = WsServer { req ->
            WsServer.sendUpgrade(req.output, req.key)
            val first = WsServer.readClientFrame(req.input)
            if (first != null && first.opcode == 0x1) joins += String(first.payload)
            val msg = pushes.poll(5, TimeUnit.SECONDS)
            if (msg != null) WsServer.sendServerFrame(req.output, 0x1, msg.toByteArray())
            // Wait until client closes or disconnects.
            while (true) {
                val f = try {
                    WsServer.readClientFrame(req.input)
                } catch (_: java.io.IOException) {
                    null
                }
                if (f == null || f.opcode == 0x8) {
                    closed.countDown()
                    break
                }
            }
        }
        server.use {
            val app = App(runner.targetContext)
            val real = drip.app.Plugins(app)
            val ws = SocketsAnswer(app, server.tlsConfig())
            val plugins = object : drip.plugin.Plugins(app) {
                override val made = real.made
                override val views = real.views
                override fun asked(call: Long, effect: String, inputs: drip.plugin.Slots): Boolean {
                    val name = effect.substringBefore(' ')
                    if (!name.startsWith("sockets.Sockets.")) return real.asked(call, effect, inputs)
                    when (name) {
                        "sockets.Sockets.open" -> tries(call, effect, true, Kinds.nil) {
                            ws.open(
                                it,
                                Kinds.text.read(inputs),
                                Kinds.text.read(inputs),
                                Kinds.map(Kinds.text, Kinds.text).read(inputs),
                                Kinds.int.read(inputs),
                                Kinds.int.read(inputs),
                                Kinds.int.read(inputs),
                                Kinds.int.read(inputs),
                                Kinds.int.read(inputs),
                                Kinds.int.read(inputs),
                                Kinds.int.read(inputs),
                                Kinds.bool.read(inputs),
                            )
                        }
                        "sockets.Sockets.send" -> tries(call, effect, false, Kinds.nil) {
                            ws.send(it, Socket(Kinds.int.read(inputs)), Kinds.text.read(inputs))
                        }
                        "sockets.Sockets.send_binary" -> tries(call, effect, false, Kinds.nil) {
                            ws.send_binary(it, Socket(Kinds.int.read(inputs)), Kinds.text.read(inputs))
                        }
                        "sockets.Sockets.next" -> tries(call, effect, false, Kinds.list(Kinds.text)) {
                            ws.next(it, Socket(Kinds.int.read(inputs)))
                        }
                        "sockets.Sockets.next_event" -> tries(call, effect, false, Kinds.list(SocketEventKind)) {
                            ws.next_event(it, Socket(Kinds.int.read(inputs)))
                        }
                        "sockets.Sockets.close" -> tries(call, effect, false, Kinds.nil) {
                            ws.close(it, Socket(Kinds.int.read(inputs)), Kinds.int.read(inputs), Kinds.text.read(inputs))
                        }
                        else -> return false
                    }
                    return true
                }
            }
            fun wsThreads() = Thread.getAllStackTraces().keys.count { it.name == "websocket" }
            val folder = files("ws_chat_engine")
            val engine = drip.engine.Engine(folder, folder, folder, plugins)
            val texts = CopyOnWriteArrayList<String>()
            val phone = object : drip.engine.Phone {
                override fun present(changes: java.nio.ByteBuffer) {
                    val bytes = ByteArray(changes.remaining())
                    changes.duplicate().get(bytes)
                    texts += String(bytes, Charsets.ISO_8859_1)
                }
                override fun measure(questions: java.nio.ByteBuffer): java.nio.ByteBuffer {
                    val count = questions.order(java.nio.ByteOrder.LITTLE_ENDIAN).getInt()
                    val answers = java.nio.ByteBuffer.allocateDirect(16 * count).order(java.nio.ByteOrder.LITTLE_ENDIAN)
                    repeat(count * 4) { answers.putInt(10) }
                    return answers.apply { flip() }
                }
                override fun ended() = Unit
                override fun failed(why: Throwable) { throw why }
                override fun trouble(what: String) = Unit
            }
            val mod = runner.targetContext.assets.open("ws_chat").use { it.readBytes() }
            pushes += "hello-live"
            engine.start(mod, phone)
            // Send an initial window size so the engine draws Live() and starts the connected source.
            drip.renderer.Events(engine::deliver).window(drip.renderer.Window(400, 800, 1f, 1f, 0, 0, 0, 0, 0, false, false, false, 400))
            same("join", joins.poll(5, TimeUnit.SECONDS))
            until("screen shows hello-live") { texts.any { "hello-live" in it } }
            same(1, wsThreads())

            // Backgrounding closes the socket and ends its thread, just like `lines`.
            main { engine.background() }
            check(closed.await(5, TimeUnit.SECONDS)) { "server did not see close on background" }
            until("no websocket thread in background") { wsThreads() == 0 }

            // Returning to foreground reconnects and shows new messages.
            pushes += "back-again"
            main { engine.active() }
            same("join", joins.poll(5, TimeUnit.SECONDS))
            until("screen shows back-again") { texts.any { "back-again" in it } }
            same(1, wsThreads())

            // Ending the engine closes the socket and stops its thread.
            engine.close()
            until("no websocket thread after engine close") { wsThreads() == 0 }
        }
    },

    "http_android http_engine handles GET, POST, upload, PUT, redirects, cookies and errors" to {
        val script = Script(this)
        val http = HttpAnswer(script.app)
        val dir = File(activity.cacheDir, "test-http-engine").apply { deleteRecursively(); mkdirs() }
        val server = java.net.ServerSocket(0, 50, java.net.InetAddress.getByName("127.0.0.1"))
        val closedPort = java.net.ServerSocket(0, 50, java.net.InetAddress.getByName("127.0.0.1")).use { it.localPort }
        // Self-signed TLS server on loopback so HttpEngine rejects the untrusted certificate.
        val keyStore = java.security.KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        val kmf = javax.net.ssl.KeyManagerFactory.getInstance(javax.net.ssl.KeyManagerFactory.getDefaultAlgorithm()).apply { init(keyStore, null) }
        val sslCtx = javax.net.ssl.SSLContext.getInstance("TLS").apply { init(kmf.keyManagers, null, null) }
        val tlsServer = sslCtx.serverSocketFactory.createServerSocket(0, 50, java.net.InetAddress.getByName("127.0.0.1"))
        val seen = CopyOnWriteArrayList<Triple<String, Map<String, String>, ByteArray>>()
        val releaseSlow = CountDownLatch(1)
        val alive = java.util.concurrent.atomic.AtomicBoolean(true)

        fun readLine(input: java.io.InputStream): String {
            val sb = StringBuilder()
            while (true) {
                val b = input.read()
                if (b < 0) throw java.io.EOFException()
                if (b == '\n'.code) return sb.toString().trimEnd('\r')
                sb.append(b.toChar())
            }
        }

        val httpThread = thread(isDaemon = true) {
            while (alive.get()) {
                val sock = runCatching { server.accept() }.getOrNull() ?: break
                thread(isDaemon = true) {
                    runCatching {
                        sock.use { s ->
                            val input = java.io.BufferedInputStream(s.getInputStream())
                            val (method, path) = readLine(input).split(" ")
                            val headers = LinkedHashMap<String, String>()
                            while (true) {
                                val line = readLine(input).ifEmpty { break }
                                headers[line.substringBefore(':').lowercase()] = line.substringAfter(':').trim()
                            }
                            val len = headers["content-length"]?.toIntOrNull() ?: 0
                            val body = ByteArray(len)
                            var got = 0
                            while (got < len) {
                                val n = input.read(body, got, len - got)
                                if (n < 0) break
                                got += n
                            }
                            val actual = body.copyOf(got)
                            seen += Triple("$method $path", headers, actual)
                            val out = s.getOutputStream()
                            fun reply(status: Int, data: ByteArray, extra: List<String> = emptyList(), cut: Boolean = false) {
                                val head = (listOf("HTTP/1.1 $status OK", "Connection: close", "Content-Length: ${data.size}") + extra)
                                    .joinToString("\r\n") + "\r\n\r\n"
                                out.write(head.toByteArray())
                                out.write(data, 0, if (cut) data.size / 2 else data.size)
                                out.flush()
                            }
                            when {
                                path.startsWith("/hello") -> reply(200, "hi:${headers["x-key"]}:$path".toByteArray())
                                path == "/login" -> reply(302, ByteArray(0), listOf("Location: /home", "Set-Cookie: sid=abc; Path=/"))
                                path == "/home" -> reply(200, "home:${headers["cookie"]}".toByteArray())
                                path == "/away" -> reply(302, "other".toByteArray(), listOf("Location: http://127.0.0.2:${server.localPort}/out"))
                                path == "/form" -> reply(200, "post:${String(actual)}:${headers["cookie"]}".toByteArray())
                                path == "/empty" -> reply(200, "empty:${actual.size}".toByteArray())
                                path == "/put" -> reply(200, "put:${actual.size}:${headers["content-type"]}".toByteArray())
                                path == "/upload" -> reply(200, "up:${actual.size}".toByteArray())
                                path == "/cut" -> reply(200, ByteArray(4096) { 1 }, cut = true)
                                path == "/slow" -> releaseSlow.await(5, TimeUnit.SECONDS)
                                else -> reply(404, "missing".toByteArray())
                            }
                        }
                    }.let {}
                }
            }
        }
        val tlsThread = thread(isDaemon = true) {
            while (alive.get()) {
                val sock = runCatching { tlsServer.accept() }.getOrNull() ?: break
                thread(isDaemon = true) {
                    runCatching {
                        sock.use { s ->
                            (s as javax.net.ssl.SSLSocket).startHandshake()
                            s.getInputStream().read()
                        }
                    }.let {}
                }
            }
        }

        try {
            val base = "http://127.0.0.1:${server.localPort}"
            // Default useEngine=false never wraps in FromEngine; useEngine=true does on API 34+.
            val plainConn = openHttp(activity, URL("$base/hello"), useEngine = false)
            check(plainConn.javaClass.simpleName != "FromEngine") { plainConn.javaClass.name }
            if (Build.VERSION.SDK_INT >= 34) {
                val engineConn = openHttp(activity, URL("$base/hello"), useEngine = true)
                same("FromEngine", engineConn.javaClass.simpleName)
                engineConn.disconnect()
            }

            // GET with custom header and query.
            val hello = script.ask(PageKind) {
                http.get(it, "$base/hello", "", 15_000, 30_000, 5, 8L shl 20, mapOf("X-Key" to "ok"), mapOf("q" to "1 2"), true)
            }!!
            same("[hi:ok:/hello?q=1%202, 200, , $base/hello]", hello)

            // Same-host redirect + Set-Cookie + Cookie forwarded to destination.
            val home = script.ask(PageKind) {
                http.get(it, "$base/login", "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), emptyMap(), true)
            }!!
            check(home.startsWith("[home:sid=abc, 200, ") && "sid\tabc" in home && home.endsWith(", $base/home]")) { home }
            val jar = home.removePrefix("[home:sid=abc, 200, ").removeSuffix(", $base/home]")

            // Cross-host redirect is not followed (HttpEngine does not deliver redirect bodies).
            val away = script.ask(PageKind) {
                http.get(it, "$base/away", "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), emptyMap(), true)
            }!!
            same("[, 302, , $base/away]", away)

            // POST with form + cookies, and empty POST.
            val posted = script.ask(PageKind) {
                http.post(it, "$base/form", mapOf("a" to "1"), jar, 15_000, 30_000, 5, 8L shl 20, emptyMap(), Send.Plain, emptyMap(), true)
            }!!
            check(posted.startsWith("[post:a=1:sid=abc, 200, ") && posted.endsWith(", $base/form]")) { posted }
            val emptyPost = script.ask(PageKind) {
                http.post(it, "$base/empty", emptyMap(), "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), Send.Plain, emptyMap(), true)
            }!!
            same("[empty:0, 200, , $base/empty]", emptyPost)

            // Streaming PUT and multipart upload with fixed-length streaming mode on HttpEngine.
            val binBytes = ByteArray(128 * 1024) { (it * 29 + 3).toByte() }
            val binFile = File(dir, "sample.bin").apply { writeBytes(binBytes) }
            seen.clear()
            val putRes = script.ask(PageKind) {
                http.put(it, "$base/put", drip.plugin.Image(binFile), "application/octet-stream", "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), true)
            }!!
            same("[put:${binBytes.size}:application/octet-stream, 200, , $base/put]", putRes)
            check(seen.single().third.contentEquals(binBytes)) { "PUT bytes differed under HttpEngine" }

            seen.clear()
            val upRes = script.ask(PageKind) {
                http.upload(it, "$base/upload", listOf(Part("f", "sample.bin", "application/octet-stream", drip.plugin.Image(binFile))), mapOf("k" to "v"), "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), 20L shl 20, emptyMap(), 10, true)
            }!!
            check(upRes.startsWith("[up:") && upRes.endsWith(", $base/upload]")) { upRes }
            val upWire = String(seen.single().third, Charsets.ISO_8859_1)
            check("name=\"k\"\r\n\r\nv\r\n" in upWire && "filename=\"sample.bin\"" in upWire) { "multipart missing fields" }

            // Refused port -> Error.Offline (0) for both GET and POST (never "The connection broke off").
            same("failed 0", script.ask(PageKind) {
                http.get(it, "http://127.0.0.1:$closedPort/down", "", 5_000, 5_000, 0, 1024, emptyMap(), emptyMap(), true)
            }, "GET refused under HttpEngine")
            same("failed 0", script.ask(PageKind) {
                http.post(it, "http://127.0.0.1:$closedPort/down", mapOf("x" to "1"), "", 5_000, 5_000, 0, 1024, emptyMap(), Send.Plain, emptyMap(), true)
            }, "POST refused under HttpEngine")

            // Untrusted TLS server -> "The connection to the server isn't safe" for both GET and POST.
            if (Build.VERSION.SDK_INT >= 34) {
                same("failed 4 The connection to the server isn't safe", script.ask(PageKind) {
                    http.get(it, "https://127.0.0.1:${tlsServer.localPort}/tls", "", 5_000, 5_000, 0, 1024, emptyMap(), emptyMap(), true)
                }, "GET bad TLS under HttpEngine")
                same("failed 4 The connection to the server isn't safe", script.ask(PageKind) {
                    http.post(it, "https://127.0.0.1:${tlsServer.localPort}/tls", mapOf("x" to "1"), "", 5_000, 5_000, 0, 1024, emptyMap(), Send.Plain, emptyMap(), true)
                }, "POST bad TLS under HttpEngine")
            }

            // Cut body -> "The connection broke off"; slow server -> TimedOut (1).
            same("failed 4 The connection broke off", script.ask(PageKind) {
                http.get(it, "$base/cut", "", 5_000, 5_000, 0, 8L shl 20, emptyMap(), emptyMap(), true)
            })
            same("failed 1", script.ask(PageKind) {
                http.get(it, "$base/slow", "", 5_000, 400, 0, 8L shl 20, emptyMap(), emptyMap(), true)
            })

            // Default http_engine = false still works unchanged against the same server.
            same("[hi:plain:/hello, 200, , $base/hello]", script.ask(PageKind) {
                http.get(it, "$base/hello", "", 15_000, 30_000, 5, 8L shl 20, mapOf("X-Key" to "plain"), emptyMap(), false)
            })
        } finally {
            alive.set(false)
            releaseSlow.countDown()
            runCatching { server.close() }.let {}
            runCatching { tlsServer.close() }.let {}
            httpThread.join(1000)
            tlsThread.join(1000)
            dir.deleteRecursively()
        }
    },

    "http_android post_json and request handle JSON POST, private bodies, field redaction and http_engine" to {
        val script = Script(this)
        val http = HttpAnswer(script.app)
        val server = java.net.ServerSocket(0, 50, java.net.InetAddress.getByName("127.0.0.1"))
        val seen = CopyOnWriteArrayList<Triple<String, Map<String, String>, ByteArray>>()
        val alive = java.util.concurrent.atomic.AtomicBoolean(true)

        fun readLine(input: java.io.InputStream): String {
            val sb = StringBuilder()
            while (true) {
                val b = input.read()
                if (b < 0) throw java.io.EOFException()
                if (b == '\n'.code) return sb.toString().trimEnd('\r')
                sb.append(b.toChar())
            }
        }

        val httpThread = thread(isDaemon = true) {
            while (alive.get()) {
                val sock = runCatching { server.accept() }.getOrNull() ?: break
                thread(isDaemon = true) {
                    runCatching {
                        sock.use { s ->
                            val input = java.io.BufferedInputStream(s.getInputStream())
                            val (method, path) = readLine(input).split(" ")
                            val headers = LinkedHashMap<String, String>()
                            while (true) {
                                val line = readLine(input).ifEmpty { break }
                                headers[line.substringBefore(':').lowercase()] = line.substringAfter(':').trim()
                            }
                            val len = headers["content-length"]?.toIntOrNull() ?: 0
                            val body = ByteArray(len)
                            var got = 0
                            while (got < len) {
                                val n = input.read(body, got, len - got)
                                if (n < 0) break
                                got += n
                            }
                            val actual = body.copyOf(got)
                            seen += Triple("$method $path", headers, actual)
                            val out = s.getOutputStream()
                            fun reply(status: Int, data: ByteArray, extra: List<String> = emptyList()) {
                                val head = (listOf("HTTP/1.1 $status OK", "Connection: close", "Content-Length: ${data.size}") + extra)
                                    .joinToString("\r\n") + "\r\n\r\n"
                                out.write(head.toByteArray())
                                if (method != "HEAD") out.write(data)
                                out.flush()
                            }
                            when {
                                path.startsWith("/json") -> reply(
                                    201,
                                    "json:${headers["content-type"]}:${String(actual, Charsets.UTF_8)}:$path".toByteArray(Charsets.UTF_8),
                                    listOf("Content-Type: text/plain; charset=utf-8"),
                                )
                                path == "/oauth" -> reply(
                                    200,
                                    """{"user":"ada","access_token":"tok-secret-1","nested":{"key":"deep-secret-2","keep":true},"empty":null}""".toByteArray(Charsets.UTF_8),
                                    listOf("Content-Type: application/json", "Set-Cookie: sid=priv; Path=/"),
                                )
                                path == "/mail" -> reply(
                                    200,
                                    "Subject: OTP\nBody: 987654 — café".toByteArray(Charsets.UTF_8),
                                    listOf("Content-Type: text/plain; charset=utf-8"),
                                )
                                path == "/html-error" -> reply(
                                    500,
                                    "<html>secret-leak-must-not-appear</html>".toByteArray(Charsets.UTF_8),
                                    listOf("Content-Type: text/html"),
                                )
                                path == "/trailing" -> reply(
                                    200,
                                    """{"ok":true} trailing-secret""".toByteArray(Charsets.UTF_8),
                                    listOf("Content-Type: application/json"),
                                )
                                path == "/verb" -> reply(
                                    200,
                                    "$method:${headers["content-type"] ?: "none"}:${String(actual, Charsets.UTF_8)}".toByteArray(Charsets.UTF_8),
                                )
                                else -> reply(404, "missing".toByteArray())
                            }
                        }
                    }.let {}
                }
            }
        }

        val rawAnswers = LinkedBlockingQueue<PrivatePage>()
        var rawCalls = 0L
        val rawApp = App(activity.applicationContext).also { app ->
            app.outlet = object : Outlet {
                override fun answer(call: Long, results: List<Any?>) {
                    check(results[0] == false) { "unexpected failure: $results" }
                    val rec = results[4] as Record
                    @Suppress("UNCHECKED_CAST")
                    rawAnswers.put(
                        PrivatePage(
                            status = rec.fields[0] as Long,
                            body = rec.fields[1] as String,
                            secret_body = rec.fields[2] as String,
                            secrets = rec.fields[3] as Map<String, String>,
                            cookies = rec.fields[4] as String,
                            url = rec.fields[5] as String,
                        )
                    )
                }
                override fun happened(event: String, inputs: List<Any?>) {}
                override fun trouble(why: String) { error("trouble: $why") }
            }
        }
        val rawHttp = HttpAnswer(rawApp)
        fun requestPage(run: (Tries<PrivatePage>) -> Unit): PrivatePage {
            rawApp.begins(++rawCalls)
            run(Tries(rawCalls, rawApp, "test", false, PrivatePageKind))
            return rawAnswers.poll(5000, TimeUnit.MILLISECONDS) ?: error("timed out waiting for PrivatePage")
        }

        try {
            val base = "http://127.0.0.1:${server.localPort}"
            for (useEngine in listOf(false, true)) {
                val label = "http_engine=$useEngine"

                // post_json sends UTF-8 JSON with Content-Type: application/json and query/headers.
                seen.clear()
                val jsonRes = script.ask(PageKind) {
                    http.post_json(
                        it,
                        "$base/json",
                        """{"msg":"café","n":1}""",
                        "",
                        15_000,
                        30_000,
                        5,
                        8L shl 20,
                        mapOf("X-Mode" to "json"),
                        mapOf("v" to "2"),
                        useEngine,
                    )
                }!!
                same("""[json:application/json:{"msg":"café","n":1}:/json?v=2, 201, , $base/json]""", jsonRes, label)
                same("POST /json?v=2", seen.single().first, label)

                // request with private_body = true keeps body empty and delivers full UTF-8 body in secret_body.
                val mail = requestPage {
                    rawHttp.request(it, "$base/mail", "GET", "", "", "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), emptyMap(), true, emptyList(), useEngine)
                }
                same(200L, mail.status, label)
                same("", mail.body, label)
                same("Subject: OTP\nBody: 987654 — café", mail.secret_body, label)
                same(emptyMap<String, String>(), mail.secrets, label)
                same("$base/mail", mail.url, label)

                // request with extract_private strips sensitive JSON paths before body reaches Drip.
                val oauth = requestPage {
                    rawHttp.request(
                        it,
                        "$base/oauth",
                        " post ",
                        """{"code":"abc"}""",
                        "application/json",
                        "",
                        15_000,
                        30_000,
                        5,
                        8L shl 20,
                        emptyMap(),
                        emptyMap(),
                        false,
                        listOf("access_token", "nested.key", "missing.path", "empty"),
                        useEngine,
                    )
                }
                same(200L, oauth.status, label)
                same("", oauth.secret_body, label)
                check("tok-secret-1" !in oauth.body && "deep-secret-2" !in oauth.body) { "$label leaked secret in body: ${oauth.body}" }
                val redacted = org.json.JSONObject(oauth.body)
                same("ada", redacted.getString("user"), label)
                same(true, redacted.getJSONObject("nested").getBoolean("keep"), label)
                check(!redacted.has("access_token") && !redacted.has("empty") && !redacted.getJSONObject("nested").has("key")) { "$label: ${oauth.body}" }
                same(mapOf("access_token" to "tok-secret-1", "nested.key" to "deep-secret-2"), oauth.secrets, label)
                check("sid\tpriv" in oauth.cookies) { "$label cookies: ${oauth.cookies}" }

                // Both private_body = true and extract_private keep body empty while populating secret_body and secrets.
                val both = requestPage {
                    rawHttp.request(
                        it,
                        "$base/oauth",
                        "GET",
                        "",
                        "",
                        "",
                        15_000,
                        30_000,
                        5,
                        8L shl 20,
                        emptyMap(),
                        emptyMap(),
                        true,
                        listOf("access_token"),
                        useEngine,
                    )
                }
                same("", both.body, label)
                check("tok-secret-1" in both.secret_body) { "$label secret_body missing" }
                same(mapOf("access_token" to "tok-secret-1"), both.secrets, label)

                // Non-JSON or trailing-garbage responses under extract_private yield empty public body (zero leak).
                for (badPath in listOf("/html-error", "/trailing")) {
                    val safe = requestPage {
                        rawHttp.request(it, "$base$badPath", "GET", "", "", "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), emptyMap(), false, listOf("access_token"), useEngine)
                    }
                    same("", safe.body, "$label $badPath")
                    same(emptyMap<String, String>(), safe.secrets, "$label $badPath")
                }

                // Custom HTTP methods: PATCH with body, DELETE without body, HEAD without body.
                val patched = requestPage {
                    rawHttp.request(it, "$base/verb", "PATCH", """{"k":1}""", "application/json", "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), emptyMap(), false, emptyList(), useEngine)
                }
                same("""PATCH:application/json:{"k":1}""", patched.body, label)

                val deleted = requestPage {
                    rawHttp.request(it, "$base/verb", "DELETE", "", "", "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), emptyMap(), false, emptyList(), useEngine)
                }
                check(deleted.body.startsWith("DELETE:") && deleted.body.endsWith(":")) { "$label: ${deleted.body}" }

                seen.clear()
                val headed = requestPage {
                    rawHttp.request(it, "$base/verb", "HEAD", "ignored", "text/plain", "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), emptyMap(), false, emptyList(), useEngine)
                }
                same(200L, headed.status, label)
                same("", headed.body, label)
                same("HEAD /verb", seen.single().first, label)

                // Invalid or unsupported method and invalid content_type fail cleanly before connecting.
                same("failed 4 The request method isn't valid", script.ask(PrivatePageKind) {
                    http.request(it, "$base/verb", "GET\r\nX", "", "", "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), emptyMap(), false, emptyList(), useEngine)
                }, label)
                same("failed 4 The request method isn't valid", script.ask(PrivatePageKind) {
                    http.request(it, "$base/verb", "FOOBAR", "", "", "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), emptyMap(), false, emptyList(), useEngine)
                }, label)
                same("failed 4 The content type isn't valid", script.ask(PrivatePageKind) {
                    http.request(it, "$base/verb", "POST", "hi", "text/plain\r\nX-Bad: 1", "", 15_000, 30_000, 5, 8L shl 20, emptyMap(), emptyMap(), false, emptyList(), useEngine)
                }, label)
            }
        } finally {
            alive.set(false)
            runCatching { server.close() }.let {}
            httpThread.join(1000)
        }
    },

    "loads: downloads with http_engine completes, persists setting, and resumes via Range" to {
        val files = Loading(this)
        val payload = ByteArray(200_000) { (it * 17 + 11).toByte() }
        val cutAt = 65_536
        val server = java.net.ServerSocket(0, 50, java.net.InetAddress.getByName("127.0.0.1"))
        val requests = CopyOnWriteArrayList<Map<String, String>>()
        val attempts = AtomicInteger(0)
        val alive = java.util.concurrent.atomic.AtomicBoolean(true)

        fun readLine(input: java.io.InputStream): String {
            val sb = StringBuilder()
            while (true) {
                val b = input.read()
                if (b < 0) throw java.io.EOFException()
                if (b == '\n'.code) return sb.toString().trimEnd('\r')
                sb.append(b.toChar())
            }
        }

        val serverThread = thread(isDaemon = true) {
            while (alive.get()) {
                val sock = runCatching { server.accept() }.getOrNull() ?: break
                thread(isDaemon = true) {
                    runCatching {
                        sock.use { s ->
                            val input = java.io.BufferedInputStream(s.getInputStream())
                            val (method, path) = readLine(input).split(" ")
                            val headers = LinkedHashMap<String, String>()
                            headers["_method"] = method
                            headers["_path"] = path
                            while (true) {
                                val line = readLine(input).ifEmpty { break }
                                headers[line.substringBefore(':').lowercase()] = line.substringAfter(':').trim()
                            }
                            val len = headers["content-length"]?.toIntOrNull() ?: 0
                            val body = ByteArray(len)
                            var got = 0
                            while (got < len) {
                                val n = input.read(body, got, len - got)
                                if (n < 0) break
                                got += n
                            }
                            headers["_body"] = String(body, 0, got)
                            requests += headers
                            val out = s.getOutputStream()
                            when (path) {
                                "/resume.bin" -> {
                                    val range = headers["range"]
                                    if (range == null && attempts.getAndIncrement() == 0) {
                                        val head = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/octet-stream\r\nETag: \"v1\"\r\nContent-Length: ${payload.size}\r\n\r\n"
                                        out.write(head.toByteArray())
                                        out.write(payload, 0, cutAt)
                                        out.flush()
                                    } else {
                                        val from = range?.removePrefix("bytes=")?.substringBefore('-')?.toIntOrNull() ?: 0
                                        val rest = payload.size - from
                                        val head = "HTTP/1.1 206 Partial Content\r\nConnection: close\r\nContent-Type: application/octet-stream\r\nETag: \"v1\"\r\nContent-Range: bytes $from-${payload.size - 1}/${payload.size}\r\nContent-Length: $rest\r\n\r\n"
                                        out.write(head.toByteArray())
                                        out.write(payload, from, rest)
                                        out.flush()
                                    }
                                }
                                "/post.bin" -> {
                                    val reply = "posted:${headers["_body"]}".toByteArray()
                                    val head = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/octet-stream\r\nContent-Length: ${reply.size}\r\n\r\n"
                                    out.write(head.toByteArray())
                                    out.write(reply)
                                    out.flush()
                                }
                                "/gzip.txt" -> {
                                    val plain = "compressed payload ".repeat(500).toByteArray()
                                    val gz = java.io.ByteArrayOutputStream().apply {
                                        java.util.zip.GZIPOutputStream(this).use { it.write(plain) }
                                    }.toByteArray()
                                    val head = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/plain\r\nContent-Encoding: gzip\r\nETag: \"gz1\"\r\nContent-Length: ${gz.size}\r\n\r\n"
                                    out.write(head.toByteArray())
                                    out.write(gz)
                                    out.flush()
                                }
                                else -> {
                                    out.write("HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".toByteArray())
                                    out.flush()
                                }
                            }
                        }
                    }.let {}
                }
            }
        }

        try {
            val base = "http://127.0.0.1:${server.localPort}"
            same("", files.start("/resume.bin", retry = 50, httpEngine = true, baseUrl = base))
            same(State.Done, files.ends(this, "/resume.bin"))
            check(files.read("/resume.bin").contentEquals(payload)) { "resumed bytes differed under HttpEngine" }
            same(2, requests.size, "expected initial partial response + Range resume")
            same("bytes=$cutAt-", requests[1]["range"])
            same("\"v1\"", requests[1]["if-range"])
            // Verify http_engine was persisted to disk in downloads/list JSON.
            val listJson = File(files.private, "list").readText()
            check("\"http_engine\":true" in listJson) { "http_engine not persisted in $listJson" }

            // Gzip-compressed response under HttpEngine (which ignores Accept-Encoding: identity) finishes with decoded bytes.
            if (Build.VERSION.SDK_INT >= 34 && android.os.ext.SdkExtensions.getExtensionVersion(Build.VERSION_CODES.S) >= 7) {
                requests.clear()
                same("", files.start("/gzip.txt", retry = 50, httpEngine = true, baseUrl = base))
                same(State.Done, files.ends(this, "/gzip.txt"))
                same("compressed payload ".repeat(500), String(files.read("/gzip.txt")))
            }

            // POST download with http_engine = true.
            requests.clear()
            same("", files.start("/post.bin", form = mapOf("doc" to "42"), httpEngine = true, baseUrl = base))
            same(State.Done, files.ends(this, "/post.bin"))
            same("posted:doc=42", String(files.read("/post.bin")))
            same("POST", requests.single()["_method"])
        } finally {
            files.loads.remove("/resume.bin")
            files.loads.remove("/gzip.txt")
            files.loads.remove("/post.bin")
            alive.set(false)
            runCatching { server.close() }.let {}
            serverThread.join(1000)
        }
    },
)
