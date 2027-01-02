package plugin.sensors_android

import android.Manifest
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import android.view.Surface
import android.view.WindowManager
import drip.plugin.App
import drip.plugin.Call
import drip.plugin.Error
import drip.plugin.Tries
import plugin.sensors.Kind
import plugin.sensors.Readings
import plugin.sensors.Sensors
import plugin.sensors.SensorsEvents
import plugin.sensors.StepTotal
import plugin.sensors.Steps
import java.io.File
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.hypot
import kotlin.math.sqrt

internal interface SensorSource {
    fun hasSensor(type: Int): Boolean
    fun maxRange(type: Int): Float
    fun isInteractive(): Boolean
    fun displayRotation(): Int
    fun hasStepsPermission(): Boolean
    fun nowMs(): Long
    fun wallTimeMs(): Long
    fun elapsedNanos(): Long
    fun bootTimeSinceMs(): Long
    fun postDelayed(delayMs: Long, action: Runnable)
    fun removeCallbacks(action: Runnable)
    fun register(type: Int, samplingUs: Int, onValue: (FloatArray, Long) -> Unit): (() -> Unit)?
    fun registerScreen(onChange: (Boolean) -> Unit): () -> Unit
}

private object From30 {
    fun displayRotation(context: Context): Int =
        runCatching { context.display.rotation }.getOrDefault(Surface.ROTATION_0)
}

private class AndroidSensorSource(private val app: App) : SensorSource {
    private val context = app.context.applicationContext
    private val manager = context.getSystemService(SensorManager::class.java)
    private val power = context.getSystemService(PowerManager::class.java)
    private val handler = Handler(Looper.getMainLooper())
    private val bootFile by lazy { File(context.noBackupFilesDir, "sensors_boot") }
    private var cachedBootCount = Int.MIN_VALUE
    private var cachedBootSinceMs = Long.MIN_VALUE

    override fun hasSensor(type: Int) = manager?.getDefaultSensor(type) != null

    override fun maxRange(type: Int) = manager?.getDefaultSensor(type)?.maximumRange ?: 0f

    override fun isInteractive() = power?.isInteractive ?: true

    override fun displayRotation(): Int {
        val host = app.activity ?: context
        return if (Build.VERSION.SDK_INT >= 30) {
            From30.displayRotation(host)
        } else {
            @Suppress("DEPRECATION")
            (host.getSystemService(Context.WINDOW_SERVICE) as? WindowManager)?.defaultDisplay?.rotation ?: Surface.ROTATION_0
        }
    }

    override fun hasStepsPermission(): Boolean =
        Build.VERSION.SDK_INT < 29 ||
            context.checkSelfPermission(Manifest.permission.ACTIVITY_RECOGNITION) == PackageManager.PERMISSION_GRANTED

    override fun nowMs() = SystemClock.uptimeMillis()

    override fun wallTimeMs() = System.currentTimeMillis()

    override fun elapsedNanos() = SystemClock.elapsedRealtimeNanos()

    override fun bootTimeSinceMs(): Long {
        val bootCount = runCatching {
            Settings.Global.getInt(context.contentResolver, Settings.Global.BOOT_COUNT, -1)
        }.getOrDefault(-1)
        if (cachedBootSinceMs == Long.MIN_VALUE && bootFile.isFile) {
            runCatching {
                val lines = bootFile.readText().lines()
                if (lines.size >= 2) {
                    cachedBootCount = lines[0].toInt()
                    cachedBootSinceMs = lines[1].toLong()
                }
            }.let {}
        }
        val approx = ((System.currentTimeMillis() - SystemClock.elapsedRealtime()) / 1000L) * 1000L
        if (bootCount >= 0) {
            if (cachedBootSinceMs != Long.MIN_VALUE && cachedBootCount == bootCount) {
                return cachedBootSinceMs
            }
            val next = if (approx == cachedBootSinceMs) approx + 1000L else approx
            cachedBootCount = bootCount
            cachedBootSinceMs = next
            runCatching { bootFile.writeText("$bootCount\n$next\n") }.let {}
            return next
        }
        if (cachedBootSinceMs != Long.MIN_VALUE && abs(approx - cachedBootSinceMs) < 60_000L) { // fixed: allow clock drift when Android hides the boot count
            return cachedBootSinceMs
        }
        cachedBootCount = -1
        cachedBootSinceMs = approx
        runCatching { bootFile.writeText("-1\n$approx\n") }.let {}
        return approx
    }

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
        val ok = try {
            manager.registerListener(listener, sensor, samplingUs, handler)
        } catch (_: SecurityException) {
            false
        }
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
        return { runCatching { context.unregisterReceiver(receiver) }.let {} }
    }
}

internal class ThrottleSlot<T>(
    var minGapMs: Long,
    private val source: SensorSource,
    /** Whether a value says nothing new after another one. */
    private val same: (T, T) -> Boolean = { a, b -> a == b },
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
        if (lastSent?.let { same(value, it) } == true) return@Runnable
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
        if (lastSent?.let { same(value, it) } == true) return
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
    constructor(app: App) : this(app, AndroidSensorSource(app))

    private lateinit var readings: Readings
    private fun still(a: Double, b: Double) =
        abs(a - b) < readings.tilt_change / 10.0 // fixed: tenths of a degree

    override fun setup(readings: Readings) = app.main {
        if (::readings.isInitialized && this.readings == readings) return@main
        resetAllSlots()
        activeSensors.values.forEach { it() }
        activeSensors.clear()
        this.readings = readings
        lightSlot.minGapMs = readings.light_gap
        nearSlot.minGapMs = readings.near_gap
        pressureSlot.minGapMs = readings.pressure_gap
        rollSlot.minGapMs = readings.motion
        pitchSlot.minGapMs = readings.motion
        headingSlot.minGapMs = readings.heading_gap
        reconcile()
    }

    private val events = SensorsEvents(app)
    private val wanted = HashSet<String>()
    private val activeSensors = HashMap<Int, () -> Unit>()
    private var stopScreen: (() -> Unit)? = null
    private var screenOn = true

    private val lightSlot = ThrottleSlot<Double>(0L, source) { events.light(it) }
    private val nearSlot = ThrottleSlot<Boolean>(0L, source) { events.near(it) }
    private val pressureSlot = ThrottleSlot<Double>(0L, source) { events.pressure(it) }

    // A sensor is never quite still. Without this, a phone on a table would move the page all the time.
    private val rollSlot = ThrottleSlot<Double>(0L, source, ::still) { events.roll(it) }
    private val pitchSlot = ThrottleSlot<Double>(0L, source, ::still) { events.pitch(it) }
    private val headingSlot = ThrottleSlot<Double>(0L, source) { events.heading(it) }

    // Filtered gravity estimate shared by shake detection and accelerometer fallback for the lean.
    private var accelInitialized = false
    private var gravX = 0.0
    private var gravY = 0.0
    private var gravZ = 0.0

    // Shake detection: two opposite peaks above the chosen threshold.
    private var peakTimeMs = -1L
    private var peakX = 0.0
    private var peakY = 0.0
    private var peakZ = 0.0
    private var peakMag = 0.0
    private var lastShakeAtMs = Long.MIN_VALUE
    private var pendingShake = false
    private var shakeScheduled = false
    private val shakeFlush = Runnable {
        shakeScheduled = false
        if (!pendingShake || "Sensors.shaken" !in wanted || !screenOn) return@Runnable
        pendingShake = false
        lastShakeAtMs = source.nowMs()
        events.shaken()
    }

    // Heading scratch arrays (main thread only).
    private val rotMatrix = FloatArray(9) // fixed: Android rotation matrix and orientation dimensions
    private val remappedMatrix = FloatArray(9) // fixed: Android rotation matrix and orientation dimensions
    private val orientation = FloatArray(3) // fixed: Android rotation matrix and orientation dimensions

    // Step batching (adding step counts and keeping the last step's wall time).
    private var lastStepCounter: Long? = null
    private var lastStepSentAtMs = Long.MIN_VALUE
    private var pendingStepCount = 0L
    private var pendingStepAt = 0L
    private var stepScheduled = false
    private val stepFlush = Runnable {
        stepScheduled = false
        if (!source.hasStepsPermission()) {
            resetSteps()
            reconcile()
            return@Runnable
        }
        val count = pendingStepCount
        if (count <= 0L || "Sensors.steps" !in wanted || !screenOn) return@Runnable
        val at = pendingStepAt
        pendingStepCount = 0L
        lastStepSentAtMs = source.nowMs()
        events.steps(Steps(count, at))
    }

    override fun has(call: Call<Boolean>, kind: Kind) {
        call.done(hasKind(kind))
    }

    private fun hasKind(kind: Kind): Boolean = when (kind) {
        Kind.Light -> source.hasSensor(Sensor.TYPE_LIGHT)
        Kind.Tilt -> source.hasSensor(Sensor.TYPE_GRAVITY) || source.hasSensor(Sensor.TYPE_ACCELEROMETER)
        Kind.Shake -> source.hasSensor(Sensor.TYPE_ACCELEROMETER)
        Kind.Heading -> source.hasSensor(Sensor.TYPE_ROTATION_VECTOR)
        Kind.Near -> source.hasSensor(Sensor.TYPE_PROXIMITY)
        Kind.Pressure -> source.hasSensor(Sensor.TYPE_PRESSURE)
        Kind.Steps -> source.hasSensor(Sensor.TYPE_STEP_DETECTOR) || source.hasSensor(Sensor.TYPE_STEP_COUNTER)
    }

    override fun allow_steps(call: Tries<Unit>) = call.main {
        if (!source.hasStepsPermission()) {
            call.fail(Error.Denied)
            return@main
        }
        if ("Sensors.steps" in wanted) {
            screenOn = source.isInteractive()
            reconcile()
        }
        call.done(Unit)
    }

    override fun total_steps(call: Call<StepTotal?>, timeout: Long) = call.main {
        if (!source.hasStepsPermission() || !source.hasSensor(Sensor.TYPE_STEP_COUNTER)) {
            call.done(null)
            return@main
        }
        var stop: (() -> Unit)? = null
        var finished = false
        lateinit var expire: Runnable
        fun finish(result: StepTotal?) {
            if (finished) return
            finished = true
            source.removeCallbacks(expire)
            stop?.invoke()
            stop = null
            call.done(result)
        }
        expire = Runnable { finish(null) }
        call.onCancel {
            app.main {
                if (!finished) {
                    finished = true
                    source.removeCallbacks(expire)
                    stop?.invoke()
                    stop = null
                }
            }
        }
        val reg = source.register(Sensor.TYPE_STEP_COUNTER, SensorManager.SENSOR_DELAY_NORMAL) { values, _ ->
            if (!source.hasStepsPermission()) {
                finish(null)
            } else if (values.isNotEmpty() && values[0].isFinite() && values[0] >= 0f) {
                finish(StepTotal(values[0].toLong(), source.bootTimeSinceMs()))
            }
        }
        if (finished) {
            reg?.invoke()
        } else if (reg == null) {
            finish(null)
        } else {
            stop = reg
            source.postDelayed(timeout, expire)
        }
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
            "Sensors.roll" -> rollSlot.reset()
            "Sensors.pitch" -> pitchSlot.reset()
            "Sensors.shaken" -> resetShake()
            "Sensors.heading" -> headingSlot.reset()
            "Sensors.steps" -> resetSteps()
        }
    }

    private fun resetAllSlots() {
        lightSlot.reset()
        nearSlot.reset()
        pressureSlot.reset()
        rollSlot.reset()
        pitchSlot.reset()
        resetShake()
        headingSlot.reset()
        resetSteps()
        accelInitialized = false
    }

    private fun resetShake() {
        source.removeCallbacks(shakeFlush)
        shakeScheduled = false
        pendingShake = false
        lastShakeAtMs = Long.MIN_VALUE
        peakTimeMs = -1L
    }

    private fun resetSteps() {
        source.removeCallbacks(stepFlush)
        stepScheduled = false
        pendingStepCount = 0L
        pendingStepAt = 0L
        lastStepSentAtMs = Long.MIN_VALUE
        lastStepCounter = null
    }

    private fun sampling(ms: Long) = ms.coerceIn(1L, Int.MAX_VALUE / 1000L).toInt() * 1000

    private fun reconcile() {
        if (wanted.isEmpty()) {
            stopScreen?.invoke()
            stopScreen = null
        } else if (stopScreen == null) {
            stopScreen = source.registerScreen(::onScreenChanged)
        }
        val needed = HashMap<Int, Int>()
        if (::readings.isInitialized && screenOn && wanted.isNotEmpty()) {
            if ("Sensors.light" in wanted) needed[Sensor.TYPE_LIGHT] = SensorManager.SENSOR_DELAY_NORMAL
            if ("Sensors.near" in wanted) needed[Sensor.TYPE_PROXIMITY] = SensorManager.SENSOR_DELAY_NORMAL
            if ("Sensors.pressure" in wanted) needed[Sensor.TYPE_PRESSURE] = SensorManager.SENSOR_DELAY_NORMAL
            if (wantsLean) {
                val type = if (source.hasSensor(Sensor.TYPE_GRAVITY)) Sensor.TYPE_GRAVITY else Sensor.TYPE_ACCELEROMETER
                needed[type] = sampling(readings.motion)
            }
            if ("Sensors.shaken" in wanted) needed[Sensor.TYPE_ACCELEROMETER] = sampling(readings.motion)
            if ("Sensors.heading" in wanted) needed[Sensor.TYPE_ROTATION_VECTOR] = sampling(readings.heading_gap)
            if ("Sensors.steps" in wanted && source.hasStepsPermission()) {
                val type = if (source.hasSensor(Sensor.TYPE_STEP_DETECTOR)) Sensor.TYPE_STEP_DETECTOR else Sensor.TYPE_STEP_COUNTER
                needed[type] = SensorManager.SENSOR_DELAY_NORMAL
            }
        }
        val toRemove = activeSensors.keys.filter { it !in needed }
        for (type in toRemove) {
            activeSensors.remove(type)?.invoke()
            if (type == Sensor.TYPE_ACCELEROMETER) accelInitialized = false
            if (type == Sensor.TYPE_STEP_COUNTER) lastStepCounter = null
        }
        for ((type, rate) in needed) {
            if (type in activeSensors) continue
            val stop = source.register(type, rate) { values, timestamp ->
                if (type in activeSensors) handleSensor(type, values, timestamp)
            }
            if (stop != null) activeSensors[type] = stop
        }
    }

    private fun handleSensor(type: Int, values: FloatArray, timestamp: Long) {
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
                    val threshold = if (range.isFinite() && range > 0f) minOf(readings.near_cm.toFloat(), range) else readings.near_cm.toFloat()
                    nearSlot.offer(distance < threshold)
                }
            }
            Sensor.TYPE_PRESSURE -> if ("Sensors.pressure" in wanted) {
                val hpa = values[0]
                if (hpa.isFinite() && hpa > 0f) pressureSlot.offer(hpa.toDouble())
            }
            Sensor.TYPE_GRAVITY -> if (values.size >= 3) { // fixed: three spatial axes
                offerLean(values[0].toDouble(), values[1].toDouble(), values[2].toDouble())
            }
            Sensor.TYPE_ACCELEROMETER -> if (values.size >= 3) { // fixed: three spatial axes
                val ax = values[0].toDouble()
                val ay = values[1].toDouble()
                val az = values[2].toDouble()
                if (!ax.isFinite() || !ay.isFinite() || !az.isFinite()) return
                if (!accelInitialized) {
                    gravX = ax
                    gravY = ay
                    gravZ = az
                    accelInitialized = true
                } else {
                    val alpha = readings.smoothing / 100.0 // fixed: percent
                    gravX = alpha * gravX + (1.0 - alpha) * ax
                    gravY = alpha * gravY + (1.0 - alpha) * ay
                    gravZ = alpha * gravZ + (1.0 - alpha) * az
                }
                if (Sensor.TYPE_GRAVITY !in activeSensors) offerLean(gravX, gravY, gravZ)
                if ("Sensors.shaken" in wanted) {
                    detectShake(ax - gravX, ay - gravY, az - gravZ)
                }
            }
            Sensor.TYPE_ROTATION_VECTOR -> if ("Sensors.heading" in wanted && values.size >= 3) { // fixed: three spatial axes
                headingFromVector(values, source.displayRotation())?.let(headingSlot::offer)
            }
            Sensor.TYPE_STEP_DETECTOR -> if ("Sensors.steps" in wanted) {
                if (!source.hasStepsPermission()) {
                    resetSteps()
                    reconcile()
                    return
                }
                offerSteps(1L, eventWallTimeMs(timestamp))
            }
            Sensor.TYPE_STEP_COUNTER -> if ("Sensors.steps" in wanted && Sensor.TYPE_STEP_DETECTOR !in activeSensors) {
                if (!source.hasStepsPermission()) {
                    resetSteps()
                    reconcile()
                    return
                }
                val raw = values[0]
                if (!raw.isFinite() || raw < 0f) return
                val count = raw.toLong()
                val prev = lastStepCounter
                lastStepCounter = count
                if (prev != null && count > prev) {
                    offerSteps(count - prev, eventWallTimeMs(timestamp))
                }
            }
        }
    }

    private val wantsLean get() = "Sensors.roll" in wanted || "Sensors.pitch" in wanted

    private fun offerLean(x: Double, y: Double, z: Double) {
        if (!wantsLean) return
        val (roll, pitch) = leanFromGravity(x, y, z, source.displayRotation()) ?: return
        if ("Sensors.roll" in wanted) rollSlot.offer(roll)
        if ("Sensors.pitch" in wanted) pitchSlot.offer(pitch)
    }

    private fun detectShake(lx: Double, ly: Double, lz: Double) {
        val mag = sqrt(lx * lx + ly * ly + lz * lz)
        if (!mag.isFinite() || mag <= readings.strength) return
        val dx = lx / mag
        val dy = ly / mag
        val dz = lz / mag
        val now = source.nowMs()
        if (peakTimeMs >= 0L && now - peakTimeMs <= readings.window) {
            val dot = dx * peakX + dy * peakY + dz * peakZ
            if (dot < -0.5) {
                peakTimeMs = -1L
                offerShake()
                return
            }
            if (mag > peakMag) {
                peakX = dx
                peakY = dy
                peakZ = dz
                peakMag = mag
            }
        } else {
            peakTimeMs = now
            peakX = dx
            peakY = dy
            peakZ = dz
            peakMag = mag
        }
    }

    private fun offerShake() {
        val now = source.nowMs()
        if (shakeScheduled) {
            pendingShake = true
            return
        }
        val elapsed = if (lastShakeAtMs == Long.MIN_VALUE) readings.shake_gap else now - lastShakeAtMs
        if (elapsed >= readings.shake_gap) {
            lastShakeAtMs = now
            events.shaken()
        } else {
            pendingShake = true
            shakeScheduled = true
            source.postDelayed(readings.shake_gap - elapsed, shakeFlush)
        }
    }

    private fun eventWallTimeMs(timestampNanos: Long): Long {
        val wall = source.wallTimeMs()
        if (timestampNanos <= 0L) return wall
        return wall + (timestampNanos - source.elapsedNanos()) / 1_000_000L
    }

    private fun offerSteps(delta: Long, atWallMs: Long) {
        if (delta <= 0L) return
        val now = source.nowMs()
        if (stepScheduled) {
            pendingStepCount += delta
            pendingStepAt = atWallMs
            return
        }
        val elapsed = if (lastStepSentAtMs == Long.MIN_VALUE) readings.steps_gap else now - lastStepSentAtMs
        if (elapsed >= readings.steps_gap) {
            lastStepSentAtMs = now
            events.steps(Steps(delta, atWallMs))
        } else {
            pendingStepCount = delta
            pendingStepAt = atWallMs
            stepScheduled = true
            source.postDelayed(readings.steps_gap - elapsed, stepFlush)
        }
    }

    private fun headingFromVector(values: FloatArray, rotation: Int): Double? {
        for (i in 0 until minOf(values.size, 4)) if (!values[i].isFinite()) return null // fixed: rotation quaternion components
        SensorManager.getRotationMatrixFromVector(rotMatrix, values)
        val matrix = when (rotation) {
            Surface.ROTATION_90 -> {
                SensorManager.remapCoordinateSystem(rotMatrix, SensorManager.AXIS_Y, SensorManager.AXIS_MINUS_X, remappedMatrix)
                remappedMatrix
            }
            Surface.ROTATION_180 -> {
                SensorManager.remapCoordinateSystem(rotMatrix, SensorManager.AXIS_MINUS_X, SensorManager.AXIS_MINUS_Y, remappedMatrix)
                remappedMatrix
            }
            Surface.ROTATION_270 -> {
                SensorManager.remapCoordinateSystem(rotMatrix, SensorManager.AXIS_MINUS_Y, SensorManager.AXIS_X, remappedMatrix)
                remappedMatrix
            }
            else -> rotMatrix
        }
        SensorManager.getOrientation(matrix, orientation)
        val raw = Math.toDegrees(orientation[0].toDouble())
        if (!raw.isFinite()) return null
        var deg = roundTenth(((raw % 360.0) + 360.0) % 360.0) // fixed: degrees in a turn
        if (deg >= 360.0) deg = 0.0 // fixed: degrees in a turn
        return deg
    }

    internal companion object {
        internal fun roundTenth(value: Double): Double {
            val rounded = Math.round(value * 10.0) / 10.0 // fixed: convert tenths of a degree
            return if (rounded == 0.0) 0.0 else rounded
        }

        internal fun leanFromGravity(gx: Double, gy: Double, gz: Double, rotation: Int): Pair<Double, Double>? {
            if (!gx.isFinite() || !gy.isFinite() || !gz.isFinite()) return null
            if (sqrt(gx * gx + gy * gy + gz * gz) < 1e-3) return null // fixed: a near-zero vector has no reliable direction
            val sx: Double
            val sy: Double
            when (rotation) {
                Surface.ROTATION_90 -> {
                    sx = -gy
                    sy = gx
                }
                Surface.ROTATION_180 -> {
                    sx = -gx
                    sy = -gy
                }
                Surface.ROTATION_270 -> {
                    sx = gy
                    sy = -gx
                }
                else -> {
                    sx = gx
                    sy = gy
                }
            }
            val roll = roundTenth(Math.toDegrees(atan2(-sx, hypot(sy, gz))))
            val pitch = roundTenth(Math.toDegrees(atan2(sy, hypot(sx, gz))))
            return roll to pitch
        }
    }
}
