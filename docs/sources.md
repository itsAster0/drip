# Sources in a module

How a [`source`](spec.md#sources) becomes part of [the module](module.md), what the [engine](live.md) does with it, and what
merging costs. **No new instruction:** a source is states, one function that fetches, and an entry that says which is which.

**The script fetches and merges. The engine decides when.**

## New in a module

| Part | Holds |
|---|---|
| `sources` | One entry for each source, with the numbers of the start and the states below |
| `Scope.many` | Of this kind, many can be open at once. A source with inputs has one, and its key is the inputs |

| In an entry | Types | |
|---|---|---|
| `fetch` | Takes only its scope. Gives a `T!` | Fetches, merges, and sets `value` and `error` |
| `value` | Any | An empty list or map at first, or a `T?` |
| `updated` | Bool, Int | A `time?`. The engine sets it |
| `old` | Bool | `is_old`. `expire()` sets it, and so does the engine |
| `loading` | Bool | `refresh()` sets it, and so does the engine |
| `error` | Any | Why the last fetch failed. Only the script uses it, but a screen that shows it shows the source |
| `fresh` `keep` | Int | How many milliseconds, when the source has them |
| `seen_updated` `seen_loading` | Bool, Int; Bool | Quiet copies of `updated` and `loading` for `x.state`, made only when `x.state` is read somewhere in the app |
| `changed` | Starts | Each `on x.changed`, which takes only its own scope |

All of these but `changed` are in one kind of scope. `value`, `updated` and `old` are saved in a `saved source`.

`check` looks at the types and scopes of an entry. That makes it safe: the engine writes only a Bool, an Int, and zero, which is a
value of every type.

## What the language becomes

| In the language | In the module |
|---|---|
| `x.value`, `.error`, `.updated`, `.is_old`, `.loading` | `GetS` |
| `x.state` | `GetS` of copies of `updated` and `loading` that don't show the source |
| `seats(bus)` | `Open` of its kind. It finds the place for these inputs or makes it, closes no other, and counts as no change. So code that draws may do it too |
| `x.refresh()` | `loading = true`. When the event pauses or ends, the engine starts the fetch, or lets the one that runs go on |
| `x.expire()` | `old = true` |
| `x.get()` | The value when there is one that isn't old. Otherwise `Single` of `fetch`, which joins one that runs |
| `answer(x, value)`, `answer(seats(1), value)`, `answer(seats, value)`, `answer(seats, bus => value)` | Sets `value`, and `updated` to `false, 1` (or `false, 2 + ver` for a catch-all). That says that it was given by hand: it's never old and never fetched. An exact `answer(seats(1), ..)` always takes priority over a catch-all `answer(seats, ..)` |
| `fresh for`, `keep for` | A state. When it's worked out, a start with `after` sets it again |
| `on x.changed`, `on seats(1).changed`, `on Account.courses.changed` | A start that takes a list of changes out of a hidden state, where `fetch` put them. The state is in the scope of the `on` |

**Why `refresh()` sets a state:** the screen shows that it's loading in the same moment, and `else undo` takes it back like
anything else.

**Looking at a source without fetching:** `x.state.loading` and `x.state.updated` give the state as it is. The compiler adds quiet copies of `updated` and `loading` to the module for this field, only when the app reads `.state`. They aren't among the cells that show a source, so reading them in a view draws again when it changes but starts no fetch. `value`, `error`, `updated`, `is_old` and `loading` still show the source as before.

## What the engine does

It learns the time from `tick`, which the app calls before everything else that comes from outside, and when `next_tick` asks for
it. It learns from [what the views read](views.md#which-sources-a-screen-shows) whether a screen shows a source, and from `online`
that the network is back.

- **`loading` is always the truth.** After each event it's true exactly when a fetch runs, also after a bug, a cancel or
  a new version.
- **Old** is what was expired, what is older than `fresh`, and what came from the future, because the clock was set back. Without
  `fresh`, everything is that wasn't fetched since the app opened. What was never fetched isn't old: there is nothing yet.
- **It fetches** what is shown and is old or was never fetched, and what `refresh()` asked for. Nothing else. What only a screen under
  another one shows isn't fetched before that one is seen again. When several fetches wait together (including in `flow.limited`),
  what is shown on the open screen or waited on by `get()` goes ahead of covered screens and background `refresh()` calls.
- **After a failure** it waits 1 to 2 seconds (half to full, chosen at random), then twice as long each time, up to 2.5 to 5 minutes. The network coming back, or showing it again,
  ends the wait. `refresh()` never waits, and `expire()` changes nothing about it. When the clock was set back, the wait counts from that time, so it never gets longer.
- **When no open screen shows it any more**, the fetch is cancelled, unless a `get()` waits for it. The state stays.
- **After a good fetch** it sets `updated`, and `old` to false. When the script said `expire()` while the fetch ran, it stays old and
  is fetched again: the answer may be from before the change. A fetch that failed or was cancelled takes that `expire()` with it.
- **Older than `keep`:** `value`, `updated` and `old` become zero, also on the phone. That happens at a `tick`, shown or not (also while
  its scope is closed), and when a scope opens. Closing and reopening a scope with the same key within `keep for` keeps non-expired
  answers per full scope key path; `Scope.forget(key)`, cache clearing, and memory pressure wipe them immediately.
- **Places for inputs** that nobody shows go when there are more than 32, those left longest ago first. A `saved` one is still on the
  phone. One that a test gave an answer stays, because it could never be fetched again.
- **What the engine sets can't be undone.** A note about such a cell is dropped, as for any later change.

A late answer can't replace a newer one. `search("app")` and `search("apple")` have places of their own, and one place has one fetch at
a time.

## Sources that stay connected

```
saved source messages: [Message] = connected { to => follow(to) }

fn follow(to: Connected<[Message]>) -> nil! {
  return Lines.open("/changes") { line =>
    let all = fetch_messages() else fail
    to.give(all)
    while true {
      let news = Lines.next(line) else fail
      to.give(changed(messages.value, news))
    }
  }
}
```

The whole of it, with a server for its tests, is in [chat.drip](examples/chat.drip).

**It's a source whose fetch goes on after its answer.** `connected` is a function of the library, and `Connected<T>` a type of it. There is no new word,
no new instruction, and nothing new in a module. The block opens a connection with any effect that [opens something](native.md#handles), asks for everything,
says `to.give(all)`, and says it again whenever something has changed.

- **`give` merges** as the end of any fetch does, sets `value` and `error`, and says `loading = false`. When the engine sees that a script did this while
  the fetch runs, it knows: here is an answer, and there will be more. It sets `updated` and `old`, and starts each `on x.changed`.
- **All screens share one**, because a source has one fetch at a time. It ends with the last screen that shows it, and begins when one shows it
  again. One under another screen stays connected. One that `refresh()` or a job began while no screen shows it ends after its answer.
- **A new connection asks for everything first**, because the block begins anew. Nothing needs to be told where the last one stopped.
- **A late answer is dropped.** What the connection waits for ends with it. And nothing can keep `to`: the compiler treats it like
  [what an effect opens](native.md#handles).

| | |
|---|---|
| Before the first answer | `loading` is true, as for any source |
| While it's connected | `loading` and `is_old` are false, `error` is `nil`. It's right for as long as it's connected, whatever time passes |
| When the connection is gone | The value stays, `is_old` is true, `error` says why, and `updated` when that was. `.Offline` when the block just ended |
| When it tries again | After 1 to 2 seconds (half to full, at random), then after twice as long each time, up to 2.5 to 5 minutes, like any source. It counts from the start again when the connection lasted longer than the full last step. So a server that hangs up at once isn't asked all the time |
| The network is back, or another one | It begins again at once, also when it's connected: the old connection may be dead, and nobody would hear of it |
| The app goes to the back | It ends, and nothing is fetched for the screens. When the app is back, it begins again. Every other fetch goes on |
| `refresh()`, `expire()` | It ends and begins again, because only the beginning asks for everything. One that expires as soon as it's there waits like after a failure |
| `keep for` | Counts from when the connection was gone |
| Two records with the same key | `error` says so and the last value stays. The connection goes on |
| `answer(messages, [..])` in a test | As for any source: it never connects |

**What only the last one counts for, and where each one does.** `give` takes the whole value, so a source is always how things are now. An app that also wants each event
has it in the loop, before `give`: `came += 1`, or a row in a list. There each one comes exactly once, in order. A server that sends all of its state each time needs no
more than `to.give(all)`.

**When more comes than the screen draws**, nothing is lost and little is kept. The loop only asks for more when it's done with the last ones, and gets all that
came meanwhile in one list. So a thousand messages are one `give`, and the screen is drawn once. What waits is with the plugin, which
[can't hold more than it says](native.md#connections).

| Decision | Reason |
|---|---|
| A function, and not a word such as `live source` | It costs no word to learn, no field in a module, and nothing in an app without one |
| The script writes the loop | What a server sends is different everywhere: all of it, only what changed, or only that something did. A loop says each of these in a few lines, and can be read |
| `to.give(whole)`, and no `add` or `remove` | One way that is always right. Records that are in it as they were cost a comparison, 0.3 ms for 1,000 |
| `to` can't be kept | Otherwise an old connection could still write, and each `give` would have to ask whether it may |
| It ends at the back | A connection keeps the phone's radio awake for what nobody sees. What has to come through then needs a push message |
| `fresh for` is refused | It would have nothing to say: connected is fresh, and everything else is old |
| `get()` is refused | It waits for the end of a fetch, and here that is only a failure |

What there is to know:

- **Put changes into `x.value`, as above,** and leave the other records in it. Then a like that the server hasn't heard of yet stays on the screen, and goes back when it fails.
- What was given is final. What else the loop changes, such as `came`, is as well, from the next `give` on. Without this, one connection would keep every
  old value for hours.
- A record that comes over the connection as a whole has all its fields. So [a field of the app alone](#fields-that-the-answer-leaves-out) needs `Message { id, text }` written in
  the fetch, and not `json.decode`.
- Don't wait for messages in `timeout(5s) { .. }`. Those that come in that moment are lost. To give up, end the block.
- To say something to the server, use an effect of its own, such as `Http.post`. A tap can't reach the connection, because it can't leave its block.
- The [model](live.md) has none of this. [connected.rs](../crates/drip-compiler/tests/connected.rs) plays the server instead: it connects, sends, breaks off and sends late.

## On the phone

`value`, `updated` and `old` of a `saved source` have [shapes](saved.md#what-a-saved-looks-like) like any `saved`. Their `place` in the module
is `.cache` by default or `.device` when set by `saved(in: .device) source`, `saved source in .device` inside a `scope`, or `saved source in
.device` in `app.drip` (nearest wins). After a restart the value is there before the first screen, isn't loading, and is as old as it is.
[kept.rs](../crates/drip-compiler/tests/kept.rs) and [places.rs](../crates/drip-compiler/tests/places.rs) test it.

- **`.device` answers stay when Android clears the cache** (in `noBackupFilesDir`, out of backups), are sealed when `private`, and are removed
  by `Account.forget` and `keep for` just like `.cache`. Changing a source between `.cache` and `.device` needs no new name and loses nothing.
- **When the app ended in the middle of an event that had set something in it**, it's old at the next start: see
  [Not sure after a crash](saved.md#not-sure-after-a-crash).
- **When the phone needs saved room**, `.cache` goes first and then unused `.device` answers, those not used for longest first, and
  [never what is shown or what the user set](saved.md#limits). Unused `.device` answers from sources removed by an update are cleaned up while idle.
- **When the type changed** so that the value doesn't fit, it counts as never fetched, whatever its time says.
- **`drip release` compares its type and its name** with older releases only when a field in it [belongs to the
  app](#fields-that-the-answer-leaves-out), because nothing brings that back. Then the rules are those of [any
  `saved`](release.md#on-the-computer). Every other source can change freely.

## Merging

`fetch` ends with these steps, in one run, so that nobody sees half of an answer:

1. Two records with the same key in the answer: that is an error, and the old value stays.
2. As long as the new list has the same keys in the same order, they are compared by place. What is left is looked up in a map by key.
3. A record that was there keeps its place in memory, and gets the new fields. A new one is used as it came. One that is gone leaves
   the list.
4. The same keys in the same order: the list itself stays too.

What happens to a field depends on its type:

| Type | |
|---|---|
| A record with a `key`, or a list of them | Merged the same way. In a list inside a record, two with the same key aren't an error: the new list replaces the old one |
| Everything else | Compared down to the last item. When it's the same, the old one stays |

**A field that is the same is still written, with its old value.** For the screen nothing changed, because the bits are the same. But
it counts as a change for `else undo`: when a tap changed a field and the server now says the same, a tap that fails later must not
take back what the server said.

**`x.changed`** gets `.Changed(old, new)` for a record of which a field was different, `.Added` and `.Removed`. `new` is the record in the
list. `old` is a copy, made only when somebody listens. A new order alone is no change. The first answer isn't one either. When the
last `on` still runs, the changes wait and come together.

**The `on` can be in any scope:** inside the source's scope, in an outer or sibling scope, or at the top level (`on Account.courses.changed`,
`on Account.folder("inbox").changed`). It hears of what changes while its own scope is open; what came before that is no news to it.
For a source with inputs (or an instance-scoped listener), `fetch` works out the target scope and inputs that the `on` names, and leaves
the changes there only when they match.

After the answer, the engine runs each of these starts in every open scope of its kind, and those without changes are over at once. It
could also have been a start with `after`, which needs nothing new in the module. But what such a start sets starts no other, so an
`on change` or a `state x = v for y` would have missed it.

### Fields that the answer leaves out

The compiler looks at each `Course { .. }` that the fetch can reach. **A field with a default that none of them gives belongs to the app.**
Merging doesn't touch it. When one gives it, all do: one that leaves it out means its default.

- This costs nothing while it runs, needs no room in a record, and saved values stay as they are.
- A plugin that makes the record gives every field.

### What it costs

1,000 records with six fields, on a cloud machine (EPYC 9355P). The middle of 60 times, three
runs. No phone yet.

| The answer | Alone | With an `on x.changed` |
|---|---|---|
| Is the same | 0.25 to 0.35 ms | 0.36 to 0.40 ms |
| Has another name in all | 0.21 to 0.30 ms | 0.34 to 0.52 ms |
| Is in the opposite order | 0.36 to 0.51 ms | 0.59 to 0.65 ms |

The slowest took 1.9 ms. A screen with 120 pictures a second has 8.3 ms for each, so it stays simple.
[merging.rs](../crates/drip-compiler/tests/merging.rs) measures it again. [old.rs](../crates/drip-compiler/tests/old.rs) tests
[Getting old](spec.md#getting-old) with a clock that it moves.

## Left out for now

See [later.md](later.md#d-language-engine-and-runtime) for the remaining deferred source and scope features (sources inside views, `Source<T>` values, and user-declared multi-instance scopes). After a bug in a fetch, `error` stays `nil` and the engine retries as after a failure.
