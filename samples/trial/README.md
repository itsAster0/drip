# Drip trial

An Android app to try Drip on a phone. Install [drip-trial.apk](drip-trial.apk). It needs Android 8 or newer.

| Example | Written in Drip |
|---|---|
| The kit | [kit.drip](../../android/demo/kit.drip) |
| 10,000 rows | [demo.drip](../../android/demo/demo.drip) |
| Attendance | [attendance.drip](../../docs/examples/attendance.drip) |
| Sign in | [signin.drip](../../docs/examples/signin.drip) |

- The app may not use the internet, and all data is made up. Sign in takes any name and any password. The code is 123456.
- [Trial.kt](Trial.kt) is the start page, made of normal Android views. The plugin [stand_in](../../android/demo/plugins/stand_in) gives the made-up answers.
- After a crash, the start page shows what happened.
- `samples/trial/build` makes the APK again. Its key is made on each computer, for trying things only. So remove the
  installed app first when the APK comes from another computer.
