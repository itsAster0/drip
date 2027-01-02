package drip.test

import android.Manifest
import android.content.pm.PackageManager
import android.hardware.Sensor
import android.os.Build
import android.view.Surface
import drip.plugin.App
import drip.plugin.Kind as DripKind
import drip.plugin.Kinds
import drip.plugin.Outlet
import drip.plugin.Record
import drip.plugin.Slots
import drip.plugin.Tries
import plugin.sensors.Kind
import plugin.sensors.Readings
import plugin.sensors.StepTotal
import plugin.sensors_android.SensorSource
import plugin.sensors_android.SensorsAnswer
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.sin

internal class FakeSensorSource : SensorSource {
    val present = mutableSetOf<Int>()
    val ranges = mutableMapOf<Int, Float>()
    var interactive = true
    var rotation = Surface.ROTATION_0
    var stepsPermitted = false
    var clockMs = 10_000L
    var wallMs = 1_700_000_000_000L
    var elapsedNs = 500_000_000_000L
    var bootSinceMs = 1_699_999_500_000L
    val registered = mutableMapOf<Int, MutableList<(FloatArray, Long) -> Unit>>()
    var registerCount = 0
    var unregisterCount = 0
    var screenListener: ((Boolean) -> Unit)? = null
    private val scheduled = mutableListOf<Pair<Long, Runnable>>()

    override fun hasSensor(type: Int) = type in present
    override fun maxRange(type: Int) = ranges[type] ?: 5f
    override fun isInteractive() = interactive
    override fun displayRotation() = rotation
    override fun hasStepsPermission() = stepsPermitted
    override fun nowMs() = clockMs
    override fun wallTimeMs() = wallMs
    override fun elapsedNanos() = elapsedNs
    override fun bootTimeSinceMs() = bootSinceMs

    override fun postDelayed(delayMs: Long, action: Runnable) {
        scheduled.add((clockMs + delayMs.coerceAtLeast(0L)) to action)
    }

    override fun removeCallbacks(action: Runnable) {
        scheduled.removeAll { it.second === action }
    }

    override fun register(type: Int, samplingUs: Int, onValue: (FloatArray, Long) -> Unit): (() -> Unit)? {
        if (type !in present) return null
        registerCount++
        val list = registered.getOrPut(type) { mutableListOf() }
        list.add(onValue)
        return {
            val current = registered[type]
            if (current != null && current.remove(onValue)) {
                if (current.isEmpty()) registered.remove(type)
                unregisterCount++
            }
        }
    }

    override fun registerScreen(onChange: (Boolean) -> Unit): () -> Unit {
        screenListener = onChange
        return { if (screenListener === onChange) screenListener = null }
    }

    fun activeCount(type: Int) = registered[type]?.size ?: 0

    fun send(type: Int, vararg values: Float, timestampNs: Long = elapsedNs) {
        val copy = registered[type]?.toList() ?: return
        for (listener in copy) listener(values, timestampNs)
    }

    fun advance(ms: Long) {
        clockMs += ms
        wallMs += ms
        elapsedNs += ms * 1_000_000L
        while (true) {
            val due = scheduled.filter { it.first <= clockMs }.minByOrNull { it.first } ?: break
            scheduled.remove(due)
            due.second.run()
        }
    }
}

private val stepTotalKind = object : DripKind<StepTotal>(2, false) {
    override fun read(from: Slots) = StepTotal(from.next() as Long, from.next() as Long)
    override fun write(value: StepTotal, to: Slots) {
        to.add(value.count)
        to.add(value.since)
    }
    override fun zeros(to: Slots) {
        to.add(0L)
        to.add(0L)
    }
}

private class SensorScript(world: World) : Outlet {
    val app = App(world.activity.applicationContext).also { it.outlet = this }
    private val answers = LinkedBlockingQueue<List<Any?>>()
    val events = LinkedBlockingQueue<Pair<String, List<Any?>>>()
    private var calls = 0L

    override fun answer(call: Long, results: List<Any?>) {
        answers.add(results)
    }

    override fun happened(event: String, inputs: List<Any?>) {
        events.add(event to inputs)
    }

    override fun trouble(why: String) {
        events.add("trouble" to listOf(why))
    }

    fun askBool(run: (drip.plugin.Call<Boolean>) -> Unit): Boolean {
        val id = ++calls
        app.begins(id)
        run(Tries(id, app, "sensors.Sensors.has", false, Kinds.bool))
        return answers.poll(5, TimeUnit.SECONDS)!!.last() as Boolean
    }

    fun askAllow(run: (Tries<Unit>) -> Unit): String {
        val id = ++calls
        app.begins(id)
        run(Tries(id, app, "sensors.Sensors.allow_steps", false, Kinds.nil))
        val slots = Slots(answers.poll(5, TimeUnit.SECONDS)!!.toMutableList())
        val failed = slots.next() as Boolean
        val err = Kinds.error.read(slots)
        return if (!failed) "ok" else err.toString()
    }

    fun startTotal(run: (drip.plugin.Call<StepTotal?>) -> Unit): Long {
        val id = ++calls
        app.begins(id)
        run(drip.plugin.Call(id, app, "sensors.Sensors.total_steps", false, Kinds.maybe(stepTotalKind)))
        return id
    }

    fun pollTotal(timeoutSec: Long = 5): StepTotal? {
        val out = answers.poll(timeoutSec, TimeUnit.SECONDS)!!
        return Kinds.maybe(stepTotalKind).read(Slots(out.toMutableList()))
    }

    fun askTotal(run: (drip.plugin.Call<StepTotal?>) -> Unit): StepTotal? {
        startTotal(run)
        return pollTotal()
    }
}

private fun nearDeg(expected: Double, actual: Double, tol: Double = 0.5, what: String = "") {
    val diff = abs(((actual - expected + 540.0) % 360.0) - 180.0)
    check(diff <= tol) { "$what: expected $expected ± $tol, found $actual (diff $diff)" }
}

private fun zRotVec(degrees: Double): FloatArray {
    val rad = Math.toRadians(degrees)
    return floatArrayOf(0f, 0f, sin(rad / 2.0).toFloat(), cos(rad / 2.0).toFloat())
}

// As the settings have them.
private val readings = Readings(
    light_gap = 1000, near_gap = 100, pressure_gap = 1000, motion = 40, heading_gap = 200, steps_gap = 1000,
    near_cm = 5, tilt_change = 2, smoothing = 80, strength = 12, window = 400, shake_gap = 500,
)

/** `setup` puts its work into the queue of the main thread, so this waits until that is through. */
private fun World.setUp(sensors: SensorsAnswer, readings: Readings) {
    main { sensors.setup(readings) }
    main { Unit }
}

val sensorTests: List<Pair<String, World.() -> Unit>> = listOf(
    "sensors_android fakes absence, bounds, throttling and removal for light, near and pressure" to {
        val script = SensorScript(this)
        val fake = FakeSensorSource()
        val sensors = SensorsAnswer(script.app, fake)
        setUp(sensors, readings)

        // Absence: has returns false, listening is silent and registers nothing.
        same(false, script.askBool { sensors.has(it, Kind.Light) })
        same(false, script.askBool { sensors.has(it, Kind.Near) })
        same(false, script.askBool { sensors.has(it, Kind.Pressure) })
        sensors.setListening("Sensors.light", true)
        sensors.setListening("Sensors.near", true)
        sensors.setListening("Sensors.pressure", true)
        same(0, fake.registerCount)
        same(null, script.events.poll())
        sensors.setListening("Sensors.light", false)
        sensors.setListening("Sensors.near", false)
        sensors.setListening("Sensors.pressure", false)
        same(null, fake.screenListener)

        // Present with bounds, thresholds, throttling and removal.
        fake.present += listOf(Sensor.TYPE_LIGHT, Sensor.TYPE_PROXIMITY, Sensor.TYPE_PRESSURE)
        fake.ranges[Sensor.TYPE_PROXIMITY] = 3f
        same(true, script.askBool { sensors.has(it, Kind.Light) })
        same(true, script.askBool { sensors.has(it, Kind.Near) })
        same(true, script.askBool { sensors.has(it, Kind.Pressure) })

        sensors.setListening("Sensors.light", true)
        sensors.setListening("Sensors.near", true)
        sensors.setListening("Sensors.pressure", true)
        same(3, fake.registerCount)

        // Out-of-bounds readings are dropped.
        fake.send(Sensor.TYPE_LIGHT, Float.NaN)
        fake.send(Sensor.TYPE_LIGHT, Float.POSITIVE_INFINITY)
        fake.send(Sensor.TYPE_LIGHT, -1f)
        fake.send(Sensor.TYPE_PROXIMITY, Float.NaN)
        fake.send(Sensor.TYPE_PROXIMITY, -0.5f)
        fake.send(Sensor.TYPE_PRESSURE, Float.NaN)
        fake.send(Sensor.TYPE_PRESSURE, 0f)
        fake.send(Sensor.TYPE_PRESSURE, -100f)
        same(null, script.events.poll(), "bad bounds must be ignored")

        // Light: immediate first, duplicate ignored, burst keeps latest after 1000 ms, bounce skipped.
        fake.send(Sensor.TYPE_LIGHT, 80f)
        same("sensors.Sensors.light" to listOf(80.0), script.events.poll())
        fake.send(Sensor.TYPE_LIGHT, 80f)
        same(null, script.events.poll())
        fake.advance(200)
        fake.send(Sensor.TYPE_LIGHT, 90f)
        fake.send(Sensor.TYPE_LIGHT, 120f)
        same(null, script.events.poll())
        fake.advance(800)
        same("sensors.Sensors.light" to listOf(120.0), script.events.poll())
        fake.advance(100)
        fake.send(Sensor.TYPE_LIGHT, 200f)
        fake.send(Sensor.TYPE_LIGHT, 120f)
        fake.advance(900)
        same(null, script.events.poll(), "bounce back to last sent should skip")

        // Near: min(5 cm, maxRange=3 cm) -> 3f is false, 2.9f is true, throttled to 100 ms.
        fake.send(Sensor.TYPE_PROXIMITY, 3f)
        same("sensors.Sensors.near" to listOf(false), script.events.poll())
        fake.advance(50)
        fake.send(Sensor.TYPE_PROXIMITY, 2.9f)
        same(null, script.events.poll())
        fake.advance(50)
        same("sensors.Sensors.near" to listOf(true), script.events.poll())
        // With maxRange=10 cm, threshold caps at 5 cm: 5f is false, 4.9f is true.
        fake.ranges[Sensor.TYPE_PROXIMITY] = 10f
        fake.advance(100)
        fake.send(Sensor.TYPE_PROXIMITY, 5f)
        same("sensors.Sensors.near" to listOf(false), script.events.poll())
        fake.advance(100)
        fake.send(Sensor.TYPE_PROXIMITY, 4.9f)
        same("sensors.Sensors.near" to listOf(true), script.events.poll())

        // Pressure: valid hPa delivered, throttled to 1000 ms.
        fake.send(Sensor.TYPE_PRESSURE, 1013.25f)
        same("sensors.Sensors.pressure" to listOf(1013.25), script.events.poll())
        fake.advance(500)
        fake.send(Sensor.TYPE_PRESSURE, 1014.0f)
        same(null, script.events.poll())

        // Removal clears pending slot, unregisters sensor, and drops stale callbacks.
        val stalePressure = fake.registered[Sensor.TYPE_PRESSURE]!!.first()
        sensors.setListening("Sensors.pressure", false)
        same(1, fake.unregisterCount)
        fake.advance(1000)
        stalePressure(floatArrayOf(999.0f), fake.elapsedNs)
        same(null, script.events.poll(), "pending and stale callbacks must be dropped")

        // Screen off unregisters remaining sensors and clears slots; screen on restores.
        fake.advance(200)
        fake.send(Sensor.TYPE_LIGHT, 300f)
        same("sensors.Sensors.light" to listOf(300.0), script.events.poll())
        fake.advance(100)
        fake.send(Sensor.TYPE_LIGHT, 400f) // pending
        fake.screenListener!!.invoke(false)
        same(3, fake.unregisterCount)
        fake.advance(2000)
        same(null, script.events.poll(), "pending light must be cleared on screen off")
        fake.screenListener!!.invoke(true)
        same(5, fake.registerCount)

        // Last removal unregisters screen receiver too.
        sensors.setListening("Sensors.light", false)
        sensors.setListening("Sensors.near", false)
        same(null, fake.screenListener)
        same(5, fake.unregisterCount)

        setUp(sensors, readings.copy(light_gap = 25))
        sensors.setListening("Sensors.light", true)
        fake.send(Sensor.TYPE_LIGHT, 1f)
        same("sensors.Sensors.light" to listOf(1.0), script.events.poll())
        fake.send(Sensor.TYPE_LIGHT, 2f)
        fake.advance(24)
        same(null, script.events.poll())
        fake.advance(1)
        same("sensors.Sensors.light" to listOf(2.0), script.events.poll())
        sensors.setListening("Sensors.light", false)
    },

    "sensors_android handles how it leans in each rotation, shared accelerometer fallback, shake bursts and heading" to {
        val script = SensorScript(this)
        val fake = FakeSensorSource()
        val sensors = SensorsAnswer(script.app, fake)
        setUp(sensors, readings)

        // Absent motion sensors.
        same(false, script.askBool { sensors.has(it, Kind.Tilt) })
        same(false, script.askBool { sensors.has(it, Kind.Shake) })
        same(false, script.askBool { sensors.has(it, Kind.Heading) })

        // Tilt via GRAVITY across all 4 screen rotations.
        fake.present += listOf(Sensor.TYPE_GRAVITY, Sensor.TYPE_ROTATION_VECTOR)
        same(true, script.askBool { sensors.has(it, Kind.Tilt) })
        same(false, script.askBool { sensors.has(it, Kind.Shake) })
        same(true, script.askBool { sensors.has(it, Kind.Heading) })

        sensors.setListening("Sensors.roll", true)
        sensors.setListening("Sensors.pitch", true)
        same(1, fake.activeCount(Sensor.TYPE_GRAVITY))

        // Upright portrait: gy = +9.81 -> roll 0, pitch +90.
        fake.rotation = Surface.ROTATION_0
        fake.send(Sensor.TYPE_GRAVITY, 0f, 9.81f, 0f)
        same("sensors.Sensors.roll" to listOf(0.0), script.events.poll())
        same("sensors.Sensors.pitch" to listOf(90.0), script.events.poll())

        // Same physical vector (gy = +9.81) with ROTATION_90 (phone turned 90 CCW, +Y now left):
        // sx = -gy = -9.81, sy = 0 -> roll +90, pitch 0.
        fake.advance(100)
        fake.rotation = Surface.ROTATION_90
        fake.send(Sensor.TYPE_GRAVITY, 0f, 9.81f, 0f)
        same("sensors.Sensors.roll" to listOf(90.0), script.events.poll())
        same("sensors.Sensors.pitch" to listOf(0.0), script.events.poll())

        // ROTATION_180: sx = 0, sy = -9.81 -> roll 0, pitch -90.
        fake.advance(100)
        fake.rotation = Surface.ROTATION_180
        fake.send(Sensor.TYPE_GRAVITY, 0f, 9.81f, 0f)
        same("sensors.Sensors.roll" to listOf(0.0), script.events.poll())
        same("sensors.Sensors.pitch" to listOf(-90.0), script.events.poll())

        // ROTATION_270: sx = +9.81, sy = 0 -> roll -90, pitch 0.
        fake.advance(100)
        fake.rotation = Surface.ROTATION_270
        fake.send(Sensor.TYPE_GRAVITY, 0f, 9.81f, 0f)
        same("sensors.Sensors.roll" to listOf(-90.0), script.events.poll())
        same("sensors.Sensors.pitch" to listOf(0.0), script.events.poll())

        // A phone that lies still says nothing new, and the last one of a burst counts.
        fake.advance(100)
        fake.rotation = Surface.ROTATION_0
        fake.send(Sensor.TYPE_GRAVITY, 0f, 0f, 9.81f)
        same("sensors.Sensors.roll" to listOf(0.0), script.events.poll())
        same(null, script.events.poll(), "its top was as far up before")
        fake.advance(100)
        fake.send(Sensor.TYPE_GRAVITY, 0.02f, 0f, 9.81f)
        same(null, script.events.poll())
        fake.send(Sensor.TYPE_GRAVITY, -1f, 0f, 9.81f)
        same(5.8, script.events.poll()!!.second[0])
        fake.send(Sensor.TYPE_GRAVITY, -2f, 0f, 9.81f)
        fake.send(Sensor.TYPE_GRAVITY, -3f, 0f, 9.81f)
        same(null, script.events.poll())
        fake.advance(40)
        same(17.0, script.events.poll()!!.second[0])

        // Bad bounds dropped.
        fake.advance(100)
        fake.send(Sensor.TYPE_GRAVITY, Float.NaN, 0f, 9.81f)
        fake.send(Sensor.TYPE_GRAVITY, 0f, 0f, 0f)
        same(null, script.events.poll())

        // Heading across all 4 rotations and wrap into [0, 360).
        sensors.setListening("Sensors.heading", true)
        fake.rotation = Surface.ROTATION_0
        fake.send(Sensor.TYPE_ROTATION_VECTOR, *zRotVec(0.0))
        val h0 = script.events.poll()!!.second[0] as Double
        nearDeg(0.0, h0, what = "rot 0 north")
        check(h0 >= 0.0 && h0 < 360.0) { "heading out of range: $h0" }

        // Rotating phone 90 deg clockwise around Z points +Y east -> heading 90 at ROTATION_0.
        fake.advance(200)
        fake.send(Sensor.TYPE_ROTATION_VECTOR, *zRotVec(-90.0))
        val hEast = script.events.poll()!!.second[0] as Double
        nearDeg(90.0, hEast, what = "rot 0 east")

        // With ROTATION_90, screen-up is +X, which points south (180) when +Y points east (90).
        fake.advance(200)
        fake.rotation = Surface.ROTATION_90
        fake.send(Sensor.TYPE_ROTATION_VECTOR, *zRotVec(-90.0))
        val h90 = script.events.poll()!!.second[0] as Double
        nearDeg(180.0, h90, what = "rot 90")

        // With ROTATION_180, screen-up is -Y, which points west (270) when +Y points east (90).
        fake.advance(200)
        fake.rotation = Surface.ROTATION_180
        fake.send(Sensor.TYPE_ROTATION_VECTOR, *zRotVec(-90.0))
        val h180 = script.events.poll()!!.second[0] as Double
        nearDeg(270.0, h180, what = "rot 180")

        // With ROTATION_270, screen-up is -X, which points north (0) when +Y points east (90).
        fake.advance(200)
        fake.rotation = Surface.ROTATION_270
        fake.send(Sensor.TYPE_ROTATION_VECTOR, *zRotVec(-90.0))
        val h270 = script.events.poll()!!.second[0] as Double
        nearDeg(0.0, h270, what = "rot 270")
        check(h270 >= 0.0 && h270 < 360.0) { "heading wrap range: $h270" }

        // Heading throttling: burst within 200 ms keeps latest.
        fake.rotation = Surface.ROTATION_0
        fake.advance(50)
        fake.send(Sensor.TYPE_ROTATION_VECTOR, *zRotVec(-45.0))
        fake.send(Sensor.TYPE_ROTATION_VECTOR, *zRotVec(-135.0))
        same(null, script.events.poll())
        fake.advance(150)
        nearDeg(135.0, script.events.poll()!!.second[0] as Double, what = "heading throttle")

        sensors.setListening("Sensors.roll", false)
        sensors.setListening("Sensors.pitch", false)
        sensors.setListening("Sensors.heading", false)

        // Accelerometer fallback for tilt + shared single listener with shaken.
        fake.present.clear()
        fake.present += Sensor.TYPE_ACCELEROMETER
        same(true, script.askBool { sensors.has(it, Kind.Tilt) })
        same(true, script.askBool { sensors.has(it, Kind.Shake) })
        fake.rotation = Surface.ROTATION_0
        sensors.setListening("Sensors.roll", true)
        sensors.setListening("Sensors.pitch", true)
        sensors.setListening("Sensors.shaken", true)
        same(1, fake.activeCount(Sensor.TYPE_ACCELEROMETER), "tilt and shaken must share one listener")

        // First accelerometer sample initializes gravity (flat face up -> roll 0, pitch 0) and does not trigger shake.
        fake.send(Sensor.TYPE_ACCELEROMETER, 0f, 0f, 9.81f)
        same("sensors.Sensors.roll" to listOf(0.0), script.events.poll())
        same("sensors.Sensors.pitch" to listOf(0.0), script.events.poll())

        // Single spike above 12 m/s^2 does not trigger shake.
        fake.advance(40)
        fake.send(Sensor.TYPE_ACCELEROMETER, 20f, 0f, 9.81f)
        while (true) check((script.events.poll() ?: break).first != "sensors.Sensors.shaken") { "one spike is no shake" }

        // Opposite peak after > 400 ms window expires does not pair with the first spike.
        fake.advance(450)
        fake.send(Sensor.TYPE_ACCELEROMETER, -20f, 0f, 9.81f)
        // Drain any tilt event caused by filtered gravity shift, confirm no shaken event.
        while (true) {
            val ev = script.events.poll() ?: break
            check(ev.first != "sensors.Sensors.shaken") { "expired peak must not trigger shake" }
        }

        // Now send a rapid opposite pair within 400 ms -> shaken fires once!
        fake.advance(100)
        fake.send(Sensor.TYPE_ACCELEROMETER, 25f, 0f, 9.81f)
        fake.advance(80)
        fake.send(Sensor.TYPE_ACCELEROMETER, -25f, 0f, 9.81f)
        var sawShaken = 0
        while (true) {
            val ev = script.events.poll() ?: break
            if (ev.first == "sensors.Sensors.shaken") sawShaken++
        }
        same(1, sawShaken, "opposite peaks within 400 ms trigger shaken")

        // Burst of 3 shakes within 500 ms merges into 1 trailing shaken after 500 ms.
        for (i in 0 until 3) {
            fake.advance(60)
            fake.send(Sensor.TYPE_ACCELEROMETER, 30f, 0f, 9.81f)
            fake.advance(60)
            fake.send(Sensor.TYPE_ACCELEROMETER, -30f, 0f, 9.81f)
        }
        var earlyShaken = 0
        while (true) {
            val ev = script.events.poll() ?: break
            if (ev.first == "sensors.Sensors.shaken") earlyShaken++
        }
        same(0, earlyShaken, "burst shakes wait for 500 ms gap")
        fake.advance(200)
        var mergedShaken = 0
        while (true) {
            val ev = script.events.poll() ?: break
            if (ev.first == "sensors.Sensors.shaken") mergedShaken++
        }
        same(1, mergedShaken, "burst shakes merge into one")

        sensors.setListening("Sensors.roll", false)
        sensors.setListening("Sensors.pitch", false)
        sensors.setListening("Sensors.shaken", false)
        same(0, fake.activeCount(Sensor.TYPE_ACCELEROMETER))
    },

    "sensors_android handles steps grants, revocation, batching and total_steps" to {
        val script = SensorScript(this)
        val fake = FakeSensorSource()
        val sensors = SensorsAnswer(script.app, fake)
        setUp(sensors, readings)

        // No hardware: has is false, total_steps is nil.
        same(false, script.askBool { sensors.has(it, Kind.Steps) })
        same(null, script.askTotal { sensors.total_steps(it, 1500) })

        // Hardware present, but permission denied: listening is silent, allow_steps fails .Denied, total_steps is nil.
        fake.present += listOf(Sensor.TYPE_STEP_DETECTOR, Sensor.TYPE_STEP_COUNTER)
        fake.stepsPermitted = false
        same(true, script.askBool { sensors.has(it, Kind.Steps) })
        sensors.setListening("Sensors.steps", true)
        same(0, fake.activeCount(Sensor.TYPE_STEP_DETECTOR))
        same("Denied", script.askAllow { sensors.allow_steps(it) })
        same(null, script.askTotal { sensors.total_steps(it, 1500) })

        // Grant permission -> allow_steps succeeds and immediately starts the waiting listener!
        fake.stepsPermitted = true
        same("ok", script.askAllow { sensors.allow_steps(it) })
        same(1, fake.activeCount(Sensor.TYPE_STEP_DETECTOR))

        // First step delivers immediately with wall time converted from event timestamp.
        val t0Wall = fake.wallMs
        val step0Ts = fake.elapsedNs - 50_000_000L // 50 ms ago
        fake.send(Sensor.TYPE_STEP_DETECTOR, 1f, timestampNs = step0Ts)
        same("sensors.Sensors.steps" to listOf(Record(listOf(1L, t0Wall - 50L))), script.events.poll())

        // Three more steps within 1 s batch into one Steps(3, lastStepWallTime).
        fake.advance(200)
        fake.send(Sensor.TYPE_STEP_DETECTOR, 1f, timestampNs = fake.elapsedNs)
        fake.advance(200)
        fake.send(Sensor.TYPE_STEP_DETECTOR, 1f, timestampNs = fake.elapsedNs)
        fake.advance(200)
        val lastWall = fake.wallMs - 10L
        fake.send(Sensor.TYPE_STEP_DETECTOR, 1f, timestampNs = fake.elapsedNs - 10_000_000L)
        same(null, script.events.poll(), "steps within 1 s must batch")
        fake.advance(400)
        same("sensors.Sensors.steps" to listOf(Record(listOf(3L, lastWall))), script.events.poll())

        // Revocation stops listening and drops pending steps.
        fake.advance(200)
        fake.send(Sensor.TYPE_STEP_DETECTOR, 1f, timestampNs = fake.elapsedNs)
        fake.stepsPermitted = false
        fake.advance(800) // stepFlush sees revoked permission
        same(null, script.events.poll(), "revoked permission must not emit pending steps")
        same(0, fake.activeCount(Sensor.TYPE_STEP_DETECTOR), "revocation must unregister listener")

        // total_steps() returns nil while revoked, and StepTotal(count, since) when granted.
        same(null, script.askTotal { sensors.total_steps(it, 1500) })
        fake.stepsPermitted = true
        val since1 = fake.bootSinceMs
        script.startTotal { sensors.total_steps(it, 1500) }
        main { Unit }
        same(1, fake.activeCount(Sensor.TYPE_STEP_COUNTER))
        main { fake.send(Sensor.TYPE_STEP_COUNTER, 1234f) }
        same(StepTotal(1234L, since1), script.pollTotal())
        same(0, fake.activeCount(Sensor.TYPE_STEP_COUNTER), "total_steps must unregister after first value")

        // Same boot: second total_steps() keeps the exact same `since`.
        script.startTotal { sensors.total_steps(it, 1500) }
        main { fake.send(Sensor.TYPE_STEP_COUNTER, 1240f) }
        same(StepTotal(1240L, since1), script.pollTotal())

        // Simulated reboot: `since` changes and count restarts.
        fake.bootSinceMs = since1 + 3_600_000L
        script.startTotal { sensors.total_steps(it, 1500) }
        main { fake.send(Sensor.TYPE_STEP_COUNTER, 42f) }
        same(StepTotal(42L, since1 + 3_600_000L), script.pollTotal())

        // Cancelling a pending total_steps() unregisters its sensor listener.
        val cancelId = script.startTotal { sensors.total_steps(it, 1500) }
        main { Unit }
        same(1, fake.activeCount(Sensor.TYPE_STEP_COUNTER))
        script.app.cancelled(cancelId)
        main { Unit } // drain app.main
        same(0, fake.activeCount(Sensor.TYPE_STEP_COUNTER), "cancelled total_steps must unregister")

        script.startTotal { sensors.total_steps(it, 1500) }
        main { fake.advance(1500) }
        same(null, script.pollTotal(), "timeout")
        same(0, fake.activeCount(Sensor.TYPE_STEP_COUNTER))

        script.startTotal { sensors.total_steps(it, 1500) }
        main {
            fake.stepsPermitted = false
            fake.send(Sensor.TYPE_STEP_COUNTER, 55f)
        }
        same(null, script.pollTotal(), "grant lost during read")
        same(0, fake.activeCount(Sensor.TYPE_STEP_COUNTER))
        fake.stepsPermitted = true

        // Fallback to TYPE_STEP_COUNTER when TYPE_STEP_DETECTOR is absent: skips initial baseline, emits deltas.
        sensors.setListening("Sensors.steps", false)
        fake.present.remove(Sensor.TYPE_STEP_DETECTOR)
        sensors.setListening("Sensors.steps", true)
        same(1, fake.activeCount(Sensor.TYPE_STEP_COUNTER))
        fake.advance(1000)
        fake.send(Sensor.TYPE_STEP_COUNTER, 500f) // baseline
        same(null, script.events.poll(), "step counter baseline must not emit")
        fake.advance(100)
        val deltaWall = fake.wallMs
        fake.send(Sensor.TYPE_STEP_COUNTER, 507f, timestampNs = fake.elapsedNs)
        same("sensors.Sensors.steps" to listOf(Record(listOf(7L, deltaWall))), script.events.poll())

        sensors.setListening("Sensors.steps", false)
        same(0, fake.activeCount(Sensor.TYPE_STEP_COUNTER))
    },

    "sensors_android reads real emulator sensors across all kinds" to {
        val script = SensorScript(this)
        val sensors = SensorsAnswer(script.app)
        setUp(sensors, readings)
        try {
            same(true, script.askBool { sensors.has(it, Kind.Light) }, "emulator has light")
            same(true, script.askBool { sensors.has(it, Kind.Near) }, "emulator has proximity")
            same(true, script.askBool { sensors.has(it, Kind.Pressure) }, "emulator has pressure")
            same(true, script.askBool { sensors.has(it, Kind.Tilt) }, "emulator has tilt")
            same(true, script.askBool { sensors.has(it, Kind.Shake) }, "emulator has shake")
            same(true, script.askBool { sensors.has(it, Kind.Heading) }, "emulator has heading")
            val hasSteps = script.askBool { sensors.has(it, Kind.Steps) }
            if (!hasSteps) {
                same(null, script.askTotal { sensors.total_steps(it, 1500) }, "total_steps nil without sensor")
            }

            sensors.listening("Sensors.light", true)
            sensors.listening("Sensors.near", true)
            sensors.listening("Sensors.pressure", true)
            sensors.listening("Sensors.roll", true)
            sensors.listening("Sensors.pitch", true)
            sensors.listening("Sensors.heading", true)
            val expected = mutableSetOf(
                "sensors.Sensors.pressure",
                "sensors.Sensors.roll",
                "sensors.Sensors.pitch",
                "sensors.Sensors.heading",
            )
            // Android 11 (API 30) Goldfish HAL does not emit initial events for on-change light/proximity sensors until externally changed.
            if (Build.VERSION.SDK_INT != 30) {
                expected += "sensors.Sensors.light"
                expected += "sensors.Sensors.near"
            }
            val seen = mutableSetOf<String>()
            val deadline = System.currentTimeMillis() + 10_000
            while (!seen.containsAll(expected) && System.currentTimeMillis() < deadline) {
                val ev = script.events.poll(1, TimeUnit.SECONDS) ?: continue
                seen += ev.first
                if (ev.first == "sensors.Sensors.heading") {
                    val deg = ev.second[0] as Double
                    check(deg >= 0.0 && deg < 360.0) { "real heading out of range: $deg" }
                }
            }
            check(seen.containsAll(expected)) { "initial emulator sensor readings: expected $expected, found $seen" }
        } finally {
            sensors.listening("Sensors.light", false)
            sensors.listening("Sensors.near", false)
            sensors.listening("Sensors.pressure", false)
            sensors.listening("Sensors.roll", false)
            sensors.listening("Sensors.pitch", false)
            sensors.listening("Sensors.heading", false)
            main { Unit }
        }
    },

    "sensors_app: live sensors and step permission refusal and grant on the emulator" to {
        shows("Allow steps")
        shows("Total steps")
        // On Android 10+, ACTIVITY_RECOGNITION starts revoked via tools/android-test; verify refusal and grant.
        if (Build.VERSION.SDK_INT >= 29) {
            val perm = Manifest.permission.ACTIVITY_RECOGNITION
            check(activity.checkSelfPermission(perm) != PackageManager.PERMISSION_GRANTED) {
                "ACTIVITY_RECOGNITION is already granted; tools/android-test revokes it first"
            }
            press("Allow steps")
            press("Continue")
            system("permission_deny_button")
            shows("grant denied")

            press("Allow steps")
            press("Continue")
            system("permission_allow_button", "permission_allow_foreground_only_button")
            shows("grant allowed")
            same(PackageManager.PERMISSION_GRANTED, activity.checkSelfPermission(perm), "ACTIVITY_RECOGNITION granted")
        } else {
            press("Allow steps")
            shows("grant allowed")
        }
        press("Total steps")
        shows("total nil")
    },
)
