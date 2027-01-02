# Web sockets

Bidirectional text and binary connections over TLS (`wss://`), for apps where both sides speak while the screen is open: chat, live scores, a delivery on a map, or working on a document together. It lives in [`plugins/sockets.drip`](../plugins/sockets.drip) with its Android half in [`plugins/sockets_android`](../plugins/sockets_android), using Android's own TLS and non-blocking sockets with no outside library.

An app that does not `use sockets` has no class, permission, or byte of it.

## In Drip

```drip
use sockets
needs Sockets("chat.example.com")

// in app.drip (all settings and ranges are in plugins/sockets.drip)
settings sockets { quiet: 2m  grace: 5s  deflate: true }

pub type Socket { }

pub enum Event {
  Message(text)
  Binary(text)
}

pub effect Sockets(wss: text) {
  open<T>(
    url: text,
    cookies: private text = "",
    headers: private [text: text] = [:],
    connect: duration = settings.connect,
    quiet: duration = settings.quiet,
    ping: duration = settings.ping,
    message: int = settings.message,
    grace: duration = settings.grace,
    handshake: int = settings.handshake,
    proxy: int = settings.proxy,
    deflate: bool = settings.deflate,
    run: (Socket) -> T!
  ) -> T!
  send(socket: Socket, text: text) -> nil!
  send_binary(socket: Socket, base64: text) -> nil!
  next(socket: Socket) -> [text]!
  next_event(socket: Socket) -> [Event]!
  close(socket: Socket, code: int = 1000, reason: text = "") -> nil!
}
```

- **Ownership:** the block of `Sockets.open` owns the `Socket` handle, just like [`Lines.open`](native.md#connections). Leaving the block — by return, failure, bug, cancel, leaving the screen, going to the background, or engine shutdown — closes the socket and ends its thread. `Socket` cannot be stored in state or passed out of the block.
- **With `connected { to => .. }`:** a `source` or `saved source` opens the socket inside `connected`, sends any subscribe or resume message with `Sockets.send` (or `Sockets.send_binary`), gives the initial state with `to.give`, and loops on `Sockets.next` (text-only) or `Sockets.next_event` (text and binary). All screens share one connection; it ends when the last screen leaves or the app goes to the background, and begins again when a screen returns.
- **Only `wss://` and `needs` hosts:** `Sockets` declares `(wss: text)`. With one host in `needs Sockets("chat.example.com")`, `Sockets.open("/chat")` becomes `wss://chat.example.com/chat`. With several hosts or a wildcard, the call passes a full `wss://` URL. The engine refuses `ws://`, `http://`, `https://`, and unlisted hosts with `.Denied` before the plugin runs, and the plugin checks `wss://` again.
- **Text and binary frames:** text-only callers keep using `Sockets.send` and `Sockets.next` — if the server sends a binary frame while using `Sockets.next`, the plugin sends Close `1003` (Unsupported Data) and fails the connection with `"The server sent binary data"`. Apps that exchange binary frames call `Sockets.send_binary(socket, base64)` and `Sockets.next_event(socket)` (returning `Event.Message(text)` and `Event.Binary(base64)` in order). Because Drip has no `bytes` type yet, binary payloads cross as standard padded base64 text (matching `pictures.from_base64`); malformed base64 fails cleanly with `"Invalid base64 data"` without closing the socket.
- **Compression (`permessage-deflate`):** enabled by default (`deflate: true` in `settings sockets` or per `Sockets.open`), offering `Sec-WebSocket-Extensions: permessage-deflate; client_no_context_takeover`. Set `deflate: false` to omit compression negotiation.
- **Cookies and headers:** `cookies` accepts the same private cookie jar string that `Http.get` and `Http.post` return and sends matching `Cookie` headers on the upgrade request. Custom `headers` follow the same ASCII and reserved-name rules as `Http`, plus rejecting WebSocket handshake headers (`Upgrade`, `Connection`, `Sec-WebSocket-*`).
- **No redirects:** any HTTP status other than `101` (including `301`/`302`/`307`/`308`) fails immediately. No redirect to another host or path is followed.

## Reconnecting after a loss

Reconnection stays in [`connected`](sources.md#sources-that-stay-connected) and the engine's source scheduler (`crates/drip-engine/src/live/sources.rs`), not inside `sockets`, so every connection plugin (`lines`, `sockets`, and any app plugin) gets the same rules:

- **Exponential backoff with jitter:** after a failure or early drop, a source waits a random duration in half to full of the current step — `1–2s`, `2–4s`, `4–8s`, up to `2.5–5m` — seeded per start from the app's random seed (and recorded in replays so replays stay exact). When the network returns (`online`) or the user returns to the screen or calls `refresh()`, the wait ends at once.
- **App owns recovery:** when a connection is lost, nothing sent in flight is ever assumed to have arrived. On reconnect, the block runs from the top and asks the server for what it missed (by cursor, timestamp, or full snapshot).

## Backpressure and memory bounds

- **Reading (slow script):** unread messages wait in a bounded queue counted as UTF-8 bytes plus 32 bytes per message (so empty messages cannot fill memory). Once queued bytes reach `message`, the connection removes `OP_READ` from its selector until the script calls `Sockets.next`. TCP flow control then makes the server wait. Nothing is dropped silently. Only the newest `Ping` waits for its answer. While reading is paused by the script, the `quiet` silence timer pauses too so a slow screen is not blamed on the server.
- **Sending (slow network or burst):** `Sockets.send` checks UTF-8 length against `message` before allocating, encodes the masked frame, and waits until the encrypted bytes are written to the socket buffer. A sequential loop therefore paces itself naturally to the network. If concurrent calls push pending outbound bytes over `message`, the excess `Sockets.send` fails immediately with `.Full` before allocating — promising nothing of that message was sent. If a connection stalls until `quiet` expires, pending sends fail with `.TimedOut` (uncertain delivery).

## Native transport on Android 8–16

Android 8 to 16 (API 26–36) has no built-in WebSocket client: `java.net.http` is absent from the Android SDK, and `HttpURLConnection` does not expose a raw socket after `101 Switching Protocols`.

| Option on Android 8–16 | Threads per socket | Idle wakeups | Read pause without blocking send/ping |
|---|---|---|---|
| `SSLSocket` (blocking) | 2 (reader + writer/pinger), or 1 with `soTimeout` polling | None with 2 threads; frequent with `soTimeout` | Blocking reader cannot write pings/sends on one thread |
| **`SocketChannel` + `Selector` + `SSLEngine`** | **1 (0 when closed)** | **0 (`Selector.select` sleeps until data or next ping/quiet deadline)** | **Yes — clear `OP_READ` while `OP_WRITE` and timers keep working** |

Each open connection runs on one dedicated daemon thread (`"websocket"`) that exits as soon as the connection closes, leaving zero threads when no socket is open and consuming no slots from the shared plugin worker pool.

### TLS, certificates, and proxies

- **App network security rules:** uses `SSLContext.getDefault()`, which on Android 8–16 uses `NetworkSecurityTrustManager` and honors the app's `network_security_config.xml` (custom trust anchors, debug overrides, certificate pins).
- **Certificate hostname check:** sets `endpointIdentificationAlgorithm = "HTTPS"` and `SNIHostName` (for DNS names, skipped for IP literals per RFC 6066) on `SSLEngine.sslParameters`, and also verifies `HttpsURLConnection.getDefaultHostnameVerifier().verify(host, session)` right after handshake before writing a single byte of the HTTP upgrade request or cookies.
- **Addresses:** a host with several is tried one after the other, each with its share of `connect`. An unknown host is `.Offline`, as without a network.
- **Proxies:** checks `ProxySelector.getDefault()` for an `HTTP` proxy and tunnels TLS with an unauthenticated `CONNECT host:port HTTP/1.1` request when one is configured. Authenticating proxies (`407`), SOCKS proxies, and JavaScript PAC scripts are not supported.

### RFC 6455 rules

- **Handshake:** 16-byte `Sec-WebSocket-Key` from `SecureRandom`; verifies `HTTP/1.1 101`, `Upgrade: websocket`, `Connection` token `upgrade`, exact single `Sec-WebSocket-Accept` (`SHA-1(key + GUID)`), valid `Sec-WebSocket-Extensions` (`permessage-deflate` only when offered, rejecting unknown extensions, duplicate parameters, or unoffered `client_max_window_bits`), and no unrequested `Sec-WebSocket-Protocol`. Response headers are capped at 16 KB by default (`sockets.handshake`), and proxy reply headers at 8 KB (`sockets.proxy`); any frame bytes pipelined after `\r\n\r\n` are fed directly into the frame decoder.
- **Masking:** every client frame uses a fresh 4-byte masking key from `SecureRandom`. Masked frames from the server are refused with Close `1002`.
- **Fragmentation and control frames:** reassembles fragmented text and binary frames (`FIN=0` followed by `0x0` continuations); handles interleaved `Ping` (`0x9`), `Pong` (`0xA`), and `Close` (`0x8`) inside fragmented messages; rejects fragmented or oversized (`> 125` bytes) control frames, `RSV2`/`RSV3` bits, `RSV1` when `permessage-deflate` is inactive or on continuation/control frames, unknown opcodes, unexpected continuations, and non-minimal length encodings (`1002`).
- **Lengths before memory:** 64-bit MSB-set lengths are rejected (`1002`); single-frame and cumulative fragmented lengths are checked in 64-bit arithmetic against `message` before allocating; frame buffers grow incrementally from 8 KB instead of pre-allocating an advertised length. Oversized messages send Close `1009` and fail with `"A message is too long"`.
- **UTF-8:** streaming strict UTF-8 decoding (`CodingErrorAction.REPORT`) across text fragments and close reasons. Invalid UTF-8 sends Close `1007` and fails with `"The server sent invalid text"`.
- **Close codes:** validates wire codes (`1000..1003`, `1007..1014`, `3000..4999`; rejects 1-byte payloads, `1004`, `1005`, `1006`, `1015`, `1016..2999`, `< 1000`, `>= 5000`). Echoes Close on peer close, waits up to 2 s by default (`sockets.grace`) to finish closing, and delivers all earlier unread messages before failing `next` / `next_event`.
- **Compression (`permessage-deflate`, RFC 7692):** when `deflate: true` and the server accepts `permessage-deflate`, inbound `RSV1=1` messages are inflated incrementally via `java.util.zip.Inflater(true)` with a strict decompressed byte cap equal to `message` — stopping zip bombs immediately with Close `1009` (`"A message is too long"`), and freeing native zlib state on close. Outbound payloads of at least 128 bytes are compressed with `Deflater(DEFAULT_COMPRESSION, true)` (`SYNC_FLUSH`, stripping the trailing `00 00 FF FF`) and sent with `RSV1=1` only when smaller than the raw payload; `client_no_context_takeover` resets outbound compression state per message.

## Testing (`drip test` and `drip sim`)

`plugins/sockets.drip` ships a `test answer Sockets` stand-in alongside test helpers (`sockets.receive`, `sockets.receive_binary`, `sockets.drop`, `sockets.sent`, `sockets.sent_binary`, `sockets.sent_events`), using a general test-only wait/wake pair (`test_wait` / `test_wake` in `drip test` and `drip sim`). `Sockets.next` and `Sockets.next_event` pause without polling timers when the inbox is empty — so `Clock.move(1h)` does not spin and `drip sim` explores reconnects and message ordering cleanly. Explicit `answer(Sockets.open, ..)` / `answer(Sockets.next, ..)` overrides still work as for `Lines`.

## Decisions

| Decision | Reason |
|---|---|
| Separate `sockets` + `sockets_android` plugin (not inside `http_android`) | Apps that only use `http` carry zero WebSocket code |
| `pub effect Sockets(wss: text)` checked in `drip-code::needs` | Engine enforces `wss://` and `needs` hosts before the plugin runs, expands `/path` to `wss://host/path`, and keeps module version 16 unchanged |
| `Sockets.next_event` + `Sockets.send_binary` with base64, while keeping `Sockets.next` text-only (Close `1003` on binary) | Preserves existing text callers and catches unexpected binary frames cleanly while supporting binary protocols until Drip has a `bytes` type |
| `Sockets.send` / `send_binary` wait for socket write; concurrent overflow fails with `.Full` | Natural backpressure for sequential loops, bounded memory under bursts, and `.Full` promises nothing of the rejected message was sent |
| `SocketChannel` + `Selector` + `SSLEngine` on one daemon thread | Zero external libraries, strictly at most 1 thread per socket (0 when closed), zero idle polling, and read pause without blocking send/ping |
| `permessage-deflate` with `client_no_context_takeover` and strict `message` inflate cap | Cuts mobile bandwidth on repetitive payloads, avoids cross-message client dictionary leaks, frees native zlib state cleanly, and stops decompression bombs at `message` bytes |
| Jittered backoff (`[base/2, base]`) in `drip-engine` `sources.rs` | Prevents thundering herds for every connection kind (`lines`, `sockets`, regular sources), replays deterministically, and stays within the documented 2s–5m upper bounds |
| Test-only `test_wait` / `test_wake` + `test answer` for `open` handles | Lets any connection plugin's stand-in pause cleanly in `drip test` and `drip sim` without polling timers |
