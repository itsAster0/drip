# A release server from parts

`samples/server` is the release server built only on the public interface of
`drip-server-core`. It is called `drip-server-sample` until `drip` uses the new
server. Nothing here has to be kept compatible with the old server's data.

## Run it

```text
cargo run -p drip-server-sample -- new /srv/drip
cargo run -p drip-server-sample -- login /srv/drip ann
cargo run -p drip-server-sample -- run /srv/drip
```

`check` reads the store and reports damage without changing it. `prune` removes
old modules nothing needs any more (`--keep`, `--older-than`, `--try`, `--yes`).
`logout` takes a login away from the next request on.

## The parts

`src/main.rs` lists the parts and nothing else:

```rust
serve(&[&logins, &previews, &plans, &counts, &stop_bad, &switches])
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
  it once.
- `switches` serves the complete switch file at `/ext/switches/<app>` without
  a login, from the one stored value of each app and the newest release lists.
  `/ext/switches/<app>/edit` lists names, types, defaults, releases, values and
  waits as JSON for a login with `State` on all channels, and takes `set`,
  `stop` and `cancel` with `Share` on all channels. A clock job runs due switch
  starts and steps within their hours.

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

The core owns request places and timing, and the sample has no dashboard,
switches or HTTPS pages of its own. So `settings` here omits the old server's
`connections`, `checks`, `head`, `body`, `log`, `counts_days`, `dashboard`,
`session` and `https`. Folder and S3-like bucket stores, `curl` signing, and
the warnings for a bucket that does not keep its promise remain.
