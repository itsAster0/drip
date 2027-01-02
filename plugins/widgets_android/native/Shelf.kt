package plugin.widgets_android

import android.app.AlarmManager
import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobScheduler
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProviderInfo
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.drawable.Icon
import android.net.Uri
import android.os.Build
import android.util.AtomicFile
import android.util.Log
import android.util.SizeF
import android.widget.RemoteViews
import org.json.JSONArray
import org.json.JSONObject
import plugin.widgets.Picture
import plugin.widgets.Place
import java.io.File
import java.io.IOException
import java.util.concurrent.Executors
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * The last pictures of each widget, on the disk, and how they come on the home screen. Android asks for them again after a restart, and the next
 * scene begins at its time, and none of the app's scripts runs then but this. Nothing here is for the main thread.
 */
internal class Shelf private constructor(private val context: Context) {
    private class Tap(val mark: String, val words: String, val x: Double, val y: Double, val width: Double, val height: Double)
    private class Kept(val place: Place, val from: Long, val file: String, val words: String, val taps: List<Tap>)

    /** None on a phone that has no widgets. */
    private val manager: AppWidgetManager? = context.getSystemService(AppWidgetManager::class.java)
    private val alarms = context.getSystemService(AlarmManager::class.java)
    private val jobs = context.getSystemService(JobScheduler::class.java)
    private val folder = File(context.noBackupFilesDir, "widgets")
    private val metrics = context.resources.displayMetrics

    /** Those in the manifest, by their class. */
    private val providers: Map<String, AppWidgetProviderInfo> by lazy {
        manager?.getInstalledProvidersForPackage(context.packageName, null).orEmpty().associateBy { it.provider.className }
    }

    private fun provider(name: String) = providers[CLASS + id(name)]

    /** The same as `drip native` makes of a name. */
    private fun id(name: String) = name.replace(Regex("[^A-Za-z0-9]"), "_")

    fun isThere(name: String) = provider(name) != null

    private fun ids(name: String) = provider(name)?.let { manager?.getAppWidgetIds(it.provider) } ?: IntArray(0)

    /** The names of those that are on the home screen. */
    fun placed(): List<String> = known().filter { ids(it).isNotEmpty() }

    private val names by lazy { context.getSharedPreferences("drip.widgets", Context.MODE_PRIVATE) }

    private fun known() = names.getStringSet("names", null).orEmpty()

    /** They are kept, because an alarm comes without a script that knows them. */
    fun learns(new: Set<String>) {
        val all = known()
        if (!all.containsAll(new)) names.edit().putStringSet("names", all + new).commit()
    }

    private val isDark get() = context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES

    /** All sizes that the home screen may give this one, such as for the phone held upright and across. The first is the usual one. */
    private fun sizes(id: Int, info: AppWidgetProviderInfo): List<SizeF> {
        val options = manager!!.getAppWidgetOptions(id)
        if (Build.VERSION.SDK_INT >= 31) {
            @Suppress("DEPRECATION") // The new one has a mistake in Android 13.
            val given = options.getParcelableArrayList<SizeF>(AppWidgetManager.OPTION_APPWIDGET_SIZES).orEmpty()
            val good = given.filter { it.width >= 1 && it.height >= 1 }.distinct().take(MOST_SIZES)
            if (good.isNotEmpty()) return good
        }
        fun side(key: String) = options.getInt(key).toFloat()
        val upright = SizeF(side(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH), side(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT))
        val across = SizeF(side(AppWidgetManager.OPTION_APPWIDGET_MAX_WIDTH), side(AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT))
        val good = listOf(upright, across).filter { it.width >= 1 && it.height >= 1 }.distinct()
        return good.ifEmpty { listOf(SizeF(info.minWidth / metrics.density, info.minHeight / metrics.density)) }
    }

    /** From Android 12 on a widget has a picture for light and one for dark, and changes with the phone. Before, it's drawn as the phone is now. */
    fun places(name: String): List<Place> {
        val info = provider(name) ?: return emptyList()
        val modes = if (Build.VERSION.SDK_INT >= 31) listOf(false, true) else listOf(isDark)
        val sizes = ids(name).flatMap { sizes(it, info) }.distinct()
        return sizes.flatMap { size -> modes.map { Place(size.width.toDouble(), size.height.toDouble(), it) } }
    }

    /** The new pictures take the place of the old ones all at once, or not at all. */
    @Synchronized
    fun put(name: String, pictures: List<Picture>, rest: Long) {
        folder.mkdirs()
        val new = JSONArray()
        val copied = HashMap<String, String>()
        for (picture in pictures) {
            // One name for each picture that was ever drawn, so an old one never shows a new text.
            val file = copied.getOrPut(picture.image.path) {
                File.createTempFile("${id(name)}-", ".png", folder).also { File(picture.image.path).copyTo(it, overwrite = true) }.name
            }
            val taps = JSONArray()
            for (it in picture.taps) taps.put(JSONArray(listOf(it.mark, it.words, it.x, it.y, it.width, it.height)))
            new.put(
                JSONObject().put("width", picture.place.width).put("height", picture.place.height).put("dark", picture.place.dark)
                    .put("from", picture.from).put("file", file).put("words", picture.words).put("taps", taps),
            )
        }
        val list = list(name)
        val out = list.startWrite()
        try {
            out.write(JSONObject().put("drawn", System.currentTimeMillis()).put("rest", rest).put("pictures", new).toString().encodeToByteArray())
            list.finishWrite(out)
        } catch (error: IOException) {
            list.failWrite(out)
            copied.values.forEach { File(folder, it).delete() }
            throw error
        }
        val used = copied.values.toSet()
        folder.listFiles { it -> it.name.startsWith("${id(name)}-") && it.name !in used }?.forEach(File::delete)
        show(name)
        waits()
    }

    private fun list(name: String) = AtomicFile(File(folder, "${id(name)}.json"))

    private fun read(name: String): JSONObject? = runCatching { JSONObject(list(name).readFully().decodeToString()) }.getOrNull()

    private fun kept(name: String): List<Kept> = runCatching {
        val all = read(name)?.getJSONArray("pictures") ?: return emptyList()
        List(all.length()) { at ->
            all.getJSONObject(at).run {
                val taps = getJSONArray("taps")
                val each = List(taps.length()) { tap ->
                    // fixed: the places in the list that `put` writes
                    taps.getJSONArray(tap).run { Tap(getString(0), getString(1), getDouble(2), getDouble(3), getDouble(4), getDouble(5)) }
                }
                Kept(Place(getDouble("width"), getDouble("height"), getBoolean("dark")), getLong("from"), getString("file"), getString("words"), each)
            }
        }
    }.getOrDefault(emptyList())

    /** None of them is on the home screen any more. */
    @Synchronized
    fun forgets(name: String) {
        if (ids(name).isNotEmpty()) return
        list(name).delete()
        folder.listFiles { it -> it.name.startsWith("${id(name)}-") }?.forEach(File::delete)
        waits()
    }

    /** Puts what is right now on the home screen, and waits for the next scene. */
    @Synchronized
    fun showAll() {
        for (name in placed()) show(name)
        waits()
    }

    private fun show(name: String) {
        val info = provider(name) ?: return
        val all = kept(name).ifEmpty { return }
        for (id in ids(name)) {
            try {
                manager!!.updateAppWidget(id, views(name, all, sizes(id, info)))
            } catch (why: Exception) {
                // The home screen can refuse one, and the others are still good. Its message could hold something of the app.
                Log.w("drip", "the home screen didn't take a widget: ${why.javaClass.name}")
            }
        }
    }

    /** The one for this size, or for the closest that was drawn. */
    private fun now(all: List<Kept>, size: SizeF, dark: Boolean): Kept {
        // fixed: the mode only counts among those with the same size
        val far = { it: Kept -> abs(it.place.width - size.width) + abs(it.place.height - size.height) + if (it.place.dark == dark) 0.0 else 0.1 }
        val least = all.minOf(far)
        val scenes = all.filter { far(it) == least }
        val time = System.currentTimeMillis()
        return scenes.filter { it.from <= time }.maxByOrNull { it.from } ?: scenes.minByOrNull { it.from }!!
    }

    private fun views(name: String, all: List<Kept>, sizes: List<SizeF>): RemoteViews {
        // fixed: Android takes six bytes for each pixel of the display in one go, and refuses what is more.
        val room = metrics.widthPixels.toLong() * metrics.heightPixels * 5
        // fixed: a pixel has four bytes
        fun bytes(sizes: List<SizeF>) = sizes.sumOf { (it.width * metrics.density).toLong() * (it.height * metrics.density).toLong() * 4 }
        val both = Build.VERSION.SDK_INT >= 31 && bytes(sizes) * 2 <= room
        val some = if (bytes(sizes) <= room) sizes else sizes.take(1)
        var smaller = 1
        while (bytes(some) / (smaller.toLong() * smaller) > room) smaller *= 2
        val each = some.map { one(name, all, it, both, smaller) }
        return when {
            each.size == 1 -> each[0]
            Build.VERSION.SDK_INT >= 31 -> RemoteViews(some.zip(each).toMap())
            else -> RemoteViews(each[1], each[0])
        }
    }

    private fun one(name: String, all: List<Kept>, size: SizeF, both: Boolean, smaller: Int): RemoteViews {
        val it = now(all, size, isDark)
        val views = RemoteViews(context.packageName, resource("layout", "drip_widget"))
        val picture = resource("id", "drip_widget_picture")
        if (both && Build.VERSION.SDK_INT >= 31) {
            val (light, dark) = listOf(false, true).map { mode -> Icon.createWithBitmap(bitmap(now(all, size, mode), smaller)) }
            views.setIcon(picture, "setImageIcon", light, dark)
        } else {
            views.setImageViewBitmap(picture, bitmap(it, smaller))
        }
        val root = resource("id", "drip_widget")
        views.setContentDescription(root, it.words)
        views.setOnClickPendingIntent(root, opens(""))
        val taps = resource("id", "drip_widget_taps")
        views.removeAllViews(taps)
        for (tap in it.taps) box(name, tap, it.place)?.let { views.addView(taps, it) }
        return views
    }

    private fun box(name: String, tap: Tap, on: Place): RemoteViews? {
        val parts = tap.mark.split(' ', limit = 2)
        if (parts.size != 2) return null
        fun pixels(units: Double) = (units * metrics.density).roundToInt().coerceAtLeast(0)
        val box = RemoteViews(context.packageName, resource("layout", "drip_widget_tap"))
        val right = on.width - tap.x - tap.width
        val bottom = on.height - tap.y - tap.height
        box.setViewPadding(resource("id", "drip_widget_place"), pixels(tap.x), pixels(tap.y), pixels(right), pixels(bottom))
        val inside = resource("id", "drip_widget_tap")
        box.setContentDescription(inside, tap.words)
        val (does, what) = parts
        box.setOnClickPendingIntent(inside, if (does == "opens") opens(what) else presses(name, what))
        return box
    }

    private fun bitmap(it: Kept, smaller: Int): Bitmap =
        BitmapFactory.decodeFile(File(folder, it.file).path, BitmapFactory.Options().apply { inSampleSize = smaller })
            ?: throw IllegalStateException("the picture is gone")

    // The build of the app gives them their numbers, and this is compiled before that.
    private fun resource(kind: String, name: String) = context.resources.getIdentifier(name, kind, context.packageName)

    /** The app, as from the home screen, or a place in it. The plugin for links takes the address, and without that one the app just opens. */
    private fun opens(link: String): PendingIntent {
        val place = Intent(Intent.ACTION_VIEW, Uri.parse("drip-app:/$link")).setPackage(context.packageName).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val good = link != "" && place.resolveActivity(context.packageManager) != null
        val intent = if (good) place else context.packageManager.getLaunchIntentForPackage(context.packageName) ?: Intent().setPackage(context.packageName)
        return PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
    }

    private fun presses(widget: String, button: String): PendingIntent {
        // Android keeps two of these apart by the address and not by what else is in them.
        val where = Uri.Builder().scheme("press").authority("widget").appendPath(widget).appendPath(button).build()
        return PendingIntent.getBroadcast(context, 0, Intent(context, Pressed::class.java).setData(where), PendingIntent.FLAG_IMMUTABLE)
    }

    /** Sets the alarm for the next scene of any widget. It wakes no phone that sleeps, because nobody sees the home screen then. */
    private fun waits() {
        val now = System.currentTimeMillis()
        val next = placed().flatMap(::kept).map { it.from }.filter { it > now }.minOrNull()
        val alarm = PendingIntent.getBroadcast(
            context, 0, Intent(context, Turns::class.java), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        if (next == null) return alarms.cancel(alarm)
        if (Build.VERSION.SDK_INT < 31 || alarms.canScheduleExactAlarms()) {
            try {
                alarms.setExact(AlarmManager.RTC, next, alarm)
                return
            } catch (_: SecurityException) {
                // Permission was revoked between the check and scheduling; fall back to an inexact window.
            }
        }
        // Android wants ten minutes to choose from. It mostly takes the end of them, so they end when the scene begins, if there is time for that.
        val first = if (next - now > WINDOW) next - WINDOW else next
        alarms.setWindow(AlarmManager.RTC, first, WINDOW, alarm)
    }

    /** The time of a scene has come, or the clock is another one. The app is asked for new ones when the last begins. */
    @Synchronized
    fun turns() {
        showAll()
        val now = System.currentTimeMillis()
        val over = placed().filter { name -> kept(name).map { it.from }.distinct().let { all -> all.size > 1 && all.all { it <= now } } }
        if (over.isEmpty()) return
        // One whose scenes are all short doesn't keep the phone awake.
        val soon = over.minOf { name -> read(name)?.run { (optLong("drawn") + optLong("rest") - now).coerceIn(0, optLong("rest")) } ?: 0 }
        drawSoon(soon)
    }

    /** Android starts the app for it, without a screen. */
    fun drawSoon(wait: Long = 0) {
        if (placed().isEmpty()) return
        if (DrawService.isBusy()) return
        // Another one with this number would take the place of one that comes sooner.
        if (wait > 0 && jobs.getPendingJob(JOB) != null) return
        val job = JobInfo.Builder(JOB, ComponentName(context, DrawService::class.java)).setMinimumLatency(wait).setOverrideDeadline(wait).build()
        runCatching { jobs.schedule(job) }.let {}
    }

    companion object {
        private const val CLASS = "plugin.widgets_android.Widget_"
        const val JOB = 0x44725769
        private const val MOST_SIZES = 4 // fixed: each is a picture, and Android takes only so much of them
        private const val WINDOW = 10 * 60_000L // fixed: Android's own rule

        val later = Executors.newSingleThreadExecutor { run -> Thread(run, "widgets").apply { isDaemon = true } }

        private var one: Shelf? = null

        @Synchronized
        fun of(context: Context) = one ?: Shelf(context.applicationContext).also { one = it }
    }
}
