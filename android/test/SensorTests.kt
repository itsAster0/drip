package drip.test

import android.hardware.Sensor
import drip.plugin.App
import drip.plugin.Kinds
import drip.plugin.Outlet
import drip.plugin.Tries
import plugin.sensors.Kind
import plugin.sensors_android.SensorSource
import plugin.sensors_android.SensorsAnswer
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

internal class FakeSensorSource : SensorSource {
    val present = mutableSetOf<Int>()
    val ranges = mutableMapOf<Int, Float>()
    var interactive = true
    var clockMs = 10_000L
    val registered = mutableMapOf<Int, (FloatArray, Long) -> Unit>()
    var registerCount = 0
    var unregisterCount = 0
    var screenListener: ((Boolean) -> Unit)? = null
    private val scheduled = mutableListOf<Pair<Long, Runnable>>()

    override fun hasSensor(type: Int) = type in present
    override fun maxRange(type: Int) = ranges[type] ?: 5f
    override fun isInteractive() = interactive
    override fun nowMs() = clockMs

    override fun postDelayed(delayMs: Long, action: Runnable) {
        scheduled.add((clockMs + delayMs.coerceAtLeast(0L)) to action)
    }

    override fun removeCallbacks(action: Runnable) {
        scheduled.removeAll { it.second === action }
    }

    override fun register(type: Int, samplingUs: Int, onValue: (FloatArray, Long) -> Unit): (() -> Unit)? {
        if (type !in present) return null
        registerCount++
        registered[type] = onValue
        return {
            if (registered[type] === onValue) {
                registered.remove(type)
                unregisterCount++
            }
        }
    }

    override fun registerScreen(onChange: (Boolean) -> Unit): () -> Unit {
        screenListener = onChange
        return { if (screenListener === onChange) screenListener = null }
    }

    fun send(type: Int, vararg values: Float, timestampNs: Long = clockMs * 1_000_000L) {
        registered[type]?.invoke(values, timestampNs)
    }

    fun advance(ms: Long) {
        clockMs += ms
        while (true) {
            val due = scheduled.filter { it.first <= clockMs }.minByOrNull { it.first } ?: break
            scheduled.remove(due)
            due.second.run()
        }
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
}

val sensorTests: List<Pair<String, World.() -> Unit>> = listOf(
    "sensors_android fakes absence, bounds, throttling and removal for light, near and pressure" to {
        val script = SensorScript(this)
        val fake = FakeSensorSource()
        val sensors = SensorsAnswer(script.app, fake)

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
        val stalePressure = fake.registered[Sensor.TYPE_PRESSURE]!!
        sensors.setListening("Sensors.pressure", false)
        same(1, fake.unregisterCount)
        fake.advance(1000)
        stalePressure(floatArrayOf(999.0f), fake.clockMs * 1_000_000L)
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
    },

    "sensors_android reads real light, proximity and pressure on the emulator" to {
        val script = SensorScript(this)
        val sensors = SensorsAnswer(script.app)
        try {
            same(true, script.askBool { sensors.has(it, Kind.Light) }, "emulator has light")
            same(true, script.askBool { sensors.has(it, Kind.Near) }, "emulator has proximity")
            same(true, script.askBool { sensors.has(it, Kind.Pressure) }, "emulator has pressure")
            sensors.listening("Sensors.light", true)
            sensors.listening("Sensors.near", true)
            sensors.listening("Sensors.pressure", true)
            val seen = mutableSetOf<String>()
            val deadline = System.currentTimeMillis() + 10_000
            while (seen.size < 3 && System.currentTimeMillis() < deadline) {
                val ev = script.events.poll(1, TimeUnit.SECONDS) ?: continue
                seen += ev.first
            }
            same(
                setOf("sensors.Sensors.light", "sensors.Sensors.near", "sensors.Sensors.pressure"),
                seen,
                "initial emulator sensor readings",
            )
        } finally {
            sensors.listening("Sensors.light", false)
            sensors.listening("Sensors.near", false)
            sensors.listening("Sensors.pressure", false)
            main { Unit }
        }
    },
)
