# A core for signed updates

Open a trusted `Store` with `Core::open`. It tests exclusive creation, checks the log and repairs the
[files phones read](release.md#the-download). `Folder` works across processes. Use a fresh private directory.
Keep `apps/` private. Only public keys come here. OpenSSL checks keys and signatures. Gzip and small
patches save downloads. See the [Rust example](../crates/drip-server-core/src/lib.rs).

## Operations

Each app has its own revision, `seen`. A slip number and a revision are different. For a write, the first
exclusive create of the next log file wins. If the answer is lost, read state before deciding again.
A stale revision gets `Trouble::Changed`, even when a different channel changed. If the exact signed
slip is already there, a retry at an old revision says which release landed. It changes nothing.

| Operation | Does | Refuses | After a crash | Safe twice? |
|---|---|---|---|---|
| `state` | Lists apps, reads an app or a channel | A wider view than granted | Rebuilds from the log | Yes, may advance |
| `events` | Reads up to 256 effects after a position, or committed changes before a number | Bad position or changed prefix | Resume at the saved position | Yes, same ids |
| `parts` | Reads up to 64 parts or finds missing ones | Bad digest on read, over 16 MiB together | A date may be fresher | Yes |
| `put` | Keeps or repairs a module or paper | Wrong digest, over 4 MiB | Whole file or absent | Yes |
| `register` | Binds two public keys | Invalid or different keys | Entry 1 decides | Yes for the same keys |
| `release` | Checks the slip and commits its first share or preview | Old revision, wrong signer, predecessor, parts or types | Uploaded parts may remain | Same slip lands once |
| `change` | Acts on a channel at `seen` | Old revision, early step, missing way back | One entry or none | Same revision loses the second time |
| `after` | Shows the state `change` would leave, with the same checks and `seen`, writing nothing | What `change` refuses | Nothing written | Yes |

## Rights

The operator gives `Core::context` an actor, apps, channels and actions. A name of `*` means all. Empty
lists grant nothing. Keep the core and its store private. Give callers only the context.

- `State` and `Events` respect channel scope. A whole app view, release events, `Parts`, `Put`, `Register`,
  `Release`, `Defaults` and `Revert` need all channels. Taking back a release affects other channels too.
- Overriding the first share needs `Override` too. Setting a preview lifetime on release also needs `Preview`.
- Grant `Create`, `Give`, `Share`, `Stop`, `Cancel`, `Preview` or `Advance` on chosen channels. `Context::may` and `Context::may_app` ask what a context may do, and `Context::actor` gives its name. Preview includes
  ending one. A stop leaves updated phones alone. A revert uses a signed way back.
- `Context::actor` names the caller. `Context::may(app, channel, action)` asks whether the action covers the
  app and that channel; a channel of `"*"` asks for every channel. `Context::may_app(app, action)` asks for any
  channel.
- `Advance` runs one due start or step. Hours limit steps. A late step starts the next wait when it runs.

## Recovery and events

Each entry starts with `drip log 1`, names its predecessor by SHA-256 and has its own checksum.
The copy starting with `drip state 1` can repair a damaged entry. Keep backups. A successful commit
with `late` still counts. Run `Core::repair` regularly if serving without `Builder`.
One entry may take up to 1 MiB. Further writes stop if the history would exceed 128 MiB.
Use `candidates` to see what is old and unreferenced. `prune` scans again before deleting. Pause uploads
and releases during pruning to avoid a race between checking a file's date and removing it.

Start with `events(app, None, limit)` and save `next` before admitting new changes. Pass that position
to read what followed. Pass an empty text as `after` to read from the start. Save the next position after processing a page. A crash may repeat an id.
One release may move several channels. A configured share of 100 can still have a rule.
`State::json` writes app state in the HTTP form, and `State::from_json` reads it again beside the same checks.
`State::newest_signed` gives the newest slip with its signature.
`changes(app, before, limit)` reads committed entries newest first, up to 256, within the
caller's channels. Pass the returned `next` as `before` for the older page. Release entries need
all channels, as for `events`.

## HTTP

Put `Builder::new(core).start("127.0.0.1:8080")` behind HTTPS. Keep the returned handle.
The server retries publication and ends previews every 30 seconds. It leaves plan steps to you.
Use `Authorization: Bearer <token>` for all seven operations. Without `auth`, none are open.
Tokens may contain spaces and punctuation. Use up to 4096 UTF-8 bytes without control characters.
Each slip in app state includes its hex `signature`, canonical `text` and digest `signed`.
Send `application/json` for objects and `application/octet-stream` for bytes. Use unsigned whole
numbers. Duplicate and extra fields are errors. JSON limits are 64 KiB in, 16 MiB out and 16 levels.

| Under `/v1/` | Send | Receive |
|---|---|---|
| `GET state`, `state/<app>` or `state/<app>/<channel>` | Nothing | `apps`, or `seen`, `now`, `published` and either `state` or `channel` with `back` |
| `POST events/<app>` | `{"limit":20}`, then include `"after":"<next>"`; or `{"before":120,"limit":20}` or `{"before":null,"limit":20}` | `items` and `next`; changes also give `number`, `at`, `by`, `reason`, `channel`, `release` and `kind` |
| `POST parts/<app>` | `{"missing":["file/<hash>","paper/<hash>"]}` or use `read` | `missing` booleans, or one JSON line of lengths (`null` if absent) then the bytes in order |
| `PUT put/<app>/file/<hash>` or `paper/<hash>` | Bytes | `{}` |
| `POST register/<app>` | `{"turn":0,"first":"<hex>","second":"<hex>"}` | `seen` and `late` |
| `POST release/<app>/<seen>` | Signed slip bytes. Optional header `Drip-Delivery: {"rollout":"10"}` or `{"preview":3600}` | `seen` and `late` |
| `POST change/<app>` | `{"seen":3,"channel":"beta","command":"stop","reason":"check reports"}`; add `"try":true` to answer with the state a change would leave, like `GET state/<app>`, and write nothing | `seen` and `late`, or the state with `try` |

`reason` is optional. Use `create`, `stop`, `cancel`, `expire` or `advance` alone. Give `preview` its
`seconds`, `revert` a `release`, `share` and `defaults` a `rollout` string, and `give` both `release`
and `rollout`. Errors carry `error`. Check the status, especially 401 for login, 403 for rights,
409 for stale state, 422 for a refused write and 503 for a busy server. A 400, 409 or 422
also gives a short `why`.

## Phones and hooks

The [download](release.md#the-download) files and `/<app>/watch` are public. Anyone with a hash
can read the file. Channel choices cannot protect secrets. The phone still checks each signature,
share and rule. A look sends private text to `POST /<app>/look`. Keep bodies and tokens out of logs.

- `look` gets the app, data, pick, own channel and running and ready numbers. Return a default and
  up to 128 distinct names in display order. The default and main are added if missing. Treat own and pick as untrusted wishes.
  Only main and previews allow direct list downloads with a hook. Keep the backing store private.
  Without a hook any regular pick works and the names are omitted. A live preview link allows
  that pick with or without a hook. Missing and ended previews are refused.
  `max_data` defaults to 1 MiB, up to 8 MiB.
  Looks share 8 MiB for questions plus room for framing. Excess data gets 413. If the hook fails
  or has no place, a join gets 503 and a regular check gets `pick unknown` and main, keeping the old pick and names.
- `auth` gives an actor or nobody. `route` takes a subtree at `/ext/name` or an exact free path.
  No token means no context. A bad token stops the request. Bodies and replies are at most 1 MiB.
  Read the raw query (up to 2 KiB) and any header except Authorization. HEAD runs GET.
  Return 200 to 599 and up to 32 headers (8 KiB each). The server owns Content-Length,
  Transfer-Encoding, Connection, Upgrade and Date. Cache-Control defaults to no-store.
- `every` has its own actor and thread. It runs at startup and waits the period after each return,
  even on failure. A stuck job stays alone. Dropping the server stops new work without waiting for hooks.

Auth, looks and routes have 16 places each, separate from downloads. Waiting and running together
get two seconds (five for routes). Late replies are discarded. A place stays taken until the hook returns. A write in flight can
still commit. The server wraps the process panic handler to silence panics inside hooks. Use only
trusted code and storage in the process. The [example](../crates/drip-server-core/src/lib.rs)
runs all four hooks. The existing server still runs independently.

To tell watching phones that something of an app changed outside its log, a part calls
`Core::notify(app)`. It changes neither the log nor `seen`, and leaves `published` at the log count.
Watches get the published count plus a notice count in `apps/<app>/live`, so both only rise. This
server's own notices are heard at once; another server on the same store reads them for watched apps
every 5 seconds, so its phones hear within 5 seconds.

For a read-only check use `inspect(store, app)`, `State::live_papers` and `gunzip`.
`Builder::new` accepts an `Arc<Core>` so a trusted route can borrow a separate, scoped context.
`Core::open_with_clock` lets tests set Unix time. `span` and `shown_span` read and print durations.
