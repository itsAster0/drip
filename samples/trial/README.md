# Drip trial

An Android app to try Drip on a phone. Install [drip-trial.apk](drip-trial.apk). It needs Android 8 or newer.

| Example | Written in Drip |
|---|---|
| The kit | [kit.drip](../../android/demo/kit.drip) |
| 10,000 rows | [demo.drip](../../android/demo/demo.drip) |
| Attendance | [attendance.drip](../../docs/examples/attendance.drip) |
| Sign in | [signin.drip](../../docs/examples/signin.drip) |
| Expenses | [expenses/main.drip](../expenses/main.drip) |
| News | [news/main.drip](../news/main.drip) |
| Habits | [habits/main.drip](../habits/main.drip) |
| Timer | [timer/main.drip](../timer/main.drip) |
| Shop | [shop/main.drip](../shop/main.drip) |

- News loads the Hacker News front page from `hn.algolia.com` over HTTPS (`http_android`) and keeps an offline copy. All other apps work offline; Sign in takes any name and password, and the code is 123456.
- [Trial.kt](Trial.kt) is the start page, made of normal Android views. Each app runs in its own engine with its own saved folders.
- **"Speed test"** measures this phone in about half a minute, for a screenshot or "Copy". [Speed.kt](Speed.kt) sends nothing and keeps nothing.
  - *Scripts*: [speed.drip](speed.drip), timed by the engine on its own thread. Two rounds warm up, and the middle one of the next seven counts.
  - *Opening*: from before the engine is made until the first frame goes to the screen. Android's own start of an activity isn't in it, and News gets no page. The first time, nothing is saved yet.
  - *Scrolling*: a frame is late when it took longer than Android gave it, or before Android 12 longer than the screen shows one.
  - A new app is slower until Android has compiled it, some time after it was installed. Battery saver and heat stand on the page.
- After a crash, the start page shows what happened.
- `samples/trial/build` makes the APK again, and `samples/trial/build android-arm32` one for old phones with 32 bits. Most phones with 64 bits run that too, except the newest. Its key is made on each computer, for trying things only. So remove the installed app first when the APK comes from another computer.
