package drip.engine

import android.app.Activity
import drip.plugin.Wakes

/**
 * The one engine of an app in this process, for its screen and for its jobs. Two would not share what is `saved`. Keep one of these where both
 * the activity and whatever wakes the app for a job find it, such as in the `Application`. [make] gives an engine that hasn't started, and
 * [start] starts it. [trouble] is for the developer, as [Phone.trouble], and hears what goes wrong while no app is open.
 */
class AppEngine(private val make: () -> Engine, private val trouble: (String) -> Unit = {}, private val start: (Engine, Phone) -> Unit) :
    Wakes {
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
        return begin().also {
            it.plugins?.app?.activity = activity
            start(it, phone)
        }
    }

    /** For [Phone.restart]: always another engine, because only that one tries the new release. */
    @Synchronized
    fun restart(activity: Activity, phone: Phone): Engine {
        val before = newest
        return begin().also {
            it.plugins?.app?.activity = activity
            start(it, phone)
            // A job may have begun one since. The user waits for the first screen, so it has to end, and Android asks for that job again.
            before?.close()
        }
    }

    /** The user has left the app for good. A job goes on, as [Engine.leave] says. For the `onDestroy` of the activity that has the engine. */
    @Synchronized
    fun leave(engine: Engine, phone: Phone) {
        // Another one waits until this one is over, so no job may hold it up.
        if (engine === newest) engine.leave(phone) else engine.close()
    }

    /** As [Engine.job], in the engine that is there, or in one without a screen. */
    @Synchronized
    override fun job(name: String, most: Long, done: (why: String?) -> Unit) = wake { it.job(name, most, done) }

    /** As [Engine.wakes]. */
    @Synchronized
    override fun happened(event: String, inputs: List<Any?>, most: Long, done: (why: String?) -> Unit) = wake { it.wakes(event, inputs, most, done) }

    private fun wake(work: (Engine) -> Boolean) {
        if (newest?.let(work) == true) return
        // It waits until the one before has written everything.
        begin().let {
            work(it).let {}
            start(it, it.nobody)
        }
    }

    /** An engine that ended before it could begin with this. */
    @Synchronized
    private fun moves(work: (Engine) -> Boolean): Boolean {
        wake(work)
        return true
    }

    private fun begin() = make().also {
        it.trouble = trouble
        it.elsewhere = ::moves
        newest = it
    }
}
