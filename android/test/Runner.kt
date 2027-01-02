package drip.test

import android.app.Activity
import android.app.Instrumentation
import android.app.LocaleManager
import android.content.Intent
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.os.LocaleList
import android.os.SystemClock
import android.util.Log
import java.io.File
import plugin.stand_in.Vtop

class Wrong(message: String) : Exception(message)

fun check(good: Boolean, message: () -> String) {
    if (!good) throw Wrong(message())
}

fun same(expected: Any?, found: Any?, what: String = "") = check(expected == found) { "$what: expected $expected, found $found" }

/** The apps in Drip that a test can run. One belongs to such an app when its name begins with it, as in `signin: ..`. */
val apps = listOf("demo", "cam", "kit", "pages", "courses", "signin", "attendance", "keeps", "stays", "views", "native", "broken", "holds", "rows", "moves", "phone", "asks", "phrases", "days", "map", "jobs", "wakes", "tells", "places", "loads", "report", "works", "notes", "spoken", "numbers", "display_size", "switch_app", "air_app", "updates", "counts_app", "slow", "week", "past", "flights", "scroll_to", "scroll_week", "scroll_clip", "screens", "charts", "drawing", "effects_demo", "capture_demo", "shaders", "shader_verify", "shader_fuzz", "listen", "sensors_app", "audio_app", "presses", "backs", "turns", "slips", "turning", "leans", "homes", "looks", "browse", "site", "awake", "small", "sharing", "nets", "fills", "text_ui", "drags", "touches", "double_taps", "rest_parts", "pager_scroll", "cut_header", "slip_first", "carry_drop", "draw_strokes", "meetings", "sizes", "points")

/** What the words after the name of an app mean, as in `kit, dark, large: ..`. */
private fun settingsOf(name: String): Configuration.() -> Unit {
    val words = name.substringBefore(":").split(", ")
    return {
        uiMode = if ("dark" in words) Configuration.UI_MODE_NIGHT_YES else Configuration.UI_MODE_NIGHT_NO
        if ("large" in words) fontScale = 2f
        if ("mirrored" in words) setLayoutDirection(java.util.Locale.forLanguageTag("ar"))
        if ("bold" in words && Build.VERSION.SDK_INT >= 31) fontWeightAdjustment = 300
        if ("dense" in words) densityDpi = 540
        if ("narrow" in words) densityDpi = 480
        if ("tablet" in words) densityDpi = 240
    }
}

/** Runs every test in an activity of its own and says how many failed. `-e only name` runs those with that in their name. */
class Runner : Instrumentation() {
    var touchFinger = false
        private set
    private var only = ""
    internal var countsPort: Int? = null
        private set

    /** How often each test runs, to find what only goes wrong once in a while. */
    private var times = 1

    /** `1/2` runs the first of two parts, so that two emulators can share the work. */
    private var part = listOf(1, 1)

    override fun onCreate(arguments: Bundle) {
        super.onCreate(arguments)
        touchFinger = arguments.getString("touchFinger") == "yes"
        only = arguments.getString("only") ?: ""
        countsPort = arguments.getString("countsPort")?.toIntOrNull()
        times = arguments.getString("times")?.toInt() ?: 1
        arguments.getString("part")?.let { part = it.split("/").map(String::toInt) }
        start()
    }

    override fun onStart() {
        super.onStart()
        Web.begin()
        var failed = 0
        val report = StringBuilder()
        val group = if (only == "pluginTests") (pluginTests + cameraTests + pdfTests) else (tests + sharedTests + pageTests + canvasTests + countingTests + libraryTests + appTests + pluginTests + cameraTests + pdfTests + replayTests + switchTests + updateTests + countsTests + feelTests + soundTests + audioTests + audioWebTests + sensorTests + shaderTests + drawingTests + effectTests + captureTests + holdTests + backTests + turnTests + slipTests + pagerTests + leanTests + widgetTests + lookTests + textUiTests + sizesTests + osTests + swipeTests + dragInfoTests + touchTests + tapTwiceTests + restPartTests + pagerScrollTests + cutHeaderTests + slipFirstTests + carryDropTests + strokeTests + meetingTests + pointsTests + scrollTests).filter { only in it.first }
        val some = group.filterIndexed { at, _ -> at % part[1] == part[0] - 1 }
        val chosen = List(times) { some }.flatten()
        for ((name, test) in chosen) {
            var world: World? = null
            val began = SystemClock.uptimeMillis()
            Vtop.reset()
            // An app asks as soon as it's open, and would keep for a day what the test before it had set.
            Web.raw = null
            Web.answer = { Reply(200, targetContext.assets.open("hills.png").use { it.readBytes() }) }
            // After a test with the Tab key, Android would mark what has the focus.
            setInTouchMode(true)
            var result = try {
                // Each one begins as a phone that never had the app.
                for (folder in targetContext.run { listOf(filesDir, noBackupFilesDir, cacheDir) }) File(folder, "saved").deleteRecursively()
                for (name in listOf("widgets", "releases", "releases.looked", "releases.channel", "releases.chance", "refused", "counts", "air_assets")) File(targetContext.noBackupFilesDir, name).deleteRecursively()
                runCatching {
                    java.security.KeyStore.getInstance("AndroidKeyStore").apply { load(null); deleteEntry("drip-counts-id") }
                }.let {}
                for (name in listOf("background", "notices", "sensors_boot")) File(targetContext.noBackupFilesDir, name).delete()
                runOnMainSync { plugin.audio_android.Player.stop() }
                targetContext.getSystemService(android.app.NotificationManager::class.java).cancelAll()
                for (name in listOf("drip", "drip.audio")) targetContext.getSharedPreferences(name, 0).edit().clear().commit()
                if (Build.VERSION.SDK_INT >= 33) targetContext.getSystemService(LocaleManager::class.java).applicationLocales = LocaleList.getEmptyLocaleList()
                drip.demo.DemoActivity.troubles.clear()
                drip.demo.DemoActivity.slows.clear()
                drip.demo.DemoActivity.looks = java.util.concurrent.CopyOnWriteArrayList()
                drip.engine.Server.forget()
                drip.engine.AirAssets.forget()
                plugin.counts_android.CountsCore.forget()
                drip.demo.DemoActivity.server = null
                drip.demo.DemoActivity.channel = null
                drip.demo.DemoActivity.onUpdates = null
                drip.demo.DemoActivity.watch = null
                drip.demo.DemoActivity.settings = settingsOf(name)
                // A key of the test before it would leave a shade on whatever has the focus.
                setInTouchMode(true)
                // A test that ended sideways must not leave the next ones sideways.
                uiAutomation.setRotation(android.app.UiAutomation.ROTATION_FREEZE_0)
                world = World(this, name.substringBefore(":").substringBefore(",").takeIf { it in apps })
                world.test()
                "ok"
            } catch (error: Throwable) {
                failed++
                Log.e("drip", name, error)
                // Android loses a report that is too long, and all that come after it.
                "FAILED: ${"$error".take(1000)} at " + error.stackTrace.filter { "drip" in it.className }.take(4).joinToString { "${it.fileName}:${it.lineNumber}" }
            }
            try {
                world?.close()
            } catch (error: Throwable) {
                // The other tests still run.
                if (result == "ok") failed++
                result = "FAILED: $error, $result"
            }
            sendStatus(0, Bundle().apply { putString("stream", "$name: $result, ${SystemClock.uptimeMillis() - began} ms\n") })
        }
        report.append("${chosen.size} tests, $failed failed")
        finish(if (failed == 0) Activity.RESULT_OK else Activity.RESULT_CANCELED, Bundle().apply { putString("stream", report.toString()) })
    }

    fun open(app: String?): Activity = startActivitySync(
        Intent().setClassName("drip.demo", "drip.demo.DemoActivity").putExtra(if (app == null) "empty" else "app", app ?: "")
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK),
    )
}
