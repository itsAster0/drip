# The release server

It keeps every release of all your apps, sends one to a few phones first, and stops one that goes wrong. [Releases](release.md) also work with a plain folder on any web
server, and that stays one way to do it.

Built so far: the program `drip-server` with a folder or a bucket as its store, `drip release --send`, `drip rollback --send`, `drip sync`, `drip channel`, [`drip counts`](#counts) and [`drip switch`](#switches), and what a
[phone](release.md#channels-and-shares) needs for channels and shares, and [the dashboard](#the-dashboard).

## Begin

```text
drip-server new /srv/drip              makes a folder with its settings
drip-server login /srv/drip ann        shows a login once. It goes into the file .keys/login of the app
drip-server run /srv/drip              runs on 127.0.0.1:8087, with the dashboard at /dashboard
```

To look at the dashboard on that machine itself, without HTTPS, write `https off` into `/srv/drip/settings`.

It speaks HTTP and only to its own machine. Put something that does HTTPS in front, such as Caddy or nginx. Then write one line into `release/settings` of the app, and
send the first release. That one also adds the app.

```text
$ cat release/settings
server https://releases.example.com
$ drip release app.drip AndroidManifest.xml --send --data release.json
Release 2, version 1.1
Note (en): Fixes sign-in
Over the air to build 1: 1 file, 13156 bytes
No new web addresses
Release 2 goes to https://releases.example.com, to all phones of `main`
Send it? Type `yes`: yes
Sent release 2, version 1.1
```

The app gets the address and its channel: [`Updates(context, "https://releases.example.com", channel = "main")`](release.md#the-download).

## Live checks

A channel build uses one WebSocket for releases and switches, including notices. To use only timed checks, choose `POLL` when building the app.

```kotlin
Updates(context, server, channel = "main") // WS by default
Updates(context, server, channel = "main", delivery = Updates.Delivery.POLL)
```

Forward HTTP/1.1 upgrades for `/<app>/watch` through the HTTPS proxy. The app opens WSS after drawing and disconnects in the background.
The server sends one binary message with the published log number (eight bytes, big endian) on connection, after changes and every 25 seconds.
A new number reaches 128 phones a second, so that not all of them ask for files at once. It triggers the usual HTTP checks. Repeated numbers do nothing. Signing checks, channels, shares and restart rules stay the same.

The server accepts up to 4096 watches separately from HTTP requests. If a socket fails, the app reconnects with backoff.
Timed checks continue in either mode, including on older servers. Plain folders without a channel use only timed checks.

## What is where

| Part | Does | Without it |
|---|---|---|
| The store | Keeps every file, list and change. Phones read from it, through the program or a cache in front | No updates. The apps go on with what they have |
| The program | Takes releases, changes channels and shares, stops releases | Nobody can change what goes out until it's back. With a cache or a web server on the store, updates go on |
| [The dashboard](#the-dashboard) | Shows it and has buttons. It's a part of the program that can be turned off | `drip` does the same from the command line |
| The developer's computer | Plans and signs, as without a server | Nobody can make a release |

**The signing keys never go to the server.** So whoever takes it over can hold a release back, or [take it back](#taking-a-release-back) with the list that the developer signed for that, but
not make or change one. For everything else the dashboard shows the line `drip rollback .. --to 42.7` to run.

## The store

| Path | Holds | Changes |
|---|---|---|
| `files/<SHA-256>` | A module, or an over-the-air picture (pictures stay plain, with no `.gz`) | Never |
| `files/<SHA-256>.gz` | A module packed once with `gzip -9 -n`, when smaller | Never |
| `patches/<from>/<to>` and `.gz` | A patch between modules named by their SHA-256 | Never |
| `apps/<app id>/log/<number>` | One change: who, when and what | Never |
| `apps/<app id>/state` | All of the log joined | With each change |
| `apps/<app id>/papers/<SHA-256>` | Lists with and without a signature, and what a build is made of | Never |
| `<app id>/<channel>/<short name>/<turn>.list` | What a phone asks for: a copy of a signed list. Served with `ETag: "<sha256>"` and `304 Not Modified` on matching `If-None-Match` | Follows from the log |
| `<app id>/<channel>/<short name>/<turn>.next` | One byte with a share from 0 to 100, a `u16` rule length and its canonical rule text, then the signed list. Always served whole with no `ETag` | The same |
| `<app id>/switches` | The complete [switch file](switches.md#bytes), even when empty | Follows from the log |
| `sessions/<SHA-256>` | A browser that is logged in to [the dashboard](#the-dashboard): whose login, its SHA-256 and the end | Never. It goes when it ended |
| `counts/<app>/<day>/` | Private [daily totals and sketches](counts.md#on-the-server-part-b) | New parts every five minutes, joined hourly and removed after `counts_days` |
| `damaged/..` | What a file held before it was mended | Never |

**One file in the log is the one step that counts.** It's written only if there is none with this number, and all else follows from it. So nothing has to be kept in memory, the
program can stop at any moment, and two can use the same store. The order is: the parts of a release, the log, `state`, what phones ask for. Whatever is missing after a stop
is made at the next start, and every minute. Each start also reads all of the log, and mends a file in it that was damaged long ago.

| Decision | Reason |
|---|---|
| The log decides, and `state` is a copy of it | The design had it the other way round. Then a change was two writes, and a stop between them left a change without its line in the log, or a line without its change. Now either one can be made again from the other |
| The store needs one promise: of several that make the same file, one does | "Write if nobody changed it since" isn't needed any more, and fewer buckets can do that. A folder does it with a second name for a file (`link`), so it needs no lock |
| The program tries that promise at each start, and doesn't run without it | Two changes at once would lose one |
| Each change has its own SHA-256 and that of the one before | A file that somebody edited by hand is found, and the last one proves all the others |
| When both `state` and the log are damaged, that app is closed for changes | Nobody guesses. Phones keep what they get, other apps go on, and the message names the file |
| Papers belong to an app, modules to all | A module is known to everybody who has the app. A list says who made it and what people save |
| A module of an older version of Drip is taken without a look into it | One server has apps of several versions. Their `drip` checked it, and the phone does it again. One of a newer version is refused, so the server is updated first |
| No release is removed by itself | [Going back](release.md#going-back) needs the old modules. `drip channel` says how much room an app takes, and [`drip-server prune`](#pruning-old-modules) frees old ones safely |

### Small patches

When a release lands, the server tries the last five different modules of its build group on each receiving channel,
and those recorded as inside a store build. It also looks back across the trip between a preview and `main`.
The original store modules already come with the releases. Later `--inside` choices are known only where the
`builds/*.inside` files are kept. The plain folder uses them too. `drip sync` makes patches again from the modules it has.

A way back gets no patches. The phone mostly has those files still, and else it asks for them whole.

The plain patch must be smaller than its target and the packed patch at most 70% of the packed target.
An error or a stop can leave a patch out. A request never makes one. Both forms are immutable like modules.
A phone asks for the `.gz` once and can always use [the whole module](release.md#the-download) instead.

## A bucket

With one line, the store is a bucket that speaks as S3 does. Then phones can read [without the program](#phones-without-the-program), and updates go on while it's away.

```text
$ cat settings
bucket https://s3.eu-central-1.amazonaws.com/our-releases
region eu-central-1
$ (umask 077; cat > bucket.key)
<id of the key>:<its secret>
```

The key needs `GetObject`, `PutObject` and `DeleteObject` on what is in the bucket, and `ListBucket`. Without the last one, a bucket says "you may not" in place of "there is
none", and the program doesn't start. Several programs may use one bucket at once.

**The bucket has to make a file only if there is none** (`If-None-Match: *`). The program tries that at each start, and refuses one that can't:

| Tried on 26 December 2026, on one computer | |
|---|---|
| MinIO, its last public source (`7aac2a2c5b7c`) | Works |
| SeaweedFS 4.59 | Works |
| Garage 2.1.0 | **Refused.** It ignores the condition and writes over the file, so of two changes at once one would be lost |
| The buckets of Railway | Works, also in use: three releases, channels, a stop and a restart, over HTTPS |
| Amazon S3, Cloudflare R2, Backblaze B2 and all others | Not tried. Amazon documents the condition. The start says whether it works |

| Decision | Reason |
|---|---|
| `curl` makes the requests and the signature | It needs no crate, and `drip` uses it already. It was tried with `curl` 8.5, and needs 7.75 or later |
| `gzip` packs each module once when it is put on the server (`files/<SHA-256>.gz`), never for a request | It needs no crate either. A module of 2.8 MB gets to 0.8 MB once, and static buckets or caches serve `.gz` straight to phones while plain `files/<SHA-256>` keeps `Range` resume working |
| The key is in `bucket.key`, and only its owner may read it. Otherwise the program doesn't start | It goes to `curl` over its input, never as an argument, because everybody on a computer can read those. No message has it |
| A call is tried again once, but never the one that makes a new file | Its answer may be lost after it was done. Then the second try would find its own file, and say that somebody else was faster. The next `drip release` finds out. It's tried again only when nothing was sent, or the bucket says that it did nothing |
| The program remembers the last state of each app, and asks the log each time whether it still counts | Otherwise each request would fetch `state` again. The last change proves it, so a wrong copy can't be used |
| Each file goes with its SHA-256 | The bucket refuses one that was cut or changed on its way |

**When the bucket is away**, `drip` hears that nothing can be changed now, and phones that read from a cache go on. What was begun is finished when it's back, within a minute. A
program that starts meanwhile says why and ends, so let whatever starts it try again.

**How long it takes**, with 50 ms to the bucket and back, without HTTPS, measured with MinIO. HTTPS adds one or two more ways for each new connection:

| | 50 releases | 1000 releases |
|---|---|---|
| A start, until it answers | 2.6 s | 6.4 s |
| A small release, from its first part until phones get it | 2.1 s | 5.8 s |
| A look each minute (`look`) | 0.9 s | 0.9 s |

A look at one app asks about eight times, and twice more for each list that phones can ask for. With many apps in a bucket that costs money for each request, a longer `look` helps.

### In a container

`tools/server/Dockerfile` makes an image for a host that does HTTPS in front. With a bucket, nothing in the container has to be kept, so it can be thrown away and started
again, and two can run at once. Variables take the place of the files:

| Variable | Holds |
|---|---|
| `DRIP_BUCKET` `DRIP_REGION` | The address of the bucket, and its region |
| `DRIP_BUCKET_KEY` | `<id of the key>:<its secret>` |
| `DRIP_LOGINS` | A line for each login: a name, and the SHA-256 of its secret. The secret itself stays with the person |
| `DRIP_SETTINGS` | More lines for [`settings`](#settings), if there are any |
| `PORT` | Where it answers. 8087 without it |

A login for it is made on any computer, and is then `ann:<secret>`:

```text
$ secret=$(openssl rand -hex 32)
$ printf %s "$secret" | sha256sum     what DRIP_LOGINS gets after the name
```

**On Railway** that is a project with a bucket and an empty service. `RAILWAY_DOCKERFILE_PATH` is `tools/server/Dockerfile`, and the others refer to the bucket, so no key is copied:
`DRIP_BUCKET` is `https://${{releases.BUCKET}}.t3.storageapi.dev` and `DRIP_BUCKET_KEY` is `${{releases.ACCESS_KEY_ID}}:${{releases.SECRET_ACCESS_KEY}}`. Its buckets can't be opened for
everybody, so phones always read through the program. A small release took 3 to 4 seconds to send there.

### Phones without the program

Everybody may read `files/`, `patches/` and the folder of each app, such as `in.example/`. **Never open the whole bucket**: `apps/` has who made which release, and the lists that never went
out. The program and `drip-server check` warn when it's open. A policy for the bucket:

```json
{"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Principal": "*", "Action": "s3:GetObject",
  "Resource": ["arn:aws:s3:::our-releases/files/*", "arn:aws:s3:::our-releases/patches/*", "arn:aws:s3:::our-releases/in.example/*"]}]}
```

Phones ask for the same paths that the bucket has, so its own address can be the one in the app. Then nothing is in front, and `drip` needs another address, that of the
program. A bucket that doesn't let everybody list its names says 403 for a file that isn't there. A phone takes that as "there is none" for a share and for a channel that
somebody joined. For its own channel it's an error, which only the developer hears of, until the first release over the air for that build is there.

Something in front is better: it's one address, a cache, and the place for HTTPS. This was tried with nginx 1.24 in front of MinIO, with the program ended and with the bucket away:

```nginx
proxy_cache_path /var/cache/nginx/drip keys_zone=drip:1m max_size=1g inactive=30d;
server {
  proxy_cache drip;
  proxy_cache_use_stale error timeout updating http_500 http_502 http_503;
  # `^~`, or a module that a developer sends would go to the rule after it.
  location ^~ /api/ { proxy_pass http://127.0.0.1:8087; proxy_cache off; client_max_body_size 5m; }
  location ^~ /dashboard { proxy_pass http://127.0.0.1:8087; proxy_cache off; }
  location = / { proxy_pass http://127.0.0.1:8087; proxy_cache off; }
  location ~ ^/ext/counts/[^/]+$ { proxy_pass http://127.0.0.1:8087; proxy_cache off; client_max_body_size 4k; }
  location ~ ^/patches/[0-9a-f]+/[0-9a-f]+(\.gz)?$ { proxy_pass https://our-releases.s3.amazonaws.com$uri; }
  location ~ ^/files/[0-9a-f]+(\.gz)?$ { proxy_pass https://our-releases.s3.amazonaws.com$uri; }
  location ~ ^/[^/]+\.[^/]+/(switches|[^/]+/[0-9a-f]+/[0-9]+\.(list|next))$ {
    proxy_pass https://our-releases.s3.amazonaws.com$uri;
    proxy_ignore_headers Cache-Control;
    proxy_cache_valid 200 404 10s;
  }
}
```

A module can be kept forever, because its name says what is in it, and the bucket says so to a cache. A list changes with each release, so it's kept for 10 seconds at most while the
bucket answers. A stop then also takes 10 seconds longer.

## Sending a release

1. `drip` asks for the log, and compares the releases there with `release/sent`. One that is missing here stops it.
2. It plans, says what goes where, and asks. `--yes` doesn't ask.
3. It signs, and puts everything into `release/waiting`.
4. It sends the parts that the server hasn't, and last a **slip**: what belongs to the release, signed with the key of the app.
5. The server asks [drip-release](../crates/drip-release/src/slip.rs) whether it's right, as each phone would. It has no rules of its own for that.
6. Only now the release gets its place in `release/sent`.

**The slip says what a release is, and the login who may talk to the server.** Sending needs a login in `.keys/login` or `DRIP_LOGIN`; without one `drip` says how to get one
before it builds or signs anything. The login goes to the server as `Authorization: Bearer <token>` through the input of `curl`, never as an argument, a log or an error.
A token is up to 4,096 bytes without control characters, and may contain spaces and punctuation. A 401 says the login isn't right, a 403 names the right that is missing and a
409 says the app changed or the release is already there, with what to do about it.
The slip has the SHA-256 of the slip before it. That does three things: nobody can send without having seen
the newest release, one signature proves the whole history, and of two people with the same number the second hears whose it is:

```text
Release 2 is there already. Ann made it on 2026-12-25 18:44 UTC
Yours wasn't sent, and nothing in `release` has changed
  Fix: get theirs (`drip sync`, and `git pull` for the sources), and make yours again. It gets the next number
```

| Decision | Reason |
|---|---|
| A slip, and not only the signed lists | A release that only goes to the store takes a number too, and its list has no signature |
| When the network ends before the answer, the next command finds out | Both are likely then. `release/waiting` stays until `state` says whether the release landed, and keeps its lines for `drip bug` |
| Releases that are only here go first | An app with a past moves to the server this way, and so do repairs that were made while the server was away |
| `drip release` without `--send` also looks at the server, when one is set | The number has to be right. When nobody can be reached it says so and goes on, because a repair can't wait |
| The server is told nothing about sources and lines | They stay with the developer, in git |

`drip sync` gets what is missing here: the lists, the modules, any over-the-air pictures (`air_assets`), and `release/app` for the next app for the store. It checks the newest slip with the key that is here, and all
else by its SHA-256. It never replaces a release that is here. What the server has lost or damaged, and somebody still has, comes back to it. Old modules and pictures that were removed by
[`drip-server prune`](#pruning-old-modules) are skipped instead of failing or being uploaded back; pass `--restore` to upload them again.

A slip is text, one line for each part, and there is only one way to write each. In front of it are the length of the signature as `u32` and the signature, as for a list:

```text
drip slip 1
app in.example
number 9
version 42.7
at 1798224250
by Ann
after <SHA-256 of the signed slip before>
back to 7            # or `back to app` for `drip rollback --to-app`
preview login-fix    # for `drip preview`
refresh of 7         # for `drip release --refresh`, instead of a preview or rollback
air <SHA-256 of the list> <SHA-256 of it with its signature>
way_back <SHA-256 of the list that takes phones back> <SHA-256 of it with its signature>
inside <SHA-256 of a list that is only in the app for the store>
past <SHA-256 of a list from before the app came here, without a signature>
build 42 <SHA-256 of its list> <SHA-256 of what its native halves contain>
```

A `way_back` line belongs to the builds of one `air` line. The server checks it as a phone would that has this release. A rollback has none, and one that isn't right stops the whole release.

Only one of `back to`, `preview` and `refresh of` can appear. A [refresh](release.md#refreshing-a-release) goes to the regular
channels that already have that code for everyone. A share, rule, scheduled start or stopped release blocks it.
The server checks this again when it takes the slip. It checks each list against the latest regular list for that build group,
allowing only the number, date and data to change. A refresh takes no extra place among the releases kept by `prune`.

Commands that use the new core server (`drip release --send`, `rollback --send`, `preview`, `sync` and `channel`) use its seven operations under `/v1` (`docs/server-core.md`)
and need the login for reading as well as for writing. A server built on the core may give each login its own rights; a refused command says which right is missing.
`drip counts`, `drip switch` and the flags `--remind`, `--stop-bad` and `--revert-bad` stay on the old `/api/` server for now. Signing keys and passphrases stay off the server.
The commands that moved (`release --send`, `rollback --send`, `preview`, `sync` and `channel`) also take `--json` for one JSON object on standard output,
with everything else on standard error and no question. A change then needs `--yes`.

## Channels, shares and stopping

A **channel** has its own newest release. Every app has `main`. An app build names its channel, and a user can [join another](guide/channels.md).

| Command | Does |
|---|---|
| `drip channel app.drip` | Shows what each channel has, how much room it takes, and the last changes |
| `.. beta --add` | Makes a channel. It begins with what `main` has |
| `.. beta --new --share "10, 100 after 1d"` | New releases go there, first to 10% of its phones |
| `.. main beta@` | `main` gets the newest of `beta`. `beta@-1` is the good one before that, and `42.7` a version. With `--share` too |
| `.. main --share "50, 100 after 6h"` | The release on its way goes to more phones |
| `.. main --stop` | The one on its way stops, or else the channel has what it had before |
| `.. main --revert` | Phones that have the newest release [go back](#taking-a-release-back) to the code before it, without a key |
| `.. main --stop-bad on` | One on its way [stops by itself](#stopping-a-bad-release-by-itself) when too many starts are bad |
| `.. main --revert-bad on` | Then it's also taken back by itself |

Each says what will happen and asks. When somebody changed something meanwhile, nothing is done, because the yes was for something else.

```text
$ drip channel app.drip main --stop
Now `main` has release 4, version 1.3 for all phones
After this `main` has release 3, version 1.2 for all phones
  Phones that have release 4 already keep it, because they never take an older one. Taking the release back (`--revert`) repairs those
Do it? Type `yes`:
```

| Decision | Reason |
|---|---|
| **Going back goes to all phones at once**, in each channel where phones may have what is undone | It's a repair. If it went to a tenth first, or only to `beta`, the others would stay broken |
| A channel only gets a newer release | Phones take no older one, so it would look as if something had happened |
| A build for which a release has nothing new keeps the newest that there is for it | As without channels |
| **Each step of a plan waits from the one before**, also when the program was away | Somebody wants to see what the first step did. Two steps at once would show nothing |
| A share can go down, but not within a plan | Phones keep what they have, so fewer only means that no more get it |
| Stopping can go on, one release after the other, until nothing is left | Only a person knows which one was good |
| A channel can't be removed | An app build may ask for it for years |
| `beta` doesn't follow `main` by itself | It may stay on something that is tried for longer. `drip channel` shows both. Phones that joined it still take what `main` has when that is newer, so nobody is left behind in it |

**The share and the rule aren't signed.** Whoever has the server can send a signed release to more or fewer phones, and can hold it back anyway.

[A phone decides itself](release.md#channels-and-shares) whether it fits the rule and is in the share: no fact about the phone is ever sent, and it mixes its own random number with the number of the release. A phone that downloads a module file which only a ruled release (such as `language hi`) gives out still shows by asking for that file that it fits the rule; the rule is still the better way, because the server learns nothing from phones that don't fit and the phone names nothing. So it isn't always the same phones that try things first. Phones that leave `beta` keep the higher number until `main` has passed it.

### Which phones, and when

Beside a share, a channel's release can have a **rule** (`--for`), a **moment to begin** (`--at`), and **hours for automatic steps** (`--steps`). The same flags work with `drip channel` and `drip release --send`.

| Command | Does |
|---|---|
| `drip channel app.drip main --share 10 --for "android 12.., language hi en, maker acme"` | Sends the release on its way to 10% of phones that fit all three |
| `.. main 42.7 --for "cpu arm64" --at "2026-12-28 09:00"` | Begins release `42.7` at that moment for arm64 phones |
| `.. main --share "10, 50 after 6h, 100 after 1d" --steps "mon-fri 9-17"` | Steps only on Monday to Friday, from 09:00 up to 17:00 |
| `.. main --for all` / `.. main --steps any` | Removes the rule or the hour window from the release on its way |
| `.. main --cancel` | Takes back a release or plan that is waiting for `--at`, before it begins |
| `.. beta --new --share "10, 100 after 1d" --for "android 12.." --steps "mon-fri 9-17"` | Sets what new releases get at first (channel, share, rule and step hours) |
| `.. --remind 30d` (or `off`) | Sets when `drip channel` and the dashboard warn that phones outside a rule have had nothing new |
| `drip release app.drip AndroidManifest.xml --send --share 10 --for ".." --at ".." --steps ".."` | Sends a new release with those in one step, instead of the app's defaults |

On a server built on the core, plans by time (`--at`), their starts and the steps of a plan wait until something runs `Advance` there. The core cannot know whether
a server runs it, and there is no address to send them to; the command only stores the plan in the state. Until something runs `Advance`, the release or step simply waits.

**The rule.** Clauses are separated by commas, and **all** of them have to fit. Several values after one word mean **one of** them. No `or`, `not`, parentheses or free expressions. Values with a space or comma use single quotes, such as `model 'pixel 8'`.

| Word | Fits | Example |
|---|---|---|
| `android` | Major Android version: one number or an inclusive range (`a..`, `..b`, `a..b`, 1 to 99) | `android 12..`, `android 12..14`, `android ..10 14..` |
| `language` | The language of the app, case-insensitive; a tag fits itself and its regions (`en` fits `en-US`) | `language hi en`, `language pt-br` |
| `cpu` | Processor kind: `arm64`, `arm32`, `x86` | `cpu arm64`, `cpu arm32 x86` |
| `maker` | Phone manufacturer, case-insensitive exact match | `maker acme`, `maker 'hmd global'` |
| `model` | Phone model, case-insensitive exact match | `model 'pixel 8' 'pixel 8 pro'` |

A rule has at most 16 clauses, 32 values per clause, 64 bytes per value, and 1,024 bytes in total. A word may not appear twice, and unknown words are refused by the server and `drip`. Adding a new fact later is one entry in the shared fact table: older phones read an unknown word in `.next` as "not me" ([release.md](release.md#channels-and-shares)).

**What follows from a rule at 100%.** A release with a rule at 100% is **not** for all phones of the channel, so it stays in `.next` (with share 100 and its rule), and `.list` keeps the previous unrestricted release:

- **A newer release for all phones (100%, no rule)** moves into `.list`, ends the ruled release in `.next`, and clears the reminder timer.
- **A newer release with a rule or a share below 100%** replaces `.next`. A channel has one `.next` at a time: phones that already took the previous release keep it, and phones of the old rule that haven't looked yet no longer get it and stay on `.list`. Both `drip channel` and the dashboard say this before "Do it?", naming the release they stay on.
- **Widening a ruled release to all phones** (`--for all` at 100%, or "Give it to all phones" in the dashboard) moves it into `.list` and removes `.next`. Changing only `--share` on an active release keeps its rule and hours so a safety filter isn't dropped by accident.
- **`beta@` and `beta@-1`**: `beta@` is the newest live release of `beta` (including one in `.next` with a rule at 100%, never one waiting for `--at`). `beta@-1` is the good unrestricted release before it.
- **`--stop`**: removes `.next` (so phones fall back to `.list`), ends any active plan, and marks the release stopped; phones that already took it keep it until `drip rollback --send`. It works at any hour. **A stop has to hold**: if a waiting `--at` change or plan is for the same (or an older) release, `--stop` clears it too so nothing brings a stopped release back at 9:00 by itself. If a different, newer release is waiting for `--at`, it stays, and both `drip channel` and the dashboard say so before "Do it?" ("Release 11 still begins on ..") and name `--cancel`. If nothing is in `.next` and a release is waiting for `--at`, `--stop` refuses and points to `--cancel`, so nobody pops `.list` by mistake.
- **A repair (`drip rollback`)** always goes to 100% of all phones of every affected channel at once, with no rule, no `--at` and no `--steps`, and clears any active `.next` or waiting release there. `drip rollback` refuses `--share`, `--for`, `--at` and `--steps`.
- **`drip sync`** fetches every release of the server as before, whether it is for all phones, behind a rule or waiting for `--at`, because rules and times belong to channels and not to releases.
- **Words on both pages**: `drip channel` and the dashboard use the same functions, such as ``all phones of `main` with Android 12 or later`` and ``10% of the phones of `main` with Android 12 or later, language hi or en, maker acme``.
- **Nobody forgotten**: each channel tracks when a ruled release first left phones outside the rule behind on `.list`. Replacing one ruled release with another doesn't reset that timer; only an unrestricted release or stopping the ruled release does. Once that passes the reminder threshold (`30d` at first, configurable from `1d` to `365d` or `off`), both `drip channel` and the dashboard warn with the channel, the days and the release those phones are still on.

**When: `--at` and `--steps`.**

- **`--at "2026-12-28 09:00"`** schedules a release (`drip release --send`, `drip channel <ch> <rel>`) or a plan/share change on the active release (`drip channel <ch> --share .. --at ..`). `drip` parses it in the developer computer's local time zone (or an explicit `UTC` / `+HH:MM` / `-HH:MM`), stores it as a UTC moment in the log, and shows both local time and UTC before asking "Do it?". It must be in the future and at most 90 days ahead.
- **While waiting**, the scheduled release sits apart from `.list` and `.next`, so phones keep seeing whatever is live now (including an active ruled release). `--cancel` (or "Take back" in the dashboard) removes it before it begins without marking it stopped, because no phone ever saw it. A repair (`drip rollback`) or an immediate newer release clears any waiting release.
- **When the server's clock reaches `--at`**, `tick` writes a `begin` entry by `"the plan"`, and the release starts with its first step waiting from that actual start moment. `--at` begins at the chosen moment even outside `--steps` hours.
- **`--steps "mon-fri 9-17"`** restricts automatic plan steps to those days (`mon`..`sun`, ranges such as `mon-fri`, comma lists such as `mon,wed,fri`, or `all`) and whole hours (`start-end`, `0 <= start < end <= 24`, start inclusive, end exclusive), with a fixed UTC offset (`UTC` or `+HH:MM` / `-HH:MM`). On the developer's computer, leaving out the offset uses the computer's current local offset and shows it before asking; in the dashboard (no script), leaving it out means `UTC`. Because it is a fixed offset and not a named time zone, it is an hour off after a change to or from summer time; the offset is always shown wherever the hours stand (`mon-fri 9-17 +05:30`), also for defaults set long ago.
- **After the server was away**, `tick` only fires a plan step when both its wait has passed **and** the current server time is inside `--steps` hours. So a server that returns at 18:00 waits until 09:00 the next allowed day, and each further step waits from when the step before actually ran. Manual actions (`--stop`, `--cancel`, `--share`, "Go on to X% now") work at any hour.

| Decision | Reason |
|---|---|
| A rule at 100% stays in `.next`, and `.list` keeps the last unrestricted release | Phones outside the rule still need `.list` to fall back to, and a channel can always widen or stop the ruled release without breaking them |
| One `.next` per channel | Keeps the phone to one extra request per channel, and keeps channel state simple to read and confirm |
| Waiting releases (`--at`) stay separate from `.next` until they begin | Scheduling Monday's release doesn't interrupt an active rollout or ruled release over the weekend, and taking it back leaves nothing in `stopped` |
| `--cancel` is separate from `--stop` | Stopping a live release in an emergency and taking back an unstarted schedule must never be confused, and `--stop` never pops `.list` when a release is only waiting |
| Changing `--share` on an active release keeps its rule and hours | Prevents accidentally dropping a safety filter like `maker acme` when raising a share from 10% to 50%; `--for all` or "Give it to all phones" widens it explicitly |
| `--steps` stores a fixed UTC offset in the log, not an IANA zone name | `Book` is replayed deterministically on the developer's computer and in minimal server containers (`tools/server/Dockerfile`) that have no `tzdata`. It is an hour off after a summer-time switch, so the offset is always shown beside the hours |
| `tick` checks both `due <= now` and `hours.allows(now)` | After a server outage that ends outside working hours, a missed step waits for the next allowed window instead of firing at night |
| `drip release --send` with `--share`, `--for`, `--at` or `--steps` needs a login and lands in one log entry | A signing key alone still can't bypass the owner's rollout defaults, and one atomic entry guarantees phones never see the release with the wrong rule or share for even a moment |
| The 30-day reminder counts from when a ruled release first left other phones behind, not from the age of `.list` | An app with no release for 40 days shouldn't warn one minute after starting a one-day test behind a rule |
| Single-line log encoding for channel changes (`\|` separator, forbidden in rule values) | Dashboard confirmation forms carry the encoded change in `<input type="hidden">`, where browsers rewrite newlines to `\r\n` |
| "Only with Wi-Fi" is not a rule fact | Over-the-air updates carry only bytecode modules: 27 to 124 kB across the eight apps in `samples/*` ([release.md](release.md#channels-and-shares)), smaller than one photo |

**What can go wrong, and how it's tested:**

- **Server and phone disagree on a rule**: both sides are tested against one shared table of cases covering all five facts, ranges, quotes, case, language prefixes, invalid rules and unknown facts.
- **Wrong clock, outage, or timezone bug**: server tests drive `Keeper` with a controlled clock across `--at`, `--cancel`, `--stop` (including clearing a waiting change for the same release and preserving a different waiting release), `--steps` boundaries (weekends, after-hours recovery, multi-step waits after downtime) and the 30-day reminder.
- **Two programs on one bucket, or two people at once**: tested with two `Keeper`s seeing the same `begin` and `step` moment simultaneously and with stops in between (each happens once, because only one creates the log file and the other sees it already applied), `seen` conflict checks (409 "Somebody was faster"), and against a bucket store.
- **Dashboard injection or CSRF**: tested with `<script>` in rule values, missing/wrong tokens, foreign `Sec-Fetch-Site`, and every new button/form over HTTP without script.

### Taking a release back

`drip release --send` also signs [the way back](release.md#a-way-back-that-is-signed-in-advance) from each release, and the server keeps it. "Bring back phones on release 9" on the dashboard,
or `drip channel app.drip main --revert`, uses it. It needs a login and no key:

- `.list` has what the channel had before, so nobody else gets release 9.
- `.next` has the way back, for everybody. A phone with release 9 takes it at its next look, and runs the code before it from the next start on. Others leave it out.
- What people saved stays, as after a rollback.
- **Only the newest release of a channel can be taken back, and only by one step.** For more there is `drip rollback .. --send`.
- **It's for good.** Phones that went back never take that code again, so no channel can give it to more phones. Repair it in a new release. When another channel still has it, the page says so.
- **The next release ends it.** For builds that get nothing from the next one, the way back stays. While the next one goes to only a part of the phones, it has the place in `.next`. So a phone that still
  has release 9 and isn't in that part waits. When the next one is stopped, the way back is there again.
- When a build has no way back, the page names it. A rollback and a release that is only in the store have none.
- A phone that joined `beta` looks in both channels, and each can have its own way back.

### Previews that end by themselves

`drip preview app.drip AndroidManifest.xml <slug> [--ttl 14d] [--allow-saved] [--yes] [--try] [--data release.json]` sends a build straight to a self-expiring channel `preview/<slug>` (never `main`), prints its landing page address `<server>/ext/preview/<app>/<slug>` and a terminal QR code (up to 134 bytes; longer addresses print a sentence and the address only). When that address gives 404, it prints the channel `preview/<slug>` instead of the link.

- **Isolated from normal releases.** A preview's signed slip and `release/sent/<n>.about` carry `preview <slug>` (never together with `back to`). The server takes such a slip only into `preview/<slug>`, refuses to put it into any other channel, and refuses non-preview slips in a preview channel. `drip release`, `drip release --diff`, `drip release --inside`, `drip rollback`, `@` and `@-1` all leave previews out, and `--to` with a preview version is refused. Rollbacks are never placed into preview channels, because phones in a preview also check their own channel. Release numbers still count up over previews too, because a phone never takes a lower number.
- **Saved values stay untouched.** `drip preview` stops if any `saved` value or type is new or different from non-preview releases, or if anything is `gone`. Pass `--allow-saved` to let it through: what testers save stays on their phones, and later releases are checked against it.
- **Limits and expiry.** `--ttl` goes from `1h` to `90d` (default `14d`), and a server allows at most 50 active previews per app at once. Use `drip channel app.drip preview/<slug> --ttl 30d` to give a preview more time, or `--end` to end it early. The dashboard shows previews apart from regular channels with their end time, and has buttons to end or extend them (logged and confirmed like any other change).
- **Landing page (`/ext/preview/<app>/<slug>`).** Plain HTML with no scripts, a strict `Content-Security-Policy` and `Cache-Control: no-store`. It shows only the app id, slug and end time, and gives the same `404` whether a slug never existed or already ended. Its button opens `<app-id>://preview/<slug>` (or shows only the channel name to type when the app id cannot be a URI scheme, such as one with `_`).
- **After it ends.** `drip-server` removes `<app>/preview/<slug>/*` and answers `410 Gone` for its `.list`. On `410 Gone` (and never on `404`), a phone leaves the preview channel and deletes `releases.channel`. A static bucket cannot answer `410`, so phones there keep asking (one small request per look, while their own channel is still asked too). For 7 days, `.next` there still has the way back that was signed with the preview, so phones that look within that time go back to what they had before, and leave after that. With `drip preview --no-revert`, when no way back
could be signed, or when a phone looks later than that, testers keep the preview's code until their own channel has a higher release number. Ended preview modules may be removed by `drip-server prune` like any other unreferenced files.

### Stopping a bad release by itself

`drip channel app.drip main --stop-bad on` turns it on for a channel, and `off` turns it off again. It reads and changes the `stop_bad` part at `/ext/stop_bad/<app>/<channel>`; without that part, `drip channel` shows no rule and changing one says the server has none. The dashboard has it too, at each channel. The app needs [`use counts`](counts.md).

- **When:** 2 of 100 starts are bad, and twice as many as with the release before, from 200 starts on. Others are set with `--stop-bad "5% 3x from 1000"`. A bad start ends
  with a bug or a crash, or the phone went back to the release before. These numbers are a guess until there are real ones.
- **Only what goes to a part of the phones**, because of a share or a rule. It then stops as with `--stop`, also in the middle of a plan. One for all phones stays until a person does
  something. So it's of use only with a plan, such as `--new --share "10, 100 after 1d"`.
- **It only stops.** Phones that have the release keep it until somebody [takes it back](#taking-a-release-back). With `--revert-bad on` the server does that too, at the same moment. It's off at first, because
  [anybody can send false counts](counts.md#false-messages): with a few hundred of them, a stranger could take a good release from the phones that have it, for good. They could do nothing worse.
- **At least 5 phones have to have had trouble.** One that can't start the app any more says so again and again. When phones send no ids, 5 bad starts do.
- **On its first day, a good start counts for more.** A phone says at once that something went wrong, and only once a day by default (`counts.interval`) that all is well. So after 6 hours each good
  start counts for 4. Without that, each release would look bad at first.
- When the release before had fewer starts than that, there is nothing to compare with, and only the first number counts.
- The server looks every five minutes, at the starts in all channels. The log says ``the counts stopped release 9, version 42.7 in `main`: 31 of 412 starts were bad, and 3 of 5000 with the one before``.
- **A person can let it go on** with the button on the dashboard, or with `drip channel app.drip main 9 --share 10`. Then it isn't stopped by itself again.

## Counts

The optional [counts plugin](guide/counts.md) sends up to 4 KB to `POST /ext/counts/<app>`.
Reports can be forged. A report never changes a rollout. Keep `counts/` private in the bucket.
Reports live under `counts/<app>/` in the store, away from every channel name.
Only an app key or login can read `GET /api/<app>/counts`. The browser uses its usual session.
The server keeps no address from a phone. Check whether the proxy logs addresses.

## Switches

After sending a release with [switches](guide/switches.md), use the app's **Switches** page or the command line.
A login can change them across all channels. Every value and rule is public. No signing key is needed.

| Command | Effect |
|---|---|
| `drip switch app.drip` | List declarations by release, defaults, timing, current overrides and waiting changes |
| `drip switch app.drip new_list on --share 10 --for "android 12.."` | Enable the new list for about 10% of matching phones |
| `drip switch app.drip new_list --share "50, 100 after 1d" --steps "mon-fri 9-17 UTC"` | Keep the rule and let the share grow during working hours |
| `drip switch app.drip new_list off --at "2027-01-04 09:00 UTC"` | Schedule a replacement. Pick a future time within 90 days |
| `drip switch app.drip new_list --cancel` | Remove only the waiting change |
| `drip switch app.drip new_list --stop` | Clear the value, its plan and any waiting change, even for an old name |

Use `on` or `off`, an integer, a finite number, text or an enum case such as `Nearest`. Only the newest release can supply a name and type for a new value.
A different value starts at 100% without a rule unless you specify an audience. Editing the same value keeps omitted settings.
An immediate edit replaces any waiting change. A scheduled edit leaves the current plan running until it begins.
The [rules and clock](#which-phones-and-when) work as for channels. The preview shows which older releases would use their defaults.
Add `--yes` to confirm from a script and `--json` for structured output.

The log includes the distinct sets of switch declarations in the checked lists of each release, so a restart needs no extra reads to replay changes.
Before logging a change the server reserves the larger of the active and waiting entries for each name. That keeps every [public file](switches.md#bytes)
within 128 entries and 64 KiB, even when several timers fire after an outage. A good empty file clears old overrides.
The name `switches` is reserved because a folder cannot hold both a channel directory and the public file at the same path.

## The dashboard

`drip-server` has pages for a browser at `/dashboard` of its own address, such as `https://releases.example.com/dashboard`, and `/` leads there. They say what `drip channel` says, from the same
functions. `dashboard off` in [`settings`](#settings) takes them away, and then no byte of them is given out.

| Page | Shows |
|---|---|
| `/dashboard` | All apps, what each of their channels has, and the last change. Without an app it says how to send the first release |
| `/dashboard/in.example` | The channels with their shares, and when the next step of a plan comes. The newest 10 releases and changes |
| `/dashboard/in.example/counts` | Daily and monthly phones, starts, crashes, bugs and memory by release. The same as `drip counts app.drip` |
| `/dashboard/in.example/switches` | Defaults, values, plans and which releases declare each name. Review and confirm edits, advance a step, cancel or stop |
| `/dashboard/in.example/releases` | 50 releases, and a link to older ones: who made each and when, its weight, its data, how much it brought, which channels have it, and what it went back to |
| `/dashboard/in.example/changes` | 50 changes in words, and a link to older ones: "Ann stopped release 9, version 42.7 in `main`, 3 hours ago" |

| Button | Does | As `drip channel app.drip` |
|---|---|---|
| Go on to 40% now | The next step of the plan, without its wait. The rule, hours and later steps stay | `main --share "40, 100 after 1d"` |
| Give it to all phones | Ends the plan and removes any rule, so all phones get it | `main --share 100 --for all` |
| Stop release 9 | The one on its way stops, or else the channel has what it had before | `main --stop` |
| Bring back phones on release 9 | Phones that have it [go back](#taking-a-release-back). When that can't be, the page says why | `main --revert` |
| Take back release 10 | Cancels a release or plan that is waiting for `--at` | `main --cancel` |
| Go on with release 9 | After a stop: the same release goes out again, with the share, rule, time and hours typed | `main 42.7 --share 10 --for ".."` |
| Change the share, rule or hours | `10`, or `10, 50 after 6h, 100 after 1d`, plus optional rule, start time and step hours | `main --share ".." --for ".." --steps ".."` |
| Give it another release | One that is newer than what all phones of the channel have, with optional share, rule, time and hours | `main 42.7 --share ".." --for ".." --at ".."` |
| Let them go somewhere else | The channel, share, rule and step hours of new releases | `beta --new --share ".." --for ".." --steps ".."` |
| Remind about phones outside a rule | After how many days to warn (`30d` or `off`) | `--remind 30d` |
| Make a new channel | It begins with what `main` has | `beta --add` |

Each one leads to a page that says what will happen, and to how many of 100 phones. Only its "Yes, do it" changes something. When somebody else changed the app meanwhile,
nothing is done and the page says who it was, because the yes was for something else.

It can't make a release or go back to any other code, because that needs a signature. A release has the command for that, to copy.

**Logging in.** One types the login that `drip-server login` made. The browser gets a cookie with another secret, and the store keeps its SHA-256, in `sessions`. It ends after
7 days (`session`), with the button "Log out", or when the login is taken away. A new start doesn't end it, and with two programs on one store it counts at both.

A login that is taken away counts until no program has the old `logins` any more. `drip-server logout` changes the file of a program that runs, so there it's the next
request. Where the file is made at each start, it's when the last program with the old one ends.

| Decision | Reason |
|---|---|
| Plain HTML, and no script at all | What isn't there can't be turned against somebody. The page forbids every script, picture and foreign file (`Content-Security-Policy`), so text that slipped through could do nothing |
| HTML is only written down in the code. Everything else goes in as text | Whoever has the key of one app writes notes and versions, and must not get the login for all apps with them. The compiler refuses HTML that was put together while the program runs |
| The command to go back is only shown for a plain version | A version such as `$(..)` would do something in the shell of whoever copies it |
| The cookie has a secret of its own | Who finds one gets a browser for some days, and not the login |
| A session is a small file in the store, not in memory or in the folder of the program | In a container nothing else is kept, and two programs may run behind one address. Otherwise each new version would log everybody out, and people would keep the login somewhere to have it at hand. Each page reads one more file for it, and without the bucket nobody can log in, but then the pages have nothing to show either |
| The session also holds the SHA-256 of the login that began it | So it ends with that login, also when the same name gets another one, and no program has to tell the others |
| Not a cookie that the program signs itself | "Log out" couldn't end one, and its key would have to be the same in every program |
| The cookie is `HttpOnly`, `SameSite=Strict` and `Secure`, and its name begins with `__Host-` | No script reads it, no other site sends it along, and no other name under the same domain can set it |
| The setting `https` says whether HTTPS is in front, and it's `on` at first | The program only sees HTTP from the host in front. A header such as `X-Forwarded-Proto` could come from anybody, and who connects says nothing. Only `https off` leaves out `Secure` and that name, to try a server on its own machine, and with it the program refuses to listen on any other address |
| With `https on`, a login from a page without HTTPS is refused, and the page says why | The browser would drop the cookie without a word |
| Somebody who follows a link from another site has to click "go on" | That is what `SameSite=Strict` costs |
| Each form brings a token that follows from the cookie, and the browser says that it's a page of this server (`Sec-Fetch-Site`) | Either one is enough against a foreign page. A browser from before 2023 doesn't say it, so then only the token counts. A foreign page could log such a browser in, but only with a login that it has |
| Pressing "Yes, do it" twice counts once | The second time finds the same change by the same person right after what they had seen. The same helps when the first answer was lost |
| A right login never waits. A wrong one hears so after a second, only 4 wait at once, and the others are turned away | All connections come from the host in front, so a limit by address would shut out everybody at once, and one for all would let a stranger keep the owner out while a release goes wrong. This only keeps wrong ones from taking all places. What makes a login safe is that nobody can try 256 random bits, also not over `/api/`, where there is no such wait |

## Who can do what

| | Read modules and what phones ask for | See releases and who made them | Send parts | Send a release | Switches, channels, shares, stopping, adding an app | Change a key | Logins and settings |
|---|---|---|---|---|---|---|---|
| Everybody | Yes | No | No | No | No | No | No |
| The first key of an app | Yes | Its app | Its app | Its app, to the channel that is set | No | No | No |
| The second key | Yes | Its app | Its app | One that brings the next first key | No | The first one | No |
| A login | Yes | All apps | All apps | No | All apps | No | No |
| A browser that is logged in | Yes | All apps | No | No | What its login may, but adding an app | No | Its own end |
| The files of the server | Yes | Yes | Yes | No | Yes, also without a trace | No phone takes another one | Yes |

- Somebody with the key signs a permission for five minutes to read and to send parts. It's for one app, and changes nothing that phones get. Sending a release with `--share`, `--for`, `--at` or `--steps` also needs a login, because it overrides the channel's defaults.
- **A login is a secret of 256 random bits that the program makes**, and it's kept as its SHA-256. A password would need a hash that is slow to try, such as Argon2, and that needs
  [a crate](#crates-that-would-help). With so many random bits a quick hash is as good, because nobody can try them. A wrong name and a wrong secret get the same answer.
- Each person can have a login of their own, so the log says who did what. The name in a slip is only what somebody calls themselves: whoever has the key can write any.
- **Every login may do the same.** Logins with fewer rights were left out on 26 December 2026: nobody needs them, and a login can't make a release anyway.
- **Whoever takes over the server, or has a login, can take back the newest release** where a way back was signed, also a good one. They can't choose another code, or keep the next release from phones by that.
- Whoever takes over the server can leave out the newest releases when a developer asks. A developer who has them hears that they aren't there. They can't invent one.
- `log changes` writes down each change with its name. No setting writes a secret, a header, an address of a phone, or what a request held.

**On the internet.** Each connection has one request, and whatever could be read in two ways is refused: a `%` or `..` in a path, two lengths, a length in pieces. A path is put
together from names that were checked, never taken from the request. Who asks is clear before a body is read. The first limit that is reached ends it:

| Most | |
|---|---|
| The head of a request | 8 KB, 64 headers, 10 seconds |
| A module or a paper | 4 MB, 60 seconds |
| A slip | 64 KB |
| A form of the dashboard | 8 KB |
| Wrong logins at the dashboard | 4 at once, a second each. A right one doesn't wait |
| A change, or the names of parts | 256 KB |
| An answer | 60 seconds |
| At once | 64 requests, 4 checks of a signature. More get 503 and come again |

Many who only want to be in the way can take all 64 places. That is for what stands in front to stop, and phones look again by themselves.

## Settings

For the server, in the file `settings` of its folder. It's read when the program starts:

| Setting | At first | Means |
|---|---|---|
| `listen` | `127.0.0.1:8087` | Where it answers. On another address than its own machine it warns, because a login would go there without HTTPS |
| `store` | `store` | The folder of the store, from the folder of the server |
| `bucket` | `none` | The address of a [bucket](#a-bucket) that is the store, in place of the folder |
| `region` | `us-east-1` | What the bucket calls the place where it is. Its signature needs it. Some want `auto` |
| `call` | `20s` | How long one call to the bucket may take, up to 300s |
| `calls` | `16` | Calls to the bucket at once, up to 100 |
| `connections` | `64` | Requests at once, up to 1000 |
| `checks` | `4` | Signatures that are checked at once, up to 64. Each takes a process of `openssl` |
| `head` | `10s` | How long the head of a request may take, up to 60s |
| `body` | `60s` | How long the rest may take, and the answer, up to 600s |
| `look` | `60s` | How often it does the steps of plans, and mends what phones ask for, up to 3600s |
| `log` | `changes` | `all` includes requests except for patches, and `off` nothing |
| `counts_days` | `90` | How many UTC days of counts to keep, including today (1 to 365) |
| `dashboard` | `on` | `off` takes away [the pages for a browser](#the-dashboard), and no byte of them is given out |
| `session` | `7d` | How long a login in a browser lasts, up to 90d |
| `https` | `on` | Whether something in front does HTTPS for browsers. `off` is to try [the dashboard](#the-dashboard) on the machine itself, and then `listen` has to be an address of it |

For an app, with `drip channel`:

| Setting | At first |
|---|---|
| Its channels | Only `main` |
| Where new releases go, and to which share | All phones of `main`, at once |
| Default rule (`--for`) for new releases | None (all phones) |
| Default step hours (`--steps`) for new releases | None (any hour) |
| Reminder for phones outside a rule (`--remind`) | `30d` (`1d` to `365d`, or `off`) |

For a developer:

| Setting | At first | Where |
|---|---|---|
| `server` | None | `release/settings`, in git. Only `https`, or the same machine |
| `wait` | `60s` | The same. How long one request may take, up to 10m |
| The login | None | `.keys/login`, never in git, or `DRIP_LOGIN` |
| Your name | `user.name` of git | `DRIP_NAME` |

**Never a setting**, because it decides whether a release is safe: signatures and SHA-256, the types of saved values, what a build can do, that numbers only go up, and that
the phone undoes a release that shows nothing. A server with other settings can only be slower or send less.

## Pruning old modules

`drip-server prune <folder> [--keep 10] [--older-than 30d] [--try] [--yes]` removes old unreferenced modules and over-the-air pictures (`air_assets`) from `files/` (plain `files/<sha256>` and any paired `files/<sha256>.gz` together), for a folder store or a bucket.

Before deleting anything, it reads every app in `apps/` and keeps every module and over-the-air picture needed by:

- any channel's `.list` or `.next`,
- any release waiting to begin (`--at`),
- the way back from any of these, and from a preview that ended in the last 7 days,
- any app build ever recorded in a slip, and
- the newest `--keep` distinct code releases of each app (default `10`, at least `1`) or any release newer than `--older-than` (default `30d`, at least `1d`).

Logs, `state`, `papers/`, `sessions/`, `counts/` and `damaged/` are never deleted. If any app, log, paper, list or file name cannot be read or understood, `prune` stops and deletes nothing.
A patch goes when either of its modules goes. Each pair of plain and packed copies counts as one file, with the bytes of both.
It prints how many files and bytes would be freed and asks before deleting (`--yes` skips the question; `--try` changes nothing).

`prune` may run while `drip-server run` serves releases. Any file written or touched within the last hour (or within `--older-than`) is spared. A release that reuses an already-stored module refreshes its modification date when it is at least 12 hours old (`set_modified` in a folder, re-putting the object in a bucket), and `prune` checks the date again right before removing each file. After the last removal, `prune` reads all app books once more and exits with an error naming the file and release if a release landed in that gap and now needs a removed file.

## When something is wrong

`drip-server check <folder>` reads everything — including every live module and over-the-air picture in `files/` — and changes nothing.

**A backup** is a copy of the folder of the store, or of the bucket, made while the program is stopped. Phones notice nothing of a minute. One made while it runs can lack parts of the newest
release, and `drip sync` brings those back from the computer that made it. After going back to an old copy, `drip release .. --send` sends the releases that it lacks. Channels,
shares and switches changed since then have to be set again.

## Later

### Crates that would help

Each would take something away that is slow or missing now. None is needed:

| Crate | Instead of | Brings |
|---|---|---|
| `ureq` 3 with `rustls` | A process of `curl` for each call to the bucket, and a new connection each time | 20 crates, 3.9 MB. MIT or Apache-2.0, and in it ISC, BSD-3-Clause and CDLA-Permissive-2.0. It needs a C compiler to build, and the signature would be our own code |
| `p256` 0.13 | A process of `openssl` for each check of a signature | 27 crates, 72 KB. MIT or Apache-2.0, one BSD-3-Clause |
| `argon2` 0.5 | Logins that the program makes. People could choose a password for the dashboard | 11 crates, 34 KB. MIT or Apache-2.0, one BSD-3-Clause |

The sizes were measured on 25 December 2026 on Linux, as what an empty program grows by.

### Still open

- **Which other buckets keep the promise.** It has to be tried with each one that the guide names.
- **Old versions cost space.** Whether one may be removed, and who says that no phone can need it.
- **A new version of the program reads the log of an older one.** Once somebody uses it, what a line of the log means must not change any more.
