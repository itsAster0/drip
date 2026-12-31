# A core for signed updates

Open a trusted `Store` with `Core::open`. It tests exclusive creation, checks the log and repairs the
[files phones read](release.md#the-download). `Folder` works across processes. Use a fresh private directory.
Keep `apps/` private. Only public keys come here. OpenSSL checks keys and signatures. Gzip and small
patches save downloads. See the [Rust example](../crates/drip-server-core/src/lib.rs).

## Seven operations

Each app has its own revision, `seen`. A slip number and a revision are different. For a write, the first
exclusive create of the next log file wins. If the answer is lost, read state before deciding again.
A stale revision gets `Trouble::Changed`, even when a different channel changed.

| Operation | Does | Refuses | After a crash | Safe twice? |
|---|---|---|---|---|
| `state` | Lists apps, reads an app or a channel | A wider view than granted | Rebuilds from the log | Yes, may advance |
| `events` | Reads up to 256 effects after a position | Bad position or changed prefix | Resume at the saved position | Yes, same ids |
| `parts` | Reads up to 64 parts or finds missing ones | Bad digest on read, over 16 MiB together | A date may be fresher | Yes |
| `put` | Keeps or repairs a module or paper | Wrong digest, over 4 MiB | Whole file or absent | Yes |
| `register` | Binds two public keys | Invalid or different keys | Entry 1 decides | Yes for the same keys |
| `release` | Checks the slip and commits its first share or preview | Old revision, wrong signer, predecessor, parts or types | Uploaded parts may remain | Same slip lands once |
| `change` | Acts on a channel at `seen` | Old revision, early step, missing way back | One entry or none | Same revision loses the second time |

## Rights

The operator gives `Core::context` an actor, apps, channels and actions. A name of `*` means all. Empty
lists grant nothing. Keep the core and its store private. Give callers only the context.

- `State` and `Events` respect channel scope. A whole app view, release events, `Parts`, `Put`, `Register`,
  `Release`, `Defaults` and `Revert` need all channels. Taking back a release affects other channels too.
- Overriding the first share needs `Override` too. Setting a preview lifetime on release also needs `Preview`.
- Grant `Create`, `Give`, `Share`, `Stop`, `Cancel`, `Preview` or `Advance` on chosen channels. Preview includes
  ending one. A stop leaves updated phones alone. A revert uses a signed way back.
- `Advance` runs one due start or step. Hours limit steps. A late step starts the next wait when it runs.

## Recovery and events

Each entry starts with `drip log 1`, names its predecessor by SHA-256 and has its own checksum.
The copy starting with `drip state 1` can repair a damaged entry. Keep backups. A successful commit
with `late` still counts. Run `Core::repair` regularly to retry publication and end expired previews.
One entry may take up to 1 MiB. Further writes stop if the history would exceed 128 MiB.
Use `candidates` to see what is old and unreferenced. `prune` scans again before deleting. Pause uploads
and releases during pruning to avoid a race between checking a file's date and removing it.

Start with `events(app, None, limit)` and save `next` before admitting new changes. Pass that position
to read what followed. Save the next position after processing a page. A crash may repeat an id.
One release may move several channels. A configured share of 100 can still have a rule.

The caller supplies authentication, HTTP, timers, reports and policy. Keep their data in separate stores.
The existing server still runs independently.
