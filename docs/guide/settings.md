# Settings and build values

Put app limits, plugin settings and build-time environment names in `app.drip`. Omit any limit or plugin setting to keep its default.

```
use http

memory 256 MB
memory warn at 75%
saved 64 MB
workers 2
settings http { connect: 15s  wait: 30s  answer: 8 MB }
env API_HOST: text = "api.in.example"
env PAGE_SIZE: int = 20
needs Http(API_HOST)

fn main() -> text! {
  let page = Http.get("/items", wait: 5s) else fail
  return page.body
}
```

- `drip settings app.drip` lists every limit and plugin setting with its value, range, origin and help.
- App limits: `memory` (32–512 MB, default 128 MB), `memory warn at` (1–99%, default 75%), `memory lower` (default `true`), `saved` (1–256 MB), `saved each`, `saved warn at`, `workers` (1–4), `workers memory`, `workers waiting`, `script steps`, `source kept`, `display width` (320–520, default off) and `display limit` (0–25%, default 15%).
- On low-RAM phones, `memory` lowers automatically unless `memory lower false` is set. Scripts can adjust it with `Memory.limit(96 MB)`, `Memory.warn_at(50%)`, `Memory.used()` and `on Memory.high { m => }`.

## Display size

- `display width 412` in `app.drip` scales phones (short side below 600 units) as if 412 units wide, capped at ±`display limit` (15% by default). Tablets keep their own size, and the user's letter size never shrinks.
- Scripts can switch display size at runtime (or in `main()` before the first frame) with `Display.use(size)` using `DisplaySize` (`.Phone`, `.Compact`, `.Medium`, `.Large`), which can be kept in `saved`.
- Because scaling shrinks non-text controls up to `display limit` for users who raised Android's Display Size setting, offer a `.Phone` option when setting `display width`.

## Plugin settings

A plugin declares its own settings with `pub settings { }` and reads them with `settings.<name>`:

```
pub settings {
  /// How long to wait for a reply.
  wait: duration = 15s from 1ms to 2m
  /// Largest answer in bytes.
  answer: size = 8 MB from 1 KB to 128 MB at most app.memory
}

pub effect Wire {
  read(wait: duration = settings.wait, answer: int = settings.answer) -> text!
}
```

- Every setting needs a `///` help line and a default. Numbers, sizes, durations and text lengths need `from .. to ..`.
- `at most` caps a setting against an earlier setting of the same type or an app limit like `app.memory`.
- An effect input defaulted to `settings.<name>` can be overridden per call within the declared range.
- Plugins with many settings group per-call overrides in one record (`audio.Playback`, `audio.Stream`, `downloads.Limits`, `pick.Limits`, `camera.Limits`, `camera.Reading`).
- Set `http_engine: true` in `settings http` or `settings downloads` (or per call) to use Android's Chrome-based HTTP stack when available.

## Environment at build time

- `env API_URL: text` stops the build when missing. `env MAPS_ID: text?` becomes `nil` with warning `W09` (`--error W09` promotes it to an error). `env PAGE_SIZE: int = 20` uses its default silently.
- Supported types: `text`, `int`, finite `num`, `bool`, plain enums and `?` after one. Constant `bool` branches are removed at build time.
- Process environment variables win over `.env` beside `app.drip`, even when empty. Empty counts as missing. `.env` is plain UTF-8 (`NAME=value`, `\\`, `\n`, `#` comments, max 64 KB) and never runs or expands anything.
- **No secrets in apps:** everything built in can be read from the APK. `private env` is refused, and names with `SECRET`, `TOKEN`, `PASSWORD` or `PRIVATE` warn (`W10`). Keep secrets on a server.
- Values never appear in diagnostics, logs, JSON or reports. `drip env app.drip` shows names, types and origins; `--example` writes `.env.example`.
- `drip test` and `drip sim` ignore the process environment and `.env`, reading only `test env NAME = value` and declared defaults.
- `drip release` asks on missing optional names, stops when a name from the previous release is missing, and lists changed names using salted hashes outside the reproducible build.
