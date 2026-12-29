package drip.test

import android.appwidget.AppWidgetHost
import android.appwidget.AppWidgetHostView
import android.appwidget.AppWidgetManager
import android.content.ComponentName
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.Build
import android.os.Bundle
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.util.SizeF
import android.view.View
import android.view.ViewGroup
import drip.demo.DemoActivity
import java.io.File

/** A small home screen in the test itself, with one widget of the app on it. */
private class HomeScreen(private val world: World) {
    private val context = world.activity.applicationContext
    private val manager = context.getSystemService(AppWidgetManager::class.java)
    private val host = AppWidgetHost(context, 7)
    private val provider = ComponentName(context, "plugin.widgets_android.Widget_homes_Next")
    val id: Int
    private lateinit var view: AppWidgetHostView
    private var size = 200 to 100
    val density = context.resources.displayMetrics.density

    init {
        world.shell("appwidget grantbind --package drip.demo --user 0")
        host.deleteHost()
        id = host.allocateAppWidgetId()
        check(manager.bindAppWidgetIdIfAllowed(id, provider, sized(200, 100))) { "Android lets the test have no widget" }
        here {
            view = host.createView(context, id, manager.getAppWidgetInfo(id))
            host.startListening()
            lays()
        }
    }

    /** On the main thread, where `until` already is. */
    private fun <T> here(work: () -> T): T = if (Looper.myLooper() == Looper.getMainLooper()) work() else world.main(work)

    private fun sized(width: Int, height: Int) = Bundle().apply {
        for (side in listOf(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH, AppWidgetManager.OPTION_APPWIDGET_MAX_WIDTH)) putInt(side, width)
        for (side in listOf(AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT, AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT)) putInt(side, height)
        if (Build.VERSION.SDK_INT >= 31) putParcelableArrayList(AppWidgetManager.OPTION_APPWIDGET_SIZES, arrayListOf(SizeF(width.toFloat(), height.toFloat())))
    }

    fun resize(width: Int, height: Int) {
        manager.updateAppWidgetOptions(id, sized(width, height))
        size = width to height
        here { lays() }
    }

    private fun lays() {
        view.setPadding(0, 0, 0, 0)
        val (w, h) = size.toList().map { (it * density).toInt() }
        view.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
        view.layout(0, 0, w, h)
    }

    private fun all(from: View): List<View> = listOf(from) + if (from is ViewGroup) (0 until from.childCount).flatMap { all(from.getChildAt(it)) } else emptyList()

    /** What a screen reader says, the whole first. */
    fun words() = here { all(view).mapNotNull { it.contentDescription?.toString() }.filter { it != "" && it != "Next class" } }

    /** The colour at this place, in units. */
    fun colour(x: Int, y: Int) = here {
        lays()
        val picture = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888)
        view.draw(Canvas(picture))
        "%08X".format(picture.getPixel((x * density).toInt(), (y * density).toInt()))
    }

    /** Where the box for this is, in units. */
    fun place(words: String) = here {
        lays()
        val box = all(view).single { it.contentDescription == words && it.isClickable }
        val at = IntArray(2)
        var step: View = box
        while (step !== view) {
            at[0] += step.left
            at[1] += step.top
            step = step.parent as View
        }
        listOf(at[0], at[1], box.width, box.height).map { Math.round(it / density) }
    }

    fun taps(words: String) = here { check(all(view).first { it.contentDescription == words && it.isClickable }.performClick()) }

    fun close() {
        here { host.stopListening() }
        host.deleteHost()
        world.shell("appwidget revokebind --package drip.demo --user 0")
    }
}

private fun World.shell(line: String) =
    ParcelFileDescriptor.AutoCloseInputStream(runner.uiAutomation.executeShellCommand(line)).use { it.readBytes().decodeToString() }

private fun World.home(test: HomeScreen.() -> Unit) {
    val home = HomeScreen(this)
    try {
        home.test()
    } finally {
        home.close()
    }
}

private fun World.leaves() {
    runner.targetContext.startActivity(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_HOME).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}

private fun World.widgetFiles() = File(activity.noBackupFilesDir, "widgets").list().orEmpty().toList()

internal val widgetTests: List<Pair<String, World.() -> Unit>> = listOf(
    "homes: a widget shows its scenes one after the other" to {
        shows("drawn 0")
        home {
            until("the first picture") { words().firstOrNull() == "More, Physics 0" }
            same("FFC00000", colour(90, 45), "the box in it")
            same("FF00C000", colour(190, 90), "what is around it")
            same(listOf(0, 0, 100, 50), place("More"), "where a tap counts")
            // Without the right to exact alarms, Android may come some minutes later.
            SystemClock.sleep(3100)
            activity.sendBroadcast(Intent().setClassName(activity, "plugin.widgets_android.Turns"))
            until("the next scene") { words().firstOrNull() == "More, Later 0" }
            same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
        }
    },

    "homes: a tap runs something without the app, and the picture shows it" to {
        home {
            until("the first picture") { words().firstOrNull()?.startsWith("More, ") == true }
            leaves()
            until("the picture after leaving") { DemoActivity.troubles.isEmpty() && words().firstOrNull() == "More, Physics 0" }
            taps("More")
            until("what the tap did") { words().firstOrNull()?.endsWith(" 1") == true }
        }
    },

    "homes: it's drawn again when the user leaves, and for another size" to {
        home {
            until("the first picture") { words().firstOrNull()?.startsWith("More, ") == true }
            press("Chemistry")
            leaves()
            until("the news") { words().firstOrNull() == "More, Chemistry 0" }
            val before = widgetFiles()
            resize(120, 60)
            until("another size") { widgetFiles().toSet() != before.toSet() && place("More") == listOf(0, 0, 100, 50) }
        }
        until("nothing is kept without a widget") { widgetFiles().isEmpty() }
    },

    "homes: the last picture stays after a mistake" to {
        home {
            until("the first picture") { words().firstOrNull() == "More, Physics 0" }
            val good = widgetFiles().toSet()
            press("Nothing")
            leaves()
            SystemClock.sleep(1500)
            same("More, Physics 0", words().first(), "after a mistake")
            same(good, widgetFiles().toSet(), "what is kept after it")
        }
    },

    "homes, dark: it's dark with the phone" to {
        home {
            until("the first picture") { words().firstOrNull()?.startsWith("More, ") == true }
            val dark = runner.targetContext.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
            same(if (dark) "FF0000C0" else "FF00C000", colour(190, 90), "around it")
        }
    },

    "homes: nothing is drawn without a widget on the home screen" to {
        leaves()
        SystemClock.sleep(1500)
        same(emptyList<String>(), widgetFiles(), "what is kept")
        same(0, scheduler.allPendingJobs.count { "widgets_android" in it.service.className }, "jobs")
    },

    "homes: corrupt metadata, app update broadcast, malformed press and alarm cleanup" to {
        // 1) Malformed Pressed broadcast without data does not crash or enqueue work.
        activity.sendBroadcast(Intent().setClassName(activity, "plugin.widgets_android.Pressed"))
        SystemClock.sleep(300)
        same(emptyList<String>(), DemoActivity.troubles.toList(), "malformed press troubles")

        // 2) Manifest registers Turns for reboot and app updates.
        for (action in listOf(Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_MY_PACKAGE_REPLACED)) {
            val found = activity.packageManager.queryBroadcastReceivers(Intent(action).setPackage(activity.packageName), 0)
            check(found.any { it.activityInfo.name == "plugin.widgets_android.Turns" }) { "Turns missing $action in manifest" }
        }

        // 3) Corrupt widget JSON does not crash Turns, and a broadcast with an action triggers redraw.
        home {
            until("the first picture") { words().firstOrNull() == "More, Physics 0" }
            val json = File(activity.noBackupFilesDir, "widgets/homes_Next.json")
            json.writeText("""{"pictures":[{"bad":1}]}""")
            // Without runCatching in kept(), Turns crashes on JSONException.
            activity.sendBroadcast(Intent("drip.test.RECOVER").setClassName(activity, "plugin.widgets_android.Turns"))
            until("redrawn after corrupt json") { words().firstOrNull() == "More, Physics 0" && json.readText().contains("More") }
            same(emptyList<String>(), DemoActivity.troubles.toList(), "corrupt json troubles")
        }
        // 4) Removing the last widget cancels the scheduled Turns alarm too.
        fun pendingAlarms() = shell("dumpsys alarm").substringBefore("LazyAlarmStore").substringBefore("Broadcast ref count").substringBefore("Past-due").substringBefore("App Alarm history")
        until("files removed") { widgetFiles().isEmpty() }
        until("alarm cancelled") { "widgets_android.Turns" !in pendingAlarms() }
    },
)
