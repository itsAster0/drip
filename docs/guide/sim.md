# Search for bad timing

`drip sim stops.drip` starts from an app's tests and runs them in many other orders to find timing, order and restart bugs. It runs only on the computer: a phone gets no byte of it. Pass a test name to narrow it, `--seed` to replay one run, `--runs` and `--time` to change how long it searches (use `--time 0` in CI to run every run), `--replay` for where to save replay files, and `--json` for tools.

```
use http
needs Http("bus.example.com")

state sent = false

fn send_note() {
  if sent { return }
  Http.post("/notes", form: ["text": "hi"]) else { return }
  sent = true
}

screen Notes() { button("Send") { send_note() } }

always "sent at most once" {
  check(calls(Http.post) <= 1)
  check(!shows("NaN"))
}

test "sends a note" {
  answer(Http.post, http.Page { status: 200, body: "ok" })
  open(Notes())
  press("Send")
}
```

Use `test env` for build values. Simulation uses the app's limits and plugin settings, including computed overrides. It delivers memory warnings after cleanup, as on a phone.

## What it disturbs and what it finds

| Perturbation | What it does |
|---|---|
| `slow` `order` | Holds effect answers for 50ms to 30s and delivers later open calls first |
| `fail` | Fails a `T!` or `T!E` call before the test's `answer` runs, or after it ran with its reply lost |
| `tap` `back` | Taps visible enabled controls again mid-request or after an error, and presses system Back |
| `away` `kill` | Sends `Background`, `Online`, `Renderer` and `Active`, or drops the VM and restarts `main` from `saved` |
| `clock` `phone` | Jumps wall `Clock.now` forward or back, or changes size, dark mode, letters, RTL and language |

| Fault | What it means |
|---|---|
| `bug` | A bug in app code, such as reading past the end of a list |
| `hang` | A task waits with nothing that can wake it, also when the test waits in a `wait(until: sent)` that nothing makes true, a screen stays blank, or an event hits the pause limit |
| `loop` | The same source or call with the same inputs asks 6 times in a row with no user action or timer between them |
| `saved` | After `kill`, `saved` fails to open or can't be read |
| `stuck` | A screen goes blank (not via root `back`) or an overlay stays open after trying Back and every control on it |
| `always` | An `always` block's `check` became false |

- An `always` block runs after every event or step once the script pauses and the screen is drawn, never mid-event. It may read top-level `state`, `saved`, `source`, `shows` and `calls`, and call pure functions. It cannot pause or change state.
- Every finding is shrunk to the smallest sequence of steps that still triggers it, and written as a `drip replay` file when the test runs `main` with real effects. Nothing `private` appears in steps, check sides, `--json` or replay files.
- Put optional settings in `sim.txt` beside the app: `runs`, `time`, `steps`, `faults`, `checks`, `tests` and `seed`. CLI flags override `sim.txt`.
- To accept one finding on purpose, write `// sim: loop ok, intentional poll` on that line or on the line above it. A comment without a reason is ignored.
- A plugin can add a `pub fn` taking `Sim` to narrow simulated errors with `s.errors` or add typed events with `s.event`. It runs only in `drip sim` and is dropped from phone builds.

## What it doesn't find

- **Across a restart:** after `kill`, the restarted app begins in a fresh VM, so `calls` and non-`saved` fake server state in tests start from nothing; a second send after a restart is not caught by `always`.
- **Outside the engine:** iPhone, real threads, native plugin code, and automatic lowering on small phones.
- **Untested flows:** screens and branches that no test reaches are not searched.
