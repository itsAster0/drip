# The files of `saved`

How [saved values](spec.md#saved-values) are kept on the phone. The code is in
[saved.rs](../crates/drip-engine/src/saved.rs). Keys and values are bytes here.

The engine has every value in memory. After each event it hands over what changed and goes on, and a thread of its own
writes that. Events that come while the disk is busy are joined and written together, never a part of one. So a key that changes
ten times in that time is written once.

**A change that is the same as what the file holds is left out.** So a like and its `else undo` write nothing when both come in one
batch. For a private value the thread also keeps what it sealed last, because the same value sealed again has other bytes.

There are no records for "event 42 is dropped" or "confirmed". They would save the few bytes of writing the old value again. For that, the
files would have to know events, and a new file could only be made when none waits, or with the old values in it.
[`unsure`](#not-sure-after-a-crash) gives the useful part without them.

## The files

| File | Holds |
|---|---|
| `saved` | Plain `saved` values, and any answer of a `saved source` in which the user set something. It also says which two other files belong to it, and how much of each counts |
| `cache-7` | What is `in: .cache`, and answers of a `saved source` by default. The number goes up with each new file |
| `device-3` | What is `in: .device`, and answers of a `saved(in: .device) source`. The number does the same |
| `saved.new` | The next `saved`, while it's being written |
| `before` | [What values were before a release first changed them](#what-a-release-changed-first), in the folder of `.device`. `before.new` is the next one |

Each kind has [a folder of its own](#where-a-value-is-kept). All are logs: a change is added at the end. When a file holds more old data than values, and 64 KB on top, a new one with
only the values takes its place.

## Bytes

Numbers are little-endian. A file starts with 16 bytes, which stay like this in every version: `SAVE`, the version as
`u32`, now 1, and the checksum of these 8 bytes as `u64`. Then come records:

| Part | Bytes |
|---|---|
| Length | `u32`, of what follows the checksum |
| Checksum | `u64`, CRC-64/XZ of the checksum before it, the length and the rest. The first one starts from the version |
| Links | Only in `saved`: the number of the `cache` file and how many of its bytes count, both `u64`, and the same for the `device` file. 0 bytes is no file |
| Changes | Any number of them |

A change is `1`, the lengths of key and value as `u32`, the key and the value. It's `2` when the value is sealed. Or it's `0`, the
length of the key as `u32` and the key, which removes it.

## What a `saved` looks like

The files don't know what a key means. The engine makes it from the scopes around the `saved`, and gives every record in the value an
entry of its own. A text has its length as `u32` before it, and so has a list.

| Key | Bytes |
|---|---|
| Each scope but the app | `1`, its name, how many parts its key has as `u32`, and the parts: `0` and an `i64`, `1` and a Bool, or `2` and a text |
| The `saved` | `0` and its name. This is the entry of the value itself |
| A record in it | The same, and then its number as `u32`, with the highest byte first. The numbers start at 1 and stay as long as the record is in it |

The entry of the value starts with the length of its shapes as `u32`, and the shapes. The first is that of the value. They name others by
their place in this list, as `u32`:

| Shape | Bytes |
|---|---|
| `Plain` | `0`, then 0 to 3 for Int, Num, Bool and Text, and its name |
| `List`, `Maybe` | `1` or `3`, and the shape of what is in it |
| `Map` | `2`, and the shapes of key and value |
| `Record` | `4`, its name, and a list of fields, each with its name and shape |
| `Enum` | `5`, whether it's an `error` as `u8`, its name, and a list of cases, each with its name and a list of the shapes of its values |

After that comes the value. The entry of a record has its fields, one after another.

| Value | Bytes |
|---|---|
| Int, Num, Bool | 8, 8 and 1 |
| Text, list, map | How many as `u32`, then the bytes, the items, or each key with its value |
| `T?` | `0`, or `1` and the value |
| Record | Its number as `u32`. 0 is the one that nobody may write |
| Enum | The place of its case as `u32`. For an `error`, its text as a `T?`. Then the values of the case |

A record that nothing in the value leads to any more loses its entry in the same write.

**Whatever the bytes are, reading them never gives a value of a wrong type.** It's proved for [the model](../model/README.md#proved-about-saved-values), and
`model/compare` reads random values of random releases with both. The interpreter looks at the types once more before it takes the value.

Each `saved` has entries of its own. So a record that is in two of them is one record until the app closes, and two after that.

## A new name

`saved per_week = false was weekly` gives `weekly` a new name, and the old line goes at once. When the phone has nothing under the new name,
the engine takes what is there under the old one and writes it under the new one, in the same start or when the scope opens. It's a copy.

- It works for each `saved` and `saved source`, in a scope too. `scope Account(key id: text) was User { }` is for all that is saved in it. From another
  file it's `was app.weekly`. With a source go the time when its answer came and what the user set in it.
- **A value under the new name wins.** Of `was b, a`, the first one that the phone has counts, so the last name comes first.
- The type fits by the same rules as in an update, but what a type of the app is called doesn't count there. So `type Profile` can become
  `type Person` in the same release. When that type fills in a generic view with `saved`, `type Task was Todo { .. }` keeps its saved values under the new name too. One that doesn't fit stays where it is, and the new name begins with its first value.
- When nobody ever set the old one, nothing is written. So a release can still change what a value begins with.
- One in a scope is written when that scope opens, also long after. `Account.forget` removes what is there under the old names too.
- What is private is sealed under the new name too. If it wasn't private under the old one, that one is sealed as well.
- **The old value stays for as long as another release on the phone reads it**, because a release can go back by itself. Then
  [`Live::clean`](release.md#what-is-gone-leaves-the-phone) removes it, but only where the value has its new name.
- **What the user changed in the new release isn't in the old one after going back**, and the other way round: from then on each has a value of its own.
  When the new release comes again, it has the one that it had.
- **It can get another [place](#where-a-value-is-kept) in the same release:** `saved(in: .cache) recent: [Search] = [] was searches`. The copy goes to
  the new place, and the old one stays in its own, so nothing that the older release needs is in a folder that the phone clears. When the
  phone clears the copy, the old one counts again for as long as it's there.
- A source that [isn't sure](#not-sure-after-a-crash) under its old name isn't under the new one either, so it's fetched again.
- Until the old one goes, the value takes its space twice, and both count for the [limit](#limits). Going over it is refused, as for any other
  event, and the next start tries again.

The module has the old names in a list of its own, so an app without `was` has 4 bytes for it and looks for no other name.

A test tries it with [`earlier { older("weekly", true) }`](spec.md#tests-and-tracing). `take_older` gives such a value its old name between two starts.

Not there: a value that moves into a scope or out of it, or whose scope gets another key. Only the app knows which account it belongs to.
A `saved` in a view has the name of the view too: `saved memo = "" was note` in `Row` was `home.Row.note`. A view has no `was` itself, so
`drip release` stops when a view with a `saved` in it gets another name. It can't be [made from another type](#a-new-type) either.

**A value that is worked out from another one that stays** starts with it: `saved view = if weekly { View.Week } else { View.Day }`.
When the phone has a value under the old name and none under the new one, the first start writes it there. So the old line can go in a later
release, and `drip release` says [when](release.md#on-the-computer).

- It counts for each `saved` whose first values come from another `saved`, also through functions or another `state`.
  `Module::starts_with` finds that in the instructions.
- An account that wasn't open meanwhile still has only the old name. `was` has no such gap.

| Decision | Reason |
|---|---|
| `was` stands at the end, after the value | The rest of the line is already what it will be without it, and taking it out later changes nothing else |
| It's a word only there | `was` stays free as a name |
| Copied, not moved | The release before finds its value |
| Copied at once, not with the next change | A later release can do without the old name after one start |
| `was` on the scope, not on each value in it | One word is enough for all of them, and none is forgotten |

## A new type

```
saved theme: Theme = .Light was dark: bool => if dark { .Dark } else { .Light }
```

After an old name can stand the type that it had, and what makes the new value from it. In there the last part of the old name is the old
value. Everything in [A new name](#a-new-name) holds here too: it's a copy, a value under the new name wins, and it works in a scope, for a
`saved source`, for what is private and for another place.

```
type OldProfile { name: text, born: int }
type Profile { first: text, last: text, born: date? }

/// `person` was in release 1, `profile` in 2 and 3.
saved me: Profile = Profile { first: "", last: "" }
    was profile, person: OldProfile => to_profile(person)
```

- **Each old name says how the value of now is made**, whatever was in between. So a phone that goes from release 1 to 4 does one step, and
  nobody has to keep the steps between.
- **The old type is written next to the new one**, under any name. Only what is in it counts, so `OldProfile` reads what `Profile` once was.
  `drip release` compares it with each release that was sent, and says it when a field is wrong.
- It sees the old value, constants, each `let` of a file, and functions that only work something out. It can't read a state, ask or pause:
  it runs before anything of the app is there, so what comes out never depends on what runs first.
- It runs once. What it gives is written under the new name in the same start, or when the scope opens.
- A `saved source` gets its value, with the time when it came. Its fetch takes over at the usual time. When its type is a record, the
  old one is that record too, without `?`, and nothing runs when there was none.
- **A bug in it, or one that never ends, loses nothing.** The new name has its first value, the old one stays as it is, and the bug is told
  as any other. The next start tries again, also one of a later release that mends it. What the user sets meanwhile counts, because a
  value under the new name wins. A source is fetched again.
- **When a release goes back by itself, the older one finds its value under the old name**, with the type that it knows.
- A [scope](#a-new-name) has no value, so its `was` has no type. When the type of its key changes, only the app knows which one was which.
- A `saved` in a view starts anew when it gets another type. What has to stay belongs in a `saved` of a file or a scope.

A test tries it with [`earlier { older("dark", true) }`](spec.md#tests-and-tracing). A bug in it fails the test, and so does the build when the
old value has another type than the one after `was`.

The module has the shape of the old type and the number of the function next to the old name, and the check looks whether they fit the
state. The engine reads the old value as in an update and gives it to the function alone, with no state and no scope.

| Decision | Reason |
|---|---|
| **Another type always needs another name** | Under the same name the older release would find a value that it can't read, and begin anew. It would also write its own there, and then nobody could tell which of the two is in the file. A name that's new has none of that, and it's one rule for all |
| The old type is written out | The value on the phone has the type of then. If the build took it from the last release, the same source would mean something else on another computer |
| What the types are called doesn't count under an old name | Otherwise a type could never have a new version next to it with its good name, and the good name is what the rest of the app uses |
| Only the old value goes in | What it read could be converted itself, in the same start. With an order between them a cycle would be possible, and an account that opens later would see other values than one that is open |
| Two old values never become one | Which one is there first depends on the phone. A `saved` that starts with both can do it, and both stay there |
| No word for the way back | The older release has its own value, as after each new name. Making the old one from the new one would lose what doesn't fit, without anybody seeing it |

## What is private

A `saved` with something `private` anywhere in it is sealed as a whole, one entry at a time. The phone brings the secure store as a
[`Vault`](../crates/drip-engine/src/saved/vault.rs) with two functions, `seal` and `open`, when it opens the files. `ToyVault` is one
for tests. In memory the values are as they are.

| Decision | Reason |
|---|---|
| Sealed bytes go into the same file, not into the phone's own store for secrets | What one event changed stays together, `forget` removes it too, and the limits hold |
| It's no effect that a script or a plugin could ask | A `saved` has its value before the first screen, without a pause and without an `else` |
| The thread that writes seals | The Keystore of Android takes milliseconds. No tap waits for that |
| The whole value, not only its private fields | The user name next to a password says something too, and nothing has to be put together again |
| When `seal` fails, the write failed: the change stays in memory and the next one tries again | Nothing gets into a file unsealed, and no half of an event either |
| `open` has three answers: the value, gone, or not now | "Not now" as "gone" would sign the user out because of one bad moment of the Keystore |
| Gone: the value counts as never saved | A copy of the files on another phone has no key. The user signs in again |
| Not now: it's tried again after 20, 80 and 200 ms, for the whole start together | The first screen waits for it, and most bad moments are over by then |
| Still not now: the app starts with the first value of everything private, and the sealed bytes stay in the files until the app sets that `saved` or forgets it | The next start has them again. Half of a list would look like all of it, so no private value is opened then |
| When a release makes a value private, the next start seals what is there, as it is, and writes the files anew | The old text doesn't stay in the file, and an older release can still read it |
| It's a write of its own, before what an event brings. A scope seals its values when it opens, and `Live::clean` the rest: those of accounts that nobody opens, and those under a name from before | An event that is refused, such as one that is too large, doesn't leave a password readable. An account that the user has left may never open again |

`open` runs once for each sealed entry when the app starts, so a long list doesn't belong in a private `saved`. The names of
scopes, their keys and the length of a value can still be read. That is why a scope with a private key can't have a `saved` (E077).

On Android, [Vault.kt](../android/engine/Vault.kt) seals with AES-GCM. Its key is made on the phone and lies in a file of `noBackupFilesDir`, sealed
by another key that never leaves the Keystore. That one has a name of its own, which is in the file too, so two engines with other folders never
take each other's. A file from before, in `filesDir` and with a name that all had together, moves there and still opens. So the slow Keystore is asked once for each start, and not for each value. Whoever copies
the files to another phone can read nothing private, and there the private values begin new.

## All or nothing

A write goes in this order, and counts from the moment its record in `saved` is whole:

1. What is in the cache goes to the end of `cache-7`, or to a new file. Then it's synced.
2. What is for this phone does the same with `device-3`.
3. The rest goes to the end of `saved` with the new links. Or `saved.new` is written, synced and renamed to `saved`.
4. When there is a new `cache` or `device` file, the old one is removed, but only once `saved` is synced.

An event that changes nothing in a place doesn't touch its file. So most events write one file, and one sync a second is enough.

The phone can clear its cache while the app runs. The next change of something in it finds no file, and writes a new one with all that the app
has in memory.

`forget` writes all files anew, so nothing old stays in them, and syncs all three folders. An app that stopped earlier may have removed a file
without the sync, and a loss of power would bring it back. Memory chips can keep old blocks for a while, and only the
phone's own encryption helps against that. `clear_cache` removes the `cache` file before anything else, so it needs no
space. It doesn't wait for earlier events, so after a crash it can be done while they are lost.

## Another store

These files are one [`Store`](../crates/drip-engine/src/saved.rs) of several. A plugin can bring its own in Rust, and `Saved::with(store, vault)` keeps the
values there. It gets keys and bytes and nothing of the language, and what is private comes sealed.

**Every store keeps the same promises**, because an app can't be written for a store that loses other things:

- Opening it gives every value, before the first screen.
- What one `write` brings is there as a whole at the next start, or not at all. Each value keeps its place and whether it's private.
- After an error nothing is lost. The next call writes what is missing too, also when it brings nothing new.
- After `write` and `sync` went well, no loss of power takes it. Until then it can take the last events, but never one from the middle.
- After `forget`, no file has the old bytes. Clearing the cache makes room first, so it works on a full disk.
- When the phone clears the cache, or a backup brings only the folder of `Files`, the rest is still there.
- Damaged bytes never become a value that wasn't there, and saving goes on after them.
- Nothing it does lets a tap wait: it runs on the thread that writes.

[`promises::check`](../crates/drip-engine/src/saved/promises.rs) tries them all. A test of the plugin is one line, and takes about 10 seconds:

```rust
promises::check(MyStore::open);
```

For that the store takes three folders, as `[impl Disk; 3]`. On a phone each is a `Folder`, in the test a `Pretend`, which stops the store at every step, takes the power away and
damages every byte. [stores.rs](../crates/drip-engine/tests/stores.rs) has a small one that writes whole files. It keeps every promise, but takes longer the more an app saves.

| Decision | Reason |
|---|---|
| The engine's files, those of `drip test` and those of a plugin pass the same tests | So the interface is enough, and an app behaves the same on all of them |
| `drip test` keeps its values with the engine's files, on a disk in memory | A store of its own for tests could be right where the real one is wrong |
| A store writes through `Disk` | Otherwise no test could stop it in the middle. A database with files of its own can't be tried like this. It has to bring its own proof |
| A store has all values in memory | The first screen needs them, and the engine never asks for a single one. The bytes are shared, so they count once |
| `private` is sealed before a store sees it | A mistake in a plugin can't show a password |
| The disk and the tests are part of the engine's crate, and not only of its own tests | A plugin's tests need them. Nothing in an app calls them, so the build leaves them out |

An app can't pick one in `app.drip` yet, and none that syncs is planned: [why](later.md#named-places-and-custom-stores).

## While a release is new

A [new release](release.md#on-the-phone) can be undone until its first screen is there. So `hold` keeps every change in
memory, also those of `forget` and `clear_cache`. Reading gives what was just set. `let_go` hands all of it to the writer
at once. If the app ends before that, none of it was ever on the disk, and the older release finds what it left there. A
`flush` during that time is an error, because it can't promise anything.

## What a release changed first

A bad release can save something wrong, and only the release after it knows. So the phone keeps what each value was before, and
[`release/restore`](release.md#putting-back-what-a-bad-release-saved) says which of them come back.

- **The first time that a release changes an entry, what was there goes into the file `before`**, or that nothing was there. That is synced before the
  change is written, so an old value is never missing. Every later change of that entry costs nothing.
- **It has only plain `saved` values.** The cache and the answers of a `saved source` can be fetched again.
- **It holds the last 3 releases, and at most 4 MB.** The oldest goes first, and leaves its number. Nothing is put back from before a release whose changes
  aren't all there, because it would be a mix.
- What is private is sealed in it too. The folder is in no backup.
- **After `forget` nothing is left in it**, and the release that runs keeps nothing more. The next one begins again. What [leaves the phone](release.md#what-is-gone-leaves-the-phone)
  goes from it as well.

It has the header and the checksums of `saved`. Each record has the number of the release as `u64`, a byte for the place that the values were in (`Files` 0, `Device` 1, `Cache` 2),
and changes as above. With 3 in that byte there are none: then what releases up to this number changed isn't all here. That can only be the first record.

**Putting back** happens when the app opens its files, before the first screen. The phone looks for the first release from the bad ones that changed the value. Each entry
that was changed since then gets what it was first, and one that is new since then goes. All of it is held as long as the release [is new](#while-a-release-is-new). It's written and synced before anything else is, and only then the entries leave
`before`. When the app ends in between, the next start does it again. When the release has changed the value already, it's too late, and nothing happens.

| What it costs | |
|---|---|
| The first change of a value, with a sync | About 0.25 ms, with `before` and without it. It's in the thread that writes, so nobody waits for it |
| A start with nothing to put back | Nothing. The file isn't read |
| A start that puts back 2,000 entries of 500 bytes | 1.4 ms, once |

These are from a cloud machine with Linux.

| Decision | Reason |
|---|---|
| Old values next to the files, and no copy of all of them | A copy is as large as everything, and the first start of each release would wait for it |
| In a file of its own | The files stay as they are, and a damaged `before` can harm no value |
| A damaged end is left out, as in `saved` | After a loss of power it belongs to a change that was never written |

## What can be lost

| What happens | At most this is lost |
|---|---|
| The app crashes or is closed | The events that weren't written yet, usually those of the last few milliseconds |
| The phone loses power | Those, and the ones since the last sync. A sync comes at most 1 second after a write, and at each `flush` |
| Either, after a `flush` that went well | Nothing |
| Any of these before the first screen of a new release | Everything since that start |
| The disk is full, or a write fails | Nothing. The error is in `trouble()`, and the change stays in memory. The next `write` or `flush` tries all of it again, with new files |
| Bytes in `saved` are damaged | Every change from the damaged record on. What comes before it is kept |
| Bytes in `cache-7` or `device-3` are damaged | The same, but only for the values in that file |
| The phone's secure store lost its key | The private values. The user has to sign in again |
| The secure store doesn't work while the app starts | Nothing, but that start has no private values. What the app sets then replaces the old one |
| `cache-7` or `device-3` is gone | Only its values. This isn't an error: the phone may clear the first, and a backup has neither |
| The files are from a newer version | Nothing. `open` refuses them and doesn't change them |

- After damage, a value can be an older one, and a key that was removed later can be back. `unread()` says how many bytes
  couldn't be read. After a crash that is normal, because the last record may be half there. The next write replaces the
  damaged file, and then the rest of it is gone.
- Damage is never read as a value, except by a chance of 1 in 2^64.
- One gap is left: a sync fails, the app crashes before it could write a new file, and then the power goes too. The system
  doesn't tell the restarted app about the failed sync, so a `flush` after that can promise too much.

## Limits

A value and its key take at most 1 MB, and everything together 32 MB, because all of it is in memory. An event that goes
over a limit is refused as a whole, with an error that says the size. But first the cache makes room.
[room.rs](../crates/drip-engine/src/live/room.rs) does it:

- **From `saved warn at` (28 MB by default) on, unused answers leave the phone, those not used for longest first.** Everything in `.cache`
  goes first. Once `.cache` has nothing left to drop, unused answers of a `saved(in: .device) source` go next, never plain `saved(in: .device)`
  values. An answer is used when it comes, a plain `saved(in: .cache)` when it's set, and both when a screen begins or stops to show them. For
  that there is an entry ` used`, with milliseconds since 1970 as an `i64`, kept in the same place as the answer and written at most once a day.
- **Answers of a `saved(in: .device) source` that an update took out don't pile up.** Once a release is settled (not held), `Live::clean`
  removes any answer in `device-N` whose source no longer exists in the running release (nor under a `was` name), bit by bit in idle steps of
  500 keys. Plain `saved(in: .device)` values have no ` updated` or ` old` sibling, so they are never touched.
- **What a screen shows stays, and so does what the user set.** Once something else than its fetch sets the value of a source, or a field in
  it, all of that answer moves from `cache-7` or `device-3` to `saved`, and is like any other `saved` from then on. That ends when `keep for`
  empties it, or when all that was set in it is taken back by `else undo` or a bug: then it goes back to the source's own place (`.cache` or
  `.device`) with the next write.
- **The running app loses nothing.** Only the files do, and the next change of such an answer writes all of it again.
- **No tap waits for it.** `Live::clean` does it in small steps, when the app has nothing else to do. Until then an eighth of `saved` (4 MB
  by default) more is fine, as long as that much can be trimmed.
- **What never trims (plain `saved`, plain `saved(in: .device)` and user-edited answers) is never more than `saved` (32 MB by default).** So
  an answer of which the user sets something needs room there, too. Only what a new release moves into it always gets it, because nobody could
  bring it back.
- When an app never calls `clean`, or one event brings more than that, the event itself makes room (`.cache` first, then unused `.device`
  answers).
- **Cost:** an app with no `.device` answers pays nothing at start, nothing in the module and no idle work. An app with them pays one ` used`
  entry per answer at most once a day, and idle steps of ~0.5–1.5 ms only when cleaning removed sources or above `saved warn at`.

| On a cloud machine, about 28 MB | Slowest idle step | The event itself |
|---|---|---|
| 100 answers with 1,000 records | 0.6 to 0.9 ms | 4 ms |
| 8,000 answers with 10 records | 0.5 to 0.6 ms | 40 ms |
| 60,000 answers with one | 0.8 to 1.5 ms | 170 to 190 ms |

`Live::clear_cache` is for a phone that is short of space itself. Everything in the cache goes at once, but not what the user set in an answer.

| Decision | Reason |
|---|---|
| The engine sees who sets a value. The module doesn't say which fields belong to the app | It needs nothing new in the module. An answer in which nobody ever set anything can leave, whatever its type is |
| A field that a fetch gives counts too, when a tap sets it before the server knows | The engine can't tell the two apart. It keeps too much then, never too little |
| The whole answer stays, and not only that field | A record without the fields that were fetched can't be read |

## Where a value is kept

```
saved dark = false                               // the app's own files
saved(in: .cache) recent: [Search] = []          // the phone may clear it
saved(in: .device) last_sync: time? = nil        // never cleared, and in no backup

// Fetched answers that stay when Android clears the cache:
saved(in: .device) source tickets: [Ticket] = fetch_tickets() fresh for 12h
saved(in: .cache) source news: [Post] = fetch_news() fresh for 15m

scope Account(key id: text) {
  saved source in .device                        // all `saved source` in this scope
  saved pinned: [text] = []                      // plain `saved` stays in the app's own files
  saved source passes(trip: text): [Pass] = fetch_passes(id, trip)
}

// In app.drip: default for every `saved source` in the app's own files
saved source in .device
```

| Place | On Android | Cleared by the phone | In a backup |
|---|---|---|---|
| None said (plain `saved`, or a source edited by the user) | `filesDir` | Never | Yes |
| `.device` (`saved(in: .device)`, or a `saved source` set to `.device`) | `noBackupFilesDir` | Never | No |
| `.cache` (`saved(in: .cache)`, or a `saved source` by default) | `cacheDir` | When it's short of space | No |

`Engine(context)` in [Engine.kt](../android/engine/Engine.kt) picks these folders, and `Saved::open` gets them. Each place has the same rules
for names, types, `private`, `keep for` and `forget`.

- **Nearest wins** for a `saved source`: an explicit `saved(in: ..) source`, then the innermost enclosing `scope` with `saved source in ..`,
  then any outer `scope`, then `app.drip` (for the app's own files; plugins keep their own choices), then `.cache`.
- `saved(in: .cache) source` and `saved source in .cache` are always allowed, whether or not something around them says `.device`.
- **Plain `saved` values are untouched** by `saved source in ..` in a scope or `app.drip`: they stay in `filesDir` (and backups) unless the
  value itself says `saved(in: .device)` or `saved(in: .cache)`.

**Changing the place loses nothing and asks nothing.** The place isn't part of the key, and the engine reads all files. It finds the value
where the older release left it, and moves it as the bytes it has — on open for open scopes, and in idle steps of `Live::clean` for closed
scopes (such as other accounts or past inputs of a source). Because `cache-N` and `device-N` are written and synced before `saved` updates
both links in one checksummed record, a kill in the middle leaves the newest whole answer and no second copy behind. An older release that
comes back does the same. So this is no new name, and `drip release` lets it pass. Only what the phone cleared from `.cache` in between is
gone. With [a new name](#a-new-name) as well, the old one stays where it is.

| Decision | Reason |
|---|---|
| A cleared value has its first value again, and nobody is told | Every `saved` has one, so there is nothing to write for this case |
| All of it is in memory before the first screen, also `.cache` and `.device` | Otherwise a value would need a loading state, and then it's a `source` |
| One `saved` limit (32 MB by default, configurable in `app.drip`) for all | It's the memory that is short. `.cache` makes room first, then unused `.device` answers. Pictures and documents don't belong here in any place: a script only has a handle of them, and the plugin that loads them keeps its own files |
| What the user set in the answer of a source moves to `filesDir`, but a plain `saved(in: .cache)` or `saved(in: .device)` stays where it is | For the second one the app has said itself where it belongs |
| `saved source in .device` sits inside `scope { .. }` rather than `scope Account(..) saved(in: .device) { .. }` on the header | A header `saved(in: .device)` looks like it moves plain `saved` values in the scope out of backups too, and clashes with `in Parent` and `was Old`. Putting `saved source in .device` inside `{ .. }` uses the exact same sentence as `app.drip`, names `saved source` plainly, and leaves `saved in ..` free for [named places](later.md#named-places-and-custom-stores) |
| `.files` can't be written on `saved` or `saved source` | For plain `saved` it would be two ways to say the default; for `saved source`, fetched server answers don't belong in cloud backups |
| `app.drip`'s `saved source in` applies only to the app's own files, not plugins | A plugin chooses its own storage and shouldn't silently consume the app's `.device` room |
| After a backup comes back, `saved` counts without its two other files | The backup has only `filesDir`. Refusing it would lose what it's for |

[places.rs](../crates/drip-compiler/tests/places.rs) moves values and source answers in both directions, across crashes, full disks, `private`
fields, `Account.forget`, `keep for`, removed sources and old inputs, and clears the cache between starts.

## Not sure after a crash

A like is shown and saved at the pause, and then the app ends before the server has answered. Nobody knows whether the like arrived.

- When an event has set something in the value of a `saved source` and isn't over, the same write has an entry ` unsure` for that source,
  next to ` updated` and ` old`. It's empty. It leaves when the event is over, whether it went well or not.
- **At the next start such a source counts as old.** What was on the screen shows, the source is fetched as soon as it's shown, and the
  server's answer wins, as always for fields that a fetch gives. A field that belongs to the app stays. Once the scope of the source is
  open, ` old` takes the place of the entry, in one write. So it stays old until the server has answered.
- A plain `saved` has no server to ask, so nothing changes for it.
- For something that must not be sent twice, this isn't enough: see [what must not be sent twice](arrive.md#what-must-not-be-sent-twice).
- An event that waits for something else, such as a screen, counts too. The engine can't know which effect tells the server, and one fetch
  too many does no harm.

[unsure.rs](../crates/drip-compiler/tests/unsure.rs) stops the app there, once with a server that had the like and once without.
