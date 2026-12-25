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
- After a crash, the start page shows what happened.
- `samples/trial/build` makes the APK again. Its key is made on each computer, for trying things only. So remove the installed app first when the APK comes from another computer.
