# The release server

It keeps every release of all your apps, sends one to a few phones first, and stops one that goes wrong. [Releases](release.md) also work with a plain folder on any web
server, and that stays one way to do it.

Built so far: the program `drip-server` with a folder or a bucket as its store, `drip release --send`, `drip rollback --send`, `drip sync` and `drip channel`, and what a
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
$ drip release app.drip AndroidManifest.xml --send --note "Fixes sign-in"
Release 2, version 1.1
Note (en): Fixes sign-in
Over the air to build 1: 1 file, 13156 bytes
No new web addresses
Release 2 goes to https://releases.example.com, to all phones of `main`
Send it? Type `yes`: yes
Sent release 2, version 1.1
```

The app gets the address and its channel: [`Updates(context, "https://releases.example.com", channel = "main")`](release.md#the-download).

## What is where

| Part | Does | Without it |
|---|---|---|
| The store | Keeps every file, list and change. Phones read from it, through the program or a cache in front | No updates. The apps go on with what they have |
| The program | Takes releases, changes channels and shares, stops releases | Nobody can change what goes out until it's back. With a cache or a web server on the store, updates go on |
| [The dashboard](#the-dashboard) | Shows it and has buttons. It's a part of the program that can be turned off | `drip` does the same from the command line |
| The developer's computer | Plans and signs, as without a server | Nobody can make a release |

**The signing keys never go to the server.** So whoever takes it over can hold a release back, but not make or change one. For the same reason the dashboard can't go
back by itself. It shows the line `drip rollback .. --to 42.7` to run.

## The store

| Path | Holds | Changes |
|---|---|---|
| `files/<SHA-256>` | A module | Never |
| `apps/<app id>/log/<number>` | One change: who, when and what | Never |
| `apps/<app id>/state` | All of the log joined | With each change |
| `apps/<app id>/papers/<SHA-256>` | Lists with and without a signature, and what a build is made of | Never |
| `<app id>/<channel>/<short name>/<turn>.list` | What a phone asks for: a copy of a signed list | Follows from the log |
| `<app id>/<channel>/<short name>/<turn>.next` | One byte with a share from 0 to 100, then the signed list that goes to so many phones | The same |
| `sessions/<SHA-256>` | A browser that is logged in to [the dashboard](#the-dashboard): whose login, its SHA-256 and the end | Never. It goes when it ended |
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
| Nothing is removed by itself | [Going back](release.md#going-back) needs the old modules. `drip channel` says how much room an app takes |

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

Everybody may read `files/` and the folder of each app, such as `in.example/`. **Never open the whole bucket**: `apps/` has who made which release, and the lists that never went
out. The program and `drip-server check` warn when it's open. A policy for the bucket:

```json
{"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Principal": "*", "Action": "s3:GetObject",
  "Resource": ["arn:aws:s3:::our-releases/files/*", "arn:aws:s3:::our-releases/in.example/*"]}]}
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
  location ~ ^/files/[0-9a-f]+$ { proxy_pass https://our-releases.s3.amazonaws.com$uri; }
  location ~ ^/[^/]+\.[^/]+/[^/]+/[0-9a-f]+/[0-9]+\.(list|next)$ {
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

**The slip is the permission to send**, so a developer needs no login. It has the SHA-256 of the slip before it. That does three things: nobody can send without having seen
the newest release, one signature proves the whole history, and of two people with the same number the second hears whose it is:

```text
Release 2 is there already. Ann made it on 2026-12-25 18:44 UTC
Yours wasn't sent, and nothing in `release` has changed
  Fix: get theirs (`drip sync`, and `git pull` for the sources), and make yours again. It gets the next number
```

| Decision | Reason |
|---|---|
| A slip, and not only the signed lists | A release that only goes to the store takes a number too, and its list has no signature |
| When the network ends before the answer, the next command finds out | Both are likely then. `release/waiting` has the release, with its lines for `drip bug` |
| Releases that are only here go first | An app with a past moves to the server this way, and so do repairs that were made while the server was away |
| `drip release` without `--send` also looks at the server, when one is set | The number has to be right. When nobody can be reached it says so and goes on, because a repair can't wait |
| The server is told nothing about sources and lines | They stay with the developer, in git |

`drip sync` gets what is missing here: the lists, the modules, and `release/app` for the next app for the store. It checks the newest slip with the key that is here, and all
else by its SHA-256. It never replaces a release that is here. What the server has lost or damaged, and somebody still has, comes back to it.

A slip is text, one line for each part, and there is only one way to write each. In front of it are the length of the signature as `u32` and the signature, as for a list:

```text
drip slip 1
app in.example
number 9
version 42.7
at 1798224250
by Ann
after <SHA-256 of the signed slip before>
back to 7
air <SHA-256 of the list> <SHA-256 of it with its signature>
inside <SHA-256 of a list that is only in the app for the store>
past <SHA-256 of a list from before the app came here, without a signature>
build 42 <SHA-256 of its list> <SHA-256 of what its native halves contain>
```

`after`, `back to`, `inside`, `past` and `build` are only there when they say something.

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

Each says what will happen and asks. When somebody changed something meanwhile, nothing is done, because the yes was for something else.

```text
$ drip channel app.drip main --stop
Now `main` has release 4, version 1.3 for all phones
After this `main` has release 3, version 1.2 for all phones
  Phones that have release 4 already keep it, because they never take an older one. `drip rollback .. --send` repairs those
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

**The share isn't signed.** Whoever has the server can send a signed release to more or fewer phones, and can hold it back anyway.

[A phone decides itself](release.md#channels-and-shares) whether it's among them: it makes a random number once, mixes it with the number of the release, and never tells it. So it
isn't always the same phones that try things first. Phones that leave `beta` keep the higher number until `main` has passed it.

## The dashboard

`drip-server` has pages for a browser at `/dashboard` of its own address, such as `https://releases.example.com/dashboard`, and `/` leads there. They say what `drip channel` says, from the same
functions. `dashboard off` in [`settings`](#settings) takes them away, and then no byte of them is given out.

| Page | Shows |
|---|---|
| `/dashboard` | All apps, what each of their channels has, and the last change. Without an app it says how to send the first release |
| `/dashboard/in.example` | The channels with their shares, and when the next step of a plan comes. The newest 10 releases and changes |
| `/dashboard/in.example/releases` | 50 releases, and a link to older ones: who made each and when, its weight, its notes, how much it brought, which channels have it, and what it went back to |
| `/dashboard/in.example/changes` | 50 changes in words, and a link to older ones: "Ann stopped release 9, version 42.7 in `main`, 3 hours ago" |

| Button | Does | As `drip channel app.drip` |
|---|---|---|
| Go on to 40% now | The next step of the plan, without its wait. The steps after it stay | `main --share "40, 100 after 1d"` |
| Give it to all phones | Ends the plan | `main --share 100` |
| Stop release 9 | The one on its way stops, or else the channel has what it had before | `main --stop` |
| Go on with release 9 | After a stop: the same release goes out again, to the share that is typed | `main 42.7 --share 10` |
| Change the share or the plan | `10`, or `10, 50 after 6h, 100 after 1d` | `main --share ".."` |
| Give it another release | One that is newer than what all phones of the channel have | `main 42.7 --share ".."` |
| Let them go somewhere else | The channel and the share of new releases | `beta --new --share ".."` |
| Make a new channel | It begins with what `main` has | `beta --add` |

Each one leads to a page that says what will happen, and to how many of 100 phones. Only its "Yes, do it" changes something. When somebody else changed the app meanwhile,
nothing is done and the page says who it was, because the yes was for something else.

It can't make a release or go back to old code, because that needs a signature. A release has the command for that, to copy.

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

| | Read modules and what phones ask for | See releases and who made them | Send parts | Send a release | Channels, shares, stopping, adding an app | Change a key | Logins and settings |
|---|---|---|---|---|---|---|---|
| Everybody | Yes | No | No | No | No | No | No |
| The first key of an app | Yes | Its app | Its app | Its app, to the channel that is set | No | No | No |
| The second key | Yes | Its app | Its app | One that brings the next first key | No | The first one | No |
| A login | Yes | All apps | All apps | No | All apps | No | No |
| A browser that is logged in | Yes | All apps | No | No | What its login may, but adding an app | No | Its own end |
| The files of the server | Yes | Yes | Yes | No | Yes, also without a trace | No phone takes another one | Yes |

- Somebody with the key signs a permission for five minutes to read and to send parts. It's for one app, and changes nothing that phones get.
- **A login is a secret of 256 random bits that the program makes**, and it's kept as its SHA-256. A password would need a hash that is slow to try, such as Argon2, and that needs
  [a crate](#crates-that-would-help). With so many random bits a quick hash is as good, because nobody can try them. A wrong name and a wrong secret get the same answer.
- Each person can have a login of their own, so the log says who did what. The name in a slip is only what somebody calls themselves: whoever has the key can write any.
- **Every login may do the same.** Logins with fewer rights were left out on 26 December 2026: nobody needs them, and a login can't make a release anyway.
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
| `log` | `changes` | `all` is each request too, and `off` nothing |
| `dashboard` | `on` | `off` takes away [the pages for a browser](#the-dashboard), and no byte of them is given out |
| `session` | `7d` | How long a login in a browser lasts, up to 90d |
| `https` | `on` | Whether something in front does HTTPS for browsers. `off` is to try [the dashboard](#the-dashboard) on the machine itself, and then `listen` has to be an address of it |

For an app, with `drip channel`:

| Setting | At first |
|---|---|
| Its channels | Only `main` |
| Where new releases go, and to which share | All phones of `main` |

For a developer:

| Setting | At first | Where |
|---|---|---|
| `server` | None | `release/settings`, in git. Only `https`, or the same machine |
| `wait` | `60s` | The same. How long one request may take, up to 10m |
| The login | None | `.keys/login`, never in git, or `DRIP_LOGIN` |
| Your name | `user.name` of git | `DRIP_NAME` |

**Never a setting**, because it decides whether a release is safe: signatures and SHA-256, the types of saved values, what a build can do, that numbers only go up, and that
the phone undoes a release that shows nothing. A server with other settings can only be slower or send less.

## When something is wrong

`drip-server check <folder>` reads everything and changes nothing.

**A backup** is a copy of the folder of the store, or of the bucket, made while the program is stopped. Phones notice nothing of a minute. One made while it runs can lack parts of the newest
release, and `drip sync` brings those back from the computer that made it. After going back to an old copy, `drip release .. --send` sends the releases that it lacks. Channels
and shares changed since then have to be set again.

## Later

**Plugins** that an app chooses, through the public interface. An app without them sends nothing and has no byte of them:

| Plugin | Does |
|---|---|
| Counting | Tells how many starts and events of a release had a bug: only the release, the short name of the build, the channel and the kind of bug. No name or number of a phone or user, and never a value. So it counts starts and not phones |
| Switches | Reads values that the developer changes without a release, such as "show the new list". They are data, so the app needs a value of its own for when there is none |

**Stopping by itself** comes with counting. It's off until somebody sets it. Then: when 2 of 100 starts of a release end with a bug, and twice as many as before it, from 200
starts on. These numbers are a guess until there are real ones.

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
