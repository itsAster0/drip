# Web sockets

Bidirectional text connections over TLS (`wss://`), for apps where both sides speak while the screen is open: chat, live scores, a delivery on a map, or working on a document together. It lives in [`plugins/sockets.drip`](../plugins/sockets.drip) with its Android half in [`plugins/sockets_android`](../plugins/sockets_android), using Android's own TLS and non-blocking sockets with no outside library.

An app that does not `use sockets` has no class, permission, or byte of it.

## In Drip

```drip
use sockets
needs Sockets("chat.example.com")

pub settings {
  /// How long to wait for the server to accept the connection.
  connect: duration = 15s from 1ms to 2m
  /// How long the server can stay silent before the connection is dropped.
  quiet: duration = 60s from 1ms to 5m
  /// How often to send a ping while connected. Set to 0ms to send none.
  ping: duration = 30s from 0ms to 5m
  /// Largest single message, in or out, and most unread bytes kept waiting.
  message: size = 1 MB from 1 KB to 16 MB at most app.memory
}

pub type Socket { }

pub effect Sockets(wss: text) {
  open<T>(
    url: text,
    cookies: private text = "",
    headers: private [text: text] = [:],
    connect: duration = settings.connect,
    quiet: duration = settings.quiet,
    ping: duration = settings.ping,
    message: int = settings.message,
    run: (Socket) -> T!
  ) -> T!
  send(socket: Socket, text: text) -> nil!
  next(socket: Socket) -> [text]!
  close(socket: Socket, code: int = 1000, reason: text = "") -> nil!
}
```

- **Ownership:** the block of `Sockets.open` owns the `Socket` handle, just like [`Lines.open`](native.md#connections). Leaving the block — by return, failure, bug, cancel, leaving the screen, going to the background, or engine shutdown — closes the socket and ends its thread. `Socket` cannot be stored in state or passed out of the block.
- **With `connected { to => .. }`:** a `source` or `saved source` opens the socket inside `connected`, sends any subscribe or resume message with `Sockets.send`, gives the initial state with `to.give`, and loops on `Sockets.next`. All screens share one connection; it ends when the last screen leaves or the app goes to the background, and begins again when a screen returns.
- **Only `wss://` and `needs` hosts:** `Sockets` declares `(wss: text)`. With one host in `needs Sockets("chat.example.com")`, `Sockets.open("/chat")` becomes `wss://chat.example.com/chat`. With several hosts or a wildcard, the call passes a full `wss://` URL. The engine refuses `ws://`, `http://`, `https://`, and unlisted hosts with `.Denied` before the plugin runs, and the plugin checks `wss://` again.
- **Text only:** Drip has no `bytes` type. If the server sends a binary frame, the plugin sends Close `1003` (Unsupported Data) and fails the connection with `"The server sent binary data"`.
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

- **Handshake:** 16-byte `Sec-WebSocket-Key` from `SecureRandom`; verifies `HTTP/1.1 101`, `Upgrade: websocket`, `Connection` token `upgrade`, exact single `Sec-WebSocket-Accept` (`SHA-1(key + GUID)`), no unexpected `Sec-WebSocket-Extensions`, and no unrequested `Sec-WebSocket-Protocol`. Response headers are capped at 16 KB; any frame bytes pipelined after `\r\n\r\n` are fed directly into the frame decoder.
- **Masking:** every client frame uses a fresh 4-byte masking key from `SecureRandom`. Masked frames from the server are refused with Close `1002`.
- **Fragmentation and control frames:** reassembles fragmented text frames (`FIN=0` followed by `0x0` continuations); handles interleaved `Ping` (`0x9`), `Pong` (`0xA`), and `Close` (`0x8`) inside fragmented messages; rejects fragmented or oversized (`> 125` bytes) control frames, reserved bits (`RSV1..3 != 0`), unknown opcodes, unexpected continuations, and non-minimal length encodings (`1002`).
- **Lengths before memory:** 64-bit MSB-set lengths are rejected (`1002`); single-frame and cumulative fragmented lengths are checked in 64-bit arithmetic against `message` before allocating; frame buffers grow incrementally from 8 KB instead of pre-allocating an advertised length. Oversized messages send Close `1009` and fail with `"A message is too long"`.
- **UTF-8:** streaming strict UTF-8 decoding (`CodingErrorAction.REPORT`) across text fragments and close reasons. Invalid UTF-8 sends Close `1007` and fails with `"The server sent invalid text"`.
- **Close codes:** validates wire codes (`1000..1003`, `1007..1014`, `3000..4999`; rejects 1-byte payloads, `1004`, `1005`, `1006`, `1015`, `1016..2999`, `< 1000`, `>= 5000`). Echoes Close on peer close and delivers all earlier unread messages before failing `next`.
- **No compression:** `permessage-deflate` is not offered. It adds native zlib heap per open socket and decompression-bomb/CRIME risk while saving little on short mobile messages.

## Testing (`drip test` and `drip sim`)

`plugins/sockets.drip` ships a `test answer Sockets` stand-in alongside test helpers (`sockets.receive`, `sockets.drop`, `sockets.sent`), using a general test-only wait/wake pair (`test_wait` / `test_wake` in `drip test` and `drip sim`). `Sockets.next` pauses without polling timers when the inbox is empty — so `Clock.move(1h)` does not spin and `drip sim` explores reconnects and message ordering cleanly. Explicit `answer(Sockets.open, ..)` / `answer(Sockets.next, ..)` overrides still work as for `Lines`.

## Decisions

| Decision | Reason |
|---|---|
| Separate `sockets` + `sockets_android` plugin (not inside `http_android`) | Apps that only use `http` carry zero WebSocket code |
| `pub effect Sockets(wss: text)` checked in `drip-code::needs` | Engine enforces `wss://` and `needs` hosts before the plugin runs, expands `/path` to `wss://host/path`, and keeps module version 16 unchanged |
| Binary frames fail with Close `1003` and clear text (no "drop" setting) | Silent drops hide server mismatches; no extra setting to misconfigure; matches `lines` ("none is ever left out") |
| `Sockets.send` waits for socket write; concurrent overflow fails with `.Full` | Natural backpressure for sequential loops, bounded memory under bursts, and `.Full` promises nothing of the rejected message was sent |
| `SocketChannel` + `Selector` + `SSLEngine` on one daemon thread | Zero external libraries, strictly at most 1 thread per socket (0 when closed), zero idle polling, and read pause without blocking send/ping |
| No `permessage-deflate` compression | Avoids native zlib memory per socket and zip-bomb/CRIME hazards; keeps RSV bits strictly 0 |
| Jittered backoff (`[base/2, base]`) in `drip-engine` `sources.rs` | Prevents thundering herds for every connection kind (`lines`, `sockets`, regular sources), replays deterministically, and stays within the documented 2s–5m upper bounds |
| Test-only `test_wait` / `test_wake` + `test answer` for `open` handles | Lets any connection plugin's stand-in pause cleanly in `drip test` and `drip sim` without polling timers |
