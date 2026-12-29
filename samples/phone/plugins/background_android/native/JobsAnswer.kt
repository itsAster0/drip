package plugin.background_android

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Home
import drip.plugin.Tries
import drip.plugin.Word
import plugin.background.Jobs

class JobsAnswer(private val app: App) : Jobs {
    private val plans = Plans.of(app.context)

    override fun words(words: List<Word>) {
        if (words.isNotEmpty() && app.context.applicationContext !is Home) app.trouble("no job can run, because the `Application` of the app isn't a `Home`")
        // The first screen waits for this thread. What gets lost here is told again at the next start.
        later.execute { plans.know(words.filter { it.word == "background.job" }) }
    }

    // At once, because Android may end the app right after a job that plans its next moment.
    override fun plan(name: String, at: Long?) = plans.plan(name, at, false)

    override fun plan_exactly(call: Tries<Unit>, name: String, at: Long) {
        if (!plans.canBeExact) return call.fail(Error.Denied)
        plans.plan(name, at, true)
        call.done(Unit)
    }

    override fun open_exact_settings() = app.main {
        if (Build.VERSION.SDK_INT >= 31) {
            val page = Intent(Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM)
            // Some phones only have the page for all apps, and some have none.
            for (one in listOf(Intent(page).setData(Uri.parse("package:${app.context.packageName}")), page)) try {
                app.activity?.startActivity(one)
                break
            } catch (_: ActivityNotFoundException) {
            }
        }
    }
}
