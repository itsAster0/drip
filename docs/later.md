# After version 1

These were in the first draft of the language. Each is useful, but none is needed to show that the idea works. The
words they need (`rule` `was` `worker`) aren't in version 1. They mean something only in their place, so adding them
later breaks no code.

| Feature | Example | Waits for |
|---|---|---|
| Rules on records, and forms made from them | `rule back > leave, "Come back after you leave"` with `form(Outing)` | A screen with a real form |
| Changing the type of saved values | `saved theme: Theme = .Light was dark: bool => if dark { .Dark } else { .Light }` | A second release that needs it. Until then, a new name |
| Tools: a language server, replaying events, looking into the network, screens and themes | "may pause" and "changes state" shown next to a call in the editor, from what the compiler already knows | The language standing still for a while |
| Calls that have to arrive | `saved fn save_note(id: CourseId, note: text) -> nil!` | A decision about waiting calls whose inputs change in an update |
| Workers with their own thread | `worker Search { fn find(words: text) -> [int] }` | A script that holds up the screen. Plugins can already use threads |
| Plugin words in front of a function | `cached(5m) fn rates() -> [Rate]! { }` | Someone who needs it. `cached(5m) { }` as a block works already |
| Asking whether a field changed during a pause | `let seen = watch(account.balance)`, then `seen.changed`. It counts changes, so going back to the old value counts too | A case that the warning and `source` don't solve. It costs memory and time while running |
| Editing a copy | `state draft = draft_of(profile)` with `changed`, `reset` and `commit`, and what to do when the original changed meanwhile | A screen that edits a saved record |
| Short names for inputs | `sessions(attended:, total:)` for `sessions(attended: attended, total: total)` | Real code where it helps |
| `undo` for single changes | Two quick likes, where the first fails, leave one | An app where the simple `undo` gives a wrong result |
| JIT on Android | | Measurements on a phone that show the interpreter is too slow |
| iPhone | A renderer for UIKit, with the same three calls | The Android app working |
| Widgets and the lock screen | | |
| Sending a user's screen, with their consent | The change blocks, without private values | Tracing |

## Rules for these

- **Rules:** making a record of a type with a `rule` gives a `T!`, and its fields can't be set later. A message belongs
  to the first field that its rule names.
- **Saved values:** the old value stays until the new release has started well, so going back finds it.
- **Calls that have to arrive** may run more than once with the same `call.id`. The other side has to ignore repeats.
  Before building them, decide what happens on a conflict, and to waiting calls when the user signs out.
- **Workers** get copies, so two threads never share a record. A bug in one also stops the event that called it.
