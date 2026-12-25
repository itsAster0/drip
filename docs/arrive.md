# Calls that have to arrive

Somebody writes a note in the train, without a signal, and puts the phone away. The note has to get to the server: not twice, not under another
account, and not only if the app happens to stay open.

```
use background
use http
use outbox

type Note { course: text, text: text }

scope Account(key number: text) {
  saved notes: outbox.Calls<Note> = outbox.Calls { }

  job SendNotes(network: true) {
    notes.send { it => put(it) else fail } else fail
  }
}

fn put(call: outbox.Call<Note>) -> nil! {
  let answer = Http.post("/notes", form: ["id": call.id, "text": call.value.text]) else fail
  if answer.status == 422 { call.refuse(answer.body) } else if answer.status != 200 { fail("The server says {answer.status}") }
}

fn save_note(course: text, text: text) in Account {
  notes.add(Note { course, text }, SendNotes.name) else undo
}
```

**It's a plugin in Drip, [outbox.drip](../samples/phone/plugins/outbox.drip), and nothing in the language, the engine or a module.** A `saved` already
survives all that a call has to survive, and a [`job`](phone.md#jobs-at-a-moment) already runs without the app, waits for a network and tries again. What
was missing is what stands between them. [samples/phone/notes.drip](../samples/phone/notes.drip) is a whole app with it, and its tests.

| Call | Does |
|---|---|
| `notes.add(value, SendNotes.name) else undo` | Writes it down and has the job send it. `.Full` when 1,000 wait already, or as many as `most:` says |
| `notes.send { it => .. } else fail` | In the job: sends each, the oldest first. The next one goes when the one before has arrived or was refused |
| `notes.send_apart { it => .. } else fail` | The same four at a time, and one that fails doesn't hold up the others |
| `it.refuse(why)` | In that block: the other side doesn't want it, however often it's sent |
| `notes.wake(SendNotes.name)` | In `on open` of the account's first screen: sends what is still there |
| `notes.again(id)`, `notes.drop(id)` | For one that has stopped: sends it again, or takes it away |
| `notes.all` | All that haven't arrived, with `id`, `value`, `added`, `tries`, `problem` and `stopped` |

## What it promises

- **Written down before it's sent.** `add` changes a `saved` and sends nothing itself. A crash, a restart of the phone and an update of the app all find it
  there.
- **The same `id` at each try**, and one by chance, so another phone or an old backup never has the same. The other side has to know an `id` again and answer
  as if it had just arrived, because a reply can get lost. **With a server that can't, use [the other way](#what-must-not-be-sent-twice).**
- **Under the account that wrote it.** It's in its scope, so no other one can send it.
- **Without the app open.** The phone starts the job when there is a network.

## What happens when

| | |
|---|---|
| It arrives | It leaves `notes.all` |
| The block fails, such as with `.Offline`, `.TimedOut` or `.Failed` | It stays, and with `send` so do those behind it. The job comes again after 30 seconds, then 1, 2, 4 minutes, up to 5 hours, and only with a network |
| `it.refuse(why)` | It stops, with the reason in `problem`, and the next one goes. The app shows it and offers `again` or `drop` |
| `.Denied` | It stops too: only the user can change that |
| The app ends while it's sent, or the block has a bug | It's sent again. After five of these in a row it stops, or one bad call would hold up all others for ever |
| The user signs out | It stays with the account, also one that was just being sent. `wake` sends it when that account is open again |
| `Account.forget(..)` | It's gone, like all of that account. An app asks first while `notes.all` isn't empty |
| The server wants the user to sign in again | The app's block fails, so all wait. `wake` after signing in doesn't wait for the job's next turn |

## What an app has to know

- **Show what isn't sent.** `if notes.all.len > 0 { text("{notes.all.len} not sent yet") }`. For one row, `notes.all.count(it => it.value.course == course) > 0`.
- **A screen shows the waiting calls beside what the server gave**, and doesn't write them into the `source`. So a refresh in between loses nothing, and
  after a refusal there is nothing to take back. To see the note in the list at once when it has arrived, the job ends with `refresh()` of that source.
- **`else undo` belongs to `add`.** It says that the call couldn't be written down. That it can't be sent comes later, maybe after days, and then no event is
  left to undo.
- **Don't change a `value` while it waits**, unless it has stopped. It may be on its way, and then the change would leave with it. `add` a second call.
- **After `drop` it may still have arrived**, when it was sent before. Only `tries == 0` is sure.
- **A server error that never ends holds up `send`.** An app that can't have that refuses after some tries: `if it.tries > 20 { it.refuse("..") }`.
- In a test, `Clock.move(1m)` runs the job. The numbers are "call 1", "call 2".

## Another release

- **The value has another type**: as for [each `saved`](saved.md#a-new-type), it gets another name and says how the old value becomes the new one. `drip release` stops
  without that. The waiting calls keep their `id`, because each may have arrived already:

  ```
  saved my_notes: outbox.Calls<Note> = outbox.Calls { }
      was notes: outbox.Calls<OldNote> => outbox.turned(notes, note_from)
  ```

- **A release that goes back by itself** finds the calls that waited before the update, and sends them again with the same `id`. New ones wait until the newer release is there
  again.
- **The function that sends is another one, or gone**: nothing of it is written down, only the value. So the new release sends the old values with its own block.
- **The app has no such calls any more**: `drip release` says that the `saved` is gone and what people lose. A release that keeps it and its job for a while loses nothing.

## Decisions

| Decision | Reason |
|---|---|
| A plugin, and not a word such as `saved fn` | The word would hide where the calls are, and an app needs them: to show them, to stop one, before signing out. As a `saved`, all that is known about one holds here too. An app saves two lines with the word, and everybody would have to learn it |
| The value waits, and not a function with its inputs | A function can be gone in the next release, and nobody could say what the call meant. The build compares the type of a `saved` with every release already |
| The job's name is given to `add` and `wake` | A plugin can't see the words of the app, and a job can't name itself |
| `wake` is a line in the app | A job runs for the accounts that are open. After signing in again nothing else would tell the phone that there is work |
| In order is the default | The second change of a note must never arrive before the first. Who knows that the order doesn't matter says `send_apart` |
| A stopped one lets the others pass | One refused note must not hold up all that come after it. Where they need it, the app refuses them too |
| A conflict is `refuse` | Only the app knows whether to merge or to ask. It still has the value, and can show both |
| `.Denied` stops | A try every few hours for months helps nobody and costs battery |
| Five in a row, and any answer begins the count again | Phones end apps in the background for no reason of the app's. Five times with the same call and nothing in between is the call |
| After such an end, `send_apart` sends what was on its way alone first | Otherwise the three beside the bad one would be blamed for it too |
| 1,000 at most | Somebody writes that many without a network in a year or never. More is a loop with a mistake, and it would fill the space for everything else |
| The job is planned for now, and once more in a minute | A plan that comes in the moment when the job ends counts as answered by that run. The second one finds nothing to do in all other cases, and `send` takes it away |
| The server's answer isn't kept | What it changes comes with the next fetch of the source |

## What must not be sent twice

An outing whose reply got lost, for a server that takes a repeat for a second one. Here sending again is the mistake, so nothing does it but the user. It needs
no plugin: a `saved` with the step, and the [kinds of errors](spec.md#kinds-of-errors). [samples/phone/once.drip](../samples/phone/once.drip) has all of it:

```
enum Step { Draft, Sending, Confirmed, Rejected(why: text), Unknown }

saved step: Step = .Draft

single fn send() {
  if step == .Sending || step == .Unknown || step == .Confirmed { return }
  step = .Sending
  let answer = Http.post("/outings", form: ["place": outing.place, "day": outing.day]) else err {
    step = if err == .Offline || err == .Denied || err == .Full { .Draft } else { .Unknown }
    return
  }
  step = if answer.status == 200 { .Confirmed } else if answer.status == 422 { .Rejected(answer.body) } else { .Unknown }
}
```

1. **It's written down first.** `step = .Sending` is saved at the pause, before the call goes out.
2. **Three kinds of errors say that surely nothing was sent.** Only then is it a draft again. All others are `.Unknown`.
3. **At the next start, `.Sending` becomes `.Unknown`**, because the app ended in the middle.
4. **`.Unknown` asks the server's list and never sends.** Finding it there confirms it. Not finding it proves nothing, so the user sees that and says whether to
   send it again.
