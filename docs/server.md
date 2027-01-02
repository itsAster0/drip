# The release server

`drip-server` keeps every release of every app, gives phones their channel's lists and files, and
serves a dashboard. It is built from independent parts on the public `drip-server-core`: see [the
parts and routes](../samples/server/README.md) and [the core API](server-core.md). **The signing keys never go on the server.**

## Begin
```text
drip-server new /srv/drip                 makes the folder and its settings
drip-server login /srv/drip ann           prints ann:<secret> once
drip-server run /srv/drip                 serves on 127.0.0.1:8087
```
Put the login in `.keys/login` of each app (or `DRIP_LOGIN`). It also opens the dashboard at
`http://127.0.0.1:8087/ext/dashboard`; `/` leads there. `login` takes `--app`, `--channel` and
`--may` (words in the sample README). `logout` takes a login away from the next request on. The
`logins` file has only SHA-256 hashes, mode 0600; `DRIP_LOGINS` holds the same lines.

## Send a release
Write the server address in `release/settings`, then send. The first release adds the app, so
its login needs `Register` as well as `Release`.

```text
$ cat release/settings
server https://releases.example.com
$ drip release app.drip AndroidManifest.xml --send
```

`drip release --send` says what will happen and asks (`--yes` skips it); `drip sync` fetches
releases made elsewhere. `drip channel` changes channels, shares, rules, plans, stops and
take-backs; `drip counts` reads counts; `drip switch` changes switches. A missing part refuses
its routes and says which is missing. Add `--json` for JSON output.

## HTTPS
The program speaks plain HTTP. Put a reverse proxy in front for HTTPS, allowing bodies up to 5 MiB,
an 8 KiB head and HTTP/1.1 Upgrade for live checks. With Caddy:

```text
releases.example.com {
  reverse_proxy 127.0.0.1:8087
}
```
The dashboard cookie is `HttpOnly`, `SameSite=Strict` and `Secure`; a login from plain HTTP is
refused, except `http://localhost`, `http://127.0.0.1` and `http://[::1]` for trying it locally.
A non-loopback `listen` prints a warning.

## Backup and restore
Stop the server and copy its folder: `settings`, `logins`, `bucket.key`, `outside.key` and
`store/`. A bucket store needs its bucket's backups or versioning, plus those four files. The log
(`store/apps/<app>/log/`), papers, files and private part data matter; `state` is rebuilt from
the log. Restore the folder on a new machine, start it, and run `drip-server check <folder>`
(read-only) to confirm nothing is damaged. `drip-server prune <folder> [--keep 10] [--older-than
30d] [--try] [--yes]` removes old unreferenced modules, copies and patches.

## Settings
The server folder's `settings` is read at each start. Blank and `#` lines are ignored; unmentioned
settings keep their first value.

| Setting | At first | Means |
|---|---|---|
| `listen` | `127.0.0.1:8087` | Address and port to serve on |
| `store` | `store` | Store folder, relative to the server folder |
| `bucket` | `none` | S3 address instead of the folder store |
| `region` | `us-east-1` | Bucket region for signing |
| `call` | `20s` | Longest one bucket call, `1s` to `300s` |
| `calls` | `16` | Bucket calls at once, 1 to 100 |
| `look` | `60s` | How often clock jobs run, `1s` to `3600s` |
| `webhook` | `none` | Your backend that hears each new event; several lines are allowed |
| `logins_at` | `none` | Your backend that says who a token is (for both API and dashboard logins) |
| `looks_at` | `none` | Your backend that says which channels a phone may have |

The last three are in [a backend of your own](../samples/server/README.md#a-backend-of-your-own-beside-the-server).

A bucket needs `bucket.key` with `<id>:<secret>` (mode 0600) and must refuse to overwrite on a
conditional create; each start tests this. Keep `apps/`, `own/`, counts and sessions private, and
only `files/`, `patches/` and app folders for phones.
`tools/server/Dockerfile` builds the container. `tools/server/begin` reads `DRIP_BUCKET`,
`DRIP_REGION`, `DRIP_BUCKET_KEY`, `DRIP_LOGINS`, `DRIP_SETTINGS`, `DRIP_OUTSIDE_KEY` and `PORT`
(8087 by default) to make the folder and run it. `DRIP_OUTSIDE_KEY` is 64 hex digits, upper or
lower case, and is written as 32 bytes to `outside.key` (mode 0600).

## Add or leave out a part
`samples/server/src/main.rs` lists the parts. Remove one to leave out its routes and jobs; the
rest keep working. `Setup::own("name")` gives private storage under `own/<name>/`; `Setup::job`
gives a job actor with only the listed actions. This short part adds a public page:

```rust
use drip_server::{logins, serve, Setup};
use drip_server_core::{Builder, Response};
fn hello(builder: Builder, _setup: &Setup) -> Result<Builder, String> {
    Ok(builder.route("/ext/hello", |_, _| {
        Ok(Response::new(200, "text/plain; charset=utf-8", "Hello\n"))
    }))
}
fn main() -> std::process::ExitCode {
    serve(&[&logins, &hello])
}
```

## Live checks
Phones use WebSocket `/<app>/watch` for changes (or timed checks): 8-byte big-endian revision on
connect, on change and every 25 seconds; forward Upgrade through the proxy.

## Channels, shares and stopping
Every app has `main`. `drip channel app.drip beta --add` makes a channel; `--new --share "10, 100
after 1d"` sets where new releases go; `--for "android 12.."` limits a rollout by rule; `--steps
"mon-fri 9-17 UTC"` limits automatic steps; `--at "2026-12-28 09:00"` schedules a start; `--stop`
stops a release on its way; `--revert` brings back phones that have it; `--cancel` removes a
waiting start. Rules are comma-separated clauses, all required: `android 12..`, `language hi en`,
`cpu arm64`, `maker acme`, `model 'pixel 8'`; `--at` uses local time, `UTC` or `+HH:MM`, and
`--steps` stores a fixed UTC offset. `plans` runs due starts and steps every `look`. A release
with a rule at 100% or share below 100% stays in `.next`; widening it to all phones moves it into
`.list`. Only a newer full release, a rollback or stopping a ruled release clears the 30-day
"phones left behind" warning.

## Taking a release back
`drip release --send` signs a way back from each release. `drip channel app.drip main --revert`
(or the dashboard button) gives phones the code before the newest release; `.list` goes back too
and the next release ends the way back. Only one step back and the newest release work this way;
otherwise use `drip rollback app.drip AndroidManifest.xml --send --to <release>`, or `--to-app`
for the module inside the app.

## Previews that end by themselves
`drip preview app.drip AndroidManifest.xml login-fix --ttl 14d` sends a release only to
`preview/login-fix` and prints its `/ext/preview/<app>/<slug>` page and a QR code. At the limit
(or `drip channel app.drip preview/login-fix --end`) it answers `410 Gone` for its lists and keeps
the way back seven days. At most 50 previews are active per app; a preview cannot change saved
values unless `--allow-saved`.

## Stopping a bad release by itself
The `stop_bad` part reads counts every five minutes. `--stop-bad on` stops a release on its way
when bad starts exceed its percentage and ratio from its start count, with at least five phones
affected; `--revert-bad on` also takes it back when a way back exists. A person who gives the
release again wins. Its JSON and rules are in the sample README.

## The dashboard
The `dashboard` part serves `/ext/dashboard` (with `/style`, login and logout), leads `/` there,
and nests app pages under `/ext/dashboard/<app>`. It shows apps, channels, previews, releases,
changes fifty at a time, counts, rules and switches; buttons ask first, act as the login and hide
what it may not do. It accepts the server's own logins first and, when `logins_at` is set, outside
tokens as well. Sessions live under `own/dashboard` for seven days or until logout; removing a
local login ends its sessions. Remove the part to omit all pages and cookies.

## Counts and switches
`counts` takes public `POST /ext/counts/<app>` (up to 4 KiB, no login), keeps 90 UTC days in
`own/counts`, and answers a login with `State` at `GET /ext/counts/<app>`; `counts_with` hands
messages with an app-chosen id to a function. `switches` serves `GET /ext/switches/<app>` without
a login, edits at `/ext/switches/<app>/edit` with a login, and runs due switch plans. JSON shapes
and edit fields are in the sample README.
