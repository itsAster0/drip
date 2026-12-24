package drip.engine

import android.app.Activity

/**
 * The one engine of an app in this process, for its screen and for its jobs. Two would not share what is `saved`. Keep one of these where both
 * the activity and whatever wakes the app for a job find it, such as in the `Application`. [make] gives an engine that hasn't started, and
 * [start] starts it.
 */
class AppEngine(private val make: () -> Engine, private val start: (Engine, Phone) -> Unit) {
    private var newest: Engine? = null

    /** For a new activity: the engine that works for a job goes on with it, or else another one begins. After this comes `Renderer.open`. */
    @Synchronized
    fun open(activity: Activity, phone: Phone): Engine {
        newest?.let { old ->
            val app = old.plugins?.app
            val before = app?.activity
            // The script may ask a plugin for something at once.
            app?.activity = activity
            if (old.show(phone)) return old
            app?.activity = before
        }
        return make().also {
            newest = it
            it.plugins?.app?.activity = activity
            start(it, phone)
        }
    }

    /** As [Engine.job], in the engine that is there, or in one without a screen. [trouble] is for the developer, as [Phone.trouble]. */
    @Synchronized
    fun job(name: String, most: Long = Engine.LONGEST, trouble: (String) -> Unit = {}, done: (why: String?) -> Unit) {
        if (newest?.job(name, most, done) == true) return
        // It waits until the one before has written everything.
        make().let {
            newest = it
            it.job(name, most, done)
            start(it, Unseen(trouble))
        }
    }
}
