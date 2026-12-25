package plugin.links_android

import android.app.Activity
import android.app.Application
import android.content.Intent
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
    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val link = intent.dataString.orEmpty().removePrefix("drip-app:/")
        val opens = packageManager.getLaunchIntentForPackage(packageName)
        if (opens != null) {
            val home = application as? Home
            if (home == null) Log.w("drip", "no link can work, because the `Application` of the app isn't a `Home`")
            // Anybody can send one. A longer one was never written by an app.
            else if (state == null && link.length in 1..LONGEST) Waits(link, home, application)
            startActivity(opens)
        }
        finish()
    }

    private companion object {
        const val LONGEST = 4000
    }
}

/** For links of the web. The app names it in its own manifest, with the address, and nothing else uses it. */
class WebLinks : OwnLinks()

/**
 * Waits until the app is on the screen. An engine that began before that would have no screen, and one with a release that nobody has seen
 * yet ends when the first screen comes.
 */
private class Waits(link: String, private val home: Home, private val app: Application) : Application.ActivityLifecycleCallbacks {
    private var link: String? = link

    init {
        app.registerActivityLifecycleCallbacks(this)
    }

    override fun onActivityCreated(activity: Activity, state: Bundle?) {
        // The activity gets its engine later in the same call.
        if (activity !is OwnLinks) Handler(Looper.getMainLooper()).post(::give)
    }

    override fun onActivityResumed(activity: Activity) {
        if (activity !is OwnLinks) give()
    }

    private fun give() {
        val now = link ?: return
        link = null
        app.unregisterActivityLifecycleCallbacks(this)
        LinksEvents.opened(home.wakes, now) {}
    }

    override fun onActivityStarted(activity: Activity) = Unit
    override fun onActivityPaused(activity: Activity) = Unit
    override fun onActivityStopped(activity: Activity) = Unit
    override fun onActivitySaveInstanceState(activity: Activity, state: Bundle) = Unit
    override fun onActivityDestroyed(activity: Activity) = Unit
}
