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
serve(&[logins, previews, plans])
```

- `logins` adds `Authorization: Bearer <name>:<secret>`, reads the `logins`
  file or `DRIP_LOGINS` again when it changes, and grants each login only its
  app, channels and actions. Without it no API login works.
- `previews` serves the plain landing page at `/ext/preview/<app>/<slug>`.
  The core ends preview channels and answers `410 Gone` for their lists.
- `plans` runs a clock job that advances due waits, starts and steps of plans,
  within the plan's hours.
- `switches` serves the complete switch file at `/ext/switches/<app>` without
  a login, from the one stored value of each app and the newest release lists.
  `/ext/switches/<app>/edit` lists names, types, defaults, releases, values and
  waits as JSON for a login with `State` on all channels, and takes `set`,
  `stop` and `cancel` with `Share` on all channels. A clock job runs due switch
  starts and steps within their hours.

## Leave one out, or add one

Remove a part from the list in `src/main.rs`: the rest keep working. A part is a
function with the shape:

```rust
fn mine(builder: Builder, setup: &Setup) -> Result<Builder, String> {
    let own = setup.own("mine")?;
    let actor = setup.job("mine", &[Action::State]);
    let _ = (own, actor);
    Ok(builder.every(setup.settings.look, actor, |_caller| Ok(())))
}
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
counts or HTTPS pages of its own. So `settings` here omits the old server's
`connections`, `checks`, `head`, `body`, `log`, `counts_days`, `dashboard`,
`session` and `https`. Folder and S3-like bucket stores, `curl` signing, and
the warnings for a bucket that does not keep its promise remain.
