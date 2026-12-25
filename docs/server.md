# The release server

Only a design: nothing of it is built. [Releases](release.md) work today with a plain folder on any web server, and that stays one way to do it. This server comes in
its place for whoever wants to see all versions, send to a few phones first, and stop a release that goes wrong.

Decided by the owner on 25 December 2026: a program of our own with a bucket beside it that keeps every version, one server for all apps, and one login for the
dashboard. Everything around a release can be set, and what can be a plugin is one.

## What is where

| Part | Does | Without it |
|---|---|---|
| The bucket | Keeps every file, list and change. Phones read from it, or from a cache in front | No updates. The apps go on with what they have |
| The server program | Takes releases, changes channels and shares, stops releases | Updates go on. Nobody can change what goes out until it's back |
| The dashboard | Shows it and has buttons. It's a part of the program that can be left out | `drip` does the same from the command line |
| The developer's computer | Plans and signs, as today | Nobody can make a release |

**The signing keys never go to the server.** So whoever takes it over can hold a release back, but not make or change one: see
[who can do what](release.md#who-can-do-what). For the same reason the dashboard can't go back by itself. It shows the line `drip rollback .. --to 42.7` to run.

## The bucket

Anything that speaks S3, or a folder on the disk for tests and for a single machine.

| Path | Holds | Changes |
|---|---|---|
| `files/<SHA-256>` | A module | Never |
| `lists/<SHA-256>` | A signed list | Never |
| `apps/<app id>/state` | All releases with their numbers, versions, dates and what they went back to, the channels with their shares, and what is stopped or planned | Only as below |
| `apps/<app id>/log/<number>` | Who changed what and when, one file for each change | Never |
| `<app id>/<channel>/<short name>/<turn>.list` | What a phone asks for: a copy of a list | Follows from `state` |

- **`state` is written only "if nobody changed it since"**: S3 has `If-Match` for that, and the folder a lock. When somebody did, the program reads it again and
  decides anew. So there is no database, and the program can be started anywhere, also twice.
- First the files and lists, then `state`, then what phones ask for. If the program stops in between, the next start writes what is missing from `state`.
- When it starts, it tries on a file of its own whether the bucket keeps this promise, and doesn't run with one that doesn't.
- Nothing is removed by itself, because [going back](release.md#going-back) needs the old modules.

## Sending a release

1. `drip release --send` asks for `state` and compares it with `release/sent`, as it does with git today. One that is missing here stops it.
2. It plans, signs, and sends the lists and the files that the server hasn't yet.
3. The server checks the signature with the key of the app, each SHA-256, and that the number is free. **It uses drip-release for that, and has no rules of its own.**
4. Of two people with the same number the second hears whose it is. This is what git [can't promise](release.md#two-developers).

**The signature is the permission to send**, so there is no other secret for that. An app is added once, with its public keys, by whoever has the login.
The sources and the lines of a bug stay with the developer.

## Channels, shares and stopping

- **A channel** is a name with its own newest release, such as `main` and `beta`. To move a release from one to the next is a change in `state`, and the signed list stays
  the same. `beta@-1` is the good one before the newest in that channel. A phone has one channel, which comes with the app or which the app sets.
- **A share** sends a release to some of the phones first. Phones read plain files, so each one decides itself: beside the list for all lies `<turn>.next`, with the
  share from 0 to 100 and the new list. The phone makes a random number once, mixes it with the number of the release, and never tells it. So it isn't always the same phones
  that try things first, and the server doesn't know which they are.
- **Stopping** puts the list from before back, and the share to 0. Phones that have the release keep it, because they never take an older number. They need a repair or
  `drip rollback`, and the dashboard says so.
- **A plan** such as "10 today, 100 tomorrow at 9" is in `state`, and the program does it. When it was away, it does it late, one step at a time.

The share isn't signed. Whoever has the server can send a signed release to more or fewer phones, and can hold it back already today.

## What is a plugin, what is a setting, and what is neither

**Plugins** that an app chooses, through the public interface. An app without them sends nothing and has no byte of them:

| Plugin | Does |
|---|---|
| Counting | Tells how many phones run a release, and how many of its starts and events had a bug: only the release, the short name of the build, the channel and the kind of bug. No name or number of a phone or user, and never a value |
| Switches | Reads values that the developer changes without a release, such as "show the new list". They are data, so the app needs a value of its own for when there is none |

**Settings**, for the server or for each app and channel:

| Setting | At first |
|---|---|
| The bucket, or a folder | A folder beside the program |
| The address that phones ask | That of the program. An app build has its own in it, as today |
| The dashboard | On, with one login. Off means that it isn't there at all |
| Channels, and which one new releases go to | Only `main` |
| Shares and their plan | 100, at once |
| Stopping by itself | Off. With counting: when 2 of 100 starts of a release end with a bug, and twice as many as before it, from 200 starts on |
| How long the log is kept | For ever |

**Never a setting**, because it decides whether a release is safe: signatures and SHA-256, the types of saved values, what a build can do, that numbers only go up, and that
the phone undoes a release that shows nothing. A server with other settings can only be slower or send less.

## Still open

- **How a phone learns its channel**: only from its app build, or also from a script, for a page "Try new versions". A user who leaves `beta` keeps the higher number until `main` has passed it.
- **The new parts on the phone**: `<turn>.next`, the random number and the channel in the path. They belong in native code with [the rest](release.md#the-download). A phone of today finds only the first list.
- **Crates.** A server for HTTP and requests signed for S3 need some, or code of our own. The first needs the owner's yes. HTTPS could be left to what stands in front.
- **Which stores keep "if nobody changed it since".** It has to be tried with each one that is named in the guide.
- **Counting without a number for each phone** counts starts, not phones. Whether "how many phones" is worth more than that is for the owner.
- **The numbers for stopping by itself** are a guess until there are real ones.
- **Old versions cost space.** Whether one may be removed, and who says that no phone can need it.
- **One login** says nothing about who did what. The log would only have a name that each person gives.
