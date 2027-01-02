# Plugins for the phone

Jobs at a moment, notifications, links to a place in the app and files chosen or downloaded. They live in
[plugins/](../plugins) and use the [public interface](native.md) alone, with what Android has itself and no library.

- **An app that uses none of them has nothing of them**: no class, no permission, no byte in its module. `tools/apk` looks at the finished APK for that.
  [Which plugins an app uses](native.md#which-plugins-are-in-an-app) doesn't depend on what lies in its folder.
- **Each brings its own stand-in for tests**, a [`test answer`](spec.md#a-stand-in-for-tests). So a test of an app sees the work without a phone.
- The app in [samples/phone](../samples/phone/main.drip) uses jobs, notifications, links and downloads.
- [Calls that have to arrive](arrive.md) are a plugin on top of `background`.

| Plugin | Status |
|---|---|
| [`background`](#jobs-at-a-moment) | Works |
| [`notices`](#notifications) | Works |
| [`links`](#links) | Works |
| [`widgets`](widgets.md) | Works |
| [`downloads`](#downloads) | Works |
| [`clipboard`](#clipboard) | Works |
| [`apps`](#other-apps) | Works |
| [`pick`](#choosing-files) | Works |
| [`share`](#sharing) | Works |
| [`network` and `battery`](#network-and-battery) | Works |
| [`camera`](camera.md) | Works |
| [`sounds` and `audio`](sound.md) | Work |
| [`sensors`](sensors.md) | Works |

## Network and battery

A view uses `network.offline()` for a banner. `network.now().status` starts at `.Unknown` (no banner), then
`.None` (no default network), `.Limited` (no internet, login page or failed check) or `.Online`.
`metered` means data may cost money, even when limited. Android 8–16 report validation and cost separately.
No mode can promise the next call will work. Try it directly and handle `.Offline`.

| Mode | Cost | When it notices | Where it can be wrong |
|---|---|---|---|
| `.Fast` | Android callbacks only | When the default network or its validation changes | Wi-Fi can stay validated after losing internet |
| `.Balanced` (default) | No requests of its own | Also on a server reply, even 404 or 500. A failed connection asks Android to recheck | Android may take time. A cancellation says nothing |
| `.Accurate` | Also one request at a time to a server of the app | On return, network change, doubt and every 30 s by default (`network.interval`) in a visible `network.watch()` | A broken check server can look like a broken connection |

On an Android 14 emulator, Wi-Fi handed over to mobile data without an offline event.
From disabling data to `.None` took 1.3 to 1.7 s, and from enabling Wi-Fi to `.Online` 1.8 to 2.5 s, in three runs. Times include the commands.
With Wi-Fi still up, Accurate noticed that the server was gone after 5.4 s at a 5 s interval.
Fast and Balanced have no deadline for an isolated server failure. A recent reply from another server outweighs a failed probe.

After an online reading we allow one second by default (`network.settle`) for a replacement, even after loss, since Android cannot promise another route isn't coming.
A first reading with no network is immediate. `Network.check()` is for a retry button. A job uses `Network.read()` for Android's reading.

For accurate checks set this in `app.drip`. Choose 5 seconds to an hour. Put `network.watch()` beside the banner.
Checks share a request and respect the interval even on retry. Each failure doubles the gap, four times at most by default (`network.slower`).
The whole answer may take four seconds by default (`network.answer`). The app asks its server itself, with any plugin that answers `Http`, so everything that
holds for its other requests holds for this one. Ask for something small.

```
use network
settings network {
  mode: .Accurate
  interval: 30s
}
```

In a file of the app, say how to ask your own server. Any answer counts, also a 404. Without it, `.Accurate` works like `.Balanced` and the log says so.
All modes need only the normal `ACCESS_NETWORK_STATE` permission to read Android, and the plugin brings it.

```
use network
use http
needs Http("in.example")
on App.active { network.ask_with(() => { Http.get("/status") else fail }) }
```

`battery.now()` gives percent, charging and power saving without permissions. Jobs use `Battery.read()`.
Both plugins refresh on return. `Network.changed` sends the current reading when listening begins, then each change; both work in Drip over `os` while the app is active (use `on change` of it to react).
For changes alone, keep the first reading as a starting point and act only when the next reading differs.
Android 14 and later can [delay broadcasts](https://developer.android.com/develop/background-work/background-tasks/broadcasts)
for cached apps. We stop listening in the background on every version.

Tests use `happen(Network.changed, network.Connection { status: .Online, metered: false })`
or `battery.becomes(battery.Charge { percent: 10, charging: false, saving: true })`.
| [`unlock`](#screen-lock) | Works |
| [`sockets`](sockets.md) | Works |

## Other apps

`Apps.browser` takes an HTTPS address. `Apps.mail` writes a draft for one address, `Apps.dial` shows a number and `Apps.map` searches for a place.
Android 8–16 leave sending and calling to the user. No call permission is needed. Even with package visibility limits from Android 11,
Drip can ask directly without listing apps. If none can help, the call fails with “No app on this phone can do that”.
Use `Share.send` for a choice of apps to receive text, `Share.send_file` for a text written as a file (such as a `Replay` record), `Share.send_image` for a file that a plugin made, and `links` for links into your own app. A shared file is copied into the cache folder of `share`, up to 20 MB by default (`share.bytes`), with a random name; another app gets a read-only `content://` address for that one file, granted to the chosen app only. Old files leave when a new one is shared or after a day, and an address still works after Android restarts the app while another app reads it. The name and type are only what another app shows.
Texts passed to `Apps.browser`, `Apps.mail` and `Apps.map` allow up to 16,000 UTF-16 units by default (`apps.most`), and `Share.send` allows 100,000 (`share.most`). Both also take `most:` on a single call, or a block in `app.drip`:

```
settings apps { most: 32000 }
settings share { bytes: 50 MB }
```

## Sharing

`Share.send("Hello")` gives text to another app, and `Share.send_file("report.txt", "text/plain", words)` shares a text as a file, such as a `Replay` record of up to 20 MB by default (`share.bytes`). `Share.send_image(name, type, file)` shares a file that a plugin made. Each waits until the list of apps is there, and `title` stands above it. A shared file is copied into the cache of `share` with a random name; another app gets a read-only `content://` address for that one file, with a read permission for the chosen app only. The name and type are only for showing, never a file name. Old files go when a new one is shared and after a day. An address still works after Android restarts the app while another app reads it.

To receive from Android's Share menu, set the types that the app takes in `app.drip`:

```
use share
settings share { types: "text/plain, image/*, application/pdf"  bytes: 20 MB }

on Share.received { it =>
  text(it.text)                                      // a shared link is text
  for file in it.files {
    image(file.image, about: file.name)              // same shape as pick.Chosen
  }
  if let problem = it.problem { text(problem.message) }
}
```

- Only then does `plugin.share_android.Receive` stand in the manifest, with those types. Without `types`, none does.
- `Share.received` comes once, also when the app was closed, and not again when the phone turns. An app that receives needs an `Application` with `Home` ([native.md](native.md#a-plugin-that-wakes-the-app)).
- `it.text` is the shared text or link; `it.files` has the files, each with `name`, `mime`, `size` and a `private Image`, like `pick.Chosen`, so pictures and uploads take it. The internal name is random; the outside name is only for showing.
- Each file is copied into the app's folder away from the screen's thread, up to `share.bytes` in all for one share. On Android 10 and later, a download in the phone's Downloads is copied through a read-only stream.
- Each received file is a private copy in the app's cache, like a picked photo. The first receive in a new process clears earlier received files, including a half copy left by a crash. This run keeps received files up to 200 MB by default (`share.cache`, leaving 2 MB free via `share.reserve`), dropping the oldest first. Android can reclaim the cache sooner, so don't save the address. A script keeps one by uploading it or showing it before the app ends; it isn't for a `saved`.
- A share has at most 100 files; more is a plain error before anything is copied.
- Everything comes from a stranger: a `file://` address, an address with a user in front (`@`), an address of a provider of this app under any authority, a type not in `settings.share.types`, a stream that breaks off, one that is too large or one that never ends gives `it.problem` (such as `.TimedOut` or `.Failed("This file is too large to share")`), and the script hears it. Partial files are removed.
- In a test, `happen(Share.received, share.Received { text: "hi" })` pretends a share came; `share.ReceivedFile { name, mime, size, image }` is one file.

## Clipboard

Read only on a tap. Drip requires a focused window even on Android 8–9. Android restricts background reads from 10 and can show a paste
notice from 12. Only the first item's text crosses over, without formatting. Missing or non-text gives `nil`. Both ways allow 100,000 UTF-16 units by default (`clipboard.most`, or `most:` on `Clipboard.copy` and `Clipboard.read`, set in `app.drip` with `settings clipboard { most: 200000 }`).
On Android 8–12 show “Copied” when `Clipboard.copy` returns true. Android 13–16 show their own notice and hide the preview with `secret: true`.
Other apps can still paste it. The test answer keeps the last copy and returns true.

## Choosing files

With [`use pick`](guide/phone.md#choosing-a-photo), Android 13–16 show the system photo picker. Android 8–12 use Open Document for
photos too. All versions use Open Document for files. No storage permission is needed. Older choosers can return too many photos,
so the plugin checks the count again (up to 10 by default, `pick.photos`). Give `Pick.file` 1–16 lowercase MIME types, including wildcards like `image/*`.
A dismissal is a normal choice to leave the screen alone, so it gives `nil` or an empty list.

The plugin copies up to 20 MB per call by default (`pick.bytes`) on a worker, with up to 3 parallel copies (`pick.parallel`) and a 30 s read timeout (`pick.timeout`). The name is for display only. The size counts bytes read and the MIME type
is the provider's claim. `Chosen.image` is a `private Image`: use `image(choice.image, about: "Preview")` for pictures and [`Http.upload` or `Http.put`](uploads.md) to send it to an allowed host. Without `max_side` or `max_size`, it keeps the provider's bytes verbatim (on Android 14 without `ACCESS_MEDIA_LOCATION`, the system photo picker zeroed GPS in place while Open Document from Downloads, Files and Images kept it); passing either shrinks the photo, bakes EXIF rotation into pixels, and writes a fresh JPEG with all EXIF (including GPS) removed. The first copy in a new process clears earlier copies.
The private cache keeps this run's choices up to 200 MB by default (`pick.cache`, leaving 2 MB free via `pick.reserve`), then drops the oldest batches.
Android can reclaim the cache sooner. Don't save the address.
Change the defaults in `app.drip` with `settings pick { bytes: 50 MB  photos: 20 }`, or override one call with `limits: pick.Limits { timeout: 1m }`:

```
let chosen = Pick.file(["application/pdf"], limits: pick.Limits { timeout: 1m }) else fail
```
Android 9 and later apply a JPEG's EXIF rotation. Android 8 can show the same photo sideways.
Rotation keeps the caller in the template activity. If Android destroys the activity, a waiting call fails. After process death the app starts normally, drops the old reply and bounds
any leftover partial files with the same cache limit.

## Camera

With [`use camera`](guide/camera.md), an app embeds `camera.preview` in its own screen (with its own size, corners and Drip overlay), calls `camera.scan()` for a ready-made scanning screen (with localizable `camera.Words`), toggles the torch when `Camera.has_torch()` is true, and takes photos with `Camera.photo(facing:, max_side:, max_size:, limits:)` in the same `Photo` shape (with a `private Image`) as `Pick.photo()`. It reads QR codes (versions 1–40, L/M/Q/H, all modes; local threshold and finder search adapted from ZXing under Apache-2.0) and EAN-13, EAN-8, UPC-A and Code 128 without Google services or any outside runtime library. See [camera.md](camera.md).

## Web sockets

With [`use sockets`](guide/sockets.md), an app opens a `wss://` connection to a host listed in `needs Sockets(..)`, negotiates `permessage-deflate` compression by default (`deflate: true`), exchanges UTF-8 text (`send`/`next`) and base64-encoded binary frames (`send_binary`/`next_event`), and closes cleanly when the block ends, when no screen shows the source, or when the app goes to the background. Calling text-only `next` on a binary frame still fails with Close `1003`, unread messages pause reading at `message` (1 MB by default), and concurrent sends over the limit fail with `.Full`. See [sockets.md](sockets.md).

## Sensors

With [`use sensors`](sensors.md), an app checks hardware with `Sensors.has(kind)` without a grant, listens to `light`, `roll`, `pitch`, `shaken`, `heading`, `near`, `pressure` and `steps` only while a visible screen or top-level handler wants them (stopping when hidden or with the screen off), asks for activity recognition via `Sensors.allow_steps()` on Android 10 and later, and reads the phone's step counter since last restart with `Sensors.total_steps()`. See [sensors.md](sensors.md).

## Jobs at a moment

```
use background

job Refresh(every: 6h, network: true) { marks.get() else fail }     // about every six hours, when there is a network
job Digest(at: 8h) { write_digest() }                               // about at eight in the morning, wherever the user is
job Remind() { remind() }                                           // when somebody says so

fn remind_before(lesson: Lesson) { Jobs.plan(Remind.name, at: lesson.starts - 10m) }

test "the reminder comes" {
  remind_before(Lesson { starts: Clock.now() + 1h })
  Clock.move(1h)
  check(reminded)
}
```

| Call | Does |
|---|---|
| `job Name(every:, at:, network:, charging:, direct_boot:) { }` | A job. Without `every` and `at` it runs only when it's planned. `direct_boot: true` keeps its non-private schedule in device-protected storage |
| `Jobs.plan(Remind.name, at: moment)` | Once, about then. A new moment takes the place of the last one, and `nil` takes it away |
| `Jobs.plan_exactly(Remind.name, at: moment) else ..` | To the minute, or `.Denied` when the user hasn't allowed that |
| `Jobs.open_exact_settings()` | The page of Android's settings where the user allows it |
| `Jobs.ignoring_battery()` | Whether Android lets this app run without battery limits |
| `Jobs.open_battery_settings()` | Android's battery optimization settings (or the app's settings page), without the restricted permission |

What a job can count on:

- **It runs without the app being open**, also after a restart of the phone and after an update of the app. On a cold start it waits for
  `main` to finish within the job's time limit (nine minutes); if `main` is still running when that time runs out — such as a `main` that
  waits for something only the job does — the job fails to be tried again instead of running beside `main` or blocking forever.
- **One that fails comes again**: after 30 seconds, then a minute, two, four and so on, five hours at most. `network` and `charging` count for each try.
- **The same job never runs twice at once.** When its time comes while it runs, that run is the answer to both.
- **What was missed isn't replayed.** After a week without power, a job with `every: 6h` runs once and not 28 times. One with `at` runs once when its last time is less
  than half a day ago, and otherwise waits for the next.
- **A clock that changes ends well**: `at: 8h` is eight in the morning where the user is now, and never comes twice within half a day, also after a flight or when somebody sets
  the clock. A moment is a moment: another time zone doesn't move it, and with a new clock it comes when that clock says so.
- When a new version of the app leaves out a job, its plans go away at the first start.

What it can't count on:

- **"About" is up to 4 minutes late, also while the phone sleeps.** It's more for an app that is seldom used, [see below](#when-a-job-really-runs).
- **`every` waits while the phone sleeps deeply**, until Android wakes up for a moment by itself. In a night that can be some hours. What has to come in time is a moment.
- When the user stops the app in Android's settings, or restricts its battery use, nothing runs until the app is opened again. That is what these buttons are for.
- A phone may stop a job, and some makers do that a lot. So a job has to be one that can begin again, which `saved` and `single fn` help with.

### When a job really runs

Tried on emulators with Android 9 and 14, with the app closed. `tools/android-wakes` does all of it again, but for what is marked "by hand". The 4 and the
26 minutes are worked out from Android's rules, and a test holds them. Nobody has waited for each of these cases.

| Situation | What happens |
|---|---|
| The phone sleeps deeply | A moment comes up to 4 minutes late, an exact one within seconds. Both have the network, and `every` waits |
| The phone was off, or restarts | What was missed runs right after the start, and all that is planned stays |
| Somebody opens the app a few times a week | Up to 26 minutes late, since Android 12. Android gives such an app two alarms in an hour |
| Somebody opens it once in weeks | Up to an hour late since Android 12, and Android gives it one alarm in an hour. Exact ones still come to the minute |
| Nearly never, since Android 12 | Android gives it one alarm in a day. So the second moment of a day can wait until the next |
| The user restricts its battery use | Nothing runs, also nothing exact (by hand). What was missed runs when the app is opened |
| The user stops the app in the settings | The same, and Android forgets all jobs. They are there again when the app is opened |
| Android ends the app in the middle of a job | The job begins again, by itself. What it saved until then is whole, never half of a change |
| A new version of the app comes | All that is planned stays |
| Another clock or time zone | `at` follows the user, and never comes twice within half a day |

An emulator can't show what makers add: battery managers of their own, lists of apps that may start by themselves. They can hold back more than this. Use `Jobs.ignoring_battery()` to check Android's own exemption and `Jobs.open_battery_settings()` to send the user to battery optimization settings without declaring Google Play's restricted `REQUEST_IGNORE_BATTERY_OPTIMIZATIONS` permission.

### How it works

- **`every` belongs to Android's `JobScheduler`**, which also keeps it over a restart. It runs in the second half of each period, or the end of one and the start of the next
  could be the same minute.
- **A moment is an alarm of `AlarmManager`, which hands the job to the `JobScheduler`** when it comes. So waiting for a network, trying again and going on after a restart are
  Android's work in both cases.
- Android forgets alarms at a restart. So the plans are in a small file, and one receiver (`directBootAware`) reads it after a restart (`LOCKED_BOOT_COMPLETED`, `BOOT_COMPLETED`, `USER_UNLOCKED`), an update of the app, a new clock, another time zone and each
  alarm: it runs what is due and sets the next alarm. No script runs for that.
- **Direct Boot (`direct_boot: true`)**: jobs that opt in mirror only their non-private schedule metadata into device-protected storage so upcoming alarms are re-armed right after a restart before first unlock without touching credential-encrypted storage. Private or sealed app data never enters device-protected storage; once the phone is unlocked, normal scheduling and due jobs resume.
- **Only two alarms at a time**: the next moment, and the next exact one.
- **An alarm that is about can come late by three quarters of the time until then**, an hour at most on Android 14, and a phone that sleeps takes all of it. So the plugin asks for one so
  early that it ends 4 minutes after the moment. When Android comes sooner, it asks again. That is 7 short looks at most for a moment tomorrow, and no script runs for them.
- **Before Android 12 every moment is an exact alarm.** There it needs no permission, and Android let another one wait for up to 18 hours of a day.
- The engine tells the plugin [which jobs there are](native.md#words-for-kotlin) after `main`.

### Decisions

| Decision | Reason |
|---|---|
| About is the default, and exact is a call of its own that can fail | Since Android 12 the user has to allow exact alarms, and Google's store only lets clocks and calendars ask. A reminder that comes four minutes late is fine for nearly all apps, and costs the battery less |
| Four minutes, and not one | Each halving is one more look at the clock for each moment. Android itself waits 10 minutes with alarms that may be a little late |
| No early look for an app that is seldom used | It would take one of the few alarms that Android gives it, and then the moment itself would wait for an hour |
| `plan_exactly` plans nothing when it's not allowed | The app has to choose: ask the user, or take `plan`. Otherwise a user would trust an alarm that comes late, and nobody would have said so |
| An exact moment that the user forbids later still comes, about | Late is better than never, and Android tells no app that it was forbidden |
| One moment for each job | A name is enough to change it or to take it away. Who needs many moments keeps a list in `saved` and plans the next one in the job |
| A moment that is over is now | A reminder that was computed a second too late would be lost without a word |
| `at` is a time of day in the user's own zone | "Every morning" means the morning of whoever holds the phone |
| Never within half a day of the last run | It is one rule that answers flights, clocks and the hour that is left out or comes twice, and it needs no list of special cases |
| `every` below 15 minutes is a warning and not an error | It's Android's limit. The job works, only not as often as it says |
| No list of the jobs that run, and no way to stop one | Nobody needed it. A job reads a state and ends by itself |
| Our own file with the plans, and not WorkManager | WorkManager is a library with a database and a start of its own. What we need of it are 200 lines |
| A stopped job isn't cut off in the middle | A script that ends between two changes leaves something half done. It goes on for as long as the phone lets it, nine minutes at most |

An alarm clock or a calendar can put `USE_EXACT_ALARM` into its own manifest. Then the user isn't asked, and the store looks at the app before it's let in.

## Notifications

```
use background
use notices

let lessons = notices.Channel { id: "lessons", title: "Lessons" }

job Remind() {
  let lesson = next_lesson() else { return }
  Notices.show(notices.Notice {
    name: "lesson"
    news: "{lesson.id}"
    channel: lessons
    title: lesson.course
    body: "In room {lesson.room}"
    buttons: [notices.Button { id: "come", title: "I'm coming" }]
  }) else { return }
}

on Notices.pressed { it => if it.button == "come" { say_that_i_come() } }

test "a reminder, and the button on it" {
  Clock.move(1h)
  check(Notices.there().map(.title) == ["Compilers"])
  check(notices.press("lesson", "I'm coming"))
}
```

| Call | Does |
|---|---|
| `Notices.show(notice) else ..` | Shows it, or changes the one with the same `name`. `.Denied` when the user wants none from this app or of this channel |
| `Notices.take("lesson")` | Takes it away |
| `Notices.there()` | The `name`, `title`, `body` and `link` of those that are there |
| `on Notices.pressed { it => }` | The user pressed a button. The app doesn't open for that, and may be closed |
| `notices.press("lesson", "I'm coming")` | Only in tests: presses the button with this title, and says whether it was there |

- **One at a moment is a [job](#jobs-at-a-moment) that shows it.** So what it says is worked out when it comes: a lesson that was moved or dropped meanwhile needs no other plan.
- **`news` says what is new about it**, such as the id of a message, the day, or all that it lists. The same news under the same name makes a sound once. After that it only changes what is
  still there, or comes back without a sound after a restart or an update of the app, and stays away when the user wiped it away or pressed one of its buttons. The phone remembers the last 500 notices by default (`notices.remember`, changeable with `settings notices { remember: 1000 }` in `app.drip` or `remember:` on `Notices.show`).
- **So a job may show it each time**, without a note of its own about what it has told. It also holds when the phone stops the app right after it was shown: then the same one
  comes back later without a sound.
- **The question for Android's permission comes before the first `show`**, with the app's [own screen](design.md#asking-the-user) if it has one. `Permission.ask(Notices.show)` asks early. A job asks
  nobody, and gets `.Denied` until the user has said yes in the app.
- **A job that shows something ends well without it:** `else { return }`. With `else fail` Android would try the whole job again.
- **A tap opens the app, or the place that its `link` names**, from the plugin [`links`](#links): `link: mark_link.write(mark.course)`.
- **A button with a `link` opens the app or a place in it directly**, as a tap does, and takes the notice away. Since Android 12 a
  broadcast can't open a screen. A button without a `link` wakes the app instead, and the script hears `on Notices.pressed`.
- A pressed button takes the notice away at once, before the script runs. Then the app has some minutes for each `on Notices.pressed`, such as to send something. Since Android 12 it
  gets at least one, and the press comes again when Android stopped the app before the end.

### More about a notice

| Field | Shows |
|---|---|
| `bar: .Share(0.5)` or `.Endless` | A bar under the body, filled from 0 to 1, or one without an end |
| `timer: .Down(moment)` or `.Up(moment)` | A time that counts down to a moment, or up from it |
| `subtitle` | A word beside the app's name |
| `ends_after: 2m` | An end by itself after that time. It isn't a wipe: the same news can come back later |
| `ongoing: true` | Stays when wiped. Since Android 14 the user can still wipe it, against it |
| `chip: "5m"` | A short text in the status bar chip on Android 16, with the `POST_PROMOTED_NOTIFICATIONS` permission that the plugin adds. Older Androids ignore it |
| `direct_boot: true` | Keeps the non-private fields in device-protected storage so Android can restore the notice silently after a restart before first unlock. Never stores `secret` |

### Loudness

| Loudness | Channel in Android |
|---|---|
| `.Quiet` | Low importance: no sound, and less prominent |
| `.Silent` | Default importance, on the lock screen, without sound or vibration. Its channel has the id `{id}.silent`, because Android can't change a channel once it is there |
| `.Normal` (default) | Default importance, with sound |
| `.Urgent` | High importance: a sound, and it shows itself above what the user is doing |

### What the lock screen shows

- `title` and `body` are ordinary texts, so **the build refuses a private value in them**.
- `secret` takes one. It stands under the `body`, and **a notice with a `secret` isn't on the lock screen at all**.
- With `on_lock_screen: true` the app says that it may be there. Then the user's own setting decides: with the `secret`, or only the `title` and the `body`.
- Notices without a `secret` follow the user's setting too.
- With `direct_boot: true`, only non-private fields are saved to device-protected storage for silent restoration on `LOCKED_BOOT_COMPLETED` / `BOOT_COMPLETED`. A notice with a `secret` and `on_lock_screen: false` is never stored there, and `secret` itself is never written to device-protected storage.

### Decisions

| Decision | Reason |
|---|---|
| `news` has no default | Whoever leaves it out would find out from annoyed users: either each run of a job makes a sound, or the second reminder never comes. Only the app knows what is new |
| Which news was told is kept by the plugin, and not by the script | What a script saves and what the phone shows are two steps, and the phone can stop the app between them |
| The plugin is all in Drip, over [`os`](os.md) | What a notice looks like and does can change over the air. The APK only has what a press wakes |
| It's noted before it was shown | A stop in between brings the same one back in silence. Noted after, it could sound twice |
| Each told notice remembers whether the user wiped it | Android loses notices in a restart or an update without a word. The delete intent says the user wanted it gone; a button press or `Notices.take` does too. A notice that timed out isn't a wipe |
| Channels are in the `Notice`, and made at the first one | Nothing has to be set up in `main`, and one that is never used isn't in Android's settings |
| `.Denied` also when the user turned off only this channel | For the app it's the same: nobody will see it |
| The buttons have an `id` and a `title` | The title is translated, and Android keeps the notice while the user changes the language |
| A press waits for no job | The user does |
| A press can come twice, when the phone stops the app in the middle | The other way round it could be lost. `single fn` and `saved` help, as for [every job](#jobs-at-a-moment) |
| No text field, picture or group in it | No app has asked for one. Each is one more field, and changes nothing here |
| The small icon is the first letter of the app, unless the manifest has `drip.notice_icon` | Android wants a shape in one colour there. Of the app's own icon it would show a white square |

The icon is a line in the app's manifest: `<meta-data android:name="drip.notice_icon" android:resource="@drawable/notice" />`.

## Links

```
use links
use links.to(Mark) as mark_link
use links.to(About) as about_link

screen Mark(course: text, tab: Tab = .All) in Account { .. }
screen About(part: int = 1) { .. }

fn share(mark: Mark) { Share.send("https://marks.example.com/open/{about_link.write(part: 2)}") else { return } }

on Links.opened { link =>
  let about = about_link.read(link) else { return follow_mark(link) }
  go(about)
}

fn follow_mark(link: text) {
  let account = Account.current else { return waiting = link }      // followed after signing in
  let place = mark_link.read(link, account: account.number) else err {
    if err == .Denied { toast("This link is for another account") }
    return
  }
  go(place)
}

test "a link opens its mark" {
  Account.open("23BCE0001")
  open(Home())
  happen(Links.opened, mark_link.write(account: "23BCE0001", "Compilers"))
  check(shows("Compilers"))
}
```

| Call | Does |
|---|---|
| `use links.to(Mark) as mark_link` | Makes the next two from the inputs of the screen |
| `mark_link.write(..)` | The link, such as `main.Mark?course=Compilers&tab=All`. It takes what the screen takes |
| `mark_link.read(link) else ..` | The screen with its inputs, for `go`. It fails when the link goes to another screen, or when an input is missing or wrong |
| `write(account: .., ..)`, `read(link, account: ..)` | The same for a screen in a scope. `read` fails with `.Denied` when the link is for another account |
| `on Links.opened { link => }` | Somebody followed a link: in a browser, in another app, or on a [notice](#notifications) of this one |

- **A link holds texts, numbers, `bool`, dates, names of an `enum`, and a `new` type or a `T?` of these.** Anything else is a mistake of the build, and so is a `private` input: whoever has the
  link can read it.
- **A broken link opens the app and nothing more.** `read` fails, so nothing opens. An app that was closed begins at its start, and one that was open stays where the user was, because what they
  typed there is worth more than a link that leads nowhere.
- **Back goes to where the user was**, or to the start of the app when it was closed. Then back leaves the app, as always.
- **For an account, the link has a mark and no name or number.** The mark is made with a key that never leaves the phone. So nobody can find the account by trying all numbers, and a link for
  an account works only on the phone that wrote it. What friends send each other belongs on a screen without a scope.
- **A link only opens a screen.** Anybody can write one, so nothing may be sent, deleted or paid because of it. That needs a button on the screen.
- What other apps add to an address, such as `&utm_source=mail` or `#top`, does no harm.
- The name of the screen and of its inputs are in the link. After a new name for one of them, old links are broken.
- The app needs an [`Application` with `Home`](native.md#a-plugin-that-wakes-the-app).

### Links of the web

Notices need nothing else. For links in a browser or in a message, the owner of the app does three things:

1. **Say the address in the app's own manifest**, inside of `<application>`:

```xml
<activity android:name="plugin.links_android.WebLinks" android:exported="true" android:theme="@android:style/Theme.Translucent.NoTitleBar"
    android:launchMode="singleTask">
  <intent-filter android:autoVerify="true">
    <action android:name="android.intent.action.VIEW" />
    <category android:name="android.intent.category.DEFAULT" />
    <category android:name="android.intent.category.BROWSABLE" />
    <data android:scheme="https" android:host="marks.example.com" android:pathPrefix="/open/" />
  </intent-filter>
</activity>
```

2. **Put a file on the server** at `https://marks.example.com/.well-known/assetlinks.json`, so that Android knows that both belong together:

```json
[{
  "relation": ["delegate_permission/common.handle_all_urls"],
  "target": {
    "namespace": "android_app",
    "package_name": "com.example.marks",
    "sha256_cert_fingerprints": ["AB:CD:.."]
  }
}]
```

   It has to come over https, without a redirect, as `application/json`. The fingerprint is the one of the key that signs what users get. When Google's store signs the app, that is the store's key,
   and its console shows it. Otherwise `apksigner verify --print-certs app.apk` does.

3. **Put a page at `/open/`**, for people who don't have the app.

`adb shell pm get-app-links com.example.marks` says whether Android has found the file: `verified` is right. Without the file, the link opens in the browser since Android 12, and before that Android asks.

### How it works

- **The plugin has a small, see-through activity that takes the link.** It uncovers or opens the app as the home screen does, and once the app is there, gives it the link as an
  [event](native.md#a-plugin-that-wakes-the-app). The activity of the app never sees the link. So it can't come a second time when Android makes that activity anew, or when the user comes back to the app later.
- The link comes after `main`, so scopes that `main` opens are open.
- A link of more than 4,000 characters is dropped.

### Decisions

| Decision | Reason |
|---|---|
| The app reads each link itself, and there is no list of all places | The order, signing in first and what to say about another account differ from app to app. It's five lines, and a reader sees what a link can do |
| The build makes `read` and `write` from the screen | Both sides fit the inputs always, and a new input without a default is seen at each `write` |
| `account` has to be there for a screen in a scope | Whoever forgets it would show one student the mark that is for another, or say nothing |
| `.Denied` for another account, and also for a link without a mark | The app can tell it from a broken one. What the link was about isn't told |
| `go`, on top of what is open | Android's own way empties the app first, and then what somebody was writing is gone. Who wants that writes `open(Home())` before it. The price: who follows the same link twice goes back twice |
| No scheme of our own such as `marks://` for others | Any app can take the same one. An address with a file on the server belongs to one app |

## Downloads

```
use downloads
needs Downloads("files.example.com")

view FileRow(file: CourseFile) {
  row(gap: 8) {
    text(file.title)
    if downloads.is_done(file.id) {
      button("Open") { Files.open(file.id) else { return } }
    } else {
      button("Load") { Downloads.start("/files/{file.id}", file.id, file.title) else { return } }
    }
  }
}

view AllFiles() { if let share = downloads.progress() { progress(share, "Loading files") } }

on Files.ended { it => if it.state == .Done { tell(it.title) } }

test "a file comes, and can be opened" {
  open(CourseFiles())
  press("Load", by: "Notes")
  downloads.becomes("notes", .Loading, loaded: 50, size: 100)
  check(downloads.progress() == 0.5)
  downloads.becomes("notes", .Done)
  check(shows("Open"))
}
```

| Call | Does |
|---|---|
| `Downloads.start(url, name, title) else ..` | Begins one. Nothing happens when one with this name waits or loads already |
| `Downloads.start_public(url, name, title) else ..` | The same, into the phone's Downloads |
| `Files.remove(name)` | Cancels it, or removes the file. Of a half one nothing stays |
| `Files.open(name) else ..` | Shows the file in another app, which may only read this one |
| `downloads.all()`, `downloads.get(name)`, `downloads.is_done(name)` | What there is, with its `state`, `loaded` and `size`. For any view, and it draws again by itself |
| `downloads.progress()` | One progress for all that wait or load, from 0 to 1, or `nil` |
| `on Files.ended { it => }` | One is done or has failed. The app may be closed, and doesn't open for it |
| `downloads.becomes(name, state)` | Only in tests: what the phone would have done meanwhile |

Both begin with three values, and take the rest by name:

| Input | Says |
|---|---|
| `to: .Private` | Only this app can ever read the file. Without it, it's in the app's folder. Not for `start_public` |
| `file_name: "Marks.pdf"` | What another app shows. Without it, the `title` with the type that the server says |
| `headers: ["X-Course": id]` | For every server that has a part in it |
| `secret_headers: ["Authorization": key]` | For the first server alone |
| `types: ["application/pdf", "image/*"]` | Check the server’s Content-Type before writing, even on resume. Case and parameters do not matter. Missing or different types fail once and leave no file. For `application/octet-stream`, or none, the end of the name that the server proposes tells the type. An empty list accepts anything |
| `query: ["ticket": token]` | Private fields for the first request only. Leave these names out of the address |
| `cookies: jar` | What [`Http`](native.md#cookies) gave in `page.cookies`, for files behind a sign-in. Those that fit the address go to the first server alone. The text of a `Cookie` header is a mistake |
| `form: ["id": id]` | Makes it a `POST`. For the first server alone |
| `on_mobile: false` | Waits for a network that costs nothing |
| `roaming: true` | Loads abroad too |
| `charging: true` | Waits for the charger |
| `notice_done: true` | Leaves a notification that opens the file |
| `limits: downloads.Limits { tries: 20 }` | Overrides `downloads` settings (timeouts, redirects, retries and update rates) for this download; kept across restarts |

| Place | Who can read it | When the app is removed |
|---|---|---|
| `start` | This app. Up to Android 10, also apps that may read all files | Gone |
| `start` with `to: .Private` | This app | Gone |
| `start_public` | The user finds it with the files of the phone, in `Download/<name of the app>`, and can give it to any app. Up to Android 10, also apps that may read all files | Stays |

- **They go on when the app closes, after a restart of the phone and after an update of the app.** Without a network they wait for one.
- **After a break they go on where they stopped**, when the server gives a strong `ETag` or a `Last-Modified` date (sent back in `If-Range`) and supports `Range`. Otherwise the file begins anew, also when somebody has deleted the half one. It's done only when all of it is there.
- **Rate limits and busy servers are respected:** when a retryable status (`429`, `503`, and other `5xx`/timeout codes) includes a `Retry-After` header (delta-seconds or HTTP-date), the plugin waits for that delay (capped at one hour) instead of hammering with the fixed retry backoff.
- **One with a `form` is sent once.** When it breaks off after that, it fails, because the server may have done something already.
- **A server may send the download on**, up to five times by default (`downloads.redirects`), to servers that `needs` names, and only with `https`. Anything else fails.
- **The script has a name and never a path.** The name is its own, such as the `id` of the file, so it can be in a `saved`.
- The user sees a notification with the progress, and can cancel it there. That's the same as `Files.remove`. Since Android 13 it needs the user's yes to notifications, which an app asks for with [`notices`](#notifications). Without it they load all the same.
- **`start_public` needs a permission up to Android 9.** The app's manifest says so with `android:maxSdkVersion="28"`, and `drip release` shows the line. The user is asked at the first use, and a no is `.Denied`.
- An event can take some minutes when the app is closed. Longer work belongs in a [job](#jobs-at-a-moment). It can come a second time when the phone goes off in the middle of it.

Timeouts, redirects, retries, update rates, `http_engine` (Android's Chrome-based HTTP stack, off by default) and `foreground` (foreground-service fallback for aggressive OEM battery killers, off by default) have defaults in `plugins/downloads.drip` (15 s connect, 30 s wait, 5 redirects, 10 tries, 500 ms open-app poll). Change them in `app.drip`, or pass `limits: downloads.Limits { ... }` per download:

```
settings downloads { tries: 20  wait: 1m  poll: 1s  foreground: true }
```

Setting `foreground: true` in `app.drip` merges `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_DATA_SYNC` and `plugin.downloads_android.LoadsForegroundService` (`dataSync`) into `AndroidManifest.xml` during `drip native` (and `drip release` checks them). Leaving it `false` adds no permissions or services to the app.

### When a download fails

`Files.ended` and `Files.all()` give the same `why`, even after a restart. It is `nil` unless the state is `.Failed`.
A clinic that serves a sign-in page instead of a PDF can ask the user to sign in again.
Remember the name until the next screen opens. After sign-in, call `Downloads.start` again with that name and the new ticket.

```
fn sign_in_again(file: downloads.Download) -> bool {
  let why = file.why else { return false }
  if let .Status(code) = why { return code == 401 || code == 403 }
  return why == .WrongType
}

fn retry(ticket: private text) -> nil! {
  Downloads.start("/report", "report", "Lab report", query: ["ticket": ticket], types: ["application/pdf"]) else fail
}
```

For `.NoSpace`, ask the user to free space. For `.Other`, offer a retry.
In a test use `downloads.becomes("report", .Failed, why: .Status(403))`.

### Decisions

| Decision | Reason |
|---|---|
| A downloader of our own, for all of them, and not Android's `DownloadManager` | `DownloadManager` follows a server to any other, sends `cookies` and headers along each time, and tells nobody. So nothing private could be loaded with it, and no `needs` would hold. It also can't send a form, or write where only the app can read. Two ways would have to behave the same in each case, so there is one |
| What that costs | 20 KB more to download, 38 KB once it is unpacked. A notification needs the user's yes since Android 13. Before Android 14, a phone gives it about ten minutes at a time, and it goes on from there after a while. Some makers let apps in the background wait longer than Android's own parts |
| Android's `JobScheduler` runs each one | It keeps them over a restart, and knows the network and the charger. Since Android 14, one that begins while the app is open is a job of the user, which may take as long as it needs |
| `start_public` is a function and no value of `to` | A permission belongs to a [function](design.md#what-a-plugin-needs-from-the-phone). So only an app that uses it has the permission, and only there the user is asked |
| What is private goes to the first server alone, and not even back to it from another | Otherwise one open redirect would give away a session. And an address that another server picked could do something in the user's name |
| `Authorization` in `headers` is an error | `headers` go to every server. The mistake shows at the first try, and in tests |
| What is private is in a file of the app until the download is over | It has to begin again when the app is closed. The file is sealed in the internal folder that no backup has, and is deleted at the end. The list of downloads doesn't have it |
| `why` has four cases | They are what an app does different things for: sign in again, free some space, or offer to try once more. The address and what the server wrote are in none of them, and not in the log |
| Ten tries without a new byte by default (`downloads.tries`), and then it fails | Android waits longer before each one, so that is about two hours. A 404 fails at once, and a server that has too much to do is asked again |
| A file name is cleaned | No `/` leads out of the folder, no dot hides it, and no character turns around how its end is shown. It has at most 180 bytes, and is cut between two characters. The name that a server proposes doesn't count, only its end when the server doesn't say what the file is |
| Two files with one name are two | In the app's folder each has a folder of its own. In the phone's Downloads the second is `Marks (1).pdf`. A half one is not to be seen there |
| The app looks twice a second by default (`downloads.poll`) how far it is, while it's open | While it's closed, nothing looks |
| Two effects, `Downloads` and `Files` | What names a host is asked for one with [each call](spec.md#effects). Opening and removing a file have no address, so they are in an effect without one |
| There is always a notification while it loads | The user sees what uses the network. Without one, Android wants a permission of its own |
| Whether it says something at the end is up to the script | Whether a finished file is news, only the app knows |
| One `remove` for a half file and a whole one | For the user it's the same: the file is gone |
| No pause | Cancel and begin again is what there is |

## Screen lock

With `use unlock`, `Unlock.ready()` checks for a PIN, pattern or password without asking.
`Unlock.ask("Delete this notebook")` gives `true` only on confirmation, `false` on refusal or interruption and `nil` without a lock.
Keep the reason to one line of at most 200 UTF-16 units. On error stay locked.
A second request while one is open gives `false`. An answer after two minutes no longer counts by default (`unlock.wait`, set in `app.drip` with `settings unlock { wait: 1m }` or `wait:` on `Unlock.ask`).
See [how to ask again on return](guide/plugins.md#locking-a-screen).

Android 8 opens the system credential screen. Android 9 and 10 offer a biometric with a button for that screen.
Android 11–16 allow a biometric such as face or fingerprint or the screen lock together.
Only apps using the plugin declare the normal permission `USE_BIOMETRIC`. Android asks for no permission at runtime.

This can stop someone holding an unlocked phone. Anyone who knows its PIN or has an enrolled finger can pass.
It encrypts nothing, leaves `private` unchanged and can be bypassed on a rooted phone. The server still checks account rights.
