# Four plugins for the phone

Jobs at a moment, notifications, links to a place in the app and downloads that go on in the background. They live in
[samples/phone/plugins](../samples/phone/plugins) and use the [public interface](native.md) alone, with what Android has itself and no library.

- **An app that uses none of them has nothing of them**: no class, no permission, no byte in its module. `tools/apk` looks at the finished APK for that.
- **Each brings its own stand-in for tests**, a [`test answer`](spec.md#a-stand-in-for-tests). So a test of an app sees the work without a phone.
- The app in [samples/phone](../samples/phone/main.drip) uses each of them once.

| Plugin | Status |
|---|---|
| [`background`](#jobs-at-a-moment) | Works |
| Notifications | Not yet |
| Links | Not yet |
| Downloads | Not yet |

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
| `job Name(every:, at:, network:, charging:) { }` | A job. Without `every` and `at` it runs only when it's planned |
| `Jobs.plan(Remind.name, at: moment)` | Once, about then. A new moment takes the place of the last one, and `nil` takes it away |
| `Jobs.plan_exactly(Remind.name, at: moment) else ..` | To the minute, or `.Denied` when the user hasn't allowed that |
| `Jobs.open_exact_settings()` | The page of Android's settings where the user allows it |

What a job can count on:

- **It runs without the app being open**, also after a restart of the phone and after an update of the app.
- **One that fails comes again**: after 30 seconds, then a minute, two, four and so on, five hours at most. `network` and `charging` count for each try.
- **The same job never runs twice at once.** When its time comes while it runs, that run is the answer to both.
- **What was missed isn't replayed.** After a week without power, a job with `every: 6h` runs once and not 28 times. One with `at` runs once when its last time is less
  than half a day ago, and otherwise waits for the next.
- **A clock that changes ends well**: `at: 8h` is eight in the morning where the user is now, and never comes twice within half a day, also after a flight or when somebody sets
  the clock. A moment is a moment: another time zone doesn't move it, and with a new clock it comes when that clock says so.
- When a new version of the app leaves out a job, its plans go away at the first start.

What it can't count on:

- **"About" means some minutes, and more while the phone sleeps.** Android gives an app that is seldom used fewer turns.
- Before Android 12, a job that is due in deep sleep can wait until the phone wakes up for a moment by itself.
- When the user stops the app in Android's settings, nothing runs until the app is opened again. That is what this button is for.
- A phone may stop a job, and some makers do that a lot. So a job has to be one that can begin again, which `saved` and `single fn` help with.

### How it works

- **`every` belongs to Android's `JobScheduler`**, which also keeps it over a restart. It runs in the second half of each period, or the end of one and the start of the next
  could be the same minute.
- **A moment is an alarm of `AlarmManager`, which hands the job to the `JobScheduler`** when it comes. So waiting for a network, trying again and going on after a restart are
  Android's work in both cases.
- Android forgets alarms at a restart. So the plans are in a small file, and one receiver reads it after a restart, an update of the app, a new clock, another time zone and each
  alarm: it runs what is due and sets the next alarm. No script runs for that.
- **Only two alarms at a time**: the next moment, and the next exact one.
- The engine tells the plugin [which jobs there are](native.md#words-for-kotlin) after `main`.

### Decisions

| Decision | Reason |
|---|---|
| About is the default, and exact is a call of its own that can fail | Since Android 12 the user has to allow exact alarms, and Google's store only lets clocks and calendars ask. A reminder that comes four minutes late is fine for nearly all apps, and costs the battery less |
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
