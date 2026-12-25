# Weather

One screen: a day in Lisbon, from dawn to night. Install [weather.apk](weather.apk). It needs Android 8 or newer. The weather is made up, and nothing goes over the network.

- Drag the sun along its line, or tap **Play day** to see 24 hours go by.
- **FPS** opens a panel that lies over the screen: frames in the last second, how long the usual and the slowest one took, and how many were late.
- The town, the sky and the line are drawn in Drip with `canvas`, without a picture or a font: [town.drip](town.drip), [sky.drip](sky.drip), [main.drip](main.drip).

The numbers of the panel come from Android itself (`FrameMetrics`). The plugin [frames_android](plugins/frames_android) collects them on a thread of its own, so that counting doesn't slow down the frames it counts. It stops when the panel is closed.

`samples/weather/build` makes the APK again. Its key is made on each computer, for trying things only. So remove the installed app first when the APK comes from another computer.
