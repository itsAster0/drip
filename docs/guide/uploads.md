# Sending files

Use `http` and `pick` to choose a photo or file, preview it, and stream it to a host in `needs`:

```
use http
use pick
needs Http("files.example.com")

screen Receipt() {
  state chosen: pick.Chosen? = nil
  state note = ""
  state error: text? = nil
  state sent = false

  column {
    button("Choose photo") {
      let one = Pick.photo(max_side: 1600, max_size: 500000) else err {
        error = err.message
        return
      }
      if let photo = one {
        chosen = photo
        error = nil
      }
    }
    if let photo = chosen {
      image(photo.image, about: "Receipt photo")
      button("Send") {
        send_receipt(photo, note) else err {
          error = err.message
          return
        }
        sent = true
        error = nil
      }
    }
    if let why = error {
      text(why)
      if let photo = chosen {
        button("Try again") {
          send_receipt(photo, note) else err {
            error = err.message
            return
          }
          sent = true
          error = nil
        }
      }
    }
    if sent { text("Sent") }
  }
}

fn send_receipt(photo: pick.Chosen, note: text) -> nil! {
  let part = http.Part { field: "receipt", name: photo.name, mime: photo.mime, file: photo.image }
  let page = Http.upload("/receipts", [part], form: ["note": note]) else fail
  if page.status != 200 { fail("The server said {page.status}") }
}

test "choose a photo, fail once and try again" {
  let img = picture("receipt.jpg")
  let sample = pick.Chosen { name: "receipt.jpg", mime: "image/jpeg", size: 24000, image: img }
  answer(Pick.photo, sample)
  answer(Http.upload, fail(.Offline))
  open(Receipt())
  press("Choose photo")
  press("Send")
  check(shows("Try again"))
  answer(Http.upload, http.Page { body: "ok", status: 200 })
  press("Try again")
  check(shows("Sent"))
}
```

- Pass `max_side` or `max_size` to `Pick.photo` or `Pick.photos` to shrink camera photos, apply rotation and take out EXIF location (GPS).
- Send up to 10 files by default (`http.file_count`) with `Http.upload` (including PDFs from `Pick.file(["application/pdf"])`). For a signed URL expecting the file alone as the body, call `Http.put(url, doc.image, doc.mime)`.
- Check file sizes upfront with `limit` (or `settings http { upload: 10 MB  send_wait: 3m  file_count: 20 }` in `app.drip`) so oversized files fail before sending rather than hitting a mid-stream close.
- Picked files are `private Image`: they stream directly from disk, go only to hosts in `needs`, and never follow cross-host redirects. See [uploads.md](../uploads.md).
