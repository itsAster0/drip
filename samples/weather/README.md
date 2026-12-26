# Weather

See the day where you are, from dawn to night, on Android 8 or newer. The [older trial APK](weather.apk) predates updates. Build the current app below.

- It asks once for your rough location. With a no, it shows Lisbon, and "Use my location" asks again.
- Temperature, rain, wind, clouds, sunrise and sunset are those of the hour under the sun. They come from [Open-Meteo](https://open-meteo.com), which needs no key and gets the place to about a kilometre. The last report stays for two days without a network.
- Clouds, rain, snow, fog and thunder are in the picture when they are in the report.
- Drag the sun along its line, or tap **Play** to see 24 hours go by. A tap on the clock goes back to now.
- **FPS** shows the Android app version, running Drip release, frames in the last second, usual and slowest frame times and late frames.
- The town, the sky and the line are drawn in Drip with `canvas`, without a picture or a font: [town.drip](town.drip), [sky.drip](sky.drip), [main.drip](main.drip). [forecast.drip](forecast.drip) has the weather.

The numbers of the panel come from Android itself (`FrameMetrics`). The plugin [frames_android](plugins/frames_android) collects them on a thread of its own, so that counting doesn't slow down the frames it counts. It stops when the panel is closed.

## Updates in 2.0

[Weather.kt](Weather.kt) shares one engine between the screen and jobs. The server build
checks `main` for signed updates after the first screen. Close with Back or swipe away
from Recents and reopen to run a download. Home keeps the current release.

- [Switches](../../docs/guide/switches.md) are checked with updates, at most hourly while running.
  An empty `notice` shows nothing. A new one appears as soon as it arrives.
  Turning off `fps_button` hides FPS on the next start.
- [Counts](../../docs/guide/counts.md) sends starts, bugs, crashes and recoveries
  with an id that changes monthly, without asking first. No forecast or location goes into counts.
- [Location](plugins/place_android) and [HTTP](plugins/http_android) fetch the forecast independently of updates.

## Build

From the repository root, `samples/weather/build` makes a trial APK with local keys
and no release server. Add `android-arm32` for 32-bit phones. A trial signed with a
different key requires a fresh install, which loses saved data.

For the first server build, follow [Your first app](../../docs/first-app.md).
`samples/weather/build --unsigned release.der second.der` leaves the aligned APK and
its matching release history in `out/weather`. Keep the private keys on the signing computer.
