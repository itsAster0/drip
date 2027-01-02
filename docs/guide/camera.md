# Camera, scanning codes and photos

Embed `camera.preview` in your own screen with your own size, corners and overlay. Call `Camera.allow()` before showing it, or handle `.Denied` in `on_state`.

```
use apps
use camera

screen TicketScanner() needs Camera.allow {
  state allowed = false
  state torch = false
  state has_light = false
  state status: camera.State = .Starting
  state found = ""

  on open {
    has_light = Camera.has_torch()
    Camera.allow() else {
      status = .Denied
      return
    }
    allowed = true
  }

  column(width: .fill, height: .fill, pad: 16, gap: 12) {
    if allowed {
      stack(width: .fill, height: 320, corners: 16, clip: true) {
        camera.preview(
          torch:,
          kinds: [.Qr, .Code128],
          on_state: s => { status = s },
          on_code: seen => { found = seen.text }
        )
        column(width: .fill, height: .fill, align: .center, justify: .center) {
          box(width: 200, height: 200, corners: 12, border: 2) { }
        }
      }
      if has_light {
        button(if torch { "Light off" } else { "Light on" }) { torch = !torch }
      }
    } else {
      text("Camera permission is needed")
    }
    if found.starts("https://tickets.example/") {
      button("Open ticket") { Apps.browser(found) else { return } }
    } else if found != "" {
      text("Code: {found}")
    }
  }
}
```

- **Untrusted text:** a scanned code comes from a stranger. Check its prefix, host or format before opening an address or acting on it.
- **Repeated scans:** a code with the same `kind` and `text` is delivered once and ignored until it has been out of sight for 2 seconds by default (`camera.cooldown`), or until the preview pauses and resumes.
- **Settings:** change defaults in `app.drip` with `settings camera { cooldown: 5s }`, or override one preview with `camera.preview(reading: camera.Reading { cooldown: 5s })` or one photo with `Camera.photo(limits: camera.Limits { parallel: 1 })`.
- **Simple scan:** `let seen = camera.scan(words: camera.Words { title: "Scan ticket", cancel: "Close" }) else err { return }` opens a ready-made scanning screen written in Drip (all labels have English defaults) and gives `nil` if dismissed.
- **Taking a photo:** `let shot = Camera.photo(max_side: 1600) else err { return }` returns `camera.Photo?` (`name`, `mime`, `size` and a private `image`), the same shape as `Pick.photo()`, or `nil` if dismissed. `max_side` and `max_size` re-encode as JPEG and strip EXIF/GPS metadata.
- **Zoom and exposure:** pass `zoom:` (1.0 to `Camera.zoom_range().max`) and `exposure:` (steps inside `Camera.exposure_range()`) to `camera.preview`. Out-of-range values clamp safely; Android 11+ uses `CONTROL_ZOOM_RATIO`, older phones crop the sensor region.
- **Video:** toggle `recording: true` / `false` on `camera.preview`, with an `on_video` callback receiving a `camera.Video` (`name`, `mime`, `size`, private `file`) or `nil`. Pass `video_limits` with a `camera.VideoLimits` record to cap duration and size (also the `camera.video_duration` and `camera.video_bytes` settings). For sound call `Camera.allow_audio()` and pass `audio: true`; without `RECORD_AUDIO` an audio request gives `nil`.
- **Tests:** `happen(Camera.code, camera.Code { kind: .Qr, text: "T-42" })` delivers a code to an open preview or `camera.scan()`; `happen(Camera.state, .Busy)` sends a state. See [camera.md](../camera.md).
