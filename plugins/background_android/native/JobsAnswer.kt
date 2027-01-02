package plugin.background_android

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import drip.plugin.App
import drip.plugin.Call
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

    override fun ignoring_battery(call: Call<Boolean>) {
        val power = app.context.getSystemService(PowerManager::class.java)
        val ignored = runCatching { power?.isIgnoringBatteryOptimizations(app.context.packageName) == true }.getOrDefault(false)
        call.done(ignored)
    }

    override fun open_battery_settings() = app.main {
        val activity = app.activity ?: return@main
        for (one in batterySettingsIntents(app.context.packageName)) try {
            activity.startActivity(one)
            break
        } catch (_: ActivityNotFoundException) {
        } catch (_: SecurityException) {
        }
    }

    internal companion object {
        /** Opens the battery optimization settings list without requiring `REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`, falling back to app details. */
        fun batterySettingsIntents(packageName: String): List<Intent> = listOf(
            Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS),
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)),
        )
    }
}
