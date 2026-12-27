# Sensors (proposal)

A walk diary, scavenger hunt and campus tour count steps. A level, flight game
and camera follow tilt. A dice game, drawing tool and bug reporter detect shakes.
Maps, stargazing and surveying need magnetic heading. Readers, cameras and plant
guides use light. Calls, voice notes and audio guides use proximity. Weather logs,
hiking and flight instruments use pressure. Leave calories, undo and floor numbers
to apps. No sleep tracking, location or background collection.

Polling wakes a quiet phone. Handles duplicate [on in a view](views.md). A view listens until removed, even under another screen.
At file level listen whenever the app is visible. Neither runs with the screen off.

```
use sensors
let available = Sensors.has(.Light)     // has(kind: Kind) -> bool
Sensors.allow_steps()                   // -> nil!, only on user request
on Sensors.light { lux => brightness = lux }
on Sensors.tilt { t => angle = t.roll }
on Sensors.shaken { roll_dice() }
on Sensors.heading { degrees => bearing = degrees }
on Sensors.near { near => covered = near }
on Sensors.pressure { hpa => pressure = hpa }
on Sensors.steps { s => total += s.count }
answer(Sensors.has, false)
answer(Sensors.allow_steps, fail(.Denied))
happen(Sensors.light, 80.0)
happen(Sensors.steps, sensors.Steps { count: 2, at: Clock.now() })
```

Kind is .Light, .Tilt, .Shake, .Heading, .Near, .Pressure or .Steps. Checking
hardware needs no grant. Missing hardware gives false and silence. Listening
never prompts. Check for steps before asking. After a grant, start any waiting listener.
Only allow_steps asks for ACTIVITY_RECOGNITION from Android 10
via plugin.drip, as Camera.allow does. Refusal gives .Denied. Stop on revocation.
Test answers default to absent and denied. Tests inject each event with happen.

## Android 8–16
| Event and type | Sensor.TYPE_ source and units | Minimum gap |
|---|---|---|
| light: num | LIGHT in lux | 1 s |
| tilt: Tilt { roll: num, pitch: num } | GRAVITY or filtered ACCELEROMETER in screen-relative degrees | 100 ms |
| shaken (no value) | ACCELEROMETER, two opposite peaks above 12 m/s² after removing gravity within 400 ms | 500 ms |
| heading: num | ROTATION_VECTOR remapped to screen, clockwise from magnetic north in 0° to below 360° degrees | 200 ms |
| near: bool | PROXIMITY below min(5 cm, maximum range) | 100 ms |
| pressure: num | PRESSURE in hPa | 1 s |
| steps: Steps { count: int, at: time } | STEP_DETECTOR, steps in this batch and time of last step | 1 s |

The diary chooses a day, the hunt a round and the tour a route. Apps sum deltas
from their own start. Never expose a boot total or fill gaps. Convert the last
SensorEvent.timestamp using elapsedRealtimeNanos and wall time at delivery.
Prefer [individual steps](https://developer.android.com/develop/sensors-and-location/sensors/sensors_motion) to a delayed counter that needs an initial baseline.

Use SensorManager.getDefaultSensor and registerListener with SensorEventListener.
Share one listener per sensor. Request 25 Hz for motion, 5 Hz for heading and
normal delay otherwise. Rates are hints. Send changes only. Keep one pending
value per event, adding step counts and merging shakes. Drop stale callbacks.
Unregister on last listener, hide or ACTION_SCREEN_OFF. Clear slots and check
PowerManager.isInteractive on return. Android 9+ [restricts background sensors](https://developer.android.com/develop/sensors-and-location/sensors/sensors_overview).
Stay below the 12+ motion limit of 200 Hz. No network, logs or saved readings.

## What every plugin needs

Today generated events go one way. Add optional `listening(event, yes)` on
native answers. Pass the qualified name, e.g. "Sensors.light", once on zero
to one and once on one to zero. No calls on redraw. Send false on shutdown.

- In crates/drip-engine/src/live/views/ons.rs count When::Sent by EFFECT at
  told_on and drop_on from draw.rs. Remember the old name across rebinding.
  Expose counts from views.rs. Compare after a settled draw, never mid-diff.
- In crates/drip-android/src/app.rs combine these with hears.events for top-level
  handlers. Gate on visibility. Reconcile on active, background, leave and reload.
  Route to Rust first, otherwise send Say::Listening via values.rs to
  android/engine/Engine.kt. Deliver outside the draw, without re-entering Drip.
- Add default hooks in crates/drip-plugin/src/lib.rs and android/plugin/App.kt.
  Generate routing in crates/drip/src/native/{rust,kotlin}.rs. Battery and Network
  send a fresh value on true, then changes. Drop watch: true and the surrounding
  on App.active read. Keep read() for jobs and the changed handlers for now().

Later any plugin may declare a named numeric source, e.g. `pub track roll`.
Generate `sensors.roll() -> Moving`. Bind its ID like [drag.x](views.md#tracks)
in `box(rotate: sensors.roll()) { icon("plane") }`. Renderer calls the provider's
`attach(name, publish: (Double) -> Unit) -> detach` on first mount. Share the
latest number, initially zero. Invalidate on change and sample at vsync without
script. Detach on hide or last unmount. Also fits audio meters and stylus pressure.

## Commit order across plugins

1. After [sounds](sound.md) test first and last listeners with an outside plugin, two views, redraw,
   cover, hide and reload. Migrate Battery and Network and test initial events.
2. Add light, near and pressure. Fake absence, bounds and removal.
3. Add motion and steps. Emulate rotation, bursts, refusal and screen off.
   Check release APKs for zero sensor code without use. Estimate 8–16 kB compressed
   against [camera's 64 KiB](camera.md). Measure shared hooks separately.
4. After file and web playback add renderer sources. Check detach and zero script calls.
   Only phones settle drift, shake thresholds, step lag and the cost of continuous motion.
