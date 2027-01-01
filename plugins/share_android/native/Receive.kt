package plugin.share_android

import android.app.Activity
import android.app.ActivityManager
import android.app.Application
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.Log
import drip.plugin.Home
import kotlin.concurrent.thread
import plugin.share.Received
import plugin.share.ShareEvents

/**
 * Takes what another app shared, copies its files into the app's cache away from the main thread, and gives it to the script once
 * the app is on the screen. The app may have been closed. Android makes this activity only when `settings share { types: .. }` is set.
 */
class Receive : Activity() {
    private val main = Handler(Looper.getMainLooper())

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        // Turning the phone makes a new activity with the same state; the share was already taken.
        if (state == null) take(intent) else finish()
    }

    private fun take(intent: Intent) {
        val app = application
        if (app !is Home) {
            Log.w("drip", "no share can come, because the `Application` of the app isn't a `Home`")
            finish()
            return
        }
        Inbox.watch(app)
        val types = setting("drip.share.types").orEmpty()
        val bytes = setting("drip.share.bytes")?.toLongOrNull() ?: DEFAULT_BYTES
        val cache = setting("drip.share.cache")?.toLongOrNull() ?: DEFAULT_CACHE
        val reserve = setting("drip.share.reserve")?.toLongOrNull() ?: DEFAULT_RESERVE
        val context = applicationContext
        val copy = Intent(intent)
        thread(name = "share") {
            val received = Receiving(context, parseTypes(types), bytes, cache, reserve).receive(copy)
            main.post {
                Inbox.add(app, app, received)
                leave()
            }
        }
    }

    @Suppress("DEPRECATION")
    private fun setting(name: String): String? = runCatching {
        packageManager.getActivityInfo(componentName, android.content.pm.PackageManager.GET_META_DATA).metaData?.get(name)?.toString()
    }.getOrNull()

    private fun leave() {
        if (isFinishing || isDestroyed) return
        val opens = packageManager.getLaunchIntentForPackage(packageName)
        if (opens != null && !hasAppBelow()) startActivity(opens)
        finish()
    }

    private fun hasAppBelow(): Boolean {
        val manager = getSystemService(ActivityManager::class.java) ?: return false
        return manager.appTasks.any { task ->
            // From platform 37 on there can be none.
            val info = task.taskInfo ?: return@any false
            val id = if (Build.VERSION.SDK_INT >= 29) info.taskId else @Suppress("DEPRECATION") info.id
            val base = info.baseActivity
            id == taskId && base != null && base.packageName == packageName && base.className != javaClass.name && info.numActivities >= 2
        }
    }

    private companion object {
        // fixed: the default of `share.bytes` when no metadata came
        const val DEFAULT_BYTES = 20L * 1024 * 1024
    }
}

/** Waits until the app is on the screen, in the order shares came. An engine that began before that would have no screen. */
internal object Inbox : Application.ActivityLifecycleCallbacks {
    private val main = Handler(Looper.getMainLooper())
    private val pending = ArrayDeque<Pair<Home, Received>>()
    private var watching: Application? = null
    private var shown: Activity? = null

    fun watch(app: Application) {
        if (watching === app) return
        watching?.unregisterActivityLifecycleCallbacks(this)
        watching = app
        shown = null
        app.registerActivityLifecycleCallbacks(this)
    }

    fun add(app: Application, home: Home, received: Received) {
        watch(app)
        pending.addLast(home to received)
        if (shown != null) main.post(::give)
    }

    override fun onActivityResumed(activity: Activity) {
        if (activity is Receive) return
        shown = activity
        give()
    }

    override fun onActivityPaused(activity: Activity) {
        if (shown === activity) shown = null
    }

    private fun give() {
        while (pending.isNotEmpty() && shown != null) {
            val (home, received) = pending.removeFirst()
            ShareEvents.received(home.wakes, received) {}
        }
    }

    override fun onActivityCreated(activity: Activity, state: Bundle?) = Unit
    override fun onActivityStarted(activity: Activity) = Unit
    override fun onActivityStopped(activity: Activity) = Unit
    override fun onActivitySaveInstanceState(activity: Activity, state: Bundle) = Unit
    override fun onActivityDestroyed(activity: Activity) {
        if (shown === activity) shown = null
    }
}
