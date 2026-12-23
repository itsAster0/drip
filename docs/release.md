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
| Start | `DREL`, then the version as `u32`, now 1 |
| App | Its id as a text |
| Number | `u64`, goes up with each release |
| Types | A list: name, then `0` for a handle, `1` and a type for a `new` type, `2` and a list of fields (name, type, `1` when it has a default), or `3` and a list of cases (name, list of types) |
| Features | A list: kind (version of the instructions 0, effect 1, part 2, event 3), name, a list of inputs (name, type), and the type of the result |
| Saved values | A list: name, type |
| Web addresses | A list of texts from `a-z 0-9 . - : *` |
| Permissions | A list of texts |
| Files | A list: 32 bytes of SHA-256, size as `u32` |

A type is one byte: `nil` 0, `int` 1, `num` 2, `bool` 3, `text` 4, `duration` 5, `time` 6, `date` 7. With types after it:
`[T]` 8, `T?` 9, `private T` 10, `[K: V]` 11, `T!E` 12, a function 13 with a list of inputs and a result. And 14 with a name from
the types.

What is sent is the signature's length as `u32`, the signature (ECDSA with P-256 and SHA-256, as DER), and the list.

| Most | |
|---|---|
| The list, its signature | 256 KB, 72 bytes |
| Files, one file, all files | 1,000, 4 MB, 16 MB |
| Types inside each other | 16 |

## On the phone

1. **Offer.** The signature is checked before anything in the list is read. Refused: another app, a number that is too old, a
   release that failed before, something this build can't do, a new permission, a saved type that doesn't fit. The same number
   again is fine: after an update from the store, it's the same release made for the new build.
2. **Files.** The app downloads what is missing. Each file is hashed, written as `.new`, synced and renamed. A download that was cut
   off goes on where it was, unless `state` changed in between.
3. **Finish.** The list is written, then `state`. **The rename of `state` is the one step that counts.**
4. **The next start** notes in `state` that the release was started, syncs that, and only then runs it.
5. **The first screen is there.** Now the release is good, and files that no kept release needs are removed.
6. **If that didn't happen**, the next start goes back to the last good release, or to the one inside the app. The failed one
   isn't taken again. It's known by its list, because anyone can make a second valid signature from the first.

Every start checks the signature and every file again. A release with a damaged file isn't run, and can be downloaded again.
A new app build wins when its own release has the same number or a higher one, or when it can't do what the other one needs.

`state` is `DRST`, the version as `u32`, the lowest number that is still taken as `u64`, and three times (good, started, ready for
the next start) a yes or no as one byte, a number and the name of a list. Then the failed ones, at most 64, and the SHA-256 of all this.

**Time.** Checking 50 files with 1 MB together took 4.1 to 4.7 ms at each start, and nearly all of that is SHA-256. This was a
cloud machine with an AMD EPYC processor, without the phone's check of the signature. No phone was measured. If it's too slow
there, the phone's own SHA-256 can take its place.

## On the computer

- **Builds with the same features, types and permissions get one release.** What a feature looks like counts, never a version.
- A build that can't run its release gets none, and the message says what is missing. The others still get theirs.
- The store is needed when a native half, the engine, a feature or a permission changed since the newest build. A repair
  inside a native half only shows in its SHA-256, which is kept next to the build's list.
- Saved types are compared with every build and every release ever sent. A wrong change stops everything.
- New web addresses go over the air, and the message always names them.
- `openssl` signs with `.keys/release.pem`. Then the release is checked with the public key of the app, as a phone does.

## Who can do what

| Attacker with | Can | Can't |
|---|---|---|
| The network | Stop updates. Without HTTPS also see which release a phone gets | Change a byte, bring back an older release |
| The server | The same, for as long as they like. Give a build the release made for another one, if it can run it | Make a release, or go below the highest number that was good on that phone |
| The signing key | Run any script with the permissions the app has, read what it saves, and **send it to any address**. Block later updates with the highest number there is | Add a permission or native code. Leave the interpreter, as long as the check of the instructions has no hole |
| The files of the app on the phone | Remove releases, and bring back an older one by removing `state` | Run a script that wasn't signed |

## Where the design has a hole

- **A good release can be thrown away.** If the user closes the app or the battery dies before the first screen, it counts as failed
  on that phone for ever. Proposal: only after two starts.
- **A release that showed its first screen once is never undone**, also when every later start crashes.
- **Going back doesn't bring saved values back.** A release may drop a field without a default, save, and be undone. The older one
  then misses that field. Proposal: the engine saves nothing until the first screen is there.
- **The rule for saved types isn't enough when it's compared only with releases in use**, as the spec says. A name that was
  dropped and comes back with another type meets the old value. So the computer has to keep the list of every release ever made. The
  phone can't find this, because it only knows the release that runs.
- **A phone doesn't notice that updates are held back.** The list has no date.
- **The list doesn't say for which builds it was made.** That is why the server can mix them up. The short name in the signed list
  would end it.
- **There is one key and no way to change it**, except a new app build. It isn't encrypted on the disk.
- A damaged `state` forgets which releases failed and which numbers are too old.

## Still open

- The command `drip release`, which needs the compiler to make the lists and to build once for each group.
- The download itself. It has to stop reading at the size in the list, and to ask with the short name of the build's list.
- Checking the instructions on the phone. The engine does that when it loads a module. The computer does it before it signs.
- Whether the list in an app build is true. Nothing compares it with the native code yet.
- Taking a release into use while the app runs. Now it's always at the next start.
