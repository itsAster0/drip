package drip.engine

import android.Manifest.permission.ACCESS_BACKGROUND_LOCATION
import android.Manifest.permission.ACCESS_COARSE_LOCATION
import android.Manifest.permission.ACCESS_FINE_LOCATION
import android.app.Activity
import android.app.Application
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import android.provider.Settings
import drip.plugin.App
import java.io.File

/**
 * Does the language's effect `Permission`, unless a plugin of the app does. The app's activity needs no code for it: Android's question
 * lies above it, so the answer is there when the activity goes on.
 */
internal class Permissions(private val app: App, private val answer: (call: Long, result: List<Any?>) -> Unit) : Application.ActivityLifecycleCallbacks {
    private val packages = app.context.packageManager
    private val name = app.context.packageName

    /** Holds a file for each permission that the user refused. Not in a backup, because another phone knows nothing of that. */
    private val refused = File(app.context.noBackupFilesDir, "refused")

    init {
        (app.context.applicationContext as Application).registerActivityLifecycleCallbacks(this)
    }

    /** The permissions of a call have spaces between them. Gives `false` for any other effect. */
    fun asked(call: Long, effect: String, inputs: List<Any?>): Boolean {
        fun names() = (inputs[0] as String).split(' ').filter { it != "" }
        when (effect) {
            // In the order of the `enum`: allowed, not yet and blocked.
            "Permission.state" -> answer(call, listOf(names().let { if (missing(it).isEmpty()) 0L else if (missing(it).any(::isBlocked)) 2L else 1L }))
            "Permission.ask" -> names().let { names -> begin(Trip({ next(names) }) { answer(call, listOf(missing(names).isEmpty())) }) }
            "Permission.open_settings" -> {
                var gone = false
                begin(Trip({ if (gone) null else ::settings.also { gone = true } }) { answer(call, listOf()) })
            }
            else -> return false
        }
        return true
    }

    // Android's answers. Any thread may ask for them.

    private fun missing(names: List<String>): List<String> {
        val missing = names.filterNot(::isAllowed)
        // The user picks how exact the place is, and roughly is a yes too.
        return if (ACCESS_COARSE_LOCATION in names && ACCESS_COARSE_LOCATION !in missing) missing - ACCESS_FINE_LOCATION else missing
    }

    private fun isAllowed(permission: String): Boolean {
        if (app.context.checkSelfPermission(permission) != PackageManager.PERMISSION_GRANTED) return !exists(permission)
        // A script can write any text for a permission, such as `../releases`. Only one that Android knows becomes the name of a file.
        File(refused, permission).delete()
        return true
    }

    /** Older versions of Android lack some, and the manifest can name one for these alone. Then what it's for works without it. */
    private fun exists(permission: String): Boolean {
        val named = packages.getPackageInfo(name, PackageManager.GET_PERMISSIONS).requestedPermissions ?: return false
        return permission in named && try {
            packages.getPermissionInfo(permission, 0)
            true
        } catch (_: PackageManager.NameNotFoundException) {
            false
        }
    }

    /** Android tells only that a reason would help now, which is so after the first no. After the last one, it's as before the first. */
    private fun isBlocked(permission: String) = File(refused, permission).exists() && !wantsReason(permission)

    private fun wantsReason(permission: String) = app.activity?.shouldShowRequestPermissionRationale(permission) == true

    // Leaving the app and coming back. All of it is on the main thread.

    /** Opens something above the app until [next] has nothing more to open, and then [done] runs. */
    private class Trip(val next: () -> ((Activity) -> Unit)?, val done: () -> Unit)

    private val trips = ArrayDeque<Trip>()

    /** Whether the activity is the one that the user touches, once it has said so. */
    private var inFront: Boolean? = null

    /** Whether the first of [trips] has opened something. */
    private var away = false

    private fun begin(trip: Trip) = app.main {
        trips += trip
        goOn()
    }

    private fun goOn() {
        while (!away) {
            val trip = trips.firstOrNull() ?: return
            val activity = app.activity
            // Nobody can say yes in an engine that works without a screen. Otherwise, the activity will be there soon.
            if (activity != null && !(inFront ?: activity.hasWindowFocus())) return
            val open = if (activity == null) null else trip.next()
            if (open == null) {
                trips.removeFirst()
                trip.done()
            } else {
                away = true
                open(activity!!)
            }
        }
    }

    /** Asks for each only once. Android wants the place in the background on its own, after the yes to the rest. */
    private fun next(names: List<String>): ((Activity) -> Unit)? {
        val missing = missing(names)
        val now = missing.filter { it != ACCESS_BACKGROUND_LOCATION }.ifEmpty { missing }.filter { it !in requested }
        if (now.isEmpty() || missing.any { it in requested }) {
            for (permission in missing) if (wantsReason(permission)) File(refused.apply { mkdirs() }, permission).createNewFile()
            requested.clear()
            return null
        }
        requested += now
        return { it.requestPermissions(now.toTypedArray(), 0) }
    }

    /** What the first of [trips] has asked for. */
    private val requested = HashSet<String>()

    private fun settings(activity: Activity) = try {
        activity.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", name, null)))
    } catch (_: ActivityNotFoundException) {
        away = false
    }

    override fun onActivityPaused(activity: Activity) {
        if (activity === app.activity) inFront = false
    }

    override fun onActivityResumed(activity: Activity) {
        if (activity !== app.activity) return
        inFront = true
        // One that Android makes anew below the question goes on and stops again at once.
        app.main {
            if (inFront == true) {
                away = false
                goOn()
            }
        }
    }

    override fun onActivityDestroyed(activity: Activity) = app.main {
        if (app.activity == null) {
            away = false
            goOn()
        }
    }

    override fun onActivityCreated(activity: Activity, state: Bundle?) = Unit
    override fun onActivityStarted(activity: Activity) = Unit
    override fun onActivityStopped(activity: Activity) = Unit
    override fun onActivitySaveInstanceState(activity: Activity, state: Bundle) = Unit

    /** The engine is over. */
    fun ended() = app.main {
        (app.context.applicationContext as Application).unregisterActivityLifecycleCallbacks(this)
        trips.clear()
    }
}
