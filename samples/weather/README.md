# Weather

One screen: the day where you are, from dawn to night. Install [weather.apk](weather.apk). It needs Android 8 or newer.

- It asks once for your rough location. With a no, it shows Lisbon, and "Use my location" asks again.
- Temperature, rain, wind, clouds, sunrise and sunset are those of the hour under the sun. They come from [Open-Meteo](https://open-meteo.com), which needs no key and gets the place to about a kilometre. The last report stays for two days without a network.
- Clouds, rain, snow, fog and thunder are in the picture when they are in the report.
- Drag the sun along its line, or tap **Play** to see 24 hours go by. A tap on the clock goes back to now.
- **FPS** opens a panel that lies over the screen: frames in the last second, how long the usual and the slowest one took, and how many were late.
- The town, the sky and the line are drawn in Drip with `canvas`, without a picture or a font: [town.drip](town.drip), [sky.drip](sky.drip), [main.drip](main.drip). [forecast.drip](forecast.drip) has the weather.

The numbers of the panel come from Android itself (`FrameMetrics`). The plugin [frames_android](plugins/frames_android) collects them on a thread of its own, so that counting doesn't slow down the frames it counts. It stops when the panel is closed.

What is native here:

| Plugin | Asks Android for |
|---|---|
| [frames_android](plugins/frames_android) | How long each frame took |
| [place_android](plugins/place_android) | The rough location and the name of the town |
| [http_android](plugins/http_android) | The web, as in the News sample |

[Weather.kt](Weather.kt) only opens a window for the engine.

`samples/weather/build` makes the APK again, and `samples/weather/build android-arm32` one for old phones with 32 bits. Most phones with 64 bits run that too, except the newest. Its key is made on each computer, for trying things only. So remove the installed app first when the APK comes from another computer.
