package plugin.links_android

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
import plugin.links.LinksEvents

/**
 * Takes a link, opens the app as from the home screen, and gives the link to it there. The app's own activity never sees it. So nothing opens
 * it again when Android makes that activity anew or the user comes back from the list of apps.
 */
open class OwnLinks : Activity() {
    private val main = Handler(Looper.getMainLooper())
    private var leaving = false

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        if (state == null) take(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        take(intent)
    }

    override fun onResume() {
        super.onResume()
        if (!leaving) {
            leaving = true
            // Let any intents already queued for this activity run first, then uncover or open the app.
            main.post(::leave)
        }
    }

    private fun leave() {
        if (isFinishing || isDestroyed) return
        val opens = packageManager.getLaunchIntentForPackage(packageName)
        if (opens != null && !Waits.inTask(taskId) && !hasAppBelow()) startActivity(opens)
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

    private fun take(intent: Intent) {
        // A notice button's activity tells the receiver that Android starts for buttons, such as that its notice was pressed.
        // Any app can open a [WebLinks], so what such an intent asks for doesn't count: it could press the buttons of this app's notices.
        if (javaClass == OwnLinks::class.java) intent.getStringExtra("wake")?.let { action ->
            sendBroadcast(Intent(action).setClassName(packageName, "plugin.os.Waking").putExtras(intent))
        }
        val link = intent.dataString.orEmpty().removePrefix("drip-app:/")
        val home = application as? Home
        if (home == null) Log.w("drip", "no link can work, because the `Application` of the app isn't a `Home`")
        // Anybody can send one. A longer one was never written by an app.
        else if (link.length in 1..LONGEST) Waits.add(link, home, application)
    }

    private companion object {
        // fixed: a link comes before any script runs that could say it
        const val LONGEST = 4000
    }
}

/** For links of the web. The app names it in its own manifest, with the address, and nothing else uses it. */
class WebLinks : OwnLinks()

/**
 * Waits until the app is on the screen, in the order links came. An engine that began before that would have no screen, and one with a
 * release that nobody has seen yet ends when the first screen comes.
 */
private object Waits : Application.ActivityLifecycleCallbacks {
    private val main = Handler(Looper.getMainLooper())
    private val pending = ArrayDeque<Pair<Home, String>>()
    private val liveTasks = HashMap<Int, Int>()
    private var watching: Application? = null
    private var shown: Activity? = null

    fun inTask(taskId: Int) = (liveTasks[taskId] ?: 0) > 0

    fun add(link: String, home: Home, app: Application) {
        if (watching !== app) {
            watching?.unregisterActivityLifecycleCallbacks(this)
            watching = app
            shown = null
            liveTasks.clear()
            app.registerActivityLifecycleCallbacks(this)
        }
        pending.addLast(home to link)
        if (shown != null) main.post(::give)
    }

    override fun onActivityCreated(activity: Activity, state: Bundle?) {
        // The activity gets its engine later in the same call.
        if (activity !is OwnLinks) {
            liveTasks[activity.taskId] = (liveTasks[activity.taskId] ?: 0) + 1
            main.post(::give)
        }
    }

    override fun onActivityResumed(activity: Activity) {
        if (activity !is OwnLinks) {
            shown = activity
            if (!inTask(activity.taskId)) liveTasks[activity.taskId] = 1
            give()
        }
    }

    override fun onActivityPaused(activity: Activity) {
        if (shown === activity) shown = null
    }

    override fun onActivityDestroyed(activity: Activity) {
        if (shown === activity) shown = null
        if (activity !is OwnLinks) {
            val left = (liveTasks[activity.taskId] ?: 0) - 1
            if (left > 0) liveTasks[activity.taskId] = left else liveTasks.remove(activity.taskId)
        }
    }

    private fun give() {
        while (pending.isNotEmpty()) {
            val (home, now) = pending.removeFirst()
            LinksEvents.opened(home.wakes, now) {}
        }
    }

    override fun onActivityStarted(activity: Activity) = Unit
    override fun onActivityStopped(activity: Activity) = Unit
    override fun onActivitySaveInstanceState(activity: Activity, state: Bundle) = Unit
}
