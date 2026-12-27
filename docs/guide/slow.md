# Keeping the screen smooth

While an app is developed, Drip warns when one run of the engine's thread takes 16 ms or more, including drawing and layout:

- `the tap on "Load" held up the screen for 42 ms, at main.drip:12: use a worker fn`

The warning appears in the phone's log under tag `drip`, in `tools/android-edit` on your computer, and in `drip profile` when a step is already over 16 ms on a computer. It warns once for each place until the next edit. A release for a store has none of it.

## Ways out

| Warning says | What to do |
|---|---|
| `use a worker fn` | Move pure loops, json decoding, sorting or searching into a `worker fn` (`drip guide workers`). It runs on another thread while taps and scrolling go on |
| add `wait(1ms)` now and then | A loop that changes `state` can't run in a worker. Pause briefly every few hundred turns so frames and taps get a turn. Keep each pause between whole steps, never half way through a change |
| `load less at once` | Ask the server for a page of rows, or filter and trim inside the `worker fn` before returning its copy to the screen |
| use `list` in place of a loop in a `column` | A `for` loop inside a `column` draws and measures every row at once. `list` only draws the rows near the screen |

```
type Row { key id: int, name: text }

state rows: [Row] = []
state done = 0

worker fn build(count: int) -> [Row] {
  var all: [Row] = []
  for i in 0..count { all.push(Row { id: i, name: "Row {i}" }) }
  return all
}

fn count_in_pieces(limit: int) {
  for i in 0..limit {
    done += 1
    if i % 500 == 0 { wait(1ms) }
  }
}

screen Home() {
  column(height: .fill) {
    button("Load") { rows = build(500) }
    list(rows) { row => text(row.name) }
  }
}
```

- **Drip never pauses a loop by itself.** Splitting a loop without being asked could let another tap see state that is only half updated.
- **A busy phone or garbage collection does not trigger the warning.** Drip measures only the engine thread's own CPU time and subtracts heap cleanup.
- **`drip profile` finds the exact lines.** Run `drip profile main.drip "a test"` to see script time, layout time and allocations for every step.
