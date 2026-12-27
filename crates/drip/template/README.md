# My app

An app for phones, written in [Drip](https://github.com/itsAster0/drip).

| Command | Does |
|---|---|
| `mise trust` and `mise run drip-install` | Gets the Drip that this app uses, once after cloning |
| `mise run test` | Finds mistakes, runs the tests, and looks at the screens on other phones |
| `mise run apk` | Builds `app.apk`, to try on a phone |
| `mise run drip-update` | Goes to the newest Drip and says what is new |
| `drip plugin` | Lists, adds (`add`), checks (`status`) and updates (`sync`) Drip's plugins |

`main.drip` is the app, `plugins` what it can use of the phone (tracked in `drip.plugins`), and `android` the window that Android opens for it. `drip.commit` names the
Drip that it's built with, so every computer builds the same.

This needs [mise](https://mise.jdx.dev), [Rust](https://rustup.rs), and for the APK the Android SDK with its NDK, in `ANDROID_HOME` or where
Android Studio puts it.

## The APK

It's signed with a trial key that `mise run apk` makes in `.keys`. Git never sees that folder. Android refuses an app that was signed with
another key until the one before is removed, so an APK from another computer doesn't install over yours.

GitHub builds one at each push too, as `.github/workflows/apk.yml` says. To sign it with your key, run this once:

    base64 < .keys/trial.jks | gh secret set TRIAL_KEY

For the store and for updates over the air, `drip help release` and `drip guide release` say more.
