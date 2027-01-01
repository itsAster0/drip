package drip.demo

import android.app.Application
import drip.plugin.Home

/** Only in the app with the tests. Android wakes the app that was opened last, because the jobs that are planned are of that one. */
class DemoApp : Application(), Home {
    private val kept by lazy { getSharedPreferences("demo", 0) }

    override val wakes get() = DemoActivity.engine(this, kept.getString("app", "demo")!!)

    /** The app of the last screen, for a share that opens the app from outside. */
    fun current() = kept.getString("app", "demo")!!

    /** On the disk at once: a test may stop the app right after it. */
    fun opens(app: String) = kept.edit().putString("app", app).commit()
}
