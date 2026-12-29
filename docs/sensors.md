# Sensors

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
let boot = Sensors.total_steps()        // -> StepTotal?, nil without sensor or grant
on Sensors.light { lux => brightness = lux }
on Sensors.roll { degrees => angle = degrees }
on Sensors.pitch { degrees => up = degrees }
box(move_x: Sensors.roll.follow([-20: -12, 20: 12])) { text("Card") }  // moves with the phone, without a script
on Sensors.shaken { roll_dice() }
on Sensors.heading { degrees => bearing = degrees }
on Sensors.near { near => covered = near }
on Sensors.pressure { hpa => pressure = hpa }
on Sensors.steps { s => total += s.count }
answer(Sensors.has, false)
answer(Sensors.allow_steps, fail(.Denied))
answer(Sensors.total_steps, nil)
happen(Sensors.light, 80.0)
happen(Sensors.steps, sensors.Steps { count: 2, at: Clock.now() })
```

Kind is `.Light`, `.Tilt`, `.Shake`, `.Heading`, `.Near`, `.Pressure` or `.Steps`. Checking
hardware needs no grant. Missing hardware gives `false` and silence. Listening
never prompts. Check for steps before asking. After a grant, start any waiting listener.
Only `allow_steps` asks for `ACTIVITY_RECOGNITION` from Android 10
via `plugin.drip`, as `Camera.allow` does. Refusal gives `.Denied`. Stop on revocation.
Test answers default to absent, `nil` and denied. Tests inject each event with `happen`.

## Moving with the phone

Don't write `roll` into a state to move something: the page would be drawn 25 times in a second by default (`sensors.motion`). `Sensors.roll.follow(points)` in a look gives the number
to the renderer alone. [views.md](views.md#what-moves-with-the-phone) has the rules, which are the same for every plugin.

## Live steps and `total_steps()`

A hunt or campus tour adds each live `s.count` from `on Sensors.steps`.
Listening stops when the app hides or the screen turns off.

A diary saves the last `StepTotal` from `Sensors.total_steps()`. On return,
subtract the saved count if `since` still matches and the count hasn't fallen.
Otherwise start a new baseline. A restart changes `since`. Don't add live
events again for the same interval. Android may stop counting while no app
uses the counter. Only steps the phone actually counted can be recovered.
A missing counter, missing grant or no reading within 1.5 seconds by default (`sensors.timeout`, or `timeout:` on `Sensors.total_steps`) gives `nil`.

## Android 8–16

All gaps and thresholds below are defaults from `plugins/sensors.drip`, sent to the phone when the app becomes active (`Sensors.setup()`). Change them in `app.drip`:

```
settings sensors { strength: 15  window: 500ms  heading_gap: 100ms }
```

| Event / call | `Sensor.TYPE_` source and units | Default gap |
|---|---|---|
| `light: num` | `LIGHT` in lux | 1 s (`sensors.light_gap`) |
| `roll: num`, `pitch: num` | `GRAVITY` or filtered `ACCELEROMETER` (smoothing 80%, `sensors.smoothing`). Degrees that the screen leans to the right, and that its top is up: 0 on a table, 90 when it stands. Only changes of 0.2° or more (`sensors.tilt_change`, in tenths of a degree), so a phone that lies still is quiet | 40 ms (`sensors.motion`) |
| `shaken` (no value) | `ACCELEROMETER`, two opposite peaks above 12 m/s² (`sensors.strength`) after removing gravity within 400 ms (`sensors.window`) | 500 ms (`sensors.shake_gap`) |
| `heading: num` | `ROTATION_VECTOR` remapped to screen, clockwise from magnetic north in `[0°, 360°)` | 200 ms (`sensors.heading_gap`) |
| `near: bool` | `PROXIMITY` below `min(5 cm, maximum range)` (`sensors.near_cm`) | 100 ms (`sensors.near_gap`) |
| `pressure: num` | `PRESSURE` in hPa | 1 s (`sensors.pressure_gap`) |
| `steps: Steps { count: int, at: time }` | `STEP_DETECTOR` (or `STEP_COUNTER` deltas), steps in batch and time of last step | 1 s (`sensors.steps_gap`) |
| `total_steps(timeout:) -> StepTotal?` | `STEP_COUNTER` one-shot total and stable boot time `since` (1500 ms default via `sensors.timeout`) | on demand |

For `steps`, convert the last `SensorEvent.timestamp` using `elapsedRealtimeNanos` and wall time at delivery. Prefer [individual steps](https://developer.android.com/develop/sensors-and-location/sensors/sensors_motion) for live events and fall back to `STEP_COUNTER` deltas when a phone only has the counter.

Use `SensorManager.getDefaultSensor` and `registerListener` with `SensorEventListener`.
Share one listener per sensor. Request the delay from `sensors.motion` (25 Hz by default) for motion, `sensors.heading_gap` (5 Hz by default) for heading and
normal delay otherwise. Rates are hints. Send changes only. Keep one pending
value per event, adding step counts and merging shakes. Drop stale callbacks.
Unregister on last listener, hide or `ACTION_SCREEN_OFF`. Clear slots and check
`PowerManager.isInteractive` on return. Android 9+ [restricts background sensors](https://developer.android.com/develop/sensors-and-location/sensors/sensors_overview).
Stay below the 12+ motion limit of 200 Hz. No network, logs or saved readings.

## What every plugin has (`listening`)

Generated events work both ways: any native plugin can override `listening(event, yes)`
(see [native.md](native.md) and [guide/extend.md](guide/extend.md)). Drip passes the
qualified name, e.g. `"Sensors.light"`, once on zero-to-one and once on one-to-zero,
never on redraw, and sends `false` on hide or shutdown.

- `crates/drip-engine/src/live/views/ons.rs` counts `When::Sent` by `EFFECT` at
  `told_on` (including rebinding) and `drop_on`, exposed from `views.rs`.
- `crates/drip-android/src/app.rs` combines view counts with `hears.events` for
  top-level plugin handlers, gated on visibility, and reconciles on active,
  background, leave and reload, delivering `Say::Listening` outside the draw.
- Default hooks live in `crates/drip-plugin/src/lib.rs` and `android/plugin/App.kt`,
  with routing generated in `crates/drip/src/native/{rust,kotlin}.rs`. `battery` and
  `network` use it to send a fresh value on `true`, then changes.

## Later: renderer sources

Later any plugin may declare a named numeric source, e.g. `pub track roll`.
Generate `sensors.roll() -> Moving`. Bind its ID like [drag.x](views.md#tracks)
in `box(rotate: sensors.roll()) { icon("plane") }`. Renderer calls the provider's
`attach(name, publish: (Double) -> Unit) -> detach` on first mount. Share the
latest number, initially zero. Invalidate on change and sample at vsync without
script. Detach on hide or last unmount. Also fits audio meters and stylus pressure.
