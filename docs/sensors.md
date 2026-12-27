# Sensors (proposal)

A walk diary, scavenger hunt and campus tour count steps. A level, flight game
and camera follow tilt. A dice game, drawing tool and bug reporter detect shakes.
Maps, stargazing and surveying need magnetic heading. Readers, cameras and plant
guides use light. Calls, voice notes and audio guides use proximity. Weather logs,
hiking and flight instruments use pressure. Leave calories, undo and floor numbers
to apps. No sleep tracking, location, microphone or background collection.

## First release

Polling wakes a quiet phone. A global changed event like Battery outlives the
page. Use [scoped handles](native.md#handles) and wait for the next reading.
With no sensor, the first read gives nil immediately. End the loop then, without retrying.

```
use sensors
Sensors.open(.Light) { feed =>
  Sensors.next(feed)
}
sensors.steps() { feed => Sensors.next(feed) }
answer(Sensors.open, nil)
answer(Sensors.next, .Light(80.0), after: 1s)
answer(Sensors.next, nil)
answer(Sensors.steps, fail(.Denied))
```

`open<T>(kind: Kind, run: (Feed) -> T!) -> T!` and `steps<T>(run: (Feed) -> T!) -> T!`
give an empty handle type Feed. Only steps needs a permission. The Drip helper
`sensors.steps` uses `Sensors.has_steps() -> bool`. If absent return nil, otherwise call
the permission-gated `Sensors.steps`. `next(feed: Feed) -> Reading?!` gives one event. Kind has the first six
names below without payloads. A test answer waits with test_wait like sockets.

| Reading | Android Sensor.TYPE_ source | Fastest delivery |
|---|---|---|
| .Tilt(num, num) | GRAVITY or filtered ACCELEROMETER, roll and pitch in screen degrees | 100 ms |
| .Shake | ACCELEROMETER, two opposite peaks above 12 m/s² after removing gravity within 400 ms | 500 ms |
| .Heading(num) | ROTATION_VECTOR remapped to screen, clockwise from magnetic north 0° to below 360° | 200 ms |
| .Light(num) | LIGHT in lux | 1 s |
| .Near(bool) | PROXIMITY below min(5 cm, maximum range) | 100 ms |
| .Pressure(num) | PRESSURE in hPa | 1 s |
| .Steps(int) | STEP_COUNTER since first sample in this block, reset baseline on decrease | 1 s |

## Android 8–16

Use SensorManager.getDefaultSensor and registerListener with SensorEventListener.
Share one listener per sensor. Request 25 Hz for motion and 5 Hz for heading,
normal delay for others. Rates are hints. Emit changes only. [Steps](https://developer.android.com/develop/sensors-and-location/sensors/sensors_motion) may lag 10 s.
Keep the latest sample or one shake per feed, eight feeds max. Excess opens
or concurrent waits fail with `.Full`. Missing or refused registration gives nil.
Only steps asks for ACTIVITY_RECOGNITION from 10 via plugin.drip. Refusal or
revocation gives `.Denied`. No high rate grant (12+ limits motion to 200 Hz).

Use call.onCancel on page exit, app.whileVisible for background and a screen-off
receiver plus PowerManager.isInteractive for screen state. Unregister immediately, clear
slots and end waits with nil on hiding. Reopen on return. Android 9+ already
[restricts background readings](https://developer.android.com/develop/sensors-and-location/sensors/sensors_overview). Never log, persist or send readings. No network grant.

For smooth tilt follow [drag.x and tracks](views.md#tracks). Add a public plugin
source of Moving values bound to a mounted part, for tilt, audio meters and
stylus pressure. For example `box(rotate: sensors.roll()) { icon("plane") }`.
The renderer samples the latest angle at vsync, zero if absent. No script per
frame. Stop on detach or hide. Today's native events cannot drive tracks directly.

## Commits in order

1. Scoped feeds and light, near and pressure. Fake absent hardware, bounds and exit.
2. Tilt, heading and shake. Replay rotated axes, noise and bursts on emulator.
3. Steps. Test missing before prompt, refusal, counter reset and screen off.
4. Renderer sources. Check detach and zero script calls while tilting.
5. Check that only apps with `use sensors` carry it. Expect 8–16 kB compressed for sensors
   versus [camera's 64 KiB](camera.md), zero when unused. Measure shared renderer
   changes separately. Motion costs more power than on-change light. Only phones
   settle drift, magnetic interference, shake thresholds, step lag and drain.
