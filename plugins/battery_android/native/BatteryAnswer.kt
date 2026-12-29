package plugin.battery_android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import android.os.PowerManager
import drip.plugin.App
import drip.plugin.Call
import plugin.battery.Battery
import plugin.battery.BatteryEvents
import plugin.battery.Charge

class BatteryAnswer(private val app: App) : Battery {
    private val context = app.context.applicationContext
    private val battery = context.getSystemService(BatteryManager::class.java)
    private val power = context.getSystemService(PowerManager::class.java)
    private val events = BatteryEvents(app)
    private var listener: BroadcastReceiver? = null
    private var last: Charge? = null

    private fun current(): Charge {
        val info = context.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        val scale = info?.getIntExtra(BatteryManager.EXTRA_SCALE, 0) ?: 0
        val level = info?.getIntExtra(BatteryManager.EXTRA_LEVEL, -1) ?: -1
        // fixed: percent
        val percent = if (scale > 0 && level in 0..scale) level * 100L / scale
            // fixed: percent
            else battery.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY).coerceIn(0, 100).toLong()
        return Charge(percent, battery.isCharging, power.isPowerSaveMode)
    }

    private fun update(value: Charge) {
        if (value != last) {
            last = value
            events.changed(value)
        }
    }

    override fun listening(event: String, yes: Boolean) {
        if (event != "Battery.changed") return
        app.main {
            if (yes) {
                if (listener != null) return@main
                val receiver = object : BroadcastReceiver() {
                    override fun onReceive(context: Context, intent: Intent) {
                        if (listener === this) update(current())
                    }
                }
                // Both broadcasts are from the system. Never read extras from a sender.
                context.registerReceiver(receiver, IntentFilter(Intent.ACTION_BATTERY_CHANGED).apply {
                    addAction(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED)
                })
                listener = receiver
                val value = current()
                last = value
                events.changed(value)
            } else {
                val receiver = listener ?: return@main
                listener = null
                last = null
                context.unregisterReceiver(receiver)
            }
        }
    }

    override fun read(call: Call<Charge>) = call.main {
        call.done(current())
    }
}
