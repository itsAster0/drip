# Changing a value without a release

Copy `switches.drip` and the `switches_android` folder from `plugins` into the app's plugins.
Give each value a name, a type and a default. A wrong name stops the build.

```
use switches
use switches.of(Flags) as flags
use switches.live(Alerts) as alerts

type Flags { heading: text = "Stops" }
type Alerts { paused: bool = false }

screen Home() {
  column {
    text(flags.heading())
    if alerts.paused() { text("Orders paused") }
  }
}

fn main() { open(Home()) }

test "a look between two starts" {
  earlier { happen(Switches.changed, ["heading": .Words("Harbour")]) }
  check(flags.heading() == "Harbour")
  happen(Switches.changed, ["paused": .Flag(true)])
  check(alerts.paused())
  check(flags.heading() == "Harbour")
}
```

- `of` reads the last answer at the start. The heading stays put even when the phone turns or the app comes back.
  Pass the value to a worker as an input.
- `live` changes when the answer arrives. Reading it twice in an event gives the same value until the event waits.
  Read it again after a wait if it still matters.
- Use `bool`, `int`, `num`, `text` or an enum without inputs. Names are shared by the whole app.
  A missing name, another type or an unknown case gives the default in this release.
- After showing the first screen, the phone asks the release server with each look for updates.
  A share and a rule are checked on the phone. Without a server, or on a failed look, the last good answer stays.
  A good empty answer clears it. To leave a value behind when the server is gone, ship a fresh name.
- `settings switches { every: 6h  wait: 15s }` in `app.drip` asks less often while the app stays in memory (`switches.every`) and changes the 10 s timeout (`switches.wait`). A new start always asks.
- In a test, send the whole answer as above. Other cases are `.Whole(12)`, `.Number(1.5)` and `.Choice("main.Order", "Recent")`.
  To try another service, write an answer for `Switches`. The first `begin()` says that the running release uses it.

## On the release server

Send a release that declares the switches. Open the app's **Switches** page or use the same login with these commands.

- `drip switch app.drip` lists the defaults by release, the current value, who gets it and what is waiting. Add `--json` for a program.
- `drip switch app.drip paused on --share 10 --for "android 12.."` pauses orders for about one in ten matching phones.
- `drip switch app.drip paused --share "50, 100 after 6h"` keeps that rule. Add `--steps "mon-fri 9-17 UTC"` to limit automatic steps.
- `drip switch app.drip heading "Harbour" --at "2027-01-04 09:00 UTC"` waits until that time. Choose a future time within 90 days.
- `drip switch app.drip heading --cancel` takes back the waiting change. The current value stays.
- `drip switch app.drip paused --stop` clears the value, its plan and any waiting change. Each release uses its own default again after a good look.

Read the preview before saying yes. A phone outside the share or rule uses its default.
The same switch applies across channels. An old release with a different type or an unknown enum case keeps its default.

**Anyone can read or change these values on their own phone.** Keep secrets out of them.
Check permissions and charges on the service itself.
