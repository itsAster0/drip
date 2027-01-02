package plugin.place_android

import android.annotation.SuppressLint
import android.content.Context
import android.location.Address
import android.location.Geocoder
import android.location.Location as Found
import android.location.LocationListener
import android.location.LocationManager
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.os.Looper
import android.os.SystemClock
import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Tries
import java.util.Locale
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import plugin.place.Location
import plugin.place.Place
import kotlin.math.pow

/** The engine has asked the user before it calls this. */
class LocationAnswer(private val app: App) : Location {
    @SuppressLint("MissingPermission")
    override fun here(call: Tries<Place>, old: Long, wait: Long, digits: Long) {
        val cancelled = AtomicBoolean()
        call.onCancel { cancelled.set(true) }
        call.work {
            if (cancelled.get()) return@work
            val manager = app.context.getSystemService(Context.LOCATION_SERVICE) as? LocationManager
                ?: return@work call.fail(Error.Failed("Location is turned off on this phone"))
            val all = runCatching { manager.allProviders }.getOrDefault(emptyList())
            fun enabled(provider: String) = provider in all && runCatching { manager.isProviderEnabled(provider) }.getOrDefault(false)
            // Prefer fused and network providers; include GPS as fallback for devices without network location.
            val sources = listOf("fused", LocationManager.NETWORK_PROVIDER, LocationManager.GPS_PROVIDER).filter(::enabled)
            if (sources.isEmpty()) return@work call.fail(Error.Failed("Location is turned off on this phone"))
            val deadline = SystemClock.elapsedRealtime() + wait
            try {
                val cacheSources = (sources + LocationManager.PASSIVE_PROVIDER).distinct().filter { it in all }
                var anyAllowed = false
                var sawDenied = false
                val lastList = ArrayList<Found>()
                for (provider in cacheSources) {
                    try {
                        val loc = manager.getLastKnownLocation(provider)
                        anyAllowed = true
                        if (loc != null) lastList += loc
                    } catch (_: SecurityException) {
                        sawDenied = true
                    } catch (_: IllegalArgumentException) {
                    }
                }
                if (!anyAllowed && sawDenied) return@work call.fail(Error.Denied)
                val nowNanos = SystemClock.elapsedRealtimeNanos()
                val known = lastList.filter { it.elapsedRealtimeNanos in 1L..nowNanos }.maxByOrNull { it.elapsedRealtimeNanos }
                val age = known?.let { TimeUnit.NANOSECONDS.toMillis(nowNanos - it.elapsedRealtimeNanos) }
                val found = if (age != null && age in 0 until old) {
                    known
                } else {
                    ask(manager, sources, wait, cancelled, call) ?: known
                }
                if (cancelled.get()) return@work
                if (found == null) {
                    call.fail(Error.TimedOut)
                } else {
                    val town = name(found, deadline, cancelled, call)
                    if (!cancelled.get()) call.done(Place(town, short(found.latitude, digits), short(found.longitude, digits)))
                }
            } catch (_: SecurityException) {
                call.fail(Error.Denied)
            }
        }
    }

    /** The first one that knows it, within [wait] milliseconds, stopping immediately if cancelled. */
    @SuppressLint("MissingPermission")
    private fun ask(manager: LocationManager, sources: List<String>, wait: Long, cancelled: AtomicBoolean, call: Tries<Place>): Found? {
        if (cancelled.get()) return null
        val first = CompletableFuture<Found>()
        // Android 11's getCurrentLocation(CancellationSignal) only stops client delivery and leaves the system listener until its 30s timeout; use requestLocationUpdates/removeUpdates before API 31.
        if (Build.VERSION.SDK_INT >= 31) {
            val signals = ArrayList<CancellationSignal>(sources.size)
            val cancelAll = {
                val active = synchronized(signals) { signals.toList() }
                for (signal in active) signal.cancel()
            }
            call.onCancel {
                cancelAll()
                first.cancel(false)
            }
            if (cancelled.get()) return null
            var started = 0
            var sawDenied = false
            try {
                val executor = app.context.mainExecutor
                for (source in sources) {
                    // Each getCurrentLocation registers its own cancel listener; sharing one CancellationSignal would overwrite earlier ones.
                    val signal = CancellationSignal()
                    synchronized(signals) { signals += signal }
                    if (cancelled.get()) {
                        signal.cancel()
                        return null
                    }
                    try {
                        manager.getCurrentLocation(source, signal, executor) { loc -> if (loc != null) first.complete(loc) }
                        started++
                    } catch (_: SecurityException) {
                        sawDenied = true
                    } catch (_: IllegalArgumentException) {
                    }
                }
                if (started == 0) {
                    if (sawDenied) throw SecurityException()
                    return null
                }
                return runCatching { first.get(wait, TimeUnit.MILLISECONDS) }.getOrNull()
            } finally {
                cancelAll()
            }
        }
        val listener = object : LocationListener {
            override fun onLocationChanged(location: Found) {
                first.complete(location)
            }

            // Older versions of Android call these, and there they have no body of their own.
            @Deprecated("Android 10 stopped calling it")
            @Suppress("OVERRIDE_DEPRECATION")
            override fun onStatusChanged(provider: String?, status: Int, extras: Bundle?) = Unit
            override fun onProviderEnabled(provider: String) = Unit
            override fun onProviderDisabled(provider: String) = Unit
        }
        call.onCancel { first.cancel(false) }
        if (cancelled.get()) return null
        var started = 0
        var sawDenied = false
        try {
            for (source in sources) {
                try {
                    manager.requestLocationUpdates(source, 0, 0f, listener, Looper.getMainLooper())
                    started++
                } catch (_: SecurityException) {
                    sawDenied = true
                } catch (_: IllegalArgumentException) {
                }
            }
            if (started == 0) {
                if (sawDenied) throw SecurityException()
                return null
            }
            return runCatching { first.get(wait, TimeUnit.MILLISECONDS) }.getOrNull()
        } finally {
            runCatching { manager.removeUpdates(listener) }.let {}
        }
    }

    /** The town. Android asks a service of the phone for it, and some phones have none. */
    private fun name(at: Found, deadline: Long, cancelled: AtomicBoolean, call: Tries<Place>): String {
        if (cancelled.get() || !Geocoder.isPresent()) return ""
        val left = (deadline - SystemClock.elapsedRealtime()).coerceAtLeast(1L)
        if (Build.VERSION.SDK_INT >= 33) {
            val got = CompletableFuture<String>()
            call.onCancel { got.cancel(false) }
            if (cancelled.get()) return ""
            return runCatching {
                Geocoder(app.context, Locale.getDefault()).getFromLocation(
                    at.latitude,
                    at.longitude,
                    1,
                    object : Geocoder.GeocodeListener {
                        override fun onGeocode(addresses: MutableList<Address>) {
                            val one = addresses.firstOrNull()
                            got.complete(one?.locality ?: one?.subAdminArea ?: one?.adminArea ?: "")
                        }

                        override fun onError(errorMessage: String?) {
                            got.complete("")
                        }
                    },
                )
                got.get(left, TimeUnit.MILLISECONDS)
            }.getOrDefault("")
        }
        // Before Android 13, getFromLocation blocks without a timeout; bound it by `deadline` as API 33+ does.
        val got = CompletableFuture.supplyAsync {
            @Suppress("DEPRECATION") // What replaces it needs Android 13.
            val one = runCatching { Geocoder(app.context, Locale.getDefault()).getFromLocation(at.latitude, at.longitude, 1) }.getOrNull()?.firstOrNull()
            one?.locality ?: one?.subAdminArea ?: one?.adminArea ?: ""
        }
        call.onCancel { got.cancel(true) }
        if (cancelled.get()) return ""
        return runCatching { got.get(left, TimeUnit.MILLISECONDS) }.getOrDefault("")
    }

    /** A server needs no exact place to know the weather. */
    private fun short(degrees: Double, digits: Long) = 10.0.pow(digits.toInt()).let { Math.round(degrees * it) / it } // fixed: ten digits
}
