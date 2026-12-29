package plugin.place_android

import android.annotation.SuppressLint
import android.content.Context
import android.location.Geocoder
import android.location.Location as Found
import android.location.LocationListener
import android.location.LocationManager
import android.os.Bundle
import android.os.Looper
import android.os.SystemClock
import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Tries
import java.util.Locale
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import plugin.place.Location
import plugin.place.Place
import kotlin.math.pow

/** The engine has asked the user before it calls this. */
class LocationAnswer(private val app: App) : Location {
    @SuppressLint("MissingPermission")
    override fun here(call: Tries<Place>, old: Long, wait: Long, digits: Long) = call.work {
        val manager = app.context.getSystemService(Context.LOCATION_SERVICE) as LocationManager
        // GPS alone would need the exact place, and it takes long inside a house.
        val sources = listOf("fused", LocationManager.NETWORK_PROVIDER).filter { it in manager.allProviders && manager.isProviderEnabled(it) }
        if (sources.isEmpty()) return@work call.fail(Error.Failed("Location is turned off on this phone"))
        try {
            val known = sources.mapNotNull { manager.getLastKnownLocation(it) }.maxByOrNull { it.elapsedRealtimeNanos }
            val age = known?.let { TimeUnit.NANOSECONDS.toMillis(SystemClock.elapsedRealtimeNanos() - it.elapsedRealtimeNanos) }
            val found = if (age != null && age < old) known else ask(manager, sources, wait) ?: known
            if (found == null) call.fail(Error.TimedOut) else call.done(Place(name(found), short(found.latitude, digits), short(found.longitude, digits)))
        } catch (_: SecurityException) {
            call.fail(Error.Denied)
        }
    }

    /** The first one that knows it, within [wait] milliseconds. */
    @SuppressLint("MissingPermission")
    private fun ask(manager: LocationManager, sources: List<String>, wait: Long): Found? {
        val first = CompletableFuture<Found>()
        val listener = object : LocationListener {
            override fun onLocationChanged(location: Found) {
                first.complete(location)
            }

            // Older versions of Android call these, and there they have no body of their own.
            @Deprecated("Android 10 stopped calling it")
            override fun onStatusChanged(provider: String?, status: Int, extras: Bundle?) = Unit
            override fun onProviderEnabled(provider: String) = Unit
            override fun onProviderDisabled(provider: String) = Unit
        }
        try {
            for (source in sources) manager.requestLocationUpdates(source, 0, 0f, listener, Looper.getMainLooper())
            return runCatching { first.get(wait, TimeUnit.MILLISECONDS) }.getOrNull()
        } finally {
            manager.removeUpdates(listener)
        }
    }

    /** The town. Android asks a service of the phone for it, and some phones have none. */
    private fun name(at: Found): String {
        if (!Geocoder.isPresent()) return ""
        @Suppress("DEPRECATION") // What replaces it needs Android 13.
        val all = runCatching { Geocoder(app.context, Locale.getDefault()).getFromLocation(at.latitude, at.longitude, 1) }.getOrNull()
        val one = all?.firstOrNull() ?: return ""
        return one.locality ?: one.subAdminArea ?: one.adminArea ?: ""
    }

    /** A server needs no exact place to know the weather. */
    private fun short(degrees: Double, digits: Long) = 10.0.pow(digits.toInt()).let { Math.round(degrees * it) / it } // fixed: ten digits
}
