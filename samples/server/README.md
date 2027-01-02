# A release server from parts

`samples/server` is the release server built only on the public interface of
`drip-server-core`. It is the program `drip-server`. Nothing here has to be kept compatible with the
old server's data.

## Run it

```text
cargo run -p drip-server -- new /srv/drip
cargo run -p drip-server -- login /srv/drip ann
cargo run -p drip-server -- run /srv/drip
```

`check` reads the store and reports damage without changing it. `prune` removes
old modules nothing needs any more (`--keep`, `--older-than`, `--try`, `--yes`).
`logout` takes a login away from the next request on.

## The parts

`src/main.rs` lists the parts and nothing else:

```rust
serve(&[
    &logins,
    &previews,
    &plans,
    &counts,
    &stop_bad,
    &switches,
    &dashboard,
    &webhooks,
    &outside_logins,
    &outside_looks,
])
```

- `logins` adds `Authorization: Bearer <name>:<secret>`, reads the `logins`
  file or `DRIP_LOGINS` again when it changes, and grants each login only its
  app, channels and actions. Without it no API login works.
- `previews` serves the plain landing page at `/ext/preview/<app>/<slug>`.
  The core ends preview channels and answers `410 Gone` for their lists.
- `plans` runs a clock job that advances due waits, starts and steps of plans,
  within the plan's hours.
- `counts` takes `POST /ext/counts/<app>` without a login (up to 4 KiB), keeps
  the daily counts in `own/counts` (flushed every five minutes, joined hourly)
  and gives `GET /ext/counts/<app>` as JSON to a login with `State` for the
  app. A login limited to a channel sees only that channel. For example:

  ```text
  curl -H "Authorization: Bearer ann:secret" http://127.0.0.1:8087/ext/counts/in.example
  ```

  The JSON has `counts` rows with `day`, `release`, `channel`, `starts`,
  `bad_starts`, `bug_starts`, `crashes`, `late_crashes`, `cut`, `undone`,
  `id_sources` (`keystore`, `random`, `own`), `bugs` (each `place` and
  `starts`), `memory` (`warnings`, `stops`, `lowered`, `peaks`) and `phones`,
  plus `phones_by_day` rows with `day`, `release` and `phones`, and the summaries
  `days` (`day`, `phones`, `starts`), `months` (`month`, `phones`, `starts`) and
  `releases` (`release`, `phones`, `recent_phones`, `share`) with an
  `*_estimated` flag beside each phone count. Damaged days
  are listed in `damaged_days`. An id of the app's own (`id_source own`) counts
  as a phone and is written nowhere; to see those messages, use `counts_with`
  beside plain `counts`:

  ```rust
  serve(&[
      &logins,
      &previews,
      &plans,
      &counts_with(|message| eprintln!("{} release {}: {} starts", message.app, message.release, message.starts)),
  ])
  ```

  `counts_with` hands each counted message with an id of its own to the
  function after the answer, through one worker and a bounded queue. A slow,
  hanging or panicking function doesn't hold up or break the taking; when the
  queue is full the message is still counted and one line is logged. Without it
  the totals and phone counts remain. The id isn't proven, so use it for
  showing, never for access; ask people first where the law says so.
- `stop_bad` reads the counts and stops a release that is on its way when too many of its
  starts are bad, or takes it back when allowed. Its rule per app and channel lives in
  `own/stop_bad`, is off at first, and is read every five minutes, so it changes
  while the server runs. `GET /ext/stop_bad/<app>/<channel>` needs `State` and returns
  `seen`, `rule`, `take_back`, `who`, `when` and `reason` as JSON;
  `POST` needs `Stop` and `Revert` when `take_back` is true, and takes
  `{"seen":0,"rule":"2% 2x from 200","take_back":false,"reason":".."}`.
  `rule` is `off`, `on` or such as `2% 2x from 200`. It changes with an ordinary channel
  stop or take back, by `the counts`, with the numbers in the reason. A person who lets
  the release go on wins: it isn't stopped by itself again. Two servers on one store stop
  it once. Sending `"try":true` on a `POST` answers with the state a change would leave,
  like `GET` does, and writes nothing.
- `switches` serves the complete switch file at `/ext/switches/<app>` without
  a login, from the one stored value of each app and the newest release lists.
  `/ext/switches/<app>/edit` lists names, types, defaults, releases, values and
  waits as JSON for a login with `State` on all channels, and takes `set`,
  `stop` and `cancel` with `Share` on all channels. A clock job runs due switch
  starts and steps within their hours.
- `dashboard` serves browser pages at `/ext/dashboard` and leads `/` there.
  People log in with the same login and secret as `Authorization: Bearer` (own
  logins first, then `outside_logins` when `logins_at` is set); the
  session cookie is `HttpOnly`, `Secure` and `SameSite=Strict`, and its SHA-256
  lives under `own/dashboard` for 7 days or until logout. Pages show all apps;
  one app's channels, shares, plans, waiting releases, previews, counts,
  switches and releases; and changes 50 at a time. Each button asks what will
  happen first, then acts as that person through a core `Context` with their
  apps, channels and actions. Buttons they may not use are hidden and the core
  still refuses them. Pages have no script or outside files, escape all text
  and send a token in each form. Counts, stopping rules and switches appear
  only when their own parts are installed. Remove `&dashboard` from the list
  in `src/main.rs` to leave it out: no page, cookie or style is served and `/`
  is not redirected. For trying it on the same computer, login allows plain
  HTTP origins `http://localhost`, `http://127.0.0.1` and `http://[::1]` with
  any port. The cookie is still `Secure`: browsers treat localhost as secure
  for it, but not every browser does, and another address needs HTTPS.

## A backend of your own beside the server

`webhooks` sends each new event of every app to each `webhook` address as JSON and `POST /v1/events` gives it.
`outside_logins` asks `logins_at` who a token is (for both API `Bearer` requests and dashboard logins)
when the server's own `logins` don't know it; own logins go first and never ask. Names from outside get
the mark `outside:` before them. `outside_looks` asks `looks_at`
which channels a phone may have. All three read only addresses from the settings file: `https://`, or `http://`
to this computer. `outside-secret <folder>` shows the shared 32-byte secret (also in `outside.key`, mode 0600).
To make a new secret, delete `outside.key`, start the server again (or run `outside-secret`), and put the new one into the backend.
In the container, `DRIP_OUTSIDE_KEY` with the 64 hex digits writes that secret to `outside.key` at start.

```text
webhook https://backend.example.com/drip/events
logins_at https://backend.example.com/drip/who
looks_at https://backend.example.com/drip/looks
```

Every request is `POST` with JSON and `Drip-Signature: <seconds>.<hex>`, an HMAC-SHA256 of `<seconds>.<body>`.
Answers are JSON, at most 64 KiB; unknown fields are errors. Webhooks answer `{}` to a 2xx before the next event.
The server remembers positions, retries with a growing wait up to 10 minutes, and may repeat an event id.
Outside logins keep an answer, including `{}` for nobody, 30 seconds per token hash in memory. Look failures
leave the core's usual `unknown`/503 result. Errors in the server log carry no token, phone data, answer or secret.

```text
POST /v1/events
{"id":"in.example/3/ab/1","app":"in.example","seen":3,"at":1800000000,"kind":"moved","channel":"main","release":2,"share":100,"filtered":false,"by":"Ann","reason":""}
{}
```

```text
POST /drip/who      {"token":"solo:secret"}
{"name":"ann","apps":["in.example"],"channels":["main"],"may":["state","share"]}
```

```text
POST /drip/looks    {"app":"in.example","data":"hello","picked":"main","own":"main","runs":12,"ready":9}
{"channel":"beta","channels":["beta","main"]}
```

```javascript
async function check(secretHex, header, body) {
  if (!/^\d+\.[0-9a-f]{64}$/.test(header)) return false;
  const [seconds, hex] = header.split(".");
  if (Math.abs(Date.now() / 1000 - Number(seconds)) > 300) return false;
  const raw = (s) => Uint8Array.from(s.match(/../g), (x) => parseInt(x, 16));
  const key = await crypto.subtle.importKey("raw", raw(secretHex), { name: "HMAC", hash: "SHA-256" }, false, ["verify"]);
  return crypto.subtle.verify("HMAC", key, raw(hex), new TextEncoder().encode(seconds + "." + body));
}
```

## Leave one out, or add one

Remove a part from the list in `src/main.rs`: the rest keep working. A part is a
reference to any function with the shape:

```rust
fn mine(builder: Builder, setup: &Setup) -> Result<Builder, String> {
    let own = setup.own("mine")?;
    let actor = setup.job("mine", &[Action::State]);
    let _ = (own, actor);
    Ok(builder.every(setup.settings.look, actor, |_caller| Ok(())))
}

serve(&[&logins, &mine])
```

The builder configures auth, looks, routes and clock jobs. `Setup::own` gives a
private folder or bucket prefix under `own/<name>/`, which phones never see.
`Own::values` is a small numbered log for values that change while running:
each change names who, when, why and its text, the first change at a revision
wins, and a writer that dies before updating `latest` is found again. A damaged
last value stops writers instead of guessing.

## A page of your own beside the dashboard

Add a part of your own to the list in `src/main.rs`. This one uses
`counts_with` instead of `&counts`: when a phone reports an id of the app's own
(`id_source own`), the callback keeps the newest release that id is on, and
`GET /ext/runs/<app>` shows the map as plain text to a login with `State`:

```rust
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use drip_server_core::{Builder, Response, is_app};

let runs: Arc<Mutex<BTreeMap<(String, String), u64>>> =
    Arc::new(Mutex::new(BTreeMap::new()));
let seen = runs.clone();
let counts = counts_with(move |message| {
    let mut runs = seen.lock().unwrap_or_else(|it| it.into_inner());
    runs.entry((message.app.clone(), message.id.clone()))
        .and_modify(|release| *release = (*release).max(message.release))
        .or_insert(message.release);
});
let page = move |builder: Builder, _setup: &Setup| -> Result<Builder, String> {
    let runs = runs.clone();
    Ok(builder.route("/ext/runs", move |request, caller| {
        let Some(caller) = caller else {
            return Ok(Response::new(401, "text/plain; charset=utf-8", "This needs a login\n"));
        };
        let path: Vec<&str> = request.path.iter().map(String::as_str).collect();
        let ["ext", "runs", app] = path.as_slice() else {
            return Ok(Response::new(404, "text/plain; charset=utf-8", "Not found\n"));
        };
        if !is_app(app) {
            return Ok(Response::new(404, "text/plain; charset=utf-8", "Not found\n"));
        }
        if !caller.may_app(app, drip_server_core::Action::State) {
            return Ok(Response::new(403, "text/plain; charset=utf-8", "Permission denied\n"));
        }
        let runs = runs.lock().unwrap_or_else(|it| it.into_inner());
        let mut body = String::new();
        for ((_, id), release) in runs.iter().filter(|((at, _), _)| at == app) {
            body.push_str(&format!("{id} is on release {release}\n"));
        }
        Ok(Response::new(200, "text/plain; charset=utf-8", body))
    }))
};
serve(&[&logins, &previews, &plans, &counts, &stop_bad, &switches, &dashboard, &page]);
```

A real page would keep its data in `setup.own("runs")` or a bucket so it
survives restarts, and would use the dashboard's wording and escaping if it
wrote HTML. Drip maps no own ids itself; a phone can send any id, so show them
only to people who may see the app, and ask people first where the law says so.

## Logins

`login <home> <name> [--app a] [--channel c] [--may state,share,stop]` makes a
login and shows `name:secret` once. Without options it may do everything. With
options it is limited to the listed apps, channels and actions. Valid `--may`
words are `state`, `events`, `parts`, `put`, `register`, `release`, `override`,
`create`, `give`, `share`, `defaults`, `cancel`, `stop`, `revert`, `preview`,
`advance`, `change` (all channel changes) and `all`. Unknown words are an error.

The `logins` file has one line per login, each with its end. Only a SHA-256 hash is kept, never the
secret:

```text
ann <64 hex digits>
bo <64 hex digits> app in.example channel main may state,share,stop
```

`DRIP_LOGINS` holds lines in the same form. A bad line stops the start; while
the server runs a half-written file keeps the last good list and prints one
warning.

## Settings left out

The core owns request places and timing, and the sample uses its own parts for
switches and the dashboard, so `settings` here omits the old server's
`connections`, `checks`, `head`, `body`, `log`, `counts_days`, `dashboard`,
`session` and `https`. Folder and S3-like bucket stores, `curl` signing, and
the warnings for a bucket that does not keep its promise remain.
