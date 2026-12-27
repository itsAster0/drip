# Your first app on the release server

Start with [Weather](../samples/weather). Use the **same version of Drip** for the
`drip` program, the app's plugins and the Android build. An older program may reject
`settings` as “Only declarations can be at the top of a file”.

## Start the server

On the server, make a login and keep it private. Put [HTTPS](server.md#begin) in
front of the service on port 8087. Use your address in place of the example below.

```sh
umask 077
drip-server new /srv/drip
drip-server login /srv/drip owner > login
drip-server run /srv/drip
```

## Build once

Set the HTTPS address in [Weather.kt](../samples/weather/Weather.kt) and keep
the channel `main`. On the signing computer, from the repository root, run

```sh
cd samples/weather
drip keys main.drip
openssl pkey -in .keys/release.pem -pubout -outform DER -out .keys/release.der
```

Move `.keys/second.pem` to two offline backups. Keep `.keys/release.pem` for
signing releases. Transfer the login securely into `.keys/login`. Send **only**
`release.der` and `second.der` from that folder to the builder.

On Linux with the Android SDK, NDK, Kotlin, JDK and Rust, use the same sources
and run this from the repository root with both public files there.

```sh
samples/weather/build --unsigned release.der second.der
```

Bring back **out/weather/unsigned.apk and the entire out/weather/release/**
from that run. Put both in `samples/weather` on the signing computer. Keep
`release/app`, `release/builds` and `release/sent` together. Never regenerate
them for that APK. This command starts a fresh history and is for the first build only.

## Sign, register and install

In `samples/weather`, use the app's Android signing key. For a new app, make
one with the first command and back it up. An existing app needs its original key.

```sh
keytool -genkeypair -keystore .keys/app.jks -alias app -keyalg RSA -validity 10000
apksigner sign --ks .keys/app.jks --out weather.apk unsigned.apk
apksigner verify weather.apk
echo 'server https://releases.example.com' > release/settings
drip release main.drip AndroidManifest.xml --send
```

Confirm the preview. “Nothing has changed” is expected. This sends the existing
release 1 and registers the app. Install the signed APK. Weather's Android version
is 2.0 and its first Drip version is 1.0.

## Build another APK

A new Drip, another plugin or a permission needs a new APK. Raise `versionCode` in the manifest. On the signing computer, with the history of
all releases, run this in `samples/weather`. It says why the store is needed and writes the first release of the new build, without sending it:

```sh
drip release main.drip AndroidManifest.xml
```

Send the sources and the folder `release` to the builder, but no `.keys`. It has to have the same version of Drip. There, from the repository root:

```sh
samples/weather/build --release samples/weather/release
```

Bring back `out/weather/unsigned.apk` and sign it with **the same Android key** as before. Then `drip release main.drip AndroidManifest.xml --send`
tells the server. Phones with the old APK stay on what fits them.

## Send an edit

Change a line of text in `main.drip`. Check it and send it to a tenth of phones,
then to all. Read each preview before confirming.

```sh
drip test main.drip
drip check --ui main.drip
drip release main.drip AndroidManifest.xml --send --share 10 --note "New forecast credit"
drip channel main.drip main --share 100
drip switch main.drip notice "New forecast"
drip switch main.drip fps_button off
drip counts main.drip
```

The app listens for [changes over WebSocket](server.md#live-checks) by default. A live notice can change while the app is open.
Timed checks still run, normally 30 minutes apart. Set `delivery = Updates.Delivery.POLL` in Weather.kt for timed checks alone.
After download, **close it with Back or swipe it away from Recents, then reopen**.
Home only puts it in the background. Check the release in FPS before hiding the button.
Normal counts can take a day.

A release that fails twice before drawing goes back by itself on that phone.
To bring back the previous code for everyone, run
`drip rollback main.drip AndroidManifest.xml --send --to main@-1`.
This makes a new release. Repair the source before sending again.
