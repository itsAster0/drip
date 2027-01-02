# Sending files to a server

Receipts, profile photos, and PDF applications need to stream files from the phone to a server without loading them into memory or leaking private data. File uploads live in [`plugins/http.drip`](../plugins/http.drip) and [`plugins/http_android`](../plugins/http_android), using Android's `HttpURLConnection` with no external library.

## In Drip

```drip
use http
use pick
needs Http("files.example.com")

// One file in a multipart form (`multipart/form-data`).
pub type Part {
  field: text
  name: text
  mime: text
  file: private Image
}
```

`settings http` adds three upload settings (defaults and ranges in `plugins/http.drip`): `send_wait` (2 m), `upload` (20 MB, not capped at `app.memory` because files stream straight from disk) and `file_count` (10 files per upload):

```drip
// in app.drip
settings http { upload: 20 MB  send_wait: 2m  file_count: 10 }
```

`Http(host: text)` adds two calls:

- **`Http.upload(url, files, form = [:], cookies = "", connect = settings.connect, wait = settings.send_wait, redirects = settings.redirects, answer = settings.answer, headers = [:], limit = settings.upload, query = [:], file_count = settings.file_count, http_engine = settings.http_engine) -> Page!`**
  Sends `POST` with `multipart/form-data`: optional text fields (`form`) followed by 1 to 10 file parts by default (`http.file_count`, or `file_count:` on the call). Works for photos from `Pick.photo` / `Pick.photos` / `Camera` and for documents such as PDFs from `Pick.file`, as well as presigned `POST` endpoints that pair policy fields with a file.
- **`Http.put(url, file, mime, cookies = "", connect = settings.connect, wait = settings.send_wait, redirects = settings.redirects, answer = settings.answer, headers = [:], limit = settings.upload, query = [:], http_engine = settings.http_engine) -> Page!`**
  Sends `PUT` with the single file as the whole request body and `Content-Type: mime`, for presigned object-storage URLs (S3, R2, GCS) and REST resource endpoints.

## Independence from `pick`

`http` and `pick` do not depend on each other. An app that never uses `pick` can still upload a file from a camera plugin or any other plugin. The shared type is the language's existing `Image` (`pub type Image { }`, a file path kept by a plugin). `Pick.photo`, `Pick.photos`, `Pick.file`, and the camera plugin all return an `Image`. Reusing `Image` avoids adding a new built-in type and keeps module version 17 unchanged. Because `Image` can carry a PDF from `Pick.file`, the field in `http.Part` and `Http.put` is named `file: private Image`.

## Privacy, hosts, redirects and uncertain delivery

- **Private files:** `pick.Chosen.image` is `private Image`. `image(from: private Image)` displays it while `drip look` and `drip show` redact private paths as `private`. `Http.upload` takes `files: private [Part]` and `Http.put` takes `file: private Image`, so both `private Image` (from `pick`) and plain `Image` (from another plugin) fit, while scripts cannot log a picked file or send it to a non-private effect.
- **Allowed hosts only:** the engine checks the URL against `needs Http(...)` before native code runs (`.Denied` otherwise).
- **No cross-host redirects:** `http_android` only follows redirects with the same `https` scheme, host and port (`sameServer`). Any redirect to another host returns the 3xx `Page` untouched so the file never leaves the allowed host. On the same host, `307`/`308` rewinds the open file streams and retries; `301`/`302`/`303` drops the body and follows with `GET`.
- **Uncertain delivery:** failures checked before `connect()` (missing file, over `upload` limit, bad MIME or header, count outside `1..file_count`, or `.Offline` when unreachable) guarantee nothing was sent. Once connected, a dropped connection fails with `.Failed("The connection broke off")` and a timeout fails with `.TimedOut` — never `.Offline` — matching `Http.post` and [calls that must not be sent twice](arrive.md#what-must-not-be-sent-twice). On Android 14, an early `413` before reading a small body (16 KB) returns that `413` `Page`, whereas closing the socket mid-stream on a 2 MB body raises `ConnectionResetException` and both `connection.responseCode` (`ProtocolException: unexpected end of stream`) and `connection.errorStream` (`null`) fail to read the reply; `http_android` fails cleanly with `"The connection broke off"` without retrying or hanging. Apps should therefore enforce the server's size cap upfront with `upload` in `settings http`, per-call `limit`, or `photo.size`.

## Upload progress

We checked every mechanism Drip has today for showing a progress bar during a large upload:

- **Callback input `(int, int) -> nil`:** the native plugin interface does not allow function inputs on effects (only a single handle block such as `Lines.open`).
- **Effect event (`on progress`) like `downloads`:** `downloads` pairs a caller-chosen name with a separate `Files` effect and module `state` polled twice a second by default (`downloads.poll`). Adding that to `http.drip` would force every one-shot upload to invent an ID, add state and listeners to every app using `Http.get`/`Http.post`, and still report misleading numbers because Android's kernel TCP send buffer (1–4 MB) lets `outputStream.write` finish before the server receives or processes the bytes.
- **Handle with a block (`Http.sending { up => ... }`):** turns a one-line `Http.upload(...)` call into a multi-line loop with two error sites.

None of these reads simply for a one-shot HTTP call, so `Http.upload` and `Http.put` do not report byte progress today. Screens show an indeterminate `progress("Sending...")` while a `state sending = true` flag is set, and photo resizing keeps typical uploads small. Real byte progress waits for either a lightweight progress reporter in the effect interface or a dedicated background `uploads` plugin (shaped like `downloads`, with a caller name, notification and restart survival) for multi-megabyte transfers that outlive a screen.

## Smaller photos and EXIF location

- **What we observed on Android 14 (without `ACCESS_MEDIA_LOCATION`):** `Pick.photo()`, `Pick.photos()`, and `Pick.file()` copy the bytes returned by the content provider verbatim into the private cache. On the Android 14 emulator with a GPS-tagged JPEG owned by another app (`com.android.shell`, `16.5, 80.5`, plus `Make`/`Model`):
  - The system photo picker (`MediaStore.ACTION_PICK_IMAGES`, `content://media/picker/...`) zeroed out the EXIF GPS coordinates in place (`0.0, 0.0`) while keeping camera `Make`/`Model`.
  - `ACTION_OPEN_DOCUMENT` kept the exact GPS coordinates (`16.5, 80.5`) and `Make`/`Model` intact across all three roots tested: Downloads (`com.android.providers.downloads.documents`), Files (`com.android.externalstorage.documents`), and Images (`com.android.providers.media.documents`).
- **Opt-in resizing and stripping:** `Pick.photo(max_side: int = 0, max_size: int = 0, limits: Limits = Limits { })` and `Pick.photos(limit: int, max_side: int = 0, max_size: int = 0, limits: Limits = Limits { })` accept a longest-side pixel cap (`64..16384`) and/or a byte cap (`4 KB..20 MB`). When either is non-zero, `pick_android` calls the shared `drip.plugin.Photos` helper (`android/plugin/Photos.kt`, also reusable by the camera plugin and dropped by R8 when unused): it picks a power-of-2 `inSampleSize` that bounds decoded pixels to at most 16 million (around 64 MB in `ARGB_8888`) — which can make a very large photo (such as 48 MP with `max_side: 5000`) smaller than `max_side` allows — reads and bakes EXIF orientation into the pixels, composites alpha onto white, scales down without upscaling, and writes a fresh JPEG to disk (stepping quality — and dimensions if still needed — until `<= max_size`). Writing a fresh JPEG from pixels removes all EXIF metadata, including GPS location, camera tags, and embedded thumbnails, regardless of which provider supplied the file. `Chosen.size`, `Chosen.mime` (`"image/jpeg"`), and the display name extension update to match the shrunk file.
- Leaving both `0` keeps the bytes returned by the provider bit-for-bit (preserving lossless PNGs or untouched originals).

## Native streaming and safety

- **Pre-flight open:** before calling `connect()`, `http_android` validates headers, file count (`1..file_count`, 10 by default via `http.file_count`), non-empty field names, strict ASCII MIME tokens (`type/subtype`, max 127 chars, no `;` or line breaks), opens every file as a `FileInputStream` (at most `file_count` FDs, closed in `finally`), and sums `channel.size()` against `limit`. A file evicted from cache fails immediately with `"The file is no longer available"` before any network traffic, and holding the FD open avoids races if cache cleanup unlinks the path mid-transfer.
- **Exact length and flat memory:** `MultipartBody` and `FileBody` compute the exact UTF-8 byte length as a `Long` and pass it to `setFixedLengthStreamingMode(length)`, streaming in 64 KB chunks. Android never buffers the file in heap and never transparently sends the request a second time.
- **Boundary and headers:** boundaries use 24 bytes (192 bits) from `SecureRandom` encoded as hex (`----drip<48 hex>`), making accidental collision in any file negligible. In `Content-Disposition`, `name` and `filename` escape `"`, `\r`, `\n`, `\`, and ASCII control bytes (`%22`, `%0D`, `%0A`, `%5C`, `%XX`), replace `/` in `filename` with `_`, fall back to `"file"` when empty, and encode Unicode as UTF-8 counted in exact bytes for `Content-Length`.
- **Cancellation and write stalls:** `call.onCancel` sets a flag and calls `connection.disconnect()`; the write loop also checks the flag before each 64 KB chunk so cancelling closes the socket promptly. Because Android's `HttpURLConnection` only enforces `readTimeout` on reads, requests with a body also arm a shared lazy daemon watch that resets on every written chunk and disconnects with `.TimedOut` if sending makes no progress for `wait` (`send_wait`). Calls without a body start no watch thread.

## Testing

In `drip test`, `answer(Http.upload, (url, files, form) => ...)` and `answer(Http.put, (url, file, mime) => ...)` answer calls and inspect every field without listing trailing defaults, and `picture("sample.jpg")` creates a test `Image` without needing a bundled file. `drip sim` explores errors and timings with no extra code.

## Decisions

| Decision | Reason |
|---|---|
| `Http.upload` (multipart `POST`) and `Http.put` (raw `PUT`) instead of overloading `Http.post` | Separate longer default timeout (`send_wait`), clean 2–3 parameter `answer(...)` inspection in tests, and zero breakage to existing `Http.post` callers |
| `POST` for multipart and `PUT` for raw single-file body; no raw file `POST` or `PATCH` | Covers standard form APIs, S3 presigned POSTs (`upload`) and S3/R2/GCS presigned PUTs (`put`) with ~20 lines of shared streaming code (`Http.post_json` and `Http.request` handle JSON and text bodies) |
| Reuse `Image` as the common file type between `pick`, `camera` and `http` | Keeps `http` and `pick` independent, needs no new built-in type, and keeps module version 17 unchanged |
| `upload` limit in `settings http` not capped at `app.memory` | Uploads stream from disk in 64 KB chunks, so a 32 MB VM can safely stream a 20 MB+ file |
| No upload progress API on `Http` yet | Neither events nor handle blocks read cleanly for a one-shot call; waits for effect callbacks or a background `uploads` plugin |
| `max_side` and `max_size` on `Pick.photo`/`Pick.photos` instead of `Http` | Shrinks once at pick time (not on retry), keeps `Chosen.size` accurate before sending, strips EXIF GPS early, and keeps image codecs out of `http_android` |
| Open `FileInputStream`s before `connect()` and hold until `finally` | Catches evicted cache files before any packet leaves and prevents mid-upload unlink or size-change races |
| 192-bit `SecureRandom` boundary + `setFixedLengthStreamingMode(Long)` | Prevents boundary collisions, keeps heap flat on 20 MB files, and stops Android from retrying uploads silently |
