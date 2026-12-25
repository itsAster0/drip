# Workers

A `worker fn` runs pure Drip on a background thread, so heavy parsing or sorting doesn't hold up taps or frames.

```
type Item { name: text }

worker fn rename(item: Item) -> Item {
  item.name = "Copied"
  return item
}

test "a worker gets and gives back a copy" {
  let sent = Item { name: "Original" }
  let back = rename(sent)
  check(sent.name == "Original" && back.name == "Copied" && back != sent)
}
```

- **Pure inside:** a `worker fn` can read top-level `let` constants and call pure functions, `log` and `span`. It cannot read or change `state`, `saved` or `source`, cannot be `in Scope`, and cannot pause.
- **Pauses at the call:** calling a `worker fn` may pause, so it cannot run while drawing, and other events run meanwhile. `let a, b = together(f(), g()) else fail` runs several worker calls at once.
- **What a script gets back is a copy:** for records, `back == sent` is `false`, and changing a field on one side never changes the other. Only copyable types (the same ones `saved` allows) can cross the border.
- **When a worker does not pay off:** copying 10,000 records across threads takes longer on the engine thread (1.6 to 3.7 ms) than filtering or sorting them directly (0.4 to 1.0 ms). Use a worker when the input or result is small compared to the work, such as `json.decode` on a large response.
- **Limits and bugs:** worker threads start lazily (none if the app uses no workers, at most 4 threads, sharing a 64 MB memory budget). A bug in a worker stops the event that called it. Calling past 64 waiting jobs or past the shared memory budget is a bug at the call line.
