package plugin.sensors_android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import drip.plugin.App
import drip.plugin.Call
import plugin.sensors.Kind
import plugin.sensors.Sensors
import plugin.sensors.SensorsEvents

internal interface SensorSource {
    fun hasSensor(type: Int): Boolean
    fun maxRange(type: Int): Float
    fun isInteractive(): Boolean
    fun nowMs(): Long
    fun postDelayed(delayMs: Long, action: Runnable)
    fun removeCallbacks(action: Runnable)
    fun register(type: Int, samplingUs: Int, onValue: (FloatArray, Long) -> Unit): (() -> Unit)?
    fun registerScreen(onChange: (Boolean) -> Unit): () -> Unit
}

private class AndroidSensorSource(private val context: Context) : SensorSource {
    private val manager = context.getSystemService(SensorManager::class.java)
    private val power = context.getSystemService(PowerManager::class.java)
    private val handler = Handler(Looper.getMainLooper())

    override fun hasSensor(type: Int) = manager?.getDefaultSensor(type) != null

    override fun maxRange(type: Int) = manager?.getDefaultSensor(type)?.maximumRange ?: 0f

    override fun isInteractive() = power?.isInteractive ?: true

    override fun nowMs() = SystemClock.uptimeMillis()

    override fun postDelayed(delayMs: Long, action: Runnable) {
        handler.postDelayed(action, delayMs.coerceAtLeast(0L))
    }

    override fun removeCallbacks(action: Runnable) {
        handler.removeCallbacks(action)
    }

    override fun register(type: Int, samplingUs: Int, onValue: (FloatArray, Long) -> Unit): (() -> Unit)? {
        val sensor = manager?.getDefaultSensor(type) ?: return null
        var active = true
        val listener = object : SensorEventListener {
            override fun onSensorChanged(event: SensorEvent) {
                if (active) onValue(event.values, event.timestamp)
            }
            override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) = Unit
        }
        val ok = manager.registerListener(listener, sensor, samplingUs, handler)
        if (!ok) return null
        return {
            if (active) {
                active = false
                manager.unregisterListener(listener)
            }
        }
    }

    override fun registerScreen(onChange: (Boolean) -> Unit): () -> Unit {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                when (intent.action) {
                    Intent.ACTION_SCREEN_OFF -> onChange(false)
                    Intent.ACTION_SCREEN_ON -> onChange(isInteractive())
                }
            }
        }
        context.registerReceiver(receiver, IntentFilter(Intent.ACTION_SCREEN_OFF).apply {
            addAction(Intent.ACTION_SCREEN_ON)
        })
        return { runCatching { context.unregisterReceiver(receiver) } }
    }
}

internal class ThrottleSlot<T>(
    private val minGapMs: Long,
    private val source: SensorSource,
    private val emit: (T) -> Unit,
) {
    private var lastSent: T? = null
    private var lastSentAtMs = Long.MIN_VALUE
    private var hasPending = false
    private var pending: T? = null
    private var scheduled = false

    private val flush = Runnable {
        scheduled = false
        if (!hasPending) return@Runnable
        @Suppress("UNCHECKED_CAST")
        val value = pending as T
        pending = null
        hasPending = false
        if (lastSent != null && value == lastSent) return@Runnable
        lastSent = value
        lastSentAtMs = source.nowMs()
        emit(value)
    }

    fun offer(value: T) {
        val now = source.nowMs()
        if (scheduled) {
            pending = value
            hasPending = true
            return
        }
        if (lastSent != null && value == lastSent) return
        val elapsed = if (lastSentAtMs == Long.MIN_VALUE) minGapMs else now - lastSentAtMs
        if (elapsed >= minGapMs) {
            lastSent = value
            lastSentAtMs = now
            emit(value)
        } else {
            pending = value
            hasPending = true
            scheduled = true
            source.postDelayed(minGapMs - elapsed, flush)
        }
    }

    fun reset() {
        source.removeCallbacks(flush)
        scheduled = false
        hasPending = false
        pending = null
        lastSent = null
        lastSentAtMs = Long.MIN_VALUE
    }
}

class SensorsAnswer internal constructor(
    private val app: App,
    private val source: SensorSource,
) : Sensors {
    constructor(app: App) : this(app, AndroidSensorSource(app.context.applicationContext))

    private val events = SensorsEvents(app)
    private val wanted = HashSet<String>()
    private val activeSensors = HashMap<Int, () -> Unit>()
    private var stopScreen: (() -> Unit)? = null
    private var screenOn = true

    private val lightSlot = ThrottleSlot<Double>(1000L, source) { events.light(it) }
    private val nearSlot = ThrottleSlot<Boolean>(100L, source) { events.near(it) }
    private val pressureSlot = ThrottleSlot<Double>(1000L, source) { events.pressure(it) }

    override fun has(call: Call<Boolean>, kind: Kind) {
        call.done(hasKind(kind))
    }

    private fun hasKind(kind: Kind): Boolean = when (kind) {
        Kind.Light -> source.hasSensor(Sensor.TYPE_LIGHT)
        Kind.Near -> source.hasSensor(Sensor.TYPE_PROXIMITY)
        Kind.Pressure -> source.hasSensor(Sensor.TYPE_PRESSURE)
    }

    override fun listening(event: String, yes: Boolean) {
        app.main { setListening(event, yes) }
    }

    internal fun setListening(event: String, yes: Boolean) {
        val changed = if (yes) wanted.add(event) else wanted.remove(event)
        if (!changed) return
        if (!yes) resetSlot(event)
        if (yes) screenOn = source.isInteractive()
        reconcile()
    }

    private fun onScreenChanged(interactive: Boolean) {
        if (screenOn == interactive) return
        screenOn = interactive
        if (!screenOn) resetAllSlots()
        reconcile()
    }

    private fun resetSlot(event: String) {
        when (event) {
            "Sensors.light" -> lightSlot.reset()
            "Sensors.near" -> nearSlot.reset()
            "Sensors.pressure" -> pressureSlot.reset()
        }
    }

    private fun resetAllSlots() {
        lightSlot.reset()
        nearSlot.reset()
        pressureSlot.reset()
    }

    private fun reconcile() {
        if (wanted.isEmpty()) {
            stopScreen?.invoke()
            stopScreen = null
        } else if (stopScreen == null) {
            stopScreen = source.registerScreen(::onScreenChanged)
        }
        val needed = HashMap<Int, Int>()
        if (screenOn && wanted.isNotEmpty()) {
            if ("Sensors.light" in wanted) needed[Sensor.TYPE_LIGHT] = SensorManager.SENSOR_DELAY_NORMAL
            if ("Sensors.near" in wanted) needed[Sensor.TYPE_PROXIMITY] = SensorManager.SENSOR_DELAY_NORMAL
            if ("Sensors.pressure" in wanted) needed[Sensor.TYPE_PRESSURE] = SensorManager.SENSOR_DELAY_NORMAL
        }
        val toRemove = activeSensors.keys.filter { it !in needed }
        for (type in toRemove) {
            activeSensors.remove(type)?.invoke()
        }
        for ((type, rate) in needed) {
            if (type in activeSensors) continue
            val stop = source.register(type, rate) { values, timestamp ->
                if (type in activeSensors) handleSensor(type, values, timestamp)
            }
            if (stop != null) activeSensors[type] = stop
        }
    }

    private fun handleSensor(type: Int, values: FloatArray, @Suppress("UNUSED_PARAMETER") timestamp: Long) {
        if (values.isEmpty()) return
        when (type) {
            Sensor.TYPE_LIGHT -> if ("Sensors.light" in wanted) {
                val lux = values[0]
                if (lux.isFinite() && lux >= 0f) lightSlot.offer(lux.toDouble())
            }
            Sensor.TYPE_PROXIMITY -> if ("Sensors.near" in wanted) {
                val distance = values[0]
                if (distance.isFinite() && distance >= 0f) {
                    val range = source.maxRange(Sensor.TYPE_PROXIMITY)
                    val threshold = if (range.isFinite() && range > 0f) minOf(5f, range) else 5f
                    nearSlot.offer(distance < threshold)
                }
            }
            Sensor.TYPE_PRESSURE -> if ("Sensors.pressure" in wanted) {
                val hpa = values[0]
                if (hpa.isFinite() && hpa > 0f) pressureSlot.offer(hpa.toDouble())
            }
        }
    }
}
