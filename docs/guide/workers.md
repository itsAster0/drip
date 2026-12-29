# Workers

A `worker fn` works something out on another thread. Taps and drawing go on meanwhile.

```
type Item { key id: int, name: text }

worker fn sorted(items: [Item]) -> [int] { items.sort(.name).map(it => it.id) }

state order: [int] = []

fn arrange(items: [Item]) { order = sorted(items) }

test "it gives the places in their order" {
  arrange([Item { id: 1, name: "Pear" }, Item { id: 2, name: "Apple" }])
  check(order == [2, 1])
}
```

- **The call may pause**, as one of an effect. So call it in an event and not while drawing. `together(f(), g()) else fail` runs two at once, and `timeout(5s) { f() }` ends one that takes too long.
- **It only works something out:** it can use inputs, each `let` of a file and other functions like it, `log` and `span`. No state, no effects, no clock and no random numbers: pass them in.
- **It gets copies and gives copies.** So `back == sent` is false for a record, and what one side changes the other never sees. Only what `saved` can keep can go there.
- **Copying takes time too, on the thread of the screen.** Use it where the work is large and what goes there or comes back is small, such as reading a long json text. A
  list of records that is only searched or sorted is faster without it.
- **A bug in it ends the event that called it.** So do more than 64 calls that wait, and more than 64 MB in all workers together.
