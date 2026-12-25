# Releases over the air

How an update gets from the developer's computer to the phone. The phone's side is in
[release.rs](../crates/drip-engine/src/release.rs), the computer's in [drip-release](../crates/drip-release/src/lib.rs). What
may go which way is in [design.md](design.md#updates).

A release is a list, its signature, and module files. A file's name is the SHA-256 of what it holds, so two releases share
the files that are equal. An app build carries a list of the same form. There, features and permissions say everything that the
build can do, and the rest describes the release inside the app.

## The list

Numbers are little-endian. A list is its length as `u32`, then its items. A text is its length as one byte, 1 to 255, then
UTF-8 without control characters. Types, features (first by kind), saved values, addresses and permissions are in the order of
their names' bytes, and none comes twice. So each list has only one way to be written. Nothing may follow.

| Part | Bytes |
|---|---|
| Start | `DREL`, then the version as `u32`, 1 or 2 |
| App | Its id as a text |
| Number | `u64`, goes up with each release |
| Made for | The short name of the builds that this is for, as a text |
| Date | When it was made, in seconds since 1970, as `u64` |
| First key | How often it was replaced (its turn) as `u32`, then the length of the public key as one byte, and the key |
| Types | A list: name, then `0` for a handle, `1` and a type for a `new` type, `2` and a list of fields (name, type, `1` when it has a default), or `3` and a list of cases (name, list of types) |
| Features | A list: kind (version of the instructions 0, effect 1, part 2, event 3, effect that is only told 4), name, a list of inputs (name, type), and the type of the result |
| Saved values | A list: name, type |
| Gone | A list of names of saved values that may leave the phone. One that is among those above too is a name from before |
| Web addresses | A list of texts from `a-z 0-9 . - : *` |
| Permissions | A list of texts |
| Files | A list: 32 bytes of SHA-256, size as `u32` |
| Weights (version 2) | `important_at` and `urgent_at`, each `u64`: the highest release number up to this one of that weight or higher, or 0 |
| Notes (version 2) | A sorted list of language code (a text) and note (`u16` byte length, 1 to 1,200 bytes, UTF-8 without control characters, at most 300 characters) |

A type is one byte: `nil` 0, `int` 1, `num` 2, `bool` 3, `text` 4, `duration` 5, `time` 6, `date` 7. With types after it:
`[T]` 8, `T?` 9, `private T` 10, `[K: V]` 11, `T!E` 12, a function 13 with a list of inputs and a result. And 14 with a name from
the types.

What is sent is the signature's length as `u32`, the signature (ECDSA with P-256 and SHA-256, as DER), and the list.

| Most | |
|---|---|
| The list, its signature | 256 KB, 72 bytes |
| Files, one file, all files | 1,000, 4 MB, 16 MB |
| Types inside each other | 16 |
| Notes, one note | 128 languages, 300 characters (1,200 bytes) |

Version 1 has no weights and no notes, and stands for `Usual` with no note. A list whose `important_at` and `urgent_at` are 0 and whose notes are empty is always written as version 1, and version 2 refuses an all-default tail and `urgent_at > important_at` or `important_at > number`. So every list still has one canonical encoding, and new apps read all older version 1 lists. For an older app build in `release/builds` that does not list `Updates.check` among its features, `drip release` leaves weights and notes out so that its list is version 1 and the older app goes on taking updates at the next start.

## On the phone

1. **Offer.** The signature is checked before anything in the list is read. Refused: a key that doesn't count, another app,
   another build, a number that is too old, a release that was undone before, something this build can't do, a new permission,
   a saved type that doesn't fit. The same number again is fine: after an update from the store, it's the same release made
   for the new build.
2. **Files.** The app downloads what is missing. Each file is hashed, written as `.new`, synced and renamed. A download that was cut
   off goes on where it was, unless `state` changed in between.
3. **Finish.** The list is written, then `state`. **The rename of `state` is the one step that counts.**
4. **The next start** notes in `state` that the release was started, syncs that, and only then runs it. Without that note,
   the last good one runs.
5. **The first screen is there.** Now the release is good. The good one before it stays, and files that neither of them needs
   are removed.
6. **If that didn't happen**, the next start tries it once more, and nothing else before that. After two such starts the
   release has failed: the last good one runs, or the one inside the app, and the failed one isn't taken again. It's known by
   its list, because anyone can make a second valid signature from the first.

Every start checks the signature and every file again. A release with a damaged file isn't run, and can be downloaded again.
A new app build wins when its own release has the same number or a higher one, or when it can't do what the other one needs.
A release that came before the new build may go on there, although it was made for the old one: it was checked when it came,
and what is inside the app is older.

`state` is `DRST`, the version as `u32`, the first key as in the list, the lowest number that is still taken and the date of
the newest list, both `u64`, and how often the started one was started as one byte. Then four times (good, the good one before,
started, ready for the next start) a yes or no as one byte, a number and the name of a list. Then the failed ones, at most 64,
and the SHA-256 of all this.

### What the start of the engine calls

[updates.rs](../crates/drip-android/src/updates.rs) in the Android library does this. An app gives [`Updates`](../android/engine/Updates.kt) to
`Engine.start`, and has nothing else to do.

| Call | When | What it does |
|---|---|---|
| `Releases::start` | Each start of an engine, once the one before has closed its files | Picks what runs. When `is_new()`, call `saved.hold()` |
| `shown` | The user has seen the first screen | The release is good. When that went well, call `saved.let_go()`. After an error, call `shown` again, a second later |
| `gone` | After `shown` went well | What `Live::remove_gone` takes: see [What is gone leaves the phone](#what-is-gone-leaves-the-phone) |
| `went_well` | The app has run for ten seconds, or goes to the background, or its user leaves it | This start is no crash. An app is in the background before the user closes it, except with a forced stop |

Decided here:

| Decision | Reason |
|---|---|
| The first screen counts when it was **drawn**, not when the engine has given it to the renderer | A screen that ends the app in Android's own views would be good by then, and what it saved would be on the disk |
| An empty screen doesn't count | A screen with a bug in its own view is empty, and the user could only leave. One that fills later counts from then on |
| When a new release fails before its first screen, the app starts again **by itself** ([`Engine.goesBack`](../android/engine/Engine.kt)) | The engine knows for sure that it failed. The user doesn't have to see a page about it and press "Try again" twice. It ends after two tries |
| One that was good and fails gets the page | It may be only one bug, and starting again by itself might never end |
| An app that closes itself before it has shown anything didn't end well | For the user that is the same as a crash |
| Every start of an engine counts, also a second one in the same process | Android keeps the process for days. So an update doesn't wait for that, only until the app is closed and opened |
| When Android makes the activity anew, that is no start | The engine goes on, and so does its release |
| The files are in `noBackupFilesDir` | A backup may come to a phone with another app build |
| The list in the app has to name the module in the app, or the engine doesn't start | Someone put the wrong files together. That shows at the first try, and not on the phone of a user who never gets an update |
| When the disk can't be read, the release inside the app runs and the app is told | The app works, although it's older |

`Engine.release` says what runs, for [the line of a bug](#the-line-of-a-bug). The releases outlive the engine, so an app whose engine has failed can
still get the repair.

### A job without a screen

[An engine without a screen](native.md#an-engine-without-a-screen) begins with `Releases::start_unseen`:

- **It runs the last good release, and never tries a new one.** Only a first screen that the user has seen makes a release good, and a job has none.
  The new one waits until the user opens the app.
- **Its start isn't counted**, however it ends. A phone ends jobs as it likes, and three of those must not undo a release that works. The other
  way round, a job that works says nothing about a screen that crashes. When the user leaves during a job, the start has ended well.
- **When the user opens the app meanwhile**, `Releases::opens` counts from there on, and the ten seconds begin.
- So a release whose jobs all crash stays. The app itself works, its bugs go to [`Bugs`](native.md#the-log-and-bugs), and the repair comes the usual way.

### A release that crashes later

Each start of a good release adds a byte to a small file, and `went_well` removes that. **Three bytes at a start mean three
starts in a row that didn't end well.** Then the release has failed, and the good one before it runs, or the one inside the app.
The byte isn't synced, so a start doesn't wait for the disk. After a loss of power a start may be missing from the count.

**What the older release finds then.** The bad one was good for a while, so it has saved values, and they stay as they are.
Because of the [rules for saved types](spec.md#when-an-update-changes-them), the older release can read all of them, with one
exception: a record from which the newer one dropped a field that has no default. The rule for a value that doesn't fit:

- It counts as never saved, so the script starts with the first value it names. Nothing crashes.
- Its bytes stay on the disk until the script sets that value. A repaired release still finds them.
- Every other value is read as usual. Putting an old copy of the files back would lose what the user did since.

The files keep every key that a release here can still read. The engine compares a value with its type: see
[what a `saved` looks like](saved.md#what-a-saved-looks-like).

### What is gone leaves the phone

A saved value that is gone from the source would stay on the phone for ever. So each list has the names from `release/gone` that some
older release had and that aren't in the source any more. `Releases::gone` gives those that **no other release on this phone still
has**: not the good one before, not the one inside the app, and not one that waits for the next start. Before the first screen of a new
release it gives none.

A name that a [`was`](saved.md#a-new-name) has is among them by itself, without a line in `release/gone`. It's in the list as a saved value too, with
the type that this release reads it with: the one that it has now, or [the one after the `:`](saved.md#a-new-type). So another release with the same `was` keeps it as well, and types are compared as
always. The engine removes such a value only when it's there under its new name, so an account that hasn't been opened since keeps its own.

The app hands them to `Live::remove_gone` after the first screen, and `Live::clean` removes them in small steps. When one has to
stay, the next start asks again.

| Decision | Reason |
|---|---|
| Only what the developer wrote into `release/gone` | A `saved` that a release doesn't use can still be in the source, behind a `has` or for the next release. The phone can't tell that from one that is gone |
| A value that the release inside the app has stays until the store brings a new app | After three crashes, or with a damaged file, that release runs again |
| An answer that can be fetched again has no line, and leaves when the phone [needs the space](saved.md#limits) | Its name is in no list. Nobody uses it any more, so it's among the first to go |

### The two keys

An app knows two public keys. The first one signs every release. The second one does one thing: it signs a list that names a
new first key. The rule on the phone:

- **Signed with the first key:** the list has to name the key that counts on this phone.
- **Signed with the second key:** the turn in the list has to be higher than the one on this phone.

Once such a release is whole on the phone, one write of `state` puts the new key in, and forgets everything about older
releases: the good ones, the failed ones, the date and the numbers. So a thief who used up the numbers with the first key stops
nothing, and neither does what their release says about saved values. This one is compared with what is inside the app instead.
If it fails, the release inside the app runs, because the older ones could be the thief's. The new key stays.

A new app build has its first key and the turn in its own list. It wins when its turn is higher than the phone's.

**Time.** Checking 50 files with 1 MB together took 4.1 to 4.7 ms at each start, and nearly all of that is SHA-256. This was a
cloud machine with an AMD EPYC processor, without the phone's check of the signature and without the byte for each start. No
phone was measured. If it's too slow there, the phone's own SHA-256 can take its place.

### The download

[`Download`](../crates/drip-engine/src/release/download.rs) says which bytes it wants, and the app's native code asks the server for
them. A script has no part in it, so a broken one can't stop its own repair. The server is a folder of files:

| File | Holds |
|---|---|
| `<short name of the build>/<turn of the first key>.list` | The newest release for such phones, signed |
| `files/<SHA-256>` | A module |

1. The list comes first, and is checked as a whole. A release that this build can't run costs nothing more.
2. Then each missing file, one after the other. What comes is added to `<SHA-256>.part`. A phone that stops in the middle asks for the
   rest the next time, with `Range`. A server that sends the whole file again is fine too.
3. A whole file counts only when its hash is right. Otherwise all of it is thrown away. Pieces aren't synced, because the hash also
   finds what a loss of power did to them.

The turn is in the name, so that a plain server still has the release with a new key for phones that don't know it yet.

[Server.kt](../android/engine/Server.kt) asks for the bytes. An app gives the address of the folder, and nothing more: `Updates(context, "https://..")`.

| Decision | Reason |
|---|---|
| It looks **at the start and each time the user comes back**, but not within 30 minutes of the last look that went through | A repair arrives soon, and a user who changes between two apps doesn't ask each time. A look costs one small file |
| **After a crash, the next start looks at once.** The time of the last look is only on the disk while the app is in the background | That is when a repair is needed most |
| An engine that can't go on makes it look at once too | The user sees a page with "Try again", and that can already be the repaired release |
| After a look that didn't go through, a minute passes before the next one | Being offline costs nothing, and a server that is broken gets some rest |
| The first look waits for the first screen, for up to 3 seconds. Not after a crash | What the app itself fetches first comes first |
| Only 200 and 206 are good. 404 for the list means that there is nothing new, and for a file it's an error | A list that names a file which isn't there was copied to the server too early |
| Another address in an answer is never followed | The network of a hotel answers like that, and the app should only ask the server that it was built for |
| It stops at `most` bytes, and 15 seconds without a byte end it | A bad server can't fill the phone, or keep a look open for ever by saying nothing |
| Only `https`, except on the phone itself, for tests | The signature protects the release. This keeps others from seeing which app a phone has and which release it gets |
| The server hears `drip` as the name of the client | Android's own name for it has the phone's model in it |

[tools/android-update](../tools/android-update) does all this on the emulator, with a folder on the computer as the server: an update that the next start shows, a
phone that stops in the middle of a file, a release that undoes itself, and one that crashes three times.

A server that sends a byte every 14 seconds keeps a look open for long. It holds up nothing but that look. The app needs the permission INTERNET for all
this, and `drip release` warns when it's missing.

## `drip release`

`drip release app.drip AndroidManifest.xml` decides, says why, signs and writes files. Nothing is uploaded. `drip keys app.drip` makes the
keys before the first time. The manifest is the finished one, which the build of the app leaves as a text after merging all libraries.

**With `--try` it says the same, needs no key and writes nothing.** So whoever changes a `saved` can see what people would lose, also without
the right to release. It's a flag and not a part of `drip check`, because only the whole decision, with the manifest and all builds in use, says what a
release says, and `check` runs after every edit and stays quick.

| In the folder `release` | |
|---|---|
| `server/` | What belongs on the web server. Copy `files` first, so that no list names a file that isn't there |
| `app/` | What goes into the app for the store: `release.list`, `files`, `second.der` and `version` |
| `builds/` | Each app build in use: what it can do, and the SHA-256 of its native halves. Take a build out when nobody uses it any more |
| `gone` | The names of saved values that may be lost, one in a line. You write it, and it stays. The phones [remove them](#what-is-gone-leaves-the-phone) |
| `sent/` | The list of every release. Never remove one, because phones can still hold what it saved. And which line each instruction comes from, with the sources, so it never goes to the server |

`builds`, `gone` and `sent` belong in git. Decided here:

- **The version is `42.3`:** the newest app build, and how many releases came after it. Nobody writes it down, so nobody forgets it. A
  build for the store gets the next first number, also when it's never published.
- **The engine counts as changed** when the source that `drip` was built from did. A native half does when a file in its folder `native`
  did, or its `min`.
- **What a script uses is read from the finished module**, not from the source. So a branch that `has` takes out leaves no trace: no
  feature, permission or address.
- **Without `else`, everything stops** and the message names the build and the line. An `on Push.opened` for an effect that a build lacks
  is left out in silence, because it can never happen there, and nobody could write `has` around it.
- **An app starts at its `fn main()`**, which opens the first screen.
- **What the engine itself does is in the lists too**, such as `every` and each part that can be drawn. So a build with an older engine never
  gets a screen that it can't draw.
- **An effect has no version number.** What it looks like is compared, as for [`has`](design.md#when-a-plugin-adds-native-code).
- When a build has an effect but not a permission that it needs by now, the build gets no release, and the message says so.

**Web addresses.** A file's `needs Http("a.com")` is in the module, next to each call. [`needs::allow`](../crates/drip-code/src/needs.rs)
has to come before a plugin hears of a call. It takes only `https://`, and refuses what libraries read in different ways, such as
`https://a.com@b.com`. `/marks` belongs to the only host of the file, and is refused when there are several, so that a form never goes to
the wrong one. A plugin that follows a redirect has to ask `allow` again.

### Whether the list of an app build is true

A phone believes the list inside its app. If that promises too much, a release comes that asks for something nobody there can do. So the last step of
the build is `drip built app.drip AndroidManifest.xml <each libdrip.so> <each classes.dex>`. It stops unless all of this is true:

- `release/app` belongs to the newest build in `release/builds`, and its files are whole.
- The manifest has the same app id and the same permissions as the list. A permission that a library adds later is found here.
- **The finished files were built from the native code that the list describes.** `drip native` makes a name out of each native half, the engine, and
  every feature and type that the scripts can ask them for. The name goes into `Plugins.kt` and into the library, and `drip built` looks for it in the bytes.

| Decision | Reason |
|---|---|
| It looks into the finished files | A folder with an old `libdrip.so` in it is the likely mistake, and only the file itself shows it |
| The library isn't built when its engine is another one than `drip` knows | `drip` notes in `release/builds` which engine it was built from |
| The engine doesn't start when Kotlin and the library have different names | That finds two halves which don't belong together at the first try, also without `drip built` |
| `release/builds` isn't written by the build | It says what `drip release` decided. A build that wrote it could make any mistake true |

It can't see Kotlin of the engine that was compiled earlier and put beside a new `Plugins.kt`. A build that compiles both together, as
[tools/apk](../tools/apk) does, can't make that mistake.

## On the computer

- **Builds with the same features, types and permissions get one release.** What a feature looks like counts, never a version.
- A build that can't run its release gets none, and the message says what is missing. The others still get theirs.
- The store is needed when a native half, the engine, a feature or a permission changed since the newest build. A repair
  inside a native half only shows in its SHA-256, which is kept next to the build's list.
- Saved types are compared with every build and every release ever sent. A wrong change stops everything. Making a value `private`, or
  not any more, is no change of its type.
- **A value that needs another type gets a new name**, and [a function makes it from the old one](saved.md#a-new-type). The type of the old name is
  compared like any other, so a release in which the function would get something else than what phones have doesn't pass. The names of the
  app's types don't count there, only what is in them. The message for a wrong change shows the line to write.
- **A saved name that is gone stops everything too**, because the phone finds a value only by its name, file and scopes:

```text
saved `app.weekly` is gone, so people lose what they have in it. In release 1 it was `[app.Id]`
  `app.per_week` is new and has the same type. If it is the old one, write `was weekly` at the end of its line
  Fix: write it again. Or if all of it may go, add this line to `release/gone`: app.weekly
```

  - A `saved source` counts too when no fetch gives one of its fields, such as `pinned`: what the app set there can't be fetched. One in
    which every field is fetched can go or change. One with inputs has them in its name: `app.marks in app.marks(int)`.
  - When the last such field goes, or a fetch gives it from now on, that needs no word. It's the same as a field that goes from any `saved`,
    and whoever writes it changes just that field. To lose it because another field changed is what nobody would notice.
  - [Another place](saved.md#where-a-value-is-kept), such as `saved(in: .cache)`, is no new name, so it needs nothing.
  - A `saved` that is still in the source, but isn't used by this release or this build, isn't gone.
  - One in a scope has the scopes and the types of their keys in its name: `app.pins in app.Account(text)`. So moving it to another
    scope, or giving that another key, counts as well.
  - The line is in a file and not in the source, because the source has no place left for something that is gone. It needs no new
    word in the language either.
  - **A new name** is `saved per_week = false was weekly`, and [the value goes along](saved.md#a-new-name). The `was` can go once nobody has an older
    release any more, and each release that passes says which one that is. When it goes too early, the message says since which release the value has its new name, and after that `release/gone`
    takes the old one. It finds this in the modules in `release/server` and `release/app`. Without them it says only that the value is gone. It's the
    same for an old line that another value starts with.
  - A phone can have missed a name: `was b, a`. In the wrong order it doesn't pass, because a phone with both would take the older value.
- New web addresses go over the air, and the message always names them.
- `openssl` signs with `.keys/release.pem`. Then the release is checked with the public key of the app, as a phone does.
- `Keys::make` makes both keys. **`.keys/second.pem` belongs away from the computer**, in two places that aren't online.
  Its public half stays as `.keys/second.der`, because each app build needs it.
- When the first key is lost or stolen: move away what is left of it, call `make_first`, and raise the turn by one.
  `sign_new_key` then signs the next release with the second key, also when nothing in the scripts changed. After that the
  second key goes away again. The next build for the store should have the new key inside.
- **The server keeps that release** for phones that don't know the new key yet, for as long as such builds are in use. They
  need it before any later one, and find it under their own turn.
- With the command: move `.keys/release.pem` away, call `drip keys`, and give `drip release` the file of the second key once, after the
  manifest.

## The line of a bug

A module has no lines, so the app never loads them. The developer keeps them in a file for each module: which place in the source
each instruction comes from, the names of functions, and the sources as they were at that release. `Built::lines` makes it.

A phone tells of a bug with a short text: what it is, and the number of the function and instruction, first where it was and then
of up to 31 callers. `drip bug` shows the same as `drip run` would:

```text
$ drip bug release/sent/3-1f0c.lines "Range 3:7 0:2"
stops.drip:12:9: There is no item at this place of a list
  12 |   let a = stops[at]
     |           ^^^^^^^^^
  in `nearest`
  called at stops.drip:4 in `main`
```

- **No value is in the text**, so nothing private can leave the phone this way. That also means that a bug has to be repeated to see why.
- **The file never goes to the server or into the app**, because the sources are in it.
- The numbers fit only their own module. So `drip release` writes one file for each list in `sent`, with the same name and `.lines` at the
  end, and the phone tells the number and the short name of its release too.
- The interpreter keeps the last 32 bugs until the app takes them (`Vm::failures`), so that one event with several tells all.

## Who can do what

| Attacker with | Can | Can't |
|---|---|---|
| The network | Stop updates, which shows in the age of the newest list. Without HTTPS also see which release a phone gets | Change a byte, bring back an older release |
| The server | The same, for as long as they like | Make a release, give a build one made for another, or go below the highest number that was good on that phone |
| The first key | Run any script with the permissions the app has, read what it saves, and **send it to any address**, until a release signed with the second key arrives. Give a list a date far ahead, so that nobody sees that updates have stopped | Add a permission or native code. Name another first key, or keep one away that the second key signed, without also stopping the network. Leave the interpreter, as long as the check of the instructions has no hole |
| The second key | The same, and **lock the owner out** with a first key of their own and the highest turn. Only an app from the store with another second key and the same highest turn helps then | Add a permission or native code |
| The files of the app on the phone | Remove releases, and bring back an older one by removing `state` | Run a script that wasn't signed |

## Where the design has a hole

- **A good release can still be thrown away**, when two starts end before its first screen: the user leaves twice, or the
  battery dies. The engine can't tell this from a release that
  shows nothing. The same is true of three starts that the phone or a debugger ends within ten seconds.
  Going to the home screen and closing the app there is fine once Android has told the app, which took 1.4 seconds on the emulator.
- **A crash after ten seconds, or after the app was in the background once, counts for nothing.** So does one on a full
  disk, where the byte can't be written.
- **What a crashing release saved stays**, also when it's wrong. And a release that fails can lead back to the one inside
  the app, which can be much older than the saved values: with a new key, after damage, or when both good ones crash.
- **What the user does before the first screen of a new release is lost** if the app ends there.
- **A first screen with nothing but an empty box in it counts as good.** Only one without any part doesn't.
- **The computer has to keep the list of every release ever made.** A saved name that was dropped and comes back with another
  type meets the old value. The phone can't find this, because it only knows the release that runs.
- **The age doesn't say why.** It looks the same when nobody made a release for a while. Sending the last release again with
  a new date now and then would tell the two apart, but nothing makes one yet.
- **Until the second key is used, a stolen first key does harm**, and nobody notices the theft by itself. A thief who also
  has the server, or the network of a phone, can keep the new key away for as long as that lasts.
- **The app has to look for updates in native code.** If a script did it, the thief's release would just not look.
- The keys aren't encrypted on the disk. `make` writes the second one to the computer first, so for a moment it's there.
- A damaged `state` forgets the new first key, which releases failed and which numbers are too old. The phone then takes
  the old first key again, until the release with the new one comes once more.

## Updates from a script

Native code still finds, checks and undoes every update. A script can ask to look now, hear what comes, start a ready release, and tune the timing within safe limits. The app draws all UI itself in Drip; Drip has no dialog, bar or loading screen of its own.

### Weight and notes in the signed list

- **Weights:** `Usual`, `Important`, `Urgent`. `drip release` takes `--weight usual|important|urgent` (default `usual`), `--note <text>` for the app's main language (`ORIGINAL`, `"en"`, as in [languages.md](languages.md)), and repeatable `--note-in <lang> <text>` for other languages of the app.
- **Skipped releases:** the list stores two `u64` numbers, `important_at` and `urgent_at` (the highest release number up to this one with at least that weight, or 0). A phone running release `r` gets `Urgent` if `urgent_at > r`, `Important` if `important_at > r`, else `Usual`. That stays 16 bytes forever regardless of how many releases were sent, and still works when a skipped release failed on the phone.
- **Notes:** only the newest release's note is stored and shown. Counted in Unicode characters (`<= 300`) for the author, and bounded to 1,200 UTF-8 bytes with a `u16` length in version 2 of the list (so 300 characters in scripts like Hindi, ~900 bytes, fit without raising the 255-byte limit of other texts). On the phone, the note is chosen for the app's active language, then its base tag, then the app's main language (`ORIGINAL`), else empty text; switching the app's language while a release is ready re-emits the note in the new language.
- **Compatibility:** new apps read version 1 and version 2 lists. Old builds (which lack `Updates.check` in their feature list) get a version 1 list from `drip release` and keep updating at the next start.

### Script interface

Declared in the language (no new module format or VM instruction):

- `enum UpdateWeight { Usual, Important, Urgent }`
- `enum Update { Nothing, Loading(done: num), Ready(weight: UpdateWeight, note: text), Failed(why: Error) }`
- `type UpdateSetup { after: duration = 3s, every: duration = 30m, on_leave: bool = false }`
- `effect Updates`:
  - `check() -> Update` — looks now or joins a look already running, and returns the outcome.
  - `restart()` — starts the ready release now. `saved` stays, `state` begins anew. Does nothing when no release is ready.
  - `setup(how: UpdateSetup)` — tunes native looking once per start (later calls are ignored).
  - `on changed: Update` — fires as state changes (`Loading`, `Ready`, `Nothing`, `Failed`).
- `Updates.state` — read-only reactive state holding the latest `Update`, wired only in modules that read it (zero cost for apps that don't).

### Rules and failure modes

| Decision | Reason |
|---|---|
| **No weight restarts the app by itself** | Even `Urgent` only tells the script; the app asks and the user taps, or the next start brings it |
| **`setup` only makes looks earlier or more often** (`after` clamped to `0..=3s`, `every` to `1m..=30m`, applied at most once) | A broken or stolen script can never stop, delay or hide native looks. After a crash (`!well` or `failed()`), the look is still immediate regardless of `after`. `every` also runs a periodic timer while the app is in the foreground and stops it in `background()` |
| **Native looks stay quiet on failure** | A native look only emits `Updates.changed` for `Loading` once there are files to download (`total > 0`), and for `Ready`. `Failed` only goes to a script-requested `Updates.check()` (and never overwrites a waiting `Ready` in `Updates.state`). An undone release (`Error::Failed`) reports `Nothing` to the script (or `Ready` if another release waits) and still logs to `told` for the developer |
| **Progress is throttled to whole percents** | Emit `Loading` at 0.0 when files start and only when `floor(done * 100)` increases (at most 100 events), serialized so no stale `Loading` arrives after `Ready`/`Failed`/`Nothing` |
| **Manual checks are rate-limited and survive restarts** | `check()` joins any in-flight look; within 60 seconds of a finished look it returns the waiting `Ready` (if any) or the last outcome (`Nothing` or `Failed`), and hits the server only after 60 seconds (or sooner after `failed()`, or after `online()` following a failure). In an engine without `Updates` (developing), `check()` answers `Nothing` at once. Look timestamps (`looked`, `tried`, `manualTried`) live in a process-wide map keyed by folder and `.looked` is written on a clean restart, so restarting does not look like a crash and does not reset the 60-second limit |
| **Looking again while a release waits says `Ready`** | `Download::ended` checks `Releases::ready()` on `Here`/`Older` and on 404, returning `Ready` (with weight and note, 0 file downloads) instead of `Nothing`. When an engine opens a screen after a job (`Releases::opens`), `Engine` also checks `updates.ready()` right away so `Updates.state` is `Ready` from the start |
| **How `restart()` tells the activity and handles jobs** | `Phone` gets `fun restart() { ended() }` (called on `Say::Restart` instead of `ended()`). The activity overrides `restart()` to call `AppEngine.restart(activity, phone)` — which always creates a fresh engine instead of attaching to an unseen job engine — while keeping the old renderer's view on screen until the new engine's first `present()`. Unbegun queued jobs move via `elsewhere`; a job woken in between waits on the folder lock and never hijacks the restart |
| **`restart()` waits until the running release is good** | While `release.is_unsure()` (`shown` has not yet completed), a pending `restart()` waits so held `saved` values are flushed and `state.tried` is cleared before starting `state.next`. Once good, `restart()` presents one final frame (so the app's own loading screen stays visible), flushes `saved`, marks `went_well`, closes the inbox, and sends `Say::Restart`. Double taps restart once |
| **`on_leave: true` restarts only on an idle, visible return** | Never starts a new release while hidden in the background (so leaving never burns `TRIES = 2`). On `background()`, `saved` is flushed and `left` is noted; on `active()`, Kotlin sends `News::ReturnRestart`, and the engine thread restarts only if `calls` is empty, no job is running, and `!is_unsure()`. Otherwise (for instance during `Permission.open_settings()`, a camera or browser sign-in) it runs as a normal `Active` so the waiting call gets its answer, and waits for the next idle return. Screen rotation does not call `background()` and never restarts. If `restart()` races with leaving (`!started`), starting the new engine waits for `onStart` |
| **Same trial and rollback ("undone")** | A release started by `Updates.restart()` or `on_leave` goes through `Releases::start(..., seen: true)` with `saved.hold()` and `drawn()`/`shown()`. If the engine fails before its first screen, `engine.goesBack` retries it once automatically and then falls back to the last good release. If the process itself crashes before the first screen, the next launch retries once and undoes it after the second failed try |
| **Replays** | `Updates.check` answers and `Updates.changed` events record as normal effect answers and events. `News::ReturnRestart` / `Updates.restart` record as `restart`, and `drip replay` stops cleanly there with a note that the app restarted into another release |
| **Early look (`after: 0ms`) measured first** | First-screen latency is measured with `after: 3s` vs `after: 0ms`; if `0ms` slows the first screen noticeably, `after` is clamped to a floor or removed |

### How each promise is tested

- **List format & compatibility:** round-trip v1 and v2, canonical uniqueness under byte/bit damage, 300-char Hindi note (~900 bytes) accepted and 301-char refused, skipped-release max weight (`3 -> 6` with `4` Urgent / `5` Important / `6` Usual), old build getting v1 while new build gets v2 in `drip release`.
- **Looking again while ready & state at start:** Rust and Android tests verifying a second look while a release waits returns `Ready` with weight and note without re-downloading files, returns `Nothing` once that release is running, and shows `Ready` immediately when opening after a job while a release waits.
- **Restart edge cases:** `restart()` called from `main()` waits for `shown`, saves values, and launches `next` (not `tried`); look limits survive across `restart()` without triggering a crash-look; `on_leave: true` during `Permission.open_settings()` (waiting call) does not restart on return and delivers the answer, then restarts on the next idle return; `on_leave: true` never burns a trial try when leaving without returning.
- **End-to-end with a local server:** `Loading` progress (throttled per percent) -> `Ready` with weight & localized note -> `Updates.restart()` keeping `saved` and resetting `state`; cut download in the middle and resume; broken release (both engine failure with `goesBack` and process crash) rolling back after two tries; list signed by another key refused; old list refused; double-tap on Update restarting once; offline/no network reporting `Failed(.Offline)` to `check()` while staying quiet for native looks; script loop calling `Updates.check()` hitting the server only once.
- **App tests (`drip test`):** `answer(Updates.check, ...)`, `happen(Updates.changed, ...)`, `Updates.state`, `calls(Updates.restart)` and `calls(Updates.setup)`, plus an example in `samples/phone`.
- **Performance:** first-screen time measured before and after (and with `after: 0ms`) on one machine.

## Still open

- Checking the instructions on the phone. The engine does that when it loads a module. The computer does it before it signs.
